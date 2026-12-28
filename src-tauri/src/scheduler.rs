//! Centralized, deadlock-free Tokio job scheduler for Intense Media Downloader.
//!
//! Guarantees:
//! - Single authoritative scheduling loop (no competing `run_session` runners or per-session mutexes).
//! - Instant wakeup on submit, user approval, retry, resume, limit change, or job exit via `Notify`.
//! - Bounded global concurrency (`global_limit`) and per-session concurrency (`per_session_limit`) so
//!   independent sessions progress in parallel without starving one another.
//! - Strict job-level deduplication: the same `job_id` can never be queued twice or executed twice concurrently.
//! - RAII permit & active-registration cleanup on normal completion, errors, AND panics.
//! - Graceful shutdown: stops new dispatches, signals `Paused` to active jobs, and awaits exit up to a timeout.

use crate::ytdlp::ControlSignal;
use async_trait::async_trait;
use futures_util::FutureExt;
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{watch, Notify};

#[async_trait]
pub trait JobRunner: Send + Sync + 'static {
    async fn execute(&self, job_id: String, control: watch::Receiver<ControlSignal>);
    async fn on_panic(&self, job_id: String, error_message: String);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitOutcome {
    Enqueued,
    Prioritized,
    AlreadyQueued,
    AlreadyRunning,
    ShuttingDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlOutcome {
    SignaledRunning,
    RemovedFromQueue,
    NotScheduled,
}

#[derive(Debug, Clone)]
struct QueuedEntry {
    job_id: String,
    session_id: String,
    multi_job_session: bool,
}

struct SchedulerInner {
    queued_order: VecDeque<QueuedEntry>,
    queued_set: HashSet<String>,
    running: HashMap<String, watch::Sender<ControlSignal>>,
    running_sessions: HashMap<String, String>,
    session_running_counts: HashMap<String, usize>,
    global_limit: usize,
    per_session_limit: usize,
    dispatcher_started: bool,
    shutting_down: bool,
}

impl SchedulerInner {
    fn new(global_limit: usize, per_session_limit: usize) -> Self {
        Self {
            queued_order: VecDeque::new(),
            queued_set: HashSet::new(),
            running: HashMap::new(),
            running_sessions: HashMap::new(),
            session_running_counts: HashMap::new(),
            global_limit: global_limit.clamp(1, 32),
            per_session_limit: per_session_limit.clamp(1, 32),
            dispatcher_started: false,
            shutting_down: false,
        }
    }

    fn can_dispatch(&self, entry: &QueuedEntry) -> bool {
        if self.running.len() >= self.global_limit {
            return false;
        }
        if self.running.contains_key(&entry.job_id) {
            return false;
        }
        if entry.multi_job_session {
            let active_in_session = self
                .session_running_counts
                .get(&entry.session_id)
                .copied()
                .unwrap_or(0);
            if active_in_session >= self.per_session_limit {
                return false;
            }
        }
        true
    }
}

struct ActiveJobGuard {
    inner: Arc<Mutex<SchedulerInner>>,
    dispatch_notify: Arc<Notify>,
    idle_notify: Arc<Notify>,
    job_id: String,
    session_id: String,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        let should_notify_idle = {
            if let Ok(mut g) = self.inner.lock() {
                g.running.remove(&self.job_id);
                g.running_sessions.remove(&self.job_id);
                if let Some(count) = g.session_running_counts.get_mut(&self.session_id) {
                    if *count <= 1 {
                        g.session_running_counts.remove(&self.session_id);
                    } else {
                        *count -= 1;
                    }
                }
                g.running.is_empty()
            } else {
                false
            }
        };
        // Always wake dispatcher immediately so the next ready job takes this freed slot.
        self.dispatch_notify.notify_one();
        if should_notify_idle {
            self.idle_notify.notify_waiters();
        }
    }
}

