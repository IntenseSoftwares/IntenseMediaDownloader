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
  import ClipboardConsentModal from './components/ClipboardConsentModal.svelte';
  import DashboardView from './views/DashboardView.svelte';
  import BulkImportView from './views/BulkImportView.svelte';
  import SocialView from './views/SocialView.svelte';
  import DownloadsView from './views/DownloadsView.svelte';
  import M3u8View from './views/M3u8View.svelte';
  import UniversalView from './views/UniversalView.svelte';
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
    onSocialBatchUpdated,
    onSocialJobUpdated,
    onUniversalJobUpdated,
    onUpdaterStatus,
  } from './lib/api';
  import { formatDepSidebarLabel, isNewerStableSemver, jobOverallStatus } from './lib/format';
  import { createEmptyBatchSnapshot, resolveWindowTitle } from './lib/windowTitle';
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
    SocialBatchRecord,
    SocialDownloadJob,
    TrackJob,
    UniversalJob,
  } from './lib/types';

  type Page = 'dashboard' | 'bulk' | 'social' | 'downloads' | 'universal' | 'm3u8' | 'library' | 'history' | 'failed' | 'settings';
  interface ToastItem {
    id: number;
    title: string;
    body: string;
    kind: 'info' | 'ok' | 'err' | 'warn';
  }

  let activePage = $state<Page>('dashboard');
  let settingsInitialSection = $state('general');
  let settings = $state<AppSettings | null>(null);
  let appInfo = $state<AppInfo | null>(null);
  let depReport = $state<DependencyReport | null>(null);
  let updateStatus = $state<AppUpdateStatus | null>(null);
  let jobs = $state<TrackJob[]>([]);
  let directDownloads = $state<DirectDownloadJob[]>([]);
  let universalJobs = $state<UniversalJob[]>([]);
  let socialJobs = $state<SocialDownloadJob[]>([]);
  let socialBatches = $state<SocialBatchRecord[]>([]);
  let sessions = $state<SessionManifest[]>([]);
  let failedJobs = $state<TrackJob[]>([]);
  let reviewJob = $state<TrackJob | null>(null);
  let statusText = $state('Ready');
  let toasts = $state<ToastItem[]>([]);
  let nextToastId = 1;

  // QoL states
  let showRecoveryBanner = $state(false);
  let showClipboardConsent = $state(false);
  let clipboardOfferUrl = $state('');
  let lastSeenClip = '';
  let incomingDashboardInput = $state('');
  let incomingBulkFilePath = $state('');
  let incomingM3u8Url = $state('');
  let incomingUniversalUrl = $state('');
  let incomingUniversalPaths = $state<string[]>([]);
  let isDragOver = $state(false);
  let dragOverlayLabel = $state('Drop URL or Telegram export file to import');

  // Single authoritative window title tracker (reconciled against live jobs & direct downloads)
  let windowFocused = $state(true);
  let windowMinimized = $state(false);
  const titleBatchSnapshot = createEmptyBatchSnapshot();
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
    const [sesList, recJobs, failJobs, directList, uniList, socJobs, socBatches] = await Promise.all([
      api.listSessions(200),
      api.listRecentJobs(500),
      api.listFailedJobs(500),
      api.directListDownloads(200),
      api.universalListJobs(300),
      api.socialListJobs(300),
      api.socialListBatches(100),
    ]);
    sessions = sesList;
    jobs = recJobs;
    failedJobs = failJobs;
    directDownloads = directList;
    universalJobs = uniList;
    socialJobs = socJobs;
    socialBatches = socBatches;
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

  function upsertUniversalJob(updated: UniversalJob) {
    const idx = universalJobs.findIndex((u) => u.id === updated.id);
    if (idx >= 0) {
      universalJobs = universalJobs.map((u, i) => (i === idx ? updated : u));
    } else {
      universalJobs = [updated, ...universalJobs];
    }
  }

  function upsertSocialJob(updated: SocialDownloadJob) {
    const idx = socialJobs.findIndex((s) => s.job_id === updated.job_id);
    if (idx >= 0) {
      socialJobs = socialJobs.map((s, i) => (i === idx ? updated : s));
    } else {
      socialJobs = [updated, ...socialJobs];
    }
  }

  function upsertSocialBatch(updated: SocialBatchRecord) {
    const idx = socialBatches.findIndex((b) => b.batch_id === updated.batch_id);
    if (idx >= 0) {
      socialBatches = socialBatches.map((b, i) => (i === idx ? updated : b));
    } else {
      socialBatches = [updated, ...socialBatches];
    }
  }

  async function saveSettings(next: AppSettings) {
    const prev = settings;
    const saved = await api.saveSettings(next);
    settings = saved;
    if (!saved.clipboard_watch_enabled || !saved.clipboard_consent_granted) {
      clipboardOfferUrl = '';
      lastSeenClip = '';
    }
    applyTheme(saved.theme, saved.accent);
    statusText = 'Settings saved';
    const depsConfigChanged =
      !!prev &&
      (prev.ytdlp_channel !== saved.ytdlp_channel ||
        prev.ytdlp_path !== saved.ytdlp_path ||
        prev.deno_path !== saved.deno_path ||
        prev.ffmpeg_dir !== saved.ffmpeg_dir ||
        prev.allow_intense_repo_ffmpeg_fallback !== saved.allow_intense_repo_ffmpeg_fallback);
    if (depsConfigChanged) {
      checkDeps(true).catch(() => {});
    }
  }

  async function enableClipboardMonitoringFromConsent() {
    showClipboardConsent = false;
    if (!settings) return;
    await saveSettings({
      ...settings,
      clipboard_consent_granted: true,
      clipboard_watch_enabled: true,
    });
    pushToast('Clipboard monitoring enabled', 'Supported links will be offered for import when detected.', 'info');
  }

  async function declineClipboardMonitoringFromConsent() {
    showClipboardConsent = false;
    if (!settings) return;
    if (settings.clipboard_watch_enabled) {
      await saveSettings({
        ...settings,
        clipboard_watch_enabled: false,
      });
    }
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

  async function checkClipboardIfOptedIn() {
    if (!settings?.clipboard_watch_enabled || !settings?.clipboard_consent_granted) {
      clipboardOfferUrl = '';
      return;
    }
    try {
      const foundUrl = await api.readClipboardUrlIfEnabled();
      if (foundUrl && foundUrl !== lastSeenClip) {
        lastSeenClip = foundUrl;
        clipboardOfferUrl = foundUrl;
      }
    } catch {
      // Non-fatal: clipboard busy or unavailable on platform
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

  let titleState = $derived.by(() =>
    resolveWindowTitle(jobs, directDownloads, windowFocused && !windowMinimized, titleBatchSnapshot),
  );
  let activeCount = $derived(titleState.counts.activeDownloading);
  let activeUniversalCount = $derived(
    universalJobs.filter((u) =>
      [
        'pending',
        'inspecting_url',
        'resolving_resource',
        'downloading',
        'download_completed',
        'preparing_conversion',
        'converting',
        'verifying_output',
      ].includes(u.status),
    ).length,
  );
  let activeSocialCount = $derived(
    socialJobs.filter((s) =>
      ['resolving', 'pending', 'downloading', 'converting', 'verifying'].includes(s.status),
    ).length,
  );
  let clipboardMonitoringActive = $derived(
    !!(settings?.clipboard_watch_enabled && settings?.clipboard_consent_granted),
  );

  let depDotClass = $derived.by(() => {
    if (!depReport) return 'warn';
    if (depReport.dependencies.some((d) => !d.working)) return 'err';
    if (depReport.dependencies.some((d) => d.update_available || d.outdated)) return 'warn';
    if (depReport.offline) return 'warn';
    return 'ok';
  });

  let depSidebarLabel = $derived(formatDepSidebarLabel(depReport));

  let updateAvailableNotDismissed = $derived(
    updateStatus?.state === 'update_available' &&
      isNewerStableSemver(updateStatus.available_version, updateStatus.current_version) &&
      updateStatus.available_version !== settings?.dismissed_update_version,
  );

  // Apply the single authoritative computed OS window title (never flashes or shows ghost counts).
  $effect(() => {
    const nextTitle = titleState.title;
    if (nextTitle !== lastAppliedTitle) {
      lastAppliedTitle = nextTitle;
      getCurrentWindow().setTitle(nextTitle).catch(() => {});
      document.title = nextTitle;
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
        // Native opt-in check only (never reads clipboard by default or on startup).
        if (settings?.clipboard_watch_enabled && settings?.clipboard_consent_granted) {
          checkClipboardIfOptedIn();
        }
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
      unlisteners.push(await onUniversalJobUpdated((uj) => upsertUniversalJob(uj)));
      unlisteners.push(await onSocialJobUpdated((sj) => upsertSocialJob(sj)));
      unlisteners.push(await onSocialBatchUpdated((sb) => upsertSocialBatch(sb)));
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
                if (!m && settings?.clipboard_watch_enabled && settings?.clipboard_consent_granted) {
                  checkClipboardIfOptedIn();
                }
              }).catch(() => {});
            }
          }),
        );
        unlisteners.push(
          await appWin.onResized(() => {
            appWin.isMinimized().then((m) => (windowMinimized = m)).catch(() => {});
          }),
        );
        unlisteners.push(
          await appWin.onDragDropEvent((event) => {
            if (event.payload.type === 'enter' || event.payload.type === 'over') {
              isDragOver = true;
              dragOverlayLabel = 'Drop Telegram export ZIP, HTML, JSON, folder, or text file to import';
            } else if (event.payload.type === 'leave') {
              isDragOver = false;
            } else if (event.payload.type === 'drop') {
              isDragOver = false;
              const paths = event.payload.paths;
              if (paths && paths.length > 0) {
                if (activePage === 'universal') {
                  incomingUniversalPaths = paths;
                } else {
                  incomingBulkFilePath = paths[0];
                  activePage = 'bulk';
                }
              }
            }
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
      <button class="nav-item" class:active={activePage === 'bulk'} onclick={() => (activePage = 'bulk')}>
        <Icon name="upload" /> <span>Bulk Import</span>
      </button>
      <button class="nav-item" class:active={activePage === 'social'} onclick={() => (activePage = 'social')}>
        <Icon name="social" /> <span>Social Media</span>
        {#if activeSocialCount > 0}
          <span class="nav-badge">{activeSocialCount}</span>
        {/if}
      </button>
      <button class="nav-item" class:active={activePage === 'downloads'} onclick={() => (activePage = 'downloads')}>
        <Icon name="download" /> <span>Downloads</span>
        {#if activeCount > 0}
          <span class="nav-badge">{activeCount}</span>
        {/if}
      </button>
      <button class="nav-item" class:active={activePage === 'universal'} onclick={() => (activePage = 'universal')}>
        <Icon name="globe" /> <span>Universal</span>
        {#if activeUniversalCount > 0}
          <span class="nav-badge">{activeUniversalCount}</span>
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
      <button class="dep-summary-btn" title={depReport?.summary || 'Checking media tools…'} onclick={() => openSettingsSection('dependencies')}>
        <span class="dot {depDotClass}"></span>
        <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
          {depSidebarLabel}
        </span>
      </button>
      <div class="muted" style="font-size: 11px; padding: 0 8px;">v{appInfo?.version || '4.0.0'}</div>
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
      {:else if activePage === 'bulk'}
        <BulkImportView
          {settings}
          incomingFilePath={incomingBulkFilePath}
          onClearIncomingFile={() => (incomingBulkFilePath = '')}
          onSettingsChange={saveSettings}
          onQueued={async () => { await refreshAll(); }}
          onNavigateDownloads={() => (activePage = 'downloads')}
        />
      {:else if activePage === 'social'}
        <SocialView
          {settings}
          jobs={socialJobs}
          batches={socialBatches}
          onRefresh={refreshAll}
          onOpenSettings={openSettingsSection}
        />
      {:else if activePage === 'downloads'}
        <DownloadsView
          {jobs}
          onReviewJob={(job) => (reviewJob = job)}
          onRefresh={refreshAll}
        />
      {:else if activePage === 'universal'}
        <UniversalView
          {settings}
          jobs={universalJobs}
          incomingUrl={incomingUniversalUrl}
          incomingPaths={incomingUniversalPaths}
          onClearIncoming={() => (incomingUniversalUrl = '')}
          onClearIncomingPaths={() => (incomingUniversalPaths = [])}
          onSendToDashboard={(url) => {
            incomingDashboardInput = url;
            activePage = 'dashboard';
          }}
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
            onDepReportUpdated={(rep) => {
              depReport = rep;
              statusText = rep.summary;
            }}
            onUpdateStatusChange={(st) => (updateStatus = st)}
          onThemePreview={applyTheme}
          onRequestClipboardConsent={() => (showClipboardConsent = true)}
        />
      {/if}
    {:else}
      <div class="page-body" style="justify-content: center; align-items: center;">
        <div class="muted">Loading Intense Media Downloader…</div>
      </div>
    {/if}

    <footer class="status-bar">
      <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{statusText}</span>
      <div class="row" style="gap: 10px;">
        {#if clipboardMonitoringActive}
          <button
            class="btn btn-ghost btn-sm"
            style="padding: 1px 6px; font-size: 11px; color: var(--accent);"
            onclick={() => openSettingsSection('general')}
            title="Clipboard link monitoring is enabled — click to manage"
          >
            <Icon name="paste" size={11} /> Clipboard watch ON
          </button>
        {/if}
        <span>© Intense Softwares</span>
      </div>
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
      <div class="drop-overlay-box">{dragOverlayLabel}</div>
    </div>
  {/if}
</div>

{#if showClipboardConsent}
  <ClipboardConsentModal
    onEnable={enableClipboardMonitoringFromConsent}
    onNotNow={declineClipboardMonitoringFromConsent}
    onOpenSettings={() => {
      showClipboardConsent = false;
      openSettingsSection('general');
    }}
  />
{/if}

{#if reviewJob && settings}
  <CandidateReviewModal
    job={reviewJob}
    autoThreshold={settings.match_auto_threshold}
    allowAutoApprove={settings.authorization_mode !== 'authorized_only'}
    onClose={() => (reviewJob = null)}
    onApprove={handleApproveCandidate}
  />
{/if}
