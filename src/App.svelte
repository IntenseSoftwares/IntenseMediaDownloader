<script lang="ts">
  import { onMount } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import {
    isPermissionGranted,
    requestPermission,
    sendNotification,
  } from '@tauri-apps/plugin-notification';
  import imdIcon from './assets/imd-icon.svg';
  import Icon from './components/Icon.svelte';
  import CandidateReviewModal from './components/CandidateReviewModal.svelte';
  import DashboardView from './views/DashboardView.svelte';
  import DownloadsView from './views/DownloadsView.svelte';
  import M3u8View from './views/M3u8View.svelte';
  import LibraryView from './views/LibraryView.svelte';
  import HistoryView from './views/HistoryView.svelte';
  import FailedView from './views/FailedView.svelte';
  import SettingsView from './views/SettingsView.svelte';
  import {
    api,
    onDepsUpdated,
    onDirectJobUpdated,
    onJobUpdated,
    onLogEvent,
    onNotifyEvent,
    onSessionUpdated,
    onUpdaterStatus,
  } from './lib/api';
  import { jobOverallStatus } from './lib/format';
  import type {
    AppInfo,
    AppSettings,
    AppUpdateStatus,
    DependencyReport,
    DirectDownloadJob,
    MatchCandidate,
    NotificationChannel,
    NotifyEventPayload,
    SessionManifest,
    TrackJob,
  } from './lib/types';

  type Page = 'dashboard' | 'downloads' | 'm3u8' | 'library' | 'history' | 'failed' | 'settings';
  interface ToastItem {
    id: number;
    title: string;
    body: string;
    kind: 'info' | 'ok' | 'err' | 'warn';
  }

  const APP_TITLE = 'Intense Media Downloader';

  let activePage = $state<Page>('dashboard');
  let settingsInitialSection = $state('general');
  let settings = $state<AppSettings | null>(null);
  let appInfo = $state<AppInfo | null>(null);
  let depReport = $state<DependencyReport | null>(null);
  let updateStatus = $state<AppUpdateStatus | null>(null);
  let jobs = $state<TrackJob[]>([]);
  let directDownloads = $state<DirectDownloadJob[]>([]);
  let sessions = $state<SessionManifest[]>([]);
  let failedJobs = $state<TrackJob[]>([]);
  let reviewJob = $state<TrackJob | null>(null);
  let statusText = $state('Ready');
  let toasts = $state<ToastItem[]>([]);
  let nextToastId = 1;

  // QoL states
  let showRecoveryBanner = $state(false);
  let clipboardOfferUrl = $state('');
  let lastSeenClip = '';
  let incomingDashboardInput = $state('');
  let incomingM3u8Url = $state('');
  let isDragOver = $state(false);

  // Smart window title tracking (never flashes, clears Completed on focus/restore)
  let windowFocused = $state(true);
  let windowMinimized = $state(false);
  let batchWasActive = false;
  let batchJobIds = new Set<string>();
  let batchDirectIds = new Set<string>();
  let completedWhileBackground = $state(false);
  let lastAppliedTitle = '';

  function applyTheme(theme: string, accent: string) {
    let resolved = theme;
    if (theme === 'system') {
      resolved = window.matchMedia?.('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    }
    document.documentElement.setAttribute('data-theme', resolved);
    document.documentElement.setAttribute('data-accent', accent || 'intense');
  }

  function pushToast(title: string, body: string, kind: 'info' | 'ok' | 'err' | 'warn' = 'info') {
    const id = nextToastId++;
    toasts = [...toasts.slice(-3), { id, title, body, kind }];
    setTimeout(() => {
      toasts = toasts.filter((t) => t.id !== id);
    }, 5200);
  }

  async function playConfiguredSound() {
    if (!settings || !settings.sound_enabled) return;
    try {
      const uri = await api.getSoundDataUri(
        settings.sound_choice,
        settings.sound_choice === 'custom' ? settings.custom_sound_path : null,
      );
      const audio = new Audio(uri);
      await audio.play();
    } catch {
      // Non-fatal: never block downloads
    }
  }

  async function emitOsNotification(title: string, body: string) {
    try {
      let granted = await isPermissionGranted();
      if (!granted) {
        const perm = await requestPermission();
        granted = perm === 'granted';
      }
      if (granted) {
        sendNotification({ title, body });
      }
    } catch {
      // Non-fatal on restricted environments
    }
  }

  async function dispatchNotification(ev: NotifyEventPayload) {
    if (!settings) return;
    const channel: NotificationChannel =
      ev.kind === 'individual'
        ? settings.notify_individual
        : ev.kind === 'playlist'
          ? settings.notify_playlist
          : ev.kind === 'failure'
            ? settings.notify_failure
            : settings.notify_batch;
    if (channel === 'none') return;

    const inForeground = windowFocused && !windowMinimized;
    const wantsNotif = channel === 'notification' || channel === 'both';
    const wantsSound = (channel === 'sound' || channel === 'both') && settings.sound_enabled;

    if (wantsNotif) {
      if (inForeground) {
        pushToast(ev.title, ev.body, ev.kind === 'failure' ? 'err' : 'ok');
      } else {
        await emitOsNotification(ev.title, ev.body);
      }
    }
    if (wantsSound) {
      await playConfiguredSound();
    }
  }

  async function refreshAll() {
    const [sesList, recJobs, failJobs, directList] = await Promise.all([
      api.listSessions(200),
      api.listRecentJobs(500),
      api.listFailedJobs(500),
      api.directListDownloads(200),
    ]);
    sessions = sesList;
    jobs = recJobs;
    failedJobs = failJobs;
    directDownloads = directList;
  }

  function upsertJob(updated: TrackJob) {
    const idx = jobs.findIndex((j) => j.job_id === updated.job_id);
    if (idx >= 0) {
      jobs = jobs.map((j, i) => (i === idx ? updated : j));
    } else {
      jobs = [updated, ...jobs];
    }
    const st = jobOverallStatus(updated);
    if (['failed', 'needs_review', 'needs_authorization', 'paused'].includes(st)) {
      const fIdx = failedJobs.findIndex((j) => j.job_id === updated.job_id);
      if (fIdx >= 0) failedJobs = failedJobs.map((j, i) => (i === fIdx ? updated : j));
      else failedJobs = [updated, ...failedJobs];
    } else {
      failedJobs = failedJobs.filter((j) => j.job_id !== updated.job_id);
    }
  }

  function upsertDirectJob(updated: DirectDownloadJob) {
    const idx = directDownloads.findIndex((d) => d.id === updated.id);
    if (idx >= 0) {
      directDownloads = directDownloads.map((d, i) => (i === idx ? updated : d));
    } else {
      directDownloads = [updated, ...directDownloads];
    }
  }

  async function saveSettings(next: AppSettings) {
    const saved = await api.saveSettings(next);
    settings = saved;
    applyTheme(saved.theme, saved.accent);
    statusText = 'Settings saved';
  }

  async function checkDeps(force: boolean) {
    statusText = 'Checking external tools…';
    const rep = await api.checkDependencies(force);
    depReport = rep;
    statusText = rep.summary;
  }

  async function handleApproveCandidate(
    candidate: MatchCandidate,
    authorized: boolean,
    remember: boolean,
  ) {
    if (!reviewJob) return;
    await api.approveCandidate(reviewJob.job_id, candidate, authorized, remember);
    statusText = `Approved source for "${reviewJob.track.title}"`;
  }

  function openSession(ses: SessionManifest) {
    for (const j of ses.jobs) {
      upsertJob(j);
    }
    activePage = 'downloads';
  }

  function openSettingsSection(sec: string) {
    settingsInitialSection = sec;
    activePage = 'settings';
  }

  function isSupportedClipboardUrl(text: string): boolean {
    const t = text.trim();
    if (!t || t.includes('\n') || t.length > 500) return false;
    return (
      /^https?:\/\/(open\.spotify\.com|spotify\.link|(www\.|m\.|music\.)?youtube\.com|youtu\.be)\//i.test(t) ||
      /^spotify:(track|album|playlist|artist):[A-Za-z0-9]{22}$/i.test(t) ||
      /^https?:\/\/\S+\.(m3u8|mp4|mkv|webm|mp3|m4a|flac|wav|zip|7z|pdf)(\?|$)/i.test(t)
    );
  }

  async function checkClipboard() {
    if (!settings?.clipboard_watch_enabled || !navigator.clipboard?.readText) return;
    try {
      const txt = (await navigator.clipboard.readText()).trim();
      if (txt && txt !== lastSeenClip && isSupportedClipboardUrl(txt)) {
        lastSeenClip = txt;
        clipboardOfferUrl = txt;
      }
    } catch {
      // Clipboard permission denied — silently ignore
    }
  }

  function applyClipboardOffer() {
    const url = clipboardOfferUrl;
    clipboardOfferUrl = '';
    if (!url) return;
    if (/\.m3u8(\?|$)/i.test(url) || /\.(zip|7z|rar|pdf|png|jpg|webp)(\?|$)/i.test(url)) {
      incomingM3u8Url = url;
      activePage = 'm3u8';
    } else {
      incomingDashboardInput = url;
      activePage = 'dashboard';
    }
  }

  async function handleResumeInterrupted() {
    showRecoveryBanner = false;
    try {
      const n = await api.resumeInterruptedQueue();
      pushToast('Queue resumed', `Resumed ${n} interrupted download(s).`, 'ok');
      await refreshAll();
      activePage = 'downloads';
    } catch (e) {
      pushToast('Resume failed', String(e), 'err');
    }
  }

  function handleWindowDrop(ev: DragEvent) {
    ev.preventDefault();
    isDragOver = false;
    const text = ev.dataTransfer?.getData('text/uri-list') || ev.dataTransfer?.getData('text/plain') || '';
    if (text.trim()) {
      const firstLine = text.trim().split(/\r?\n/)[0].trim();
      if (/\.m3u8(\?|$)/i.test(firstLine) || /\.(zip|7z|rar|pdf)(\?|$)/i.test(firstLine)) {
        incomingM3u8Url = firstLine;
        activePage = 'm3u8';
      } else {
        incomingDashboardInput = text.trim();
        activePage = 'dashboard';
      }
    }
  }

  let runningTrackCount = $derived(jobs.filter((j) => jobOverallStatus(j) === 'running').length);
  let pendingTrackCount = $derived(jobs.filter((j) => jobOverallStatus(j) === 'pending').length);
  let runningDirectCount = $derived(directDownloads.filter((d) => d.status === 'downloading').length);
  let pendingDirectCount = $derived(directDownloads.filter((d) => d.status === 'pending').length);
  let activeCount = $derived(runningTrackCount + runningDirectCount);

  let depDotClass = $derived.by(() => {
    if (!depReport) return 'warn';
    if (depReport.dependencies.some((d) => !d.working)) return 'err';
    if (depReport.dependencies.some((d) => d.update_available || d.outdated)) return 'warn';
    return 'ok';
  });

  let updateAvailableNotDismissed = $derived(
    updateStatus?.state === 'update_available' &&
      updateStatus.available_version &&
      updateStatus.available_version !== settings?.dismissed_update_version,
  );

  // Sync OS window title cleanly without flashing
  $effect(() => {
    const active = activeCount > 0 || pendingTrackCount > 0 || pendingDirectCount > 0;
    const focused = windowFocused && !windowMinimized;

    if (active) {
      if (!batchWasActive) {
        batchJobIds = new Set();
        batchDirectIds = new Set();
      }
      batchWasActive = true;
      completedWhileBackground = false;

      for (const j of jobs) {
        const st = jobOverallStatus(j);
        if (st === 'running' || st === 'pending') batchJobIds.add(j.job_id);
      }
      for (const d of directDownloads) {
        if (d.status === 'downloading' || d.status === 'pending') batchDirectIds.add(d.id);
      }

      const trackDone = jobs.filter(
        (j) => batchJobIds.has(j.job_id) && ['completed', 'skipped', 'failed', 'cancelled'].includes(jobOverallStatus(j)),
      ).length;
      const directDone = directDownloads.filter(
        (d) => batchDirectIds.has(d.id) && ['completed', 'failed', 'cancelled'].includes(d.status),
      ).length;
      const doneInBatch = trackDone + directDone;
      const totalInBatch = batchJobIds.size + batchDirectIds.size;

      const nextTitle =
        totalInBatch > 0
          ? `${APP_TITLE} — ${doneInBatch}/${totalInBatch} downloading`
          : `${APP_TITLE} — ${Math.max(1, activeCount)} downloading`;
      if (nextTitle !== lastAppliedTitle) {
        lastAppliedTitle = nextTitle;
        getCurrentWindow().setTitle(nextTitle).catch(() => {});
        document.title = nextTitle;
      }
      return;
    }

    if (batchWasActive) {
      const completedInBatch =
        jobs.filter(
          (j) => batchJobIds.has(j.job_id) && ['completed', 'skipped'].includes(jobOverallStatus(j)),
        ).length +
        directDownloads.filter((d) => batchDirectIds.has(d.id) && d.status === 'completed').length;
      batchWasActive = false;
      batchJobIds = new Set();
      batchDirectIds = new Set();

      if (completedInBatch > 0) {
        if (!focused) {
          completedWhileBackground = true;
        }
        dispatchNotification({
          kind: 'batch',
          title: APP_TITLE,
          body: `Finished ${completedInBatch} download(s).`,
        });
      }
    }

    const desired = completedWhileBackground && !focused ? `${APP_TITLE} — Completed` : APP_TITLE;
    if (desired !== lastAppliedTitle) {
      lastAppliedTitle = desired;
      getCurrentWindow().setTitle(desired).catch(() => {});
      document.title = desired;
    }
  });

  onMount(() => {
    const unlisteners: (() => void)[] = [];
    const appWin = getCurrentWindow();

    const handleFocusChange = async () => {
      try {
        windowFocused = await appWin.isFocused();
        windowMinimized = await appWin.isMinimized();
      } catch {
        windowFocused = document.hasFocus();
        windowMinimized = false;
      }
      if (windowFocused && !windowMinimized) {
        completedWhileBackground = false;
        checkClipboard();
      }
    };

    window.addEventListener('focus', handleFocusChange);
    window.addEventListener('blur', () => (windowFocused = false));

    (async () => {
      const [s, info, cachedDeps, upd] = await Promise.all([
        api.getSettings(),
        api.getAppInfo(),
        api.getCachedDependencies(),
        api.getAppUpdateStatus().catch(() => null),
      ]);
      settings = s;
      appInfo = info;
      depReport = cachedDeps;
      updateStatus = upd;
      applyTheme(s.theme, s.accent);
      if (info.incomplete_queue_count > 0) {
        showRecoveryBanner = true;
      }
      if (info.migration_report?.migrated) {
        statusText = `Migrated ${info.migration_report.sessions_migrated} previous session(s) and ${info.migration_report.jobs_migrated} job(s).`;
      }
      await refreshAll();

      if (s.check_app_updates_on_startup) {
        api.checkAppUpdate().then((u) => (updateStatus = u)).catch(() => {});
      }

      unlisteners.push(await onJobUpdated((job) => upsertJob(job)));
      unlisteners.push(await onDirectJobUpdated((dj) => upsertDirectJob(dj)));
      unlisteners.push(
        await onSessionUpdated((ses) => {
          const i = sessions.findIndex((x) => x.session_id === ses.session_id);
          if (i >= 0) sessions = sessions.map((x, idx) => (idx === i ? ses : x));
          else sessions = [ses, ...sessions];
        }),
      );
      unlisteners.push(
        await onDepsUpdated((rep) => {
          depReport = rep;
          statusText = rep.summary;
        }),
      );
      unlisteners.push(
        await onUpdaterStatus((st) => {
          updateStatus = st;
        }),
      );
      unlisteners.push(
        await onNotifyEvent((ev) => {
          dispatchNotification(ev);
        }),
      );
      unlisteners.push(
        await onLogEvent((ev) => {
          if (ev.level === 'ERROR' || ev.level === 'INFO') {
            statusText = ev.message;
          }
        }),
      );

      try {
        unlisteners.push(
          await appWin.onFocusChanged(({ payload: focused }) => {
            windowFocused = focused;
            if (focused) {
              appWin.isMinimized().then((m) => {
                windowMinimized = m;
                if (!m) {
                  completedWhileBackground = false;
                  checkClipboard();
                }
              }).catch(() => {
                completedWhileBackground = false;
              });
            }
          }),
        );
        unlisteners.push(
          await appWin.onResized(() => {
            appWin.isMinimized().then((m) => (windowMinimized = m)).catch(() => {});
          }),
        );
      } catch {
        // Browser preview fallback
      }
    })();

    const mq = window.matchMedia?.('(prefers-color-scheme: light)');
    const onMq = () => settings && settings.theme === 'system' && applyTheme('system', settings.accent);
    mq?.addEventListener('change', onMq);

    return () => {
      window.removeEventListener('focus', handleFocusChange);
      mq?.removeEventListener('change', onMq);
      for (const u of unlisteners) u();
    };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="app-shell"
  ondragover={(e) => { e.preventDefault(); isDragOver = true; }}
  ondragleave={(e) => { if (e.currentTarget === e.target) isDragOver = false; }}
  ondrop={handleWindowDrop}
>
  <aside class="sidebar">
    <div class="brand">
      <img src={imdIcon} alt="Intense Media Downloader" />
      <div style="min-width: 0;">
        <div class="brand-name">Intense Media<br />Downloader</div>
        <div class="brand-sub">Intense Softwares</div>
      </div>
    </div>

    <nav class="nav-list" aria-label="Main navigation">
      <button class="nav-item" class:active={activePage === 'dashboard'} onclick={() => (activePage = 'dashboard')}>
        <Icon name="dashboard" /> <span>Dashboard</span>
      </button>
      <button class="nav-item" class:active={activePage === 'downloads'} onclick={() => (activePage = 'downloads')}>
        <Icon name="download" /> <span>Downloads</span>
        {#if activeCount > 0}
          <span class="nav-badge">{activeCount}</span>
        {/if}
      </button>
      <button class="nav-item" class:active={activePage === 'm3u8'} onclick={() => (activePage = 'm3u8')}>
        <Icon name="link" /> <span>M3U8 &amp; Direct</span>
      </button>
      <button class="nav-item" class:active={activePage === 'library'} onclick={() => (activePage = 'library')}>
        <Icon name="library" /> <span>Music Library</span>
      </button>
      <button class="nav-item" class:active={activePage === 'history'} onclick={() => (activePage = 'history')}>
        <Icon name="history" /> <span>History</span>
      </button>
      <button class="nav-item" class:active={activePage === 'failed'} onclick={() => (activePage = 'failed')}>
        <Icon name="alert" /> <span>Failed</span>
        {#if failedJobs.length > 0}
          <span class="nav-badge warn">{failedJobs.length}</span>
        {/if}
      </button>
      <button class="nav-item" class:active={activePage === 'settings'} onclick={() => openSettingsSection('general')}>
        <Icon name="settings" /> <span>Settings</span>
      </button>
    </nav>

    <div class="sidebar-footer">
      {#if updateAvailableNotDismissed}
        <button class="dep-summary-btn" style="color: var(--accent);" onclick={() => openSettingsSection('dependencies')}>
          <Icon name="arrow-up" size={14} />
          <span>Update v{updateStatus?.available_version}</span>
        </button>
      {/if}
      <button class="dep-summary-btn" onclick={() => openSettingsSection('dependencies')}>
        <span class="dot {depDotClass}"></span>
        <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
          {depReport ? (depDotClass === 'ok' ? 'Tools ready' : depReport.summary) : 'Checking tools…'}
        </span>
      </button>
      <div class="muted" style="font-size: 11px; padding: 0 8px;">v{appInfo?.version || '2.0.0'}</div>
    </div>
  </aside>

  <main class="main-col">
    {#if showRecoveryBanner && appInfo}
      <div class="context-banner">
        <span>Found <strong>{appInfo.incomplete_queue_count}</strong> interrupted download(s) from a previous session.</span>
        <div class="row">
          <button class="btn btn-primary btn-sm" onclick={handleResumeInterrupted}>Resume</button>
          <button class="btn btn-ghost btn-sm" onclick={() => (showRecoveryBanner = false)}>Dismiss</button>
        </div>
      </div>
    {/if}

    {#if clipboardOfferUrl}
      <div class="context-banner">
        <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
          <Icon name="paste" size={13} /> Detected supported link in clipboard: <span class="mono">{clipboardOfferUrl}</span>
        </span>
        <div class="row">
          <button class="btn btn-primary btn-sm" onclick={applyClipboardOffer}>Paste</button>
          <button class="btn btn-ghost btn-sm" onclick={() => (clipboardOfferUrl = '')}>Dismiss</button>
        </div>
      </div>
    {/if}

    {#if settings}
      {#if activePage === 'dashboard'}
        <DashboardView
          {settings}
          recentJobs={jobs}
          incomingInput={incomingDashboardInput}
          onClearIncoming={() => (incomingDashboardInput = '')}
          onSettingsChange={saveSettings}
          onQueued={async () => { await refreshAll(); }}
          onNavigateDownloads={() => (activePage = 'downloads')}
        />
      {:else if activePage === 'downloads'}
        <DownloadsView
          {jobs}
          onReviewJob={(job) => (reviewJob = job)}
          onRefresh={refreshAll}
        />
      {:else if activePage === 'm3u8'}
        <M3u8View
          defaultDir={settings.output_dir}
          downloads={directDownloads}
          incomingUrl={incomingM3u8Url}
          onClearIncoming={() => (incomingM3u8Url = '')}
          onRefresh={refreshAll}
        />
      {:else if activePage === 'library'}
        <LibraryView defaultDir={settings.output_dir} />
      {:else if activePage === 'history'}
        <HistoryView {sessions} onOpenSession={openSession} onRefresh={refreshAll} />
      {:else if activePage === 'failed'}
        <FailedView jobs={failedJobs} onReviewJob={(job) => (reviewJob = job)} onRefresh={refreshAll} />
      {:else if activePage === 'settings'}
        <SettingsView
          {settings}
          {appInfo}
          {depReport}
          {updateStatus}
          initialSection={settingsInitialSection}
          onSave={saveSettings}
          onCheckDeps={checkDeps}
          onUpdateStatusChange={(st) => (updateStatus = st)}
          onThemePreview={applyTheme}
        />
      {/if}
    {:else}
      <div class="page-body" style="justify-content: center; align-items: center;">
        <div class="muted">Loading Intense Media Downloader…</div>
      </div>
    {/if}

    <footer class="status-bar">
      <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{statusText}</span>
      <span>© Intense Softwares</span>
    </footer>
  </main>

  {#if toasts.length > 0}
    <div class="toast-stack" role="status" aria-live="polite">
      {#each toasts as t (t.id)}
        <div class="toast {t.kind}">
          <div style="flex: 1; min-width: 0;">
            <div style="font-weight: 600; font-size: 12.5px;">{t.title}</div>
            {#if t.body}<div class="muted" style="font-size: 11.5px; margin-top: 2px;">{t.body}</div>{/if}
          </div>
          <button class="btn btn-ghost btn-sm" style="padding: 2px 4px;" onclick={() => (toasts = toasts.filter((x) => x.id !== t.id))}>
            <Icon name="x" size={12} />
          </button>
        </div>
      {/each}
    </div>
  {/if}

  {#if isDragOver}
    <div class="drop-overlay">
      <div class="drop-overlay-box">Drop URL to import into Intense Media Downloader</div>
    </div>
  {/if}
</div>

{#if reviewJob && settings}
  <CandidateReviewModal
    job={reviewJob}
    autoThreshold={settings.match_auto_threshold}
    allowAutoApprove={settings.authorization_mode !== 'authorized_only'}
    onClose={() => (reviewJob = null)}
    onApprove={handleApproveCandidate}
  />
{/if}
