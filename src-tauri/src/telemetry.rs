//! Cross-cutting runtime telemetry, truthful Speed/ETA estimation, collection discovery
//! lifecycle tracking, batch notification coalescing, taskbar state aggregation, and
//! lightweight Windows process-tree resource metrics.
//!
//! All state structures are strictly bounded, cancelable, and testable.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ─────────────────────────────────────────────────────────────────────────────
// 1. Truthful Speed & ETA Estimator (monotonic clock + rolling EWMA)
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeedEtaDisplay {
    pub bytes_per_sec: Option<u64>,
    pub speed_text: String,
    pub eta_seconds: Option<u64>,
    pub eta_text: String,
    pub eta_tooltip: String,
    pub phase: String,
}

#[derive(Debug, Clone)]
pub struct SpeedEtaEstimator {
    samples: VecDeque<(Instant, u64)>,
    ewma_bps: Option<f64>,
    last_bytes: u64,
    started_at: Option<Instant>,
    paused: bool,
    window: Duration,
    alpha: f64,
}

impl Default for SpeedEtaEstimator {
    fn default() -> Self {
        Self::new(Duration::from_secs(6), 0.30)
    }
}

impl SpeedEtaEstimator {
    pub fn new(window: Duration, alpha: f64) -> Self {
        Self {
            samples: VecDeque::with_capacity(32),
            ewma_bps: None,
            last_bytes: 0,
            started_at: None,
            paused: false,
            window,
            alpha: alpha.clamp(0.05, 0.9),
        }
    }

    pub fn reset(&mut self) {
        self.samples.clear();
        self.ewma_bps = None;
        self.last_bytes = 0;
        self.started_at = None;
        self.paused = false;
    }

    pub fn pause(&mut self) {
        self.paused = true;
        self.samples.clear();
        self.ewma_bps = None;
    }

    pub fn resume(&mut self, current_bytes: u64, now: Instant) {
        self.paused = false;
        self.samples.clear();
        self.ewma_bps = None;
        self.last_bytes = current_bytes;
        self.started_at = Some(now);
        self.samples.push_back((now, current_bytes));
    }

    /// Record a monotonic byte count snapshot and compute honest Speed/ETA output.
    pub fn record(
        &mut self,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        now: Instant,
    ) -> SpeedEtaDisplay {
        if self.paused {
            return SpeedEtaDisplay {
                bytes_per_sec: None,
                speed_text: "Paused".to_string(),
                eta_seconds: None,
                eta_text: "Paused".to_string(),
                eta_tooltip: "Download is paused.".to_string(),
                phase: "paused".to_string(),
            };
        }

        // Handle retry/restart where byte count went backwards.
        if downloaded_bytes < self.last_bytes {
            self.samples.clear();
            self.ewma_bps = None;
            self.started_at = Some(now);
        }
        if self.started_at.is_none() {
            self.started_at = Some(now);
        }
        self.last_bytes = downloaded_bytes;

        // Bound queue length strictly.
        if self.samples.len() >= 64 {
            self.samples.pop_front();
        }
        self.samples.push_back((now, downloaded_bytes));

        // Trim samples older than rolling window, keeping at least the oldest anchor inside window.
        while self.samples.len() > 2 {
            if let Some((t, _)) = self.samples.front() {
                if now.saturating_duration_since(*t) > self.window {
                    self.samples.pop_front();
                    continue;
                }
            }
            break;
        }

        // Completed download check.
        if let Some(tot) = total_bytes {
            if tot > 0 && downloaded_bytes >= tot {
                return SpeedEtaDisplay {
                    bytes_per_sec: self.ewma_bps.map(|v| v.max(0.0) as u64),
                    speed_text: self
                        .ewma_bps
                        .map(|v| format_speed_bps(v.max(0.0)))
                        .unwrap_or_else(|| "Complete".to_string()),
                    eta_seconds: Some(0),
                    eta_text: "0s".to_string(),
                    eta_tooltip: "Transfer finished.".to_string(),
                    phase: "completed".to_string(),
                };
            }
        }

        let Some(&(first_t, first_b)) = self.samples.front() else {
            return calculating_display("Starting transfer.");
        };
        let dt = now.saturating_duration_since(first_t).as_secs_f64();
        let db = downloaded_bytes.saturating_sub(first_b);

        if dt < 0.25 || self.samples.len() < 2 {
            return calculating_display("Sampling initial bytes to compute accurate speed.");
        }

        let inst_bps = (db as f64) / dt;
        let smoothed = match self.ewma_bps {
            Some(prev) if inst_bps.is_finite() => prev * (1.0 - self.alpha) + inst_bps * self.alpha,
            _ if inst_bps.is_finite() => inst_bps,
            _ => 0.0,
        };
        if smoothed.is_finite() {
            self.ewma_bps = Some(smoothed.max(0.0));
        }

        let bps = self.ewma_bps.unwrap_or(0.0);
        if db == 0 && dt >= 1.5 {
            return SpeedEtaDisplay {
                bytes_per_sec: Some(0),
                speed_text: "Stalled (0 B/s)".to_string(),
                eta_seconds: None,
                eta_text: "Estimating".to_string(),
                eta_tooltip: "No new bytes received in the last sampling window.".to_string(),
                phase: "stalled".to_string(),
            };
        }
        let speed_text = format_speed_bps(bps);

        match total_bytes {
            Some(tot) if tot > downloaded_bytes && bps >= 1.0 => {
                let remaining = (tot - downloaded_bytes) as f64;
                let eta = (remaining / bps).ceil().clamp(0.0, 359_999.0) as u64;
                SpeedEtaDisplay {
                    bytes_per_sec: Some(bps.round() as u64),
                    speed_text,
                    eta_seconds: Some(eta),
                    eta_text: format_eta_secs(eta),
                    eta_tooltip: "Estimated from rolling download speed and remaining bytes."
                        .to_string(),
                    phase: "downloading".to_string(),
                }
            }
            Some(tot) if tot > downloaded_bytes => SpeedEtaDisplay {
                bytes_per_sec: Some(bps.round() as u64),
                speed_text,
                eta_seconds: None,
                eta_text: "Estimating".to_string(),
                eta_tooltip: "Waiting for a steady positive download rate.".to_string(),
                phase: "downloading".to_string(),
            },
            _ => SpeedEtaDisplay {
                bytes_per_sec: Some(bps.round() as u64),
                speed_text,
                eta_seconds: None,
                eta_text: "Unavailable".to_string(),
                eta_tooltip: "Server did not report total file size.".to_string(),
                phase: "downloading".to_string(),
            },
        }
    }