#[derive(Clone)]
pub struct JobScheduler {
    inner: Arc<Mutex<SchedulerInner>>,
    dispatch_notify: Arc<Notify>,
    idle_notify: Arc<Notify>,
    runner: Arc<std::sync::RwLock<Option<Arc<dyn JobRunner>>>>,
}

impl JobScheduler {
    pub fn new(global_limit: usize, per_session_limit: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(SchedulerInner::new(
                global_limit,
                per_session_limit,
            ))),
            dispatch_notify: Arc::new(Notify::new()),
            idle_notify: Arc::new(Notify::new()),
            runner: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    pub fn attach_runner(&self, runner: Arc<dyn JobRunner>) {
        if let Ok(mut g) = self.runner.write() {
            *g = Some(runner);
        }
    }

    /// Start the single dispatcher loop lazily inside an active Tokio runtime.
    pub fn ensure_started(&self) {
        let should_spawn = {
            let Ok(mut g) = self.inner.lock() else {
                return;
            };
            if g.dispatcher_started || g.shutting_down {
                false
            } else {
                g.dispatcher_started = true;
                true
            }
        };
        if !should_spawn {
            return;
        }

        let inner = self.inner.clone();
        let dispatch_notify = self.dispatch_notify.clone();
        let idle_notify = self.idle_notify.clone();
        let runner_slot = self.runner.clone();

        tokio::spawn(async move {
            loop {
                let to_dispatch = {
                    let Ok(mut g) = inner.lock() else {
                        break;
                    };
                    if g.shutting_down {
                        break;
                    }
                    let mut picked: Vec<(QueuedEntry, watch::Receiver<ControlSignal>)> = Vec::new();
                    let mut scan_idx = 0usize;
                    while scan_idx < g.queued_order.len() && g.running.len() < g.global_limit {
                        let eligible = g
                            .queued_order
                            .get(scan_idx)
                            .is_some_and(|e| g.can_dispatch(e));
                        if eligible {
                            if let Some(entry) = g.queued_order.remove(scan_idx) {
                                g.queued_set.remove(&entry.job_id);
                                let (tx, rx) = watch::channel(ControlSignal::Running);
                                g.running.insert(entry.job_id.clone(), tx);
                                g.running_sessions
                                    .insert(entry.job_id.clone(), entry.session_id.clone());
                                *g.session_running_counts
                                    .entry(entry.session_id.clone())
                                    .or_insert(0) += 1;
                                picked.push((entry, rx));
                                // Do not advance scan_idx since next item shifted into scan_idx.
                                continue;
                            }
                        }
                        scan_idx += 1;
                    }
                    picked
                };

                if !to_dispatch.is_empty() {
                    let runner_opt = runner_slot.read().ok().and_then(|r| r.clone());
                    for (entry, rx) in to_dispatch {
                        let guard = ActiveJobGuard {
                            inner: inner.clone(),
                            dispatch_notify: dispatch_notify.clone(),
                            idle_notify: idle_notify.clone(),
                            job_id: entry.job_id.clone(),
                            session_id: entry.session_id.clone(),
                        };
                        let Some(runner) = runner_opt.clone() else {
                            drop(guard);
                            continue;
                        };
                        tokio::spawn(async move {
                            let _guard = guard;
                            let jid = entry.job_id;
                            let jid_panic = jid.clone();
                            let outcome = AssertUnwindSafe(runner.execute(jid, rx))
                                .catch_unwind()
                                .await;
                            if let Err(payload) = outcome {
                                let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                                    (*s).to_string()
                                } else if let Some(s) = payload.downcast_ref::<String>() {
                                    s.clone()
                                } else {
                                    "Unexpected worker task panic.".to_string()
                                };
                                runner.on_panic(jid_panic, msg).await;
                            }
                        });
                    }
                }

                // Wait until new job, approval, retry, limit change, shutdown, or worker exit wakes us.
                let is_shutting_down = inner.lock().map(|g| g.shutting_down).unwrap_or(true);
                if is_shutting_down {
                    break;
                }
                dispatch_notify.notified().await;
            }
        });
    }

    pub fn set_limits(&self, global_limit: usize, per_session_limit: usize) {
        if let Ok(mut g) = self.inner.lock() {
            g.global_limit = global_limit.clamp(1, 32);
            g.per_session_limit = per_session_limit.clamp(1, 32);
        }
        self.dispatch_notify.notify_one();
    }

    pub fn submit(
        &self,
        job_id: String,
        session_id: String,
        multi_job_session: bool,
        prioritize: bool,
    ) -> SubmitOutcome {
        let outcome = {
            let Ok(mut g) = self.inner.lock() else {
                return SubmitOutcome::ShuttingDown;
            };
            if g.shutting_down {
                return SubmitOutcome::ShuttingDown;
            }
            if g.running.contains_key(&job_id) {
                return SubmitOutcome::AlreadyRunning;
            }
            if g.queued_set.contains(&job_id) {
                if prioritize {
                    if let Some(pos) = g.queued_order.iter().position(|e| e.job_id == job_id) {
                        if let Some(existing) = g.queued_order.remove(pos) {
                            g.queued_order.push_front(existing);
                        }
                    }
                    SubmitOutcome::Prioritized
                } else {
                    SubmitOutcome::AlreadyQueued
                }
            } else {
                let entry = QueuedEntry {
                    job_id: job_id.clone(),
                    session_id,
                    multi_job_session,
                };
                g.queued_set.insert(job_id);
                if prioritize {
                    g.queued_order.push_front(entry);
                    SubmitOutcome::Prioritized
                } else {
                    g.queued_order.push_back(entry);
                    SubmitOutcome::Enqueued
                }
            }
        };
        self.ensure_started();
        self.dispatch_notify.notify_one();
        outcome
    }

    pub fn request_control(&self, job_id: &str, signal: ControlSignal) -> ControlOutcome {
        let outcome = {
            let Ok(mut g) = self.inner.lock() else {
                return ControlOutcome::NotScheduled;
            };
            if let Some(tx) = g.running.get(job_id) {
                let _ = tx.send(signal);
                ControlOutcome::SignaledRunning
            } else if g.queued_set.remove(job_id) {
                g.queued_order.retain(|e| e.job_id != job_id);
                ControlOutcome::RemovedFromQueue
            } else {
                ControlOutcome::NotScheduled
            }
        };
        if outcome == ControlOutcome::RemovedFromQueue {
            self.dispatch_notify.notify_one();
        }
        outcome
    }

    /// Signal all running jobs and drain all queued (not-yet-started) jobs, returning drained IDs.
    pub fn signal_all(&self, signal: ControlSignal) -> Vec<String> {
        let Ok(mut g) = self.inner.lock() else {
            return Vec::new();
        };
        for tx in g.running.values() {
            let _ = tx.send(signal.clone());
        }
        let drained: Vec<String> = g.queued_order.drain(..).map(|e| e.job_id).collect();
        g.queued_set.clear();
        drained
    }

    pub fn active_job_ids(&self) -> HashSet<String> {
        self.inner
            .lock()
            .map(|g| g.running.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn queued_job_ids(&self) -> HashSet<String> {
        self.inner
            .lock()
            .map(|g| g.queued_set.clone())
            .unwrap_or_default()
    }

    pub fn is_job_scheduled(&self, job_id: &str) -> bool {
        self.inner
            .lock()
            .is_ok_and(|g| g.running.contains_key(job_id) || g.queued_set.contains(job_id))
    }

    pub fn snapshot_counts(&self) -> (usize, usize) {
        self.inner
            .lock()
            .map(|g| (g.running.len(), g.queued_set.len()))
            .unwrap_or((0, 0))
    }

    pub fn is_shutting_down(&self) -> bool {
        self.inner.lock().map(|g| g.shutting_down).unwrap_or(false)
    }

    /// Stop dispatching new jobs, signal all active jobs to pause, and await exit up to `timeout`.
    pub async fn shutdown(&self, timeout: Duration) -> Vec<String> {
        let drained = {
            let Ok(mut g) = self.inner.lock() else {
                return Vec::new();
            };
            g.shutting_down = true;
            for tx in g.running.values() {
                let _ = tx.send(ControlSignal::Paused);
            }
            let ids: Vec<String> = g.queued_order.drain(..).map(|e| e.job_id).collect();
            g.queued_set.clear();
            ids
        };
        self.dispatch_notify.notify_waiters();

        let wait_idle = async {
            loop {
                let idle = self
                    .inner
                    .lock()
                    .map(|g| g.running.is_empty())
                    .unwrap_or(true);
                if idle {
                    break;
                }
                self.idle_notify.notified().await;
            }
        };
        let _ = tokio::time::timeout(timeout, wait_idle).await;
        drained
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockRunner {
        started: Mutex<Vec<String>>,
        in_flight: AtomicUsize,
        max_in_flight: AtomicUsize,
        executions: Mutex<HashMap<String, usize>>,
        panics: Mutex<Vec<String>>,
        gate: Arc<Notify>,
        auto_complete: bool,
        hold_jobs: Mutex<HashSet<String>>,
        panic_jobs: Mutex<HashSet<String>>,
        fail_jobs: Mutex<HashSet<String>>,
        completed: Mutex<Vec<String>>,
        cancelled: Mutex<Vec<String>>,
        paused: Mutex<Vec<String>>,
    }

    impl MockRunner {
        fn new(auto_complete: bool) -> Arc<Self> {
            Arc::new(Self {
                started: Mutex::new(Vec::new()),
                in_flight: AtomicUsize::new(0),
                max_in_flight: AtomicUsize::new(0),
                executions: Mutex::new(HashMap::new()),
                panics: Mutex::new(Vec::new()),
                gate: Arc::new(Notify::new()),
                auto_complete,
                hold_jobs: Mutex::new(HashSet::new()),
                panic_jobs: Mutex::new(HashSet::new()),
                fail_jobs: Mutex::new(HashSet::new()),
                completed: Mutex::new(Vec::new()),
                cancelled: Mutex::new(Vec::new()),
                paused: Mutex::new(Vec::new()),
            })
        }

        fn bump_max(&self, cur: usize) {
            let mut prev = self.max_in_flight.load(Ordering::SeqCst);
            while cur > prev {
                match self.max_in_flight.compare_exchange(
                    prev,
                    cur,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break,
                    Err(actual) => prev = actual,
                }
            }
        }
    }

    #[async_trait]
    impl JobRunner for MockRunner {
        async fn execute(&self, job_id: String, mut control: watch::Receiver<ControlSignal>) {
            let cur = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.bump_max(cur);
            self.started.lock().unwrap().push(job_id.clone());
            *self
                .executions
                .lock()
                .unwrap()
                .entry(job_id.clone())
                .or_insert(0) += 1;

            let should_panic = self.panic_jobs.lock().unwrap().contains(&job_id);
            if should_panic {
                self.in_flight.fetch_sub(1, Ordering::SeqCst);
                panic!("simulated worker crash for {job_id}");
            }

            let should_hold = self.hold_jobs.lock().unwrap().contains(&job_id);
            if should_hold || !self.auto_complete {
                loop {
                    tokio::select! {
                        _ = self.gate.notified() => {
                            if !self.hold_jobs.lock().unwrap().contains(&job_id) {
                                break;
                            }
                        }
                        changed = control.changed() => {
                            if changed.is_ok() {
                                match control.borrow().clone() {
                                    ControlSignal::Paused => {
                                        self.paused.lock().unwrap().push(job_id);
                                        self.in_flight.fetch_sub(1, Ordering::SeqCst);
                                        return;
                                    }
                                    ControlSignal::Cancelled => {
                                        self.cancelled.lock().unwrap().push(job_id);
                                        self.in_flight.fetch_sub(1, Ordering::SeqCst);
                                        return;
                                    }
                                    ControlSignal::Running => {}
                                }
                            }
                        }
                    }
                }
            } else {
                tokio::task::yield_now().await;
            }

            if !self.fail_jobs.lock().unwrap().contains(&job_id) {
                self.completed.lock().unwrap().push(job_id);
            }
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
        }

        async fn on_panic(&self, job_id: String, _error_message: String) {
            self.panics.lock().unwrap().push(job_id);
        }
    }

    async fn wait_until<F: Fn() -> bool>(cond: F) {
        for _ in 0..200 {
            if cond() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("Condition timed out in scheduler test");
    }

    #[tokio::test]
    async fn single_job_starts_and_duplicate_submissions_never_double_execute() {
        let sched = JobScheduler::new(2, 2);
        let runner = MockRunner::new(false);
        sched.attach_runner(runner.clone());

        assert_eq!(
            sched.submit("j1".into(), "s1".into(), false, false),
            SubmitOutcome::Enqueued
        );
        // Before the dispatcher polls, a duplicate returns AlreadyQueued (never double-enqueued).
        assert_eq!(
            sched.submit("j1".into(), "s1".into(), false, false),
            SubmitOutcome::AlreadyQueued
        );
        wait_until(|| runner.started.lock().unwrap().len() == 1).await;
        // Once dispatched, a duplicate returns AlreadyRunning (never double-executed).
        assert_eq!(
            sched.submit("j1".into(), "s1".into(), false, true),
            SubmitOutcome::AlreadyRunning
        );
        assert_eq!(runner.executions.lock().unwrap().get("j1"), Some(&1));

        // Release and verify completion
        runner.hold_jobs.lock().unwrap().clear();
        let _ = sched.request_control("j1", ControlSignal::Cancelled);
        wait_until(|| sched.snapshot_counts() == (0, 0)).await;
    }

    #[tokio::test]
    async fn independent_sessions_run_concurrently_without_blocking_each_other() {
        // global_limit=2, per_session_limit=1: session B must run alongside session A!
        let sched = JobScheduler::new(2, 1);
        let runner = MockRunner::new(false);
        runner.hold_jobs.lock().unwrap().insert("a1".into());
        runner.hold_jobs.lock().unwrap().insert("a2".into());
        runner.hold_jobs.lock().unwrap().insert("b1".into());
        sched.attach_runner(runner.clone());

        sched.submit("a1".into(), "ses_a".into(), true, false);
        sched.submit("a2".into(), "ses_a".into(), true, false);
        sched.submit("b1".into(), "ses_b".into(), true, false);

        wait_until(|| runner.started.lock().unwrap().len() == 2).await;
        let started = runner.started.lock().unwrap().clone();
        assert!(started.contains(&"a1".to_string()));
        assert!(
            started.contains(&"b1".to_string()),
            "Session B must not wait behind session A!"
        );
        assert!(!started.contains(&"a2".to_string()));

        // Pause a1 -> a2 immediately starts!
        assert_eq!(
            sched.request_control("a1", ControlSignal::Paused),
            ControlOutcome::SignaledRunning
        );
        wait_until(|| runner.started.lock().unwrap().contains(&"a2".to_string())).await;
        sched.shutdown(Duration::from_secs(2)).await;
    }

    #[tokio::test]
    async fn approval_starts_immediately_without_waiting_for_other_session_job() {
        // global_limit=3, per_session_limit=2: while job1 holds ses_a, approving job2 starts it immediately!
        let sched = JobScheduler::new(3, 2);
        let runner = MockRunner::new(false);
        runner.hold_jobs.lock().unwrap().insert("job1".into());
        runner.hold_jobs.lock().unwrap().insert("job2".into());
        sched.attach_runner(runner.clone());

        sched.submit("job1".into(), "ses_a".into(), true, false);
        wait_until(|| runner.started.lock().unwrap().contains(&"job1".to_string())).await;

        // Simulate user approving job2 while job1 is still executing in the same session.
        assert_eq!(
            sched.submit("job2".into(), "ses_a".into(), true, true),
            SubmitOutcome::Prioritized
        );
        wait_until(|| runner.started.lock().unwrap().contains(&"job2".to_string())).await;
        assert_eq!(sched.snapshot_counts(), (2, 0));
        sched.shutdown(Duration::from_secs(2)).await;
    }

    #[tokio::test]
    async fn panicking_and_failing_jobs_release_permits_and_never_stall_queue() {
        let sched = JobScheduler::new(1, 1);
        let runner = MockRunner::new(true);
        runner.panic_jobs.lock().unwrap().insert("j_panic".into());
        runner.fail_jobs.lock().unwrap().insert("j_fail".into());
        sched.attach_runner(runner.clone());

        sched.submit("j_panic".into(), "s1".into(), true, false);
        sched.submit("j_fail".into(), "s1".into(), true, false);
        sched.submit("j_ok".into(), "s1".into(), true, false);

        wait_until(|| {
            runner
                .completed
                .lock()
                .unwrap()
                .contains(&"j_ok".to_string())
                && sched.snapshot_counts() == (0, 0)
        })
        .await;
        assert!(runner
            .panics
            .lock()
            .unwrap()
            .contains(&"j_panic".to_string()));
    }

    #[tokio::test]
    async fn pause_cancel_queued_and_graceful_shutdown_work() {
        let sched = JobScheduler::new(1, 1);
        let runner = MockRunner::new(false);
        runner.hold_jobs.lock().unwrap().insert("j1".into());
        runner.hold_jobs.lock().unwrap().insert("j2".into());
        runner.hold_jobs.lock().unwrap().insert("j3".into());
        sched.attach_runner(runner.clone());

        sched.submit("j1".into(), "s1".into(), true, false);
        sched.submit("j2".into(), "s1".into(), true, false);
        sched.submit("j3".into(), "s1".into(), true, false);
        wait_until(|| runner.started.lock().unwrap().len() == 1).await;

        assert_eq!(
            sched.request_control("j2", ControlSignal::Cancelled),
            ControlOutcome::RemovedFromQueue
        );
        let drained = sched.shutdown(Duration::from_secs(2)).await;
        assert_eq!(drained, vec!["j3".to_string()]);
        assert_eq!(
            runner.paused.lock().unwrap().as_slice(),
            &["j1".to_string()]
        );
        assert_eq!(
            sched.submit("j4".into(), "s1".into(), false, false),
            SubmitOutcome::ShuttingDown
        );
    }

    #[tokio::test]
    async fn stress_test_multiple_sessions_and_many_jobs_respects_bounds() {
        let sched = JobScheduler::new(4, 2);
        let runner = MockRunner::new(true);
        sched.attach_runner(runner.clone());

        let mut expected = HashSet::new();
        for s in 0..6 {
            for j in 0..20 {
                let id = format!("s{s}_j{j}");
                expected.insert(id.clone());
                sched.submit(id, format!("ses_{s}"), true, false);
                // Submit intentional duplicate to verify deduplication under load.
                if j % 3 == 0 {
                    sched.submit(format!("s{s}_j{j}"), format!("ses_{s}"), true, false);
                }
            }
        }

        wait_until(|| runner.completed.lock().unwrap().len() == expected.len()).await;
        wait_until(|| sched.snapshot_counts() == (0, 0)).await;
        assert!(
            runner.max_in_flight.load(Ordering::SeqCst) <= 4,
            "Exceeded global concurrency limit!"
        );
        let execs = runner.executions.lock().unwrap();
        for id in &expected {
            assert_eq!(execs.get(id), Some(&1), "Job {id} must run exactly once");
        }
    }
}