    pub fn non_byte_phase(phase_label: &str) -> SpeedEtaDisplay {
        SpeedEtaDisplay {
            bytes_per_sec: None,
            speed_text: phase_label.to_string(),
            eta_seconds: None,
            eta_text: "—".to_string(),
            eta_tooltip: "No byte stream active during this phase.".to_string(),
            phase: phase_label.to_lowercase().replace(' ', "_"),
        }
    }
}

fn calculating_display(tooltip: &str) -> SpeedEtaDisplay {
    SpeedEtaDisplay {
        bytes_per_sec: None,
        speed_text: "Calculating…".to_string(),
        eta_seconds: None,
        eta_text: "Estimating".to_string(),
        eta_tooltip: tooltip.to_string(),
        phase: "sampling".to_string(),
    }
}

pub fn format_speed_bps(bps: f64) -> String {
    if !bps.is_finite() || bps < 0.0 {
        return "Calculating…".to_string();
    }
    if bps == 0.0 {
        return "0 B/s".to_string();
    }
    if bps < 1024.0 {
        return "<1 KB/s".to_string();
    }
    let kb = bps / 1024.0;
    if kb < 1024.0 {
        return if kb >= 100.0 {
            format!("{kb:.0} KB/s")
        } else {
            format!("{kb:.1} KB/s")
        };
    }
    let mb = kb / 1024.0;
    if mb < 1024.0 {
        return format!("{mb:.2} MB/s");
    }
    format!("{:.2} GB/s", mb / 1024.0)
}

pub fn format_eta_secs(secs: u64) -> String {
    if secs < 60 {
        return format!("{secs}s");
    }
    let m = secs / 60;
    let s = secs % 60;
    if m < 60 {
        return format!("{m}m {s:02}s");
    }
    let h = m / 60;
    let rm = m % 60;
    format!("{h}h {rm:02}m")
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. Collection Discovery Lifecycle Tracker (truthful counts & completion gate)
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryPhase {
    Idle,
    DiscoveringUnknownTotal,
    DiscoveringKnownTotal,
    FrozenComplete,
    PartialFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CollectionDiscoverySnapshot {
    pub session_id: String,
    pub label: String,
    pub phase: DiscoveryPhase,
    pub known_total: Option<usize>,
    pub discovered_count: usize,
    pub queued_count: usize,
    pub active_count: usize,
    pub completed_count: usize,
    pub failed_count: usize,
    pub skipped_count: usize,
    pub cancelled_count: usize,
    pub is_closed: bool,
    pub partial_error: Option<String>,
    pub cursor: Option<String>,
    pub status_label: String,
}

impl CollectionDiscoverySnapshot {
    /// A collection/queue is strictly complete ONLY when enumeration is closed AND every
    /// discovered item has reached a terminal state with zero active work.
    pub fn is_queue_complete(&self) -> bool {
        if !self.is_closed || self.active_count > 0 {
            return false;
        }
        let terminal = self
            .completed_count
            .saturating_add(self.failed_count)
            .saturating_add(self.skipped_count)
            .saturating_add(self.cancelled_count);
        terminal >= self.discovered_count
    }

    /// Percentage is reported ONLY when the final total is known/frozen.
    pub fn completion_percent(&self) -> Option<f64> {
        let denom = if self.is_closed {
            Some(self.discovered_count)
        } else {
            self.known_total
        }?;
        if denom == 0 {
            return Some(100.0);
        }
        let terminal = self
            .completed_count
            .saturating_add(self.failed_count)
            .saturating_add(self.skipped_count)
            .saturating_add(self.cancelled_count);
        Some((terminal as f64 / denom as f64 * 100.0).clamp(0.0, 100.0))
    }
}

#[derive(Debug, Default)]
pub struct CollectionDiscoveryTracker {
    sessions: HashMap<String, CollectionDiscoverySnapshot>,
}

impl CollectionDiscoveryTracker {
    const MAX_TRACKED_SESSIONS: usize = 64;

    pub fn start_session(
        &mut self,
        session_id: String,
        label: String,
        known_total: Option<usize>,
    ) -> CollectionDiscoverySnapshot {
        if self.sessions.len() >= Self::MAX_TRACKED_SESSIONS {
            if let Some(evict_key) = self
                .sessions
                .iter()
                .find(|(_, v)| v.is_queue_complete())
                .map(|(k, _)| k.clone())
            {
                self.sessions.remove(&evict_key);
            }
        }
        let phase = if known_total.is_some() {
            DiscoveryPhase::DiscoveringKnownTotal
        } else {
            DiscoveryPhase::DiscoveringUnknownTotal
        };
        let status_label = match known_total {
            Some(n) => format!("Discovering items — 0 of {n} queued"),
            None => "Discovering items — 0 found so far".to_string(),
        };
        let snap = CollectionDiscoverySnapshot {
            session_id: session_id.clone(),
            label,
            phase,
            known_total,
            discovered_count: 0,
            queued_count: 0,
            active_count: 0,
            completed_count: 0,
            failed_count: 0,
            skipped_count: 0,
            cancelled_count: 0,
            is_closed: false,
            partial_error: None,
            cursor: None,
            status_label,
        };
        self.sessions.insert(session_id, snap.clone());
        snap
    }

    pub fn record_discovered(
        &mut self,
        session_id: &str,
        added: usize,
        cursor: Option<String>,
    ) -> Option<CollectionDiscoverySnapshot> {
        let s = self.sessions.get_mut(session_id)?;
        s.discovered_count = s.discovered_count.saturating_add(added);
        s.queued_count = s.queued_count.saturating_add(added);
        if cursor.is_some() {
            s.cursor = cursor;
        }
        s.status_label = match s.known_total {
            Some(total) => format!("Discovering items — {} of {total} found", s.discovered_count),
            None => format!("Discovering items — {} found so far", s.discovered_count),
        };
        Some(s.clone())
    }

    pub fn close_enumeration(
        &mut self,
        session_id: &str,
        partial_error: Option<String>,
    ) -> Option<CollectionDiscoverySnapshot> {
        let s = self.sessions.get_mut(session_id)?;
        s.is_closed = true;
        s.partial_error = partial_error.clone();
        s.known_total = Some(s.discovered_count);
        s.phase = if partial_error.is_some() {
            DiscoveryPhase::PartialFailed
        } else {
            DiscoveryPhase::FrozenComplete
        };
        let done = s
            .completed_count
            .saturating_add(s.skipped_count);
        s.status_label = if partial_error.is_some() {
            format!(
                "Partial discovery — {} items found ({done} of {} completed)",
                s.discovered_count, s.discovered_count
            )
        } else {
            format!(
                "{} items found · {done} of {} completed",
                s.discovered_count, s.discovered_count
            )
        };
        Some(s.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_counts(
        &mut self,
        session_id: &str,
        queued: usize,
        active: usize,
        completed: usize,
        failed: usize,
        skipped: usize,
        cancelled: usize,
    ) -> Option<CollectionDiscoverySnapshot> {
        let s = self.sessions.get_mut(session_id)?;
        s.queued_count = queued;
        s.active_count = active;
        s.completed_count = completed;
        s.failed_count = failed;
        s.skipped_count = skipped;
        s.cancelled_count = cancelled;
        let done = completed.saturating_add(skipped);
        if s.is_closed {
            let prefix = if s.partial_error.is_some() {
                format!("Partial ({} found)", s.discovered_count)
            } else {
                format!("{} items found", s.discovered_count)
            };
            s.status_label = format!("{prefix} · {done} of {} completed", s.discovered_count);
        } else {
            s.status_label = match s.known_total {
                Some(total) => format!(
                    "Discovering items — {} of {total} found · {done} completed",
                    s.discovered_count
                ),
                None => format!(
                    "Discovering items — {} found so far · {done} completed",
                    s.discovered_count
                ),
            };
        }
        Some(s.clone())
    }

    pub fn active_snapshots(&self) -> Vec<CollectionDiscoverySnapshot> {
        self.sessions.values().cloned().collect()
    }

    pub fn has_open_discovery(&self) -> bool {
        self.sessions.values().any(|s| !s.is_closed)
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.sessions.remove(session_id);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 3. Anti-Spam Notification Coalescer & Redaction
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoalescedNotification {
    OngoingProgress {
        tag: String,
        title: String,
        body: String,
        completed: usize,
        total: Option<usize>,
        percent: Option<u8>,
    },
    SummaryComplete {
        tag: String,
        title: String,
        body: String,
        completed: usize,
        failed: usize,
        skipped: usize,
    },
}

/// Coordinates ongoing notifications so a 3,000-item batch NEVER produces 3,000 notifications.
#[derive(Debug)]
pub struct SessionNotificationCoordinator {
    tag: String,
    session_active: bool,
    last_emit: Option<Instant>,
    last_percent: Option<u8>,
    min_interval: Duration,
    completed: usize,
    failed: usize,
    skipped: usize,
}

impl SessionNotificationCoordinator {
    pub fn new(tag: impl Into<String>, min_interval: Duration) -> Self {
        Self {
            tag: tag.into(),
            session_active: false,
            last_emit: None,
            last_percent: None,
            min_interval: min_interval.max(Duration::from_millis(500)),
            completed: 0,
            failed: 0,
            skipped: 0,
        }
    }

    pub fn set_interval(&mut self, min_interval: Duration) {
        self.min_interval = min_interval.max(Duration::from_millis(500));
    }

    /// Record progress for an active batch/queue. Emits at most once per interval or >=2% change.
    pub fn record_progress(
        &mut self,
        label: &str,
        completed: usize,
        failed: usize,
        skipped: usize,
        total: Option<usize>,
        speed_text: &str,
        eta_text: &str,
        now: Instant,
    ) -> Option<CoalescedNotification> {
        self.session_active = true;
        self.completed = completed;
        self.failed = failed;
        self.skipped = skipped;

        let pct = total
            .filter(|&t| t > 0)
            .map(|t| {
                let done = completed.saturating_add(failed).saturating_add(skipped);
                ((done as f64 / t as f64) * 100.0).clamp(0.0, 100.0).round() as u8
            });

        let time_ok = self
            .last_emit
            .is_none_or(|prev| now.saturating_duration_since(prev) >= self.min_interval);
        let pct_delta_ok = match (pct, self.last_percent) {
            (Some(cur), Some(prev)) => cur.abs_diff(prev) >= 2 || cur == 100,
            (Some(_), None) => true,
            (None, _) => true,
        };

        if !(time_ok && pct_delta_ok) {
            return None;
        }
        self.last_emit = Some(now);
        self.last_percent = pct;

        let safe_label = redact_notification_text(label);
        let count_part = match total {
            Some(t) => format!("{completed}/{t}"),
            None => format!("{completed} done"),
        };
        let speed_part = if !speed_text.is_empty() && speed_text != "—" {
            if !eta_text.is_empty() && eta_text != "—" && eta_text != "Unavailable" {
                format!(" · {speed_text} · ETA {eta_text}")
            } else {
                format!(" · {speed_text}")
            }
        } else {
            String::new()
        };
        let body = match pct {
            Some(p) => format!("{count_part} ({p}%){speed_part}"),
            None => format!("{count_part}{speed_part}"),
        };

        Some(CoalescedNotification::OngoingProgress {
            tag: self.tag.clone(),
            title: format!("Downloading — {safe_label}"),
            body,
            completed,
            total,
            percent: pct,
        })
    }

    /// Record a single item finishing within a batch; returns NO per-item notification.
    pub fn record_batch_item_terminal(&mut self, completed: bool, skipped: bool, failed: bool) {
        self.session_active = true;
        if completed {
            self.completed += 1;
        }
        if skipped {
            self.skipped += 1;
        }
        if failed {
            self.failed += 1;
        }
    }

    /// Emit exactly one summary completion notification when the whole session/queue drains.
    pub fn finish_session(&mut self, label: &str) -> Option<CoalescedNotification> {
        if !self.session_active {
            return None;
        }
        let completed = self.completed;
        let failed = self.failed;
        let skipped = self.skipped;
        self.session_active = false;
        self.last_emit = None;
        self.last_percent = None;
        self.completed = 0;
        self.failed = 0;
        self.skipped = 0;
        if completed + failed + skipped == 0 {
            return None;
        }
        let safe_label = redact_notification_text(label);
        let title = if failed > 0 {
            format!("{safe_label} finished with errors")
        } else {
            format!("{safe_label} completed")
        };
        let mut parts = vec![format!("{completed} completed")];
        if skipped > 0 {
            parts.push(format!("{skipped} skipped"));
        }
        if failed > 0 {
            parts.push(format!("{failed} failed"));
        }
        Some(CoalescedNotification::SummaryComplete {
            tag: self.tag.clone(),
            title,
            body: parts.join(", "),
            completed,
            failed,
            skipped,
        })
    }
}

/// Strip cookie secrets, tokens, auth headers, and private query parameters from notification text.
pub fn redact_notification_text(input: &str) -> String {
    let mut out = input.replace(['\r', '\n'], " ");
    for marker in [
        "auth_token=",
        "ct0=",
        "sessionid=",
        "cookie:",
        "authorization:",
        "bearer ",
        "x-csrf-token=",
        "access_token=",
        "api_key=",
        "sig=",
        "signature=",
    ] {
        let low = out.to_ascii_lowercase();
        if let Some(pos) = low.find(marker) {
            let start = pos + marker.len();
            let end = out[start..]
                .find(['&', ';', ' ', '"', '\''])
                .map(|i| start + i)
                .unwrap_or(out.len());
            out.replace_range(start..end, "[redacted]");
        }
    }
    if out.chars().count() > 140 {
        let truncated: String = out.chars().take(139).collect();
        format!("{truncated}…")
    } else {
        out
    }
}

/// Returns true if current local HH:MM falls inside configured quiet hours `[start, end)`.
pub fn is_within_quiet_hours(start_hhmm: &str, end_hhmm: &str, now_minutes: u16) -> bool {
    let parse = |s: &str| -> Option<u16> {
        let (h, m) = s.trim().split_once(':')?;
        let hh = h.parse::<u16>().ok()?;
        let mm = m.parse::<u16>().ok()?;
        (hh < 24 && mm < 60).then_some(hh * 60 + mm)
    };
    let (Some(start), Some(end)) = (parse(start_hhmm), parse(end_hhmm)) else {
        return false;
    };
    if start == end {
        return false;
    }
    if start < end {
        now_minutes >= start && now_minutes < end
    } else {
        // Overnight window (e.g. 22:00 -> 07:00).
        now_minutes >= start || now_minutes < end
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 4. Deterministic Windows Taskbar Progress Aggregation
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarMode {
    NoProgress,
    Indeterminate,
    Normal,
    Paused,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskbarProgressState {
    pub mode: TaskbarMode,
    pub completed: u64,
    pub total: u64,
}

impl Default for TaskbarProgressState {
    fn default() -> Self {
        Self {
            mode: TaskbarMode::NoProgress,
            completed: 0,
            total: 0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TaskbarQueueInput {
    pub active_jobs: usize,
    pub pending_jobs: usize,
    pub paused_jobs: usize,
    pub attention_jobs: usize,
    pub failed_jobs: usize,
    pub completed_jobs: usize,
    pub has_open_discovery: bool,
    pub known_bytes_downloaded: u64,
    pub known_bytes_total: u64,
    /// Used when an app update is actively downloading.
    pub app_update_progress: Option<(u64, u64)>,
}

/// Deterministic multi-queue taskbar aggregation matching Microsoft `ITaskbarList3` semantics:
/// 1. App update download takes visual precedence when actively downloading bytes.
/// 2. If zero active/pending/paused/attention/failed/discovery work exists -> `NoProgress`.
/// 3. Active errors while nothing is actively downloading -> `Error` (red).
/// 4. Paused or awaiting user attention while nothing is actively downloading -> `Paused` (yellow).
/// 5. Active discovery or active work with unknown totals -> `Indeterminate`.
/// 6. Active work with reliable byte totals -> weighted byte `Normal` (green).
/// 7. Active work with known job counts -> item-count `Normal` (green).
/// 8. Mixed active + failed -> stays `Error` only if user attention is blocked, otherwise `Normal`
///    (shows active progress; transitions to `Error` once active work finishes with failures).
pub fn aggregate_taskbar_state(input: &TaskbarQueueInput) -> TaskbarProgressState {
    if let Some((dl, tot)) = input.app_update_progress {
        if tot > 0 {
            return TaskbarProgressState {
                mode: TaskbarMode::Normal,
                completed: dl.min(tot),
                total: tot,
            };
        }
        return TaskbarProgressState {
            mode: TaskbarMode::Indeterminate,
            completed: 0,
            total: 0,
        };
    }

    let running_or_queued = input.active_jobs + input.pending_jobs;
    let total_known_jobs = running_or_queued
        + input.paused_jobs
        + input.attention_jobs
        + input.failed_jobs
        + input.completed_jobs;

    if running_or_queued == 0
        && input.paused_jobs == 0
        && input.attention_jobs == 0
        && input.failed_jobs == 0
        && !input.has_open_discovery
    {
        return TaskbarProgressState::default();
    }

    // Nothing actively running: surface error / attention / paused deterministically.
    if running_or_queued == 0 && !input.has_open_discovery {
        if input.failed_jobs > 0 {
            let total = total_known_jobs.max(1) as u64;
            let done = (input.completed_jobs + input.failed_jobs).min(total as usize) as u64;
            return TaskbarProgressState {
                mode: TaskbarMode::Error,
                completed: done.max(1),
                total,
            };
        }
        if input.paused_jobs > 0 || input.attention_jobs > 0 {
            let total = total_known_jobs.max(1) as u64;
            let done = input.completed_jobs.min(total as usize) as u64;
            return TaskbarProgressState {
                mode: TaskbarMode::Paused,
                completed: done.max(1),
                total,
            };
        }
        return TaskbarProgressState::default();
    }

    // Active discovery with unknown final total -> indeterminate.
    if input.has_open_discovery && input.known_bytes_total == 0 {
        return TaskbarProgressState {
            mode: TaskbarMode::Indeterminate,
            completed: 0,
            total: 0,
        };
    }

    // Weighted byte progress when reliable total bytes exist.
    if input.known_bytes_total > 0 {
        return TaskbarProgressState {
            mode: TaskbarMode::Normal,
            completed: input.known_bytes_downloaded.min(input.known_bytes_total),
            total: input.known_bytes_total,
        };
    }

    // Otherwise use job completion counts only when total is known and non-zero.
    let job_total = running_or_queued + input.completed_jobs + input.failed_jobs;
    if job_total > 0 && !input.has_open_discovery {
        return TaskbarProgressState {
            mode: TaskbarMode::Normal,
            completed: (input.completed_jobs + input.failed_jobs).min(job_total) as u64,
            total: job_total as u64,
        };
    }

    TaskbarProgressState {
        mode: TaskbarMode::Indeterminate,
        completed: 0,
        total: 0,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 5. Lightweight Process-Tree System Metrics (Windows main + WebView2 children)
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SystemMetricsSnapshot {
    pub supported: bool,
    pub process_count: usize,
    pub main_ram_bytes: u64,
    pub webview_ram_bytes: u64,
    pub total_ram_bytes: u64,
    #[serde(default)]
    pub main_private_bytes: u64,
    #[serde(default)]
    pub total_private_bytes: u64,
    pub cpu_percent: Option<f64>,
    #[serde(default)]
    pub cpu_status: String,
    #[serde(default)]
    pub ram_status: String,
    pub download_bytes_per_sec: u64,
    pub upload_bytes_per_sec: u64,
    #[serde(default)]
    pub active_transfer_count: usize,
    #[serde(default)]
    pub measurement_scope: String,
    pub sampled_at_ms: u64,
}

#[derive(Default)]
struct TransferCounters {
    dl_bytes: u64,
    ul_bytes: u64,
    last_dl: u64,
    last_ul: u64,
    last_sample: Option<Instant>,
    dl_bps: u64,
    ul_bps: u64,
    active_transfers: usize,
}

#[derive(Clone, Default)]
pub struct AppTransferMeter {
    inner: Arc<Mutex<TransferCounters>>,
}

/// RAII guard tracking active app-managed network transfers across all subsystems.
pub struct ActiveTransferGuard {
    meter: AppTransferMeter,
}

impl Drop for ActiveTransferGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = self.meter.inner.lock() {
            g.active_transfers = g.active_transfers.saturating_sub(1);
        }
    }
}

impl AppTransferMeter {
    pub fn begin_transfer(&self) -> ActiveTransferGuard {
        if let Ok(mut g) = self.inner.lock() {
            g.active_transfers = g.active_transfers.saturating_add(1);
        }
        ActiveTransferGuard {
            meter: self.clone(),
        }
    }

    pub fn active_count(&self) -> usize {
        self.inner.lock().map(|g| g.active_transfers).unwrap_or(0)
    }

    pub fn add_download_bytes(&self, n: u64) {
        if n == 0 {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            g.dl_bytes = g.dl_bytes.saturating_add(n);
        }
    }

    pub fn add_upload_bytes(&self, n: u64) {
        if n == 0 {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            g.ul_bytes = g.ul_bytes.saturating_add(n);
        }
    }

    pub fn sample_rates(&self, now: Instant) -> (u64, u64, usize) {
        let Ok(mut g) = self.inner.lock() else {
            return (0, 0, 0);
        };
        if let Some(prev) = g.last_sample {
            let dt = now.saturating_duration_since(prev).as_secs_f64();
            if dt >= 0.25 {
                let d_dl = g.dl_bytes.saturating_sub(g.last_dl);
                let d_ul = g.ul_bytes.saturating_sub(g.last_ul);
                let dl_rate = (d_dl as f64) / dt;
                let ul_rate = (d_ul as f64) / dt;
                g.dl_bps = if dl_rate.is_finite() && dl_rate >= 0.0 {
                    dl_rate.round() as u64
                } else {
                    0
                };
                g.ul_bps = if ul_rate.is_finite() && ul_rate >= 0.0 {
                    ul_rate.round() as u64
                } else {
                    0
                };
                g.last_dl = g.dl_bytes;
                g.last_ul = g.ul_bytes;
                g.last_sample = Some(now);
            }
        } else {
            g.last_dl = g.dl_bytes;
            g.last_ul = g.ul_bytes;
            g.last_sample = Some(now);
        }
        (g.dl_bps, g.ul_bps, g.active_transfers)
    }
}

/// Pure helper computing normalized CPU% from per-PID cumulative CPU time snapshots.
/// Tracking per-PID prevents permanent disappearance when child processes (yt-dlp/ffmpeg/WebView2) exit.
pub fn compute_tree_cpu_percent(
    prev_pid_cpu: &mut HashMap<u32, u64>,
    current_pid_cpu: &[(u32, u64)],
    dt_secs: f64,
    cpu_count: usize,
) -> Option<f64> {
    if !dt_secs.is_finite() || dt_secs <= 0.05 || cpu_count == 0 {
        return None;
    }
    let mut delta_100ns: u64 = 0;
    let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::with_capacity(current_pid_cpu.len());
    let mut saw_existing = false;
    for &(pid, cur_cpu) in current_pid_cpu {
        seen.insert(pid);
        if let Some(&prev_cpu) = prev_pid_cpu.get(&pid) {
            saw_existing = true;
            if cur_cpu >= prev_cpu {
                delta_100ns = delta_100ns.saturating_add(cur_cpu - prev_cpu);
            }
        }
        prev_pid_cpu.insert(pid, cur_cpu);
    }
    // Prune exited PIDs cleanly so memory stays bounded.
    prev_pid_cpu.retain(|pid, _| seen.contains(pid));
    if !saw_existing {
        return None;
    }
    let dt_100ns = dt_secs * 10_000_000.0;
    let pct = (delta_100ns as f64 / (dt_100ns * cpu_count as f64)) * 100.0;
    if pct.is_finite() {
        Some(pct.clamp(0.0, 100.0))
    } else {
        None
    }
}

struct ProcessTreeSample {
    supported: bool,
    count: usize,
    main_ram: u64,
    child_ram: u64,
    main_private: u64,
    total_private: u64,
    pid_cpu_100ns: Vec<(u32, u64)>,
    reason: String,
}

pub struct SystemMetricsSampler {
    prev_pid_cpu: HashMap<u32, u64>,
    last_cpu_percent: Option<f64>,
    prev_sample: Option<Instant>,
    cpu_count: usize,
    transfer: AppTransferMeter,
}

impl SystemMetricsSampler {
    pub fn new(transfer: AppTransferMeter) -> Self {
        let cpu_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        Self {
            prev_pid_cpu: HashMap::new(),
            last_cpu_percent: None,
            prev_sample: None,
            cpu_count,
            transfer,
        }
    }

    pub fn sample(&mut self) -> SystemMetricsSnapshot {
        let now = Instant::now();
        let (dl_bps, ul_bps, active_count) = self.transfer.sample_rates(now);
        let tree = sample_os_process_tree();
        let (cpu_percent, cpu_status) = if !tree.supported {
            (None, tree.reason.clone())
        } else if let Some(prev_t) = self.prev_sample {
            let dt = now.saturating_duration_since(prev_t).as_secs_f64();
            match compute_tree_cpu_percent(&mut self.prev_pid_cpu, &tree.pid_cpu_100ns, dt, self.cpu_count) {
                Some(pct) => {
                    self.last_cpu_percent = Some(pct);
                    (Some(pct), format!("Normalized across {} logical CPU(s) for {} app process(es)", self.cpu_count, tree.count))
                }
                None => (self.last_cpu_percent, "Sampling initial CPU window…".to_string()),
            }
        } else {
            for &(pid, cur_cpu) in &tree.pid_cpu_100ns {
                self.prev_pid_cpu.insert(pid, cur_cpu);
            }
            (None, "Initializing CPU baseline…".to_string())
        };
        if tree.supported || self.prev_sample.is_none() {
            self.prev_sample = Some(now);
        }
        let ram_status = if tree.supported {
            format!("Working set + private bytes across {} app process(es)", tree.count)
        } else {
            tree.reason.clone()
        };
        let sampled_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        SystemMetricsSnapshot {
            supported: tree.supported,
            process_count: tree.count,
            main_ram_bytes: tree.main_ram,
            webview_ram_bytes: tree.child_ram,
            total_ram_bytes: tree.main_ram.saturating_add(tree.child_ram),
            main_private_bytes: tree.main_private,
            total_private_bytes: tree.total_private,
            cpu_percent,
            cpu_status,
            ram_status,
            download_bytes_per_sec: dl_bps,
            upload_bytes_per_sec: ul_bps,
            active_transfer_count: active_count,
            measurement_scope: "App downloads (all active IMD transfers) · App process tree CPU/RAM".to_string(),
            sampled_at_ms,
        }
    }
}

#[cfg(target_os = "windows")]
fn sample_os_process_tree() -> ProcessTreeSample {
    use std::collections::HashSet;
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let root_pid = unsafe { GetCurrentProcessId() };
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return ProcessTreeSample {
            supported: false,
            count: 0,
            main_ram: 0,
            child_ram: 0,
            main_private: 0,
            total_private: 0,
            pid_cpu_100ns: Vec::new(),
            reason: "Windows process snapshot API unavailable.".to_string(),
        };
    }

    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
    while ok != 0 {
        children_map
            .entry(entry.th32ParentProcessID)
            .or_default()
            .push(entry.th32ProcessID);
        ok = unsafe { Process32NextW(snap, &mut entry) };
    }
    unsafe { CloseHandle(snap) };

    // BFS from root PID to gather all descendant WebView2/helper/yt-dlp/ffmpeg processes (bounded).
    let mut tree_pids: Vec<u32> = Vec::with_capacity(16);
    let mut seen: HashSet<u32> = HashSet::new();
    let mut queue: VecDeque<u32> = VecDeque::new();
    seen.insert(root_pid);
    queue.push_back(root_pid);
    while let Some(pid) = queue.pop_front() {
        tree_pids.push(pid);
        if tree_pids.len() >= 128 {
            break;
        }
        if let Some(kids) = children_map.get(&pid) {
            for &kid in kids {
                if seen.insert(kid) {
                    queue.push_back(kid);
                }
            }
        }
    }

    let filetime_to_u64 = |ft: FILETIME| -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    };

    let mut main_ram = 0u64;
    let mut child_ram = 0u64;
    let mut main_private = 0u64;
    let mut total_private = 0u64;
    let mut pid_cpu_100ns = Vec::with_capacity(tree_pids.len());
    let mut sampled_count = 0usize;

    for pid in tree_pids {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            continue;
        }
        sampled_count += 1;
        let mut mem: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        mem.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if unsafe {
            K32GetProcessMemoryInfo(
                handle,
                &mut mem as *mut _ as *mut _,
                mem.cb,
            )
        } != 0
        {
            let ws = mem.WorkingSetSize as u64;
            let priv_b = mem.PrivateUsage as u64;
            if pid == root_pid {
                main_ram = main_ram.saturating_add(ws);
                main_private = main_private.saturating_add(priv_b);
            } else {
                child_ram = child_ram.saturating_add(ws);
            }
            total_private = total_private.saturating_add(priv_b);
        }
        let (mut create_t, mut exit_t, mut kernel_t, mut user_t): (
            FILETIME,
            FILETIME,
            FILETIME,
            FILETIME,
        ) = unsafe { std::mem::zeroed() };
        if unsafe {
            GetProcessTimes(handle, &mut create_t, &mut exit_t, &mut kernel_t, &mut user_t)
        } != 0
        {
            let total_t = filetime_to_u64(kernel_t).saturating_add(filetime_to_u64(user_t));
            pid_cpu_100ns.push((pid, total_t));
        }
        unsafe { CloseHandle(handle) };
    }

    ProcessTreeSample {
        supported: sampled_count > 0,
        count: sampled_count,
        main_ram,
        child_ram,
        main_private,
        total_private,
        pid_cpu_100ns,
        reason: if sampled_count > 0 {
            "OK".to_string()
        } else {
            "Process query access denied.".to_string()
        },
    }
}

#[cfg(not(target_os = "windows"))]
fn sample_os_process_tree() -> ProcessTreeSample {
    ProcessTreeSample {
        supported: false,
        count: 0,
        main_ram: 0,
        child_ram: 0,
        main_private: 0,
        total_private: 0,
        pid_cpu_100ns: Vec::new(),
        reason: "OS process-tree metrics are implemented for Windows.".to_string(),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 6. Lightweight Progress Update Event (avoids flooding full TrackJob JSON)
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobProgressLite {
    pub id: String,
    pub source_job_id: String,
    pub progress_percent: f64,
    pub speed_text: String,
    pub eta_text: String,
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Bounded map coalescing high-frequency progress updates so UI receives at most one
/// batched payload per flush interval.
#[derive(Clone)]
pub struct ProgressBatcher {
    pending: Arc<Mutex<HashMap<String, JobProgressLite>>>,
    max_entries: usize,
}

impl Default for ProgressBatcher {
    fn default() -> Self {
        Self::new(512)
    }
}

impl ProgressBatcher {
    pub fn new(max_entries: usize) -> Self {
        Self {
            pending: Arc::new(Mutex::new(HashMap::new())),
            max_entries: max_entries.max(32),
        }
    }

    pub fn push(&self, item: JobProgressLite) {
        if let Ok(mut g) = self.pending.lock() {
            if !g.contains_key(&item.id) && g.len() >= self.max_entries {
                if let Some(evict) = g.keys().next().cloned() {
                    g.remove(&evict);
                }
            }
            g.insert(item.id.clone(), item);
        }
    }

    pub fn drain_all(&self) -> Vec<JobProgressLite> {
        let Ok(mut g) = self.pending.lock() else {
            return Vec::new();
        };
        if g.is_empty() {
            return Vec::new();
        }
        g.drain().map(|(_, v)| v).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_eta_handles_all_edge_cases() {
        let t0 = Instant::now();
        let mut est = SpeedEtaEstimator::default();

        // Initial sampling window shows Calculating… instead of dash
        let s0 = est.record(1024, Some(10240), t0);
        assert_eq!(s0.speed_text, "Calculating…");
        assert_eq!(s0.eta_text, "Estimating");

        // Normal download rate
        let s1 = est.record(1024 * 512, Some(1024 * 1024 * 2), t0 + Duration::from_secs(1));
        assert!(s1.bytes_per_sec.unwrap() > 100_000);
        assert!(s1.eta_seconds.is_some());

        // Tiny sub-KB/s rate
        let mut slow = SpeedEtaEstimator::default();
        slow.record(0, Some(100_000), t0);
        let s_slow = slow.record(200, Some(100_000), t0 + Duration::from_secs(2));
        assert_eq!(s_slow.speed_text, "<1 KB/s");

        // Unknown total size: speed shown, ETA Unavailable
        let mut unk = SpeedEtaEstimator::default();
        unk.record(0, None, t0);
        let s_unk = unk.record(1024 * 100, None, t0 + Duration::from_secs(1));
        assert_eq!(s_unk.eta_text, "Unavailable");
        assert!(s_unk.eta_seconds.is_none());

        // Zero byte delta over 2s -> Stalled
        let mut stall = SpeedEtaEstimator::default();
        stall.record(1000, Some(5000), t0);
        let s_stall = stall.record(1000, Some(5000), t0 + Duration::from_secs(2));
        assert_eq!(s_stall.speed_text, "Stalled (0 B/s)");
        assert!(s_stall.eta_seconds.is_none());

        // Instant completion
        let mut inst = SpeedEtaEstimator::default();
        let s_done = inst.record(5000, Some(5000), t0);
        assert_eq!(s_done.phase, "completed");
        assert_eq!(s_done.eta_seconds, Some(0));

        // Pause/resume clears stale rate
        est.pause();
        let sp = est.record(1024 * 600, Some(1024 * 1024 * 2), t0 + Duration::from_secs(2));
        assert_eq!(sp.speed_text, "Paused");
        est.resume(1024 * 600, t0 + Duration::from_secs(3));
        let sr = est.record(1024 * 600, Some(1024 * 1024 * 2), t0 + Duration::from_millis(3100));
        assert_eq!(sr.speed_text, "Calculating…");
    }

    #[test]
    fn discovery_tracker_blocks_premature_completion() {
        let mut tr = CollectionDiscoveryTracker::default();
        let s0 = tr.start_session("s1".into(), "Artist Releases".into(), None);
        assert_eq!(s0.phase, DiscoveryPhase::DiscoveringUnknownTotal);
        assert!(s0.completion_percent().is_none());

        tr.record_discovered("s1", 1000, Some("page2".into()));
        let mid = tr.sync_counts("s1", 0, 0, 1000, 0, 0, 0).unwrap();
        assert!(!mid.is_queue_complete(), "Open discovery must never complete queue!");
        assert!(mid.status_label.contains("1000 found so far"));

        tr.record_discovered("s1", 2000, None);
        let closed = tr.close_enumeration("s1", None).unwrap();
        assert_eq!(closed.discovered_count, 3000);
        assert_eq!(closed.known_total, Some(3000));
        assert!(!closed.is_queue_complete());
        assert_eq!(closed.phase, DiscoveryPhase::FrozenComplete);

        let done = tr.sync_counts("s1", 0, 0, 2995, 2, 3, 0).unwrap();
        assert!(done.is_queue_complete());
        assert_eq!(done.completion_percent(), Some(100.0));
    }

    #[test]
    fn batch_of_3000_items_produces_zero_per_item_notifications() {
        let mut coord = SessionNotificationCoordinator::new("imd-queue", Duration::from_secs(3));
        let t0 = Instant::now();
        let mut ongoing_count = 0usize;
        for i in 0..3000usize {
            coord.record_batch_item_terminal(true, false, false);
            if coord
                .record_progress(
                    "Large Playlist",
                    i + 1,
                    0,
                    0,
                    Some(3000),
                    "4.2 MB/s",
                    "1m 10s",
                    t0 + Duration::from_millis((i as u64) * 50),
                )
                .is_some()
            {
                ongoing_count += 1;
            }
        }
        assert!(ongoing_count < 60, "Expected heavily coalesced updates, got {ongoing_count}");
        let summary = coord.finish_session("Large Playlist").unwrap();
        match summary {
            CoalescedNotification::SummaryComplete { completed, failed, .. } => {
                assert_eq!(completed, 3000);
                assert_eq!(failed, 0);
            }
            _ => panic!("Expected SummaryComplete"),
        }
        assert!(coord.finish_session("Large Playlist").is_none());
    }

    #[test]
    fn taskbar_aggregation_is_deterministic() {
        // Idle -> NoProgress
        assert_eq!(aggregate_taskbar_state(&TaskbarQueueInput::default()).mode, TaskbarMode::NoProgress);

        // Open discovery with unknown total -> Indeterminate
        assert_eq!(
            aggregate_taskbar_state(&TaskbarQueueInput {
                active_jobs: 2,
                has_open_discovery: true,
                ..Default::default()
            })
            .mode,
            TaskbarMode::Indeterminate
        );

        // Weighted bytes -> Normal
        let n = aggregate_taskbar_state(&TaskbarQueueInput {
            active_jobs: 2,
            known_bytes_downloaded: 500,
            known_bytes_total: 1000,
            ..Default::default()
        });
        assert_eq!(n.mode, TaskbarMode::Normal);
        assert_eq!((n.completed, n.total), (500, 1000));

        // Paused only -> Paused
        assert_eq!(
            aggregate_taskbar_state(&TaskbarQueueInput {
                paused_jobs: 1,
                completed_jobs: 2,
                ..Default::default()
            })
            .mode,
            TaskbarMode::Paused
        );

        // Failed only -> Error
        assert_eq!(
            aggregate_taskbar_state(&TaskbarQueueInput {
                failed_jobs: 1,
                completed_jobs: 4,
                ..Default::default()
            })
            .mode,
            TaskbarMode::Error
        );
    }

    #[test]
    fn notification_redaction_strips_secrets_and_quiet_hours_wrap() {
        let s = redact_notification_text("Error fetching ?auth_token=supersecret123&foo=bar");
        assert!(!s.contains("supersecret123"));
        assert!(s.contains("[redacted]"));
        assert!(is_within_quiet_hours("22:00", "07:00", 23 * 60));
        assert!(is_within_quiet_hours("22:00", "07:00", 3 * 60));
        assert!(!is_within_quiet_hours("22:00", "07:00", 12 * 60));
        assert!(is_within_quiet_hours("09:00", "17:00", 12 * 60));
        assert!(!is_within_quiet_hours("09:00", "17:00", 18 * 60));
    }

    #[test]
    fn progress_batcher_coalesces_by_id_and_is_bounded() {
        let b = ProgressBatcher::new(32);
        for i in 0..100 {
            b.push(JobProgressLite {
                id: format!("job_{}", i % 10),
                source_job_id: format!("j{}", i % 10),
                progress_percent: i as f64,
                speed_text: "1 MB/s".into(),
                eta_text: "10s".into(),
                stage: "downloading".into(),
                downloaded_bytes: i as u64,
                total_bytes: Some(100),
            });
        }
        let drained = b.drain_all();
        assert_eq!(drained.len(), 10);
        assert!(b.drain_all().is_empty());
    }

    #[test]
    fn transfer_meter_aggregates_concurrent_jobs_and_resets_when_idle() {
        let meter = AppTransferMeter::default();
        let t0 = Instant::now();
        assert_eq!(meter.sample_rates(t0), (0, 0, 0));

        let g1 = meter.begin_transfer();
        let g2 = meter.begin_transfer();
        meter.add_download_bytes(1_000_000);
        meter.add_download_bytes(500_000);
        meter.add_upload_bytes(200_000);
        let (dl, ul, active) = meter.sample_rates(t0 + Duration::from_secs(1));
        assert_eq!(dl, 1_500_000);
        assert_eq!(ul, 200_000);
        assert_eq!(active, 2);

        drop(g1);
        drop(g2);
        let (dl_idle, ul_idle, active_idle) = meter.sample_rates(t0 + Duration::from_secs(2));
        assert_eq!((dl_idle, ul_idle, active_idle), (0, 0, 0));
    }

    #[test]
    fn per_pid_cpu_tracking_survives_child_process_exit() {
        let mut prev = HashMap::new();
        // Baseline sample: root (pid 1) at 10s, child yt-dlp (pid 2) at 5s
        let first = compute_tree_cpu_percent(&mut prev, &[(1, 100_000_000), (2, 50_000_000)], 1.0, 4);
        assert!(first.is_none());

        // Child exits! Only root remains at 10.4s (delta = 0.4s across 4 cores = 10%)
        let after_exit = compute_tree_cpu_percent(&mut prev, &[(1, 104_000_000)], 1.0, 4);
        let pct = after_exit.expect("CPU must NOT disappear when a child process exits");
        assert!((pct - 10.0).abs() < 0.01, "Expected ~10%, got {pct}");
        assert!(!prev.contains_key(&2), "Exited child PID should be pruned");
    }
}
