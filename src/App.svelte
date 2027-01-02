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
  import DependencyBanner from './components/DependencyBanner.svelte';
  import DependencySetupPanel from './components/DependencySetupPanel.svelte';
  import AppUpdateBanner from './components/AppUpdateBanner.svelte';
  import DeviceConnectModals from './components/DeviceConnectModals.svelte';
  import SendToDeviceModal from './components/SendToDeviceModal.svelte';
  import TutorialOverlay from './components/TutorialOverlay.svelte';
  import WelcomeTutorialModal from './components/WelcomeTutorialModal.svelte';
  import ResourceProfileModal from './components/ResourceProfileModal.svelte';
  import MusicVideoView from './views/MusicVideoView.svelte';
  import BulkImportView from './views/BulkImportView.svelte';
  import SocialView from './views/SocialView.svelte';
  import DownloadsView from './views/DownloadsView.svelte';
  import M3u8View from './views/M3u8View.svelte';
  import UniversalView from './views/UniversalView.svelte';
  import ConverterView from './views/ConverterView.svelte';
  import LibraryView from './views/LibraryView.svelte';
  import FailedView from './views/FailedView.svelte';
  import SettingsView from './views/SettingsView.svelte';
  import {
    api,
    onActivityUpdated,
    onDcIncomingTransfer,
    onDcStatusUpdated,
    onDepInstallProgress,
    onDepsUpdated,
    onDirectJobUpdated,
    onJobProgressBatch,
    onJobUpdated,
    onLogEvent,
    onNavigateTo,
    onNotifyEvent,
    onSessionUpdated,
    onSocialBatchUpdated,
    onSocialJobUpdated,
    onSystemMetrics,
    onUniversalJobUpdated,
    onUpdaterStatus,
  } from './lib/api';
  import {
    formatDepSidebarLabel,
    isNewerStableSemver,
    normalizePageId,
  } from './lib/format';
  import {
    FULL_TOUR_STEPS,
    getPageTutorial,
    type TutorialStep,
  } from './lib/tutorials';
  import { resolveUnifiedWindowTitle } from './lib/windowTitle';
  import type {
    ActivityJob,
    AppInfo,
    AppPage,
    AppSettings,
    AppUpdateStatus,
    BulkImportRecord,
    DependencyReport,
    DeviceConnectStatus,
    DirectDownloadJob,
    HardwareProfileRecommendation,
    JobProgressLite,
    MatchCandidate,
    NotificationChannel,
    NotifyEventPayload,
    ResourceProfileId,
    SessionManifest,
    SocialBatchRecord,
    SocialDownloadJob,
    SystemMetricsSnapshot,
    TrackJob,
    TransferQueueItem,
    TransferRecord,
    TutorialState,
    UniversalJob,
  } from './lib/types';

  interface ToastItem {
    id: number;
    title: string;
    body: string;
    kind: 'info' | 'ok' | 'err' | 'warn';
  }

  interface ActiveTutorial {
    kind: 'full' | 'page';
    label: string;
    page?: AppPage;
    steps: TutorialStep[];
    index: number;
  }

  let downloadsInitialTab = $state<'active' | 'completed' | 'all'>('active');

  function initialPageFromLocation(): AppPage {
    try {
      const hash = window.location.hash.replace(/^#\/?/, '').trim();
      if (hash === 'history') {
        downloadsInitialTab = 'completed';
      }
      const norm = normalizePageId(hash);
      const valid: AppPage[] = [
        'music_video', 'bulk', 'social', 'universal', 'converter', 'm3u8',
        'downloads', 'failed', 'library', 'settings',
      ];
      return (valid.includes(norm as AppPage) ? norm : 'music_video') as AppPage;
    } catch {
      return 'music_video';
    }
  }

  let activePage = $state<AppPage>(initialPageFromLocation());
  let settingsInitialSection = $state('general');
  let settings = $state<AppSettings | null>(null);
  let appInfo = $state<AppInfo | null>(null);
  let depReport = $state<DependencyReport | null>(null);
  let updateStatus = $state<AppUpdateStatus | null>(null);
  let systemMetrics = $state<SystemMetricsSnapshot | null>(null);
  let showMetricsPopover = $state(false);
  let depSetupInstalling = $state(false);
  let depSetupBusyTool = $state<string | null>(null);
  let depSetupError = $state('');
  let depSetupProgress = $state<Record<string, { phase: string; message: string }>>({});
  let depSetupIndex = $state(0);
  let depSetupTotal = $state(0);
  let activities = $state<ActivityJob[]>([]);
  let jobs = $state<TrackJob[]>([]);
  let directDownloads = $state<DirectDownloadJob[]>([]);
  let universalJobs = $state<UniversalJob[]>([]);
  let socialJobs = $state<SocialDownloadJob[]>([]);
  let socialBatches = $state<SocialBatchRecord[]>([]);
  let bulkImports = $state<BulkImportRecord[]>([]);
  let sessions = $state<SessionManifest[]>([]);
  let reviewJob = $state<TrackJob | null>(null);
  let statusText = $state('Ready');
  let toasts = $state<ToastItem[]>([]);
  let nextToastId = 1;

  // Guided tutorial state (persisted in SQLite `tutorial_state`)
  let tutorialState = $state<TutorialState>({
    first_run_completed: true,
    initial_tutorial_choice: null,
    full_tutorial_completed: false,
    completed_tutorials: [],
    last_tutorial_version: null,
  });
  let showWelcomeModal = $state(false);
  let showResourceProfileModal = $state(false);
  let resourceProfileRec = $state<HardwareProfileRecommendation | null>(null);
  let resourceProfileIsUpgrade = $state(false);
  let activeTutorial = $state<ActiveTutorial | null>(null);

  // Device Connect state (disabled by default)
  let dcStatus = $state<DeviceConnectStatus | null>(null);
  let sendModalOpen = $state(false);
  let sendModalItems = $state<TransferQueueItem[]>([]);
  let sendModalSource = $state('');
  let activeIncomingTransfer = $state<TransferRecord | null>(null);

  function openSendToDevice(items: TransferQueueItem[], sourceLabel: string) {
    if (items.length === 0) {
      pushToast('Nothing to send', 'Enter or select at least one valid URL first.', 'warn');
      return;
    }
    sendModalItems = items;
    sendModalSource = sourceLabel;
    sendModalOpen = true;
    api.dcGetStatus().then((st) => (dcStatus = st)).catch(() => {});
  }

  async function handleSendQueueToDevice(deviceId: string, items: TransferQueueItem[]) {
    const rec = await api.dcSendQueue(deviceId, items);
    dcStatus = await api.dcGetStatus();
    pushToast('Queue sent', `Delivered ${rec.item_count} item(s) to ${rec.peer_device_name}.`, 'ok');
  }

  async function handleRespondPairing(requestId: string, accept: boolean) {
    await api.dcRespondPairing(requestId, accept);
    dcStatus = await api.dcGetStatus();
    pushToast(accept ? 'Device paired' : 'Pairing rejected', accept ? 'Trusted connection established.' : 'Request declined.', accept ? 'ok' : 'info');
  }

  async function handleAcceptTransfer(transferId: string) {
    const rec = await api.dcAcceptIncomingTransfer(transferId);
    activeIncomingTransfer = null;
    dcStatus = await api.dcGetStatus();
    await refreshAll();
    pushToast('Incoming queue accepted', rec.message || `Queued ${rec.queued_count ?? 0} item(s).`, 'ok');
    activePage = 'downloads';
  }

  async function handleRejectTransfer(transferId: string) {
    await api.dcRejectIncomingTransfer(transferId);
    activeIncomingTransfer = null;
    dcStatus = await api.dcGetStatus();
    pushToast('Incoming queue rejected', 'No items were added to your queue.', 'info');
  }

  // QoL states
  let showRecoveryBanner = $state(false);
  let showClipboardConsent = $state(false);
  let clipboardOfferUrl = $state('');
  let lastSeenClip = '';
  let incomingMusicVideoInput = $state('');
  let incomingBulkFilePath = $state('');
  let incomingM3u8Url = $state('');
  let incomingUniversalUrl = $state('');
  let incomingConverterPaths = $state<string[]>([]);
  let isDragOver = $state(false);
  let dragOverlayLabel = $state('Drop URL or Telegram export file to import');

  let windowFocused = $state(true);
  let windowMinimized = $state(false);
  let lastAppliedTitle = '';

  function navigateTo(rawPage: string) {
    if (rawPage === 'history') {
      downloadsInitialTab = 'completed';
      activePage = 'downloads';
      return;
    }
    const norm = normalizePageId(rawPage) as AppPage;
    activePage = norm;
  }

  function applyTheme(theme: string, accent: string, s?: AppSettings | null) {
    let resolved = theme;
    if (theme === 'system') {
      resolved = window.matchMedia?.('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    } else if (theme === 'liquid_glass') {
      resolved = 'liquid-glass';
    }
    document.documentElement.setAttribute('data-theme', resolved);
    document.documentElement.setAttribute('data-accent', accent || 'intense');
    const cfg = s ?? settings;
    if (cfg?.high_contrast) {
      document.documentElement.setAttribute('data-high-contrast', 'true');
    } else {
      document.documentElement.removeAttribute('data-high-contrast');
    }
    if (cfg?.reduced_motion) {
      document.documentElement.setAttribute('data-reduced-motion', 'true');
    } else {
      document.documentElement.removeAttribute('data-reduced-motion');
    }
    const scale = cfg?.ui_scale_percent ?? 100;
    document.documentElement.style.fontSize = `${Math.round(13 * Math.max(90, Math.min(150, scale)) / 100)}px`;
  }

  function applyProgressBatch(batch: JobProgressLite[]) {
    if (batch.length === 0) return;
    const map = new Map(batch.map((b) => [b.id, b]));
    let changed = false;
    const next = activities.map((a) => {
      const p = map.get(a.id);
      if (!p) return a;
      changed = true;
      return {
        ...a,
        progress_percent: p.progress_percent,
        speed_text: p.speed_text,
        eta_text: p.eta_text,
        stage: p.stage,
        downloaded_bytes: p.downloaded_bytes,
        total_bytes: p.total_bytes ?? a.total_bytes,
      };
    });
    if (changed) activities = next;
  }

  async function installSingleDepInPlace(depId: string) {
    depSetupBusyTool = depId;
    depSetupError = '';
    depSetupProgress = { ...depSetupProgress, [depId]: { phase: 'downloading', message: `Installing ${depId}…` } };
    try {
      await api.installDependency(depId);
      const fresh = await api.checkDependencies(false);
      depReport = fresh;
      depSetupProgress = { ...depSetupProgress, [depId]: { phase: 'ready', message: 'Ready' } };
      pushToast('Tool updated', `${depId} is installed and verified ready.`, 'ok');
    } catch (e) {
      depSetupError = String(e);
      depSetupProgress = { ...depSetupProgress, [depId]: { phase: 'failed', message: String(e) } };
      pushToast('Tool update failed', String(e), 'err');
    } finally {
      depSetupBusyTool = null;
    }
  }

  async function installRecommendedDepsInPlace(depIds: string[]) {
    depSetupInstalling = true;
    depSetupError = '';
    depSetupIndex = 0;
    depSetupTotal = depIds.length;
    try {
      const rep = await api.installRecommendedDependencies(depIds);
      depReport = rep;
      const allReady = rep.dependencies.every((d) => d.working && !d.outdated);
      if (allReady) {
        await persistTutorial({ ...tutorialState, dep_setup_completed: true, dep_setup_skipped: false });
        pushToast('Tools ready', 'All recommended download tools are installed and verified.', 'ok');
      }
    } catch (e) {
      depSetupError = String(e);
      pushToast('Setup incomplete', String(e), 'warn');
    } finally {
      depSetupInstalling = false;
    }
  }

  async function skipDepSetup() {
    await persistTutorial({ ...tutorialState, dep_setup_skipped: true });
  }

  async function installAppUpdateInPlace() {
    try {
      updateStatus = await api.installAppUpdate();
    } catch (e) {
      pushToast('App update failed', String(e), 'err');
    }
  }

  function formatCompactBps(bps: number): string {
    if (!Number.isFinite(bps) || bps <= 0) return '0 B/s';
    if (bps < 1024) return `${Math.round(bps)} B/s`;
    if (bps < 1024 * 1024) return `${(bps / 1024).toFixed(1)} KB/s`;
    return `${(bps / (1024 * 1024)).toFixed(2)} MB/s`;
  }

  function formatCompactRam(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes <= 0) return '—';
    const mb = bytes / (1024 * 1024);
    if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
    return `${Math.round(mb)} MB`;
  }

  function pushToast(title: string, body: string, kind: 'info' | 'ok' | 'err' | 'warn' = 'info') {
    const id = nextToastId++;
    toasts = [...toasts.slice(-3), { id, title, body, kind }];
    setTimeout(() => {
      toasts = toasts.filter((t) => t.id !== id);
    }, 5200);
  }

  async function playConfiguredSound(eventKind?: string) {
    if (!settings || !settings.sound_enabled) return;
    const rawVol = typeof settings.sound_volume_percent === 'number' ? settings.sound_volume_percent : 70;
    const vol = Math.max(0, Math.min(100, Math.round(rawVol)));
    if (vol === 0) return;
    try {
      const playedNatively = await api.playNotificationSound(
        settings.sound_choice,
        settings.sound_choice === 'custom' ? settings.custom_sound_path : null,
        vol,
      );
      if (!playedNatively) {
        const uri = await api.getSoundDataUri(
          settings.sound_choice,
          settings.sound_choice === 'custom' ? settings.custom_sound_path : null,
        );
        const audio = new Audio(uri);
        audio.volume = vol / 100;
        await audio.play();
      }
    } catch (err) {
      console.warn('Notification sound playback failed:', eventKind, err);
    }
  }

  async function emitOsNotification(title: string, body: string): Promise<boolean> {
    try {
      let granted = await isPermissionGranted();
      if (!granted) {
        const perm = await requestPermission();
        granted = perm === 'granted';
      }
      if (!granted) {
        pushToast('Notifications blocked', 'Allow notifications for Intense Media Downloader in Windows Settings.', 'warn');
        return false;
      }
      sendNotification({ title, body });
      return true;
    } catch (err) {
      console.warn('OS notification failed:', err);
      pushToast('Notification error', String(err), 'warn');
      return false;
    }
  }

  async function sendTestNotification() {
    const ok = await emitOsNotification(
      'Intense Media Downloader',
      'Notifications and sound alerts are working properly.',
    );
    await playConfiguredSound('attention');
    if (ok) {
      pushToast('Test sent', 'Check Windows Notification Center and audio output.', 'ok');
    }
  }

  async function dispatchNotification(ev: NotifyEventPayload & { sound_played_natively?: boolean }) {
    if (!settings) return;
    const channel: NotificationChannel =
      ev.kind === 'individual'
        ? settings.notify_individual
        : ev.kind === 'playlist'
          ? settings.notify_playlist
          : ev.kind === 'queue_complete'
            ? settings.notify_queue_complete
            : ev.kind === 'failure'
              ? settings.notify_failure
              : ev.kind === 'attention'
                ? settings.notify_attention
                : ev.kind === 'social_batch'
                  ? settings.notify_social_batch
                  : ev.kind === 'universal'
                    ? settings.notify_universal
                    : ev.kind === 'conversion'
                      ? settings.notify_conversion
                      : ev.kind === 'app_update'
                        ? settings.notify_app_update
                        : ev.kind === 'tool_update'
                          ? settings.notify_tool_update
                          : ev.kind === 'device_connect'
                            ? settings.notify_device_connect
                            : settings.notify_batch;
    if (channel === 'none') return;

    const inForeground = windowFocused && !windowMinimized;
    const wantsNotif = channel === 'notification' || channel === 'both';
    const wantsSound = (channel === 'sound' || channel === 'both') && settings.sound_enabled;

    if (wantsNotif) {
      const toastKind = ev.kind === 'failure' ? 'err' : ev.kind === 'attention' ? 'warn' : ev.kind === 'app_update' || ev.kind === 'tool_update' || ev.kind === 'device_connect' ? 'info' : 'ok';
      if (inForeground) {
        pushToast(ev.title, ev.body, toastKind);
      } else {
        await emitOsNotification(ev.title, ev.body);
      }
    }
    if (wantsSound && !ev.sound_played_natively) {
      await playConfiguredSound(ev.kind);
    }
  }

  async function refreshAll() {
    const [actList, sesList, recJobs, directList, uniList, socJobs, socBatches, bulkList] =
      await Promise.all([
        api.activityList(300),
        api.listSessions(100),
        api.listRecentJobs(200),
        api.directListDownloads(100),
        api.universalListJobs(150),
        api.socialListJobs(150),
        api.socialListBatches(60),
        api.bulkListImports(60),
      ]);
    activities = actList;
    sessions = sesList;
    jobs = recJobs;
    directDownloads = directList;
    universalJobs = uniList;
    socialJobs = socJobs;
    socialBatches = socBatches;
    bulkImports = bulkList;
  }

  function upsertActivity(updated: ActivityJob) {
    const idx = activities.findIndex((a) => a.id === updated.id);
    if (idx >= 0) {
      const copy = activities.slice();
      copy[idx] = updated;
      activities = copy;
    } else {
      activities = [updated, ...activities];
    }
  }

  function upsertJob(updated: TrackJob) {
    const idx = jobs.findIndex((j) => j.job_id === updated.job_id);
    if (idx >= 0) jobs = jobs.map((j, i) => (i === idx ? updated : j));
    else jobs = [updated, ...jobs];
  }

  function upsertDirectJob(updated: DirectDownloadJob) {
    const idx = directDownloads.findIndex((d) => d.id === updated.id);
    if (idx >= 0) directDownloads = directDownloads.map((d, i) => (i === idx ? updated : d));
    else directDownloads = [updated, ...directDownloads];
  }

  function upsertUniversalJob(updated: UniversalJob) {
    const idx = universalJobs.findIndex((u) => u.id === updated.id);
    if (idx >= 0) universalJobs = universalJobs.map((u, i) => (i === idx ? updated : u));
    else universalJobs = [updated, ...universalJobs];
  }

  function upsertSocialJob(updated: SocialDownloadJob) {
    const idx = socialJobs.findIndex((s) => s.job_id === updated.job_id);
    if (idx >= 0) socialJobs = socialJobs.map((s, i) => (i === idx ? updated : s));
    else socialJobs = [updated, ...socialJobs];
  }

  function upsertSocialBatch(updated: SocialBatchRecord) {
    const idx = socialBatches.findIndex((b) => b.batch_id === updated.batch_id);
    if (idx >= 0) socialBatches = socialBatches.map((b, i) => (i === idx ? updated : b));
    else socialBatches = [updated, ...socialBatches];
  }

  // ── Guided Tutorial Flow ─────────────────────────────────────────────────
  async function persistTutorial(next: TutorialState) {
    tutorialState = next;
    try {
      tutorialState = await api.saveTutorialState(next);
    } catch {
      // Keep local state usable
    }
  }

  async function acceptWelcomeTour() {
    showWelcomeModal = false;
    await persistTutorial({
      ...tutorialState,
      first_run_completed: true,
      initial_tutorial_choice: 'started',
      last_tutorial_version: appInfo?.version ?? '7.1.0',
    });
    startFullTour();
  }

  async function skipWelcomeTour() {
    showWelcomeModal = false;
    await persistTutorial({
      ...tutorialState,
      first_run_completed: true,
      initial_tutorial_choice: 'skipped',
      last_tutorial_version: appInfo?.version ?? '7.1.0',
    });
    if (settings && !settings.resource_profile_prompted_v710) {
      resourceProfileIsUpgrade = false;
      api.getResourceProfileInfo().then((rec) => {
        resourceProfileRec = rec;
        showResourceProfileModal = true;
      }).catch(() => {});
    }
  }

  async function handleApplyResourceProfile(profile: ResourceProfileId) {
    showResourceProfileModal = false;
    try {
      const saved = await api.applyResourceProfile(profile, true);
      settings = saved;
      pushToast('Resource profile applied', `Active profile: ${profile.replace(/_/g, ' ')}. Editable anytime in Settings.`, 'ok');
    } catch (e) {
      pushToast('Profile update failed', String(e), 'err');
    }
  }

  async function handleSkipResourceProfile() {
    showResourceProfileModal = false;
    if (!settings) return;
    try {
      await saveSettings({ ...settings, resource_profile_prompted_v710: true });
    } catch {
      // Keep UI dismissed
    }
  }

  function applyTutorialStepNavigation(step: TutorialStep | undefined) {
    if (!step) return;
    if (activePage !== step.page) activePage = step.page;
    if (step.page === 'settings' && step.settingsSection) {
      settingsInitialSection = step.settingsSection;
    }
  }

  function startFullTour() {
    const first = FULL_TOUR_STEPS[0];
    applyTutorialStepNavigation(first);
    activeTutorial = {
      kind: 'full',
      label: 'Application Tour',
      steps: FULL_TOUR_STEPS,
      index: 0,
    };
  }

  function startPageTutorial(page: AppPage) {
    const pt = getPageTutorial(page);
    if (!pt || pt.steps.length === 0) return;
    if (activePage !== page) activePage = page;
    if (pt.steps[0].settingsSection) {
      settingsInitialSection = pt.steps[0].settingsSection;
    }
    activeTutorial = {
      kind: 'page',
      label: `${pt.label} Tutorial`,
      page,
      steps: pt.steps,
      index: 0,
    };
  }

  async function finishActiveTutorial() {
    const tut = activeTutorial;
    activeTutorial = null;
    if (!tut) return;
    if (tut.kind === 'full') {
      await persistTutorial({
        ...tutorialState,
        first_run_completed: true,
        full_tutorial_completed: true,
        last_tutorial_version: appInfo?.version ?? '7.1.0',
      });
      pushToast('Tour complete', 'You can replay the tour or any page tutorial from Settings → Tutorials & Help.', 'ok');
    } else if (tut.page) {
      const done = Array.from(new Set([...tutorialState.completed_tutorials, tut.page]));
      await persistTutorial({
        ...tutorialState,
        completed_tutorials: done,
        last_tutorial_version: appInfo?.version ?? '7.1.0',
      });
    }
  }

  function advanceTutorial() {
    if (!activeTutorial) return;
    if (activeTutorial.index + 1 >= activeTutorial.steps.length) {
      void finishActiveTutorial();
      return;
    }
    const nextIdx = activeTutorial.index + 1;
    applyTutorialStepNavigation(activeTutorial.steps[nextIdx]);
    activeTutorial = { ...activeTutorial, index: nextIdx };
  }

  function retreatTutorial() {
    if (!activeTutorial || activeTutorial.index <= 0) return;
    const prevIdx = activeTutorial.index - 1;
    applyTutorialStepNavigation(activeTutorial.steps[prevIdx]);
    activeTutorial = { ...activeTutorial, index: prevIdx };
  }

  function closeTutorial() {
    activeTutorial = null;
  }

  async function resetTutorials(resetFirstRun: boolean) {
    try {
      tutorialState = await api.resetTutorialState(resetFirstRun);
    } catch {
      // Ignore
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
    applyTheme(saved.theme, saved.accent, saved);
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
      await saveSettings({ ...settings, clipboard_watch_enabled: false });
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

  async function handleApproveExactSource(jobId: string) {
    await api.approveExactSourceAudio(jobId);
    statusText = 'Switched job to exact original URL download (no matching)';
    await refreshAll();
  }

  function handleReviewActivity(item: ActivityJob) {
    if (item.source === 'music_video') {
      const found = jobs.find((j) => j.job_id === item.source_job_id);
      if (found) {
        reviewJob = found;
        return;
      }
      api.listRecentJobs(500).then((all) => {
        jobs = all;
        const tj = all.find((j) => j.job_id === item.source_job_id);
        if (tj) reviewJob = tj;
      }).catch(() => {});
    } else if (item.source === 'social') {
      pushToast(
        'Authorization required',
        'Review private post session settings in Settings → Social Media, or retry the public link in Social Media.',
        'warn',
      );
      openSettingsSection('social');
    }
  }

  function openSession(ses: SessionManifest) {
    for (const j of ses.jobs) {
      upsertJob(j);
    }
    downloadsInitialTab = 'all';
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
      // Non-fatal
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
      incomingMusicVideoInput = url;
      activePage = 'music_video';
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
        incomingMusicVideoInput = text.trim();
        activePage = 'music_video';
      }
    }
  }

  // Unified real-time derived state across EVERY subsystem
  let failedActivities = $derived(
    activities.filter((a) =>
      a.status === 'failed' || a.status === 'awaiting_review' || a.status === 'awaiting_authorization',
    ),
  );
  let unifiedTitleState = $derived.by(() =>
    resolveUnifiedWindowTitle(activities, windowFocused && !windowMinimized),
  );
  let activeCount = $derived(unifiedTitleState.activeCount);
  let attentionCount = $derived(unifiedTitleState.attentionCount);
  let activeUniversalCount = $derived(
    activities.filter(
      (a) =>
        a.source === 'universal' &&
        ['downloading', 'converting', 'resolving', 'verifying'].includes(a.status),
    ).length,
  );
  let activeConverterCount = $derived(
    activities.filter(
      (a) =>
        a.source === 'conversion' &&
        ['downloading', 'converting', 'resolving', 'verifying'].includes(a.status),
    ).length,
  );
  let activeSocialCount = $derived(
    activities.filter(
      (a) =>
        a.source === 'social' &&
        ['downloading', 'converting', 'resolving', 'verifying'].includes(a.status),
    ).length,
  );
  let clipboardMonitoringActive = $derived(
    !!(settings?.clipboard_watch_enabled && settings?.clipboard_consent_granted),
  );

  let showDepSetupPanel = $derived(
    tutorialState.first_run_completed &&
      !tutorialState.dep_setup_completed &&
      !tutorialState.dep_setup_skipped &&
      depReport !== null &&
      depReport.dependencies.some((d) => !d.working || d.outdated),
  );

  let showGlobalDepBanner = $derived(
    !showDepSetupPanel &&
      (settings?.dep_auto_prompt_missing ?? true) &&
      depReport !== null &&
      depReport.dependencies.some((d) => !d.working || d.outdated || d.update_available),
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

  $effect(() => {
    const nextTitle = unifiedTitleState.title;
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
        if (settings?.clipboard_watch_enabled && settings?.clipboard_consent_granted) {
          checkClipboardIfOptedIn();
        }
      }
    };

    window.addEventListener('focus', handleFocusChange);
    window.addEventListener('blur', () => (windowFocused = false));

    (async () => {
      const [s, info, cachedDeps, upd, tutState, dc] = await Promise.all([
        api.getSettings(),
        api.getAppInfo(),
        api.getCachedDependencies(),
        api.getAppUpdateStatus().catch(() => null),
        api.getTutorialState().catch(() => ({
          first_run_completed: true,
          initial_tutorial_choice: null,
          full_tutorial_completed: false,
          completed_tutorials: [],
          last_tutorial_version: null,
        })),
        api.dcGetStatus().catch(() => null),
      ]);
      settings = s;
      appInfo = info;
      depReport = cachedDeps;
      updateStatus = upd;
      tutorialState = tutState;
      dcStatus = dc;
      applyTheme(s.theme, s.accent, s);
      if (info.incomplete_queue_count > 0) {
        showRecoveryBanner = true;
      }
      if (info.migration_report?.migrated) {
        statusText = `Migrated ${info.migration_report.sessions_migrated} previous session(s) and ${info.migration_report.jobs_migrated} job(s).`;
      }
      await refreshAll();

      // Prompt once on first launch after initialization finishes, or once on v7.1.0 upgrade for Resource Profile.
      if (!tutState.first_run_completed) {
        showWelcomeModal = true;
      } else if (!s.resource_profile_prompted_v710) {
        resourceProfileIsUpgrade = true;
        api.getResourceProfileInfo().then((rec) => {
          resourceProfileRec = rec;
          showResourceProfileModal = true;
        }).catch(() => {});
      }

      if (s.check_app_updates_on_startup && info.distribution_channel !== 'microsoft_store') {
        api.checkAppUpdate().then((u) => (updateStatus = u)).catch(() => {});
      }

      unlisteners.push(await onActivityUpdated((a) => upsertActivity(a)));
      unlisteners.push(await onJobProgressBatch((batch) => applyProgressBatch(batch)));
      unlisteners.push(await onSystemMetrics((snap) => { systemMetrics = snap; }));
      unlisteners.push(await onDepInstallProgress((ev) => {
        depSetupProgress = { ...depSetupProgress, [ev.dep_id]: { phase: ev.phase, message: ev.message } };
        depSetupIndex = ev.index;
        depSetupTotal = ev.total;
      }));
      unlisteners.push(await onNavigateTo((page) => navigateTo(page)));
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
        await onDcStatusUpdated((st) => {
          dcStatus = st;
        }),
      );
      unlisteners.push(
        await onDcIncomingTransfer((rec) => {
          if (rec.status === 'awaiting_approval') {
            activeIncomingTransfer = rec;
          }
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
                if (activePage === 'converter' || activePage === 'universal') {
                  incomingConverterPaths = paths;
                  activePage = 'converter';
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

<a class="skip-link" href="#main-content">Skip to main content</a>
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="app-shell"
  ondragover={(e) => { e.preventDefault(); isDragOver = true; }}
  ondragleave={(e) => { if (e.currentTarget === e.target) isDragOver = false; }}
  ondrop={handleWindowDrop}
>
  <aside class="sidebar" aria-label="Application navigation">
    <div class="brand">
      <img src={imdIcon} alt="" />
      <div style="min-width: 0;">
        <div class="brand-name">Intense Media<br />Downloader</div>
        <div class="brand-sub">Intense Softwares</div>
      </div>
    </div>

    <nav class="nav-list" aria-label="Main navigation">
      <div class="nav-section-label">Sources</div>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'music_video'}
        aria-current={activePage === 'music_video' ? 'page' : undefined}
        data-tour="nav-music_video"
        title="Download music and videos from Spotify, YouTube and YouTube Music"
        onclick={() => navigateTo('music_video')}
      >
        <Icon name="music_video" /> <span>Music &amp; Video</span>
      </button>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'bulk'}
        aria-current={activePage === 'bulk' ? 'page' : undefined}
        data-tour="nav-bulk"
        title="Import Telegram exports, pasted paragraphs, and mixed link lists"
        onclick={() => navigateTo('bulk')}
      >
        <Icon name="upload" /> <span>Bulk Import</span>
      </button>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'social'}
        aria-current={activePage === 'social' ? 'page' : undefined}
        data-tour="nav-social"
        title="Download public Instagram, Threads, and Facebook posts and carousels"
        onclick={() => navigateTo('social')}
      >
        <Icon name="social" /> <span>Social Media</span>
        {#if activeSocialCount > 0}
          <span class="nav-badge" aria-label="{activeSocialCount} active">{activeSocialCount}</span>
        {/if}
      </button>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'universal'}
        aria-current={activePage === 'universal' ? 'page' : undefined}
        data-tour="nav-universal"
        title="Inspect URLs/webpages, download files, and optionally convert on download"
        onclick={() => navigateTo('universal')}
      >
        <Icon name="globe" /> <span>Universal Downloader</span>
        {#if activeUniversalCount > 0}
          <span class="nav-badge" aria-label="{activeUniversalCount} active">{activeUniversalCount}</span>
        {/if}
      </button>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'converter'}
        aria-current={activePage === 'converter' ? 'page' : undefined}
        data-tour="nav-converter"
        title="Batch-convert local images, video, audio, documents, and archives privately"
        onclick={() => navigateTo('converter')}
      >
        <Icon name="swap" /> <span>Converter</span>
        {#if activeConverterCount > 0}
          <span class="nav-badge" aria-label="{activeConverterCount} active">{activeConverterCount}</span>
        {/if}
      </button>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'm3u8'}
        aria-current={activePage === 'm3u8' ? 'page' : undefined}
        data-tour="nav-m3u8"
        title="Direct HTTP downloads and HLS (.m3u8) playlists"
        onclick={() => navigateTo('m3u8')}
      >
        <Icon name="link" /> <span>M3U8 &amp; Direct</span>
      </button>

      <div class="nav-section-label">Activity</div>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'downloads'}
        aria-current={activePage === 'downloads' ? 'page' : undefined}
        data-tour="nav-downloads"
        title="Unified Downloads activity (Active, Completed, and All)"
        onclick={() => { downloadsInitialTab = 'active'; navigateTo('downloads'); }}
      >
        <Icon name="download" /> <span>Downloads</span>
        {#if activeCount > 0}
          <span class="nav-badge" aria-label="{activeCount} active">{activeCount}</span>
        {/if}
      </button>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'failed'}
        aria-current={activePage === 'failed' ? 'page' : undefined}
        data-tour="nav-failed"
        title="Failures and items awaiting review across all providers"
        onclick={() => navigateTo('failed')}
      >
        <Icon name="alert" /> <span>Failed</span>
        {#if attentionCount > 0}
          <span class="nav-badge warn" aria-label="{attentionCount} need attention">{attentionCount}</span>
        {/if}
      </button>

      <div class="nav-section-label">Library</div>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'library'}
        aria-current={activePage === 'library' ? 'page' : undefined}
        data-tour="nav-library"
        title="Scan local music folders, edit tags, artwork, and detect duplicates"
        onclick={() => navigateTo('library')}
      >
        <Icon name="library" /> <span>Music Library</span>
      </button>

      <div class="nav-section-label">Application</div>
      <button
        type="button"
        class="nav-item"
        class:active={activePage === 'settings'}
        aria-current={activePage === 'settings' ? 'page' : undefined}
        data-tour="nav-settings"
        title="Configure preferences, dependencies, appearance, privacy, and tutorials"
        onclick={() => openSettingsSection('general')}
      >
        <Icon name="settings" /> <span>Settings</span>
      </button>
    </nav>

    <div class="sidebar-footer">
      {#if updateAvailableNotDismissed && appInfo?.distribution_channel !== 'microsoft_store'}
        <button type="button" class="dep-summary-btn" style="color: var(--accent);" onclick={() => openSettingsSection('dependencies')}>
          <Icon name="arrow-up" size={14} />
          <span>Update v{updateStatus?.available_version}</span>
        </button>
      {/if}
      <button type="button" class="dep-summary-btn" title={depReport?.summary || 'Checking media tools…'} onclick={() => openSettingsSection('dependencies')}>
        <span class="dot {depDotClass}" aria-hidden="true"></span>
        <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
          {depSidebarLabel}
        </span>
      </button>
      <div class="muted" style="font-size: 11px; padding: 0 8px;">v{appInfo?.version || '7.1.0'}</div>
    </div>
  </aside>

  <main id="main-content" class="main-col" tabindex="-1">
    {#if showRecoveryBanner && appInfo}
      <div class="context-banner" role="region" aria-label="Interrupted downloads recovery" aria-live="polite">
        <span>Found <strong>{appInfo.incomplete_queue_count}</strong> interrupted download(s) from a previous session.</span>
        <div class="row">
          <button type="button" class="btn btn-primary btn-sm" onclick={handleResumeInterrupted}>Resume</button>
          <button type="button" class="btn btn-ghost btn-sm" onclick={() => (showRecoveryBanner = false)}>Dismiss</button>
        </div>
      </div>
    {/if}

    {#if clipboardOfferUrl}
      <div class="context-banner" role="region" aria-label="Clipboard link detected" aria-live="polite">
        <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
          <Icon name="paste" size={13} /> Detected supported link in clipboard: <span class="mono">{clipboardOfferUrl}</span>
        </span>
        <div class="row">
          <button class="btn btn-primary btn-sm" onclick={applyClipboardOffer}>Paste</button>
          <button class="btn btn-ghost btn-sm" onclick={() => (clipboardOfferUrl = '')}>Dismiss</button>
        </div>
      </div>
    {/if}

    {#if showDepSetupPanel}
      <DependencySetupPanel
        {depReport}
        installing={depSetupInstalling}
        progressByTool={depSetupProgress}
        overallIndex={depSetupIndex}
        overallTotal={depSetupTotal}
        onInstallAll={installRecommendedDepsInPlace}
        onCancel={async () => { await api.cancelDependencyInstall(); }}
        onSkip={skipDepSetup}
        onRetryTool={installSingleDepInPlace}
      />
    {:else if showGlobalDepBanner && (activePage === 'music_video' || activePage === 'social' || activePage === 'm3u8' || activePage === 'universal' || activePage === 'converter' || activePage === 'downloads')}
      <DependencyBanner
        {depReport}
        busyToolId={depSetupBusyTool ?? (depSetupInstalling ? 'all' : null)}
        errorMessage={depSetupError}
        onUpdateTool={installSingleDepInPlace}
        onUpdateAll={installRecommendedDepsInPlace}
      />
    {/if}

    {#if settings}
      {#if activePage === 'music_video'}
        <MusicVideoView
          {settings}
          recentJobs={jobs}
          incomingInput={incomingMusicVideoInput}
          onClearIncoming={() => (incomingMusicVideoInput = '')}
          onSettingsChange={saveSettings}
          onQueued={async () => { await refreshAll(); }}
          onNavigateDownloads={() => (activePage = 'downloads')}
          onStartTutorial={() => startPageTutorial('music_video')}
          onSendToDevice={openSendToDevice}
        />
      {:else if activePage === 'bulk'}
        <BulkImportView
          {settings}
          incomingFilePath={incomingBulkFilePath}
          onClearIncomingFile={() => (incomingBulkFilePath = '')}
          onSettingsChange={saveSettings}
          onQueued={async () => { await refreshAll(); }}
          onNavigateDownloads={() => (activePage = 'downloads')}
          onStartTutorial={() => startPageTutorial('bulk')}
          onSendToDevice={openSendToDevice}
        />
      {:else if activePage === 'social'}
        <SocialView
          {settings}
          jobs={socialJobs}
          batches={socialBatches}
          onRefresh={refreshAll}
          onOpenSettings={openSettingsSection}
          onSettingsChange={saveSettings}
          onNavigateDownloads={() => (activePage = 'downloads')}
          onStartTutorial={() => startPageTutorial('social')}
          onSendToDevice={openSendToDevice}
        />
      {:else if activePage === 'downloads'}
        <DownloadsView
          {activities}
          {sessions}
          {socialBatches}
          {bulkImports}
          initialTab={downloadsInitialTab}
          onOpenSession={openSession}
          onReviewActivity={handleReviewActivity}
          onRefresh={refreshAll}
          onStartTutorial={() => startPageTutorial('downloads')}
        />
      {:else if activePage === 'universal'}
        <UniversalView
          {settings}
          jobs={universalJobs}
          incomingUrl={incomingUniversalUrl}
          onClearIncoming={() => (incomingUniversalUrl = '')}
          onSendToMusicVideo={(url) => {
            incomingMusicVideoInput = url;
            activePage = 'music_video';
          }}
          onOpenConverter={() => (activePage = 'converter')}
          onNavigateDownloads={() => (activePage = 'downloads')}
          onRefresh={refreshAll}
          onStartTutorial={() => startPageTutorial('universal')}
          onSendToDevice={openSendToDevice}
        />
      {:else if activePage === 'converter'}
        <ConverterView
          {settings}
          jobs={universalJobs}
          incomingPaths={incomingConverterPaths}
          onClearIncomingPaths={() => (incomingConverterPaths = [])}
          onNavigateDownloads={() => (activePage = 'downloads')}
          onRefresh={refreshAll}
          onStartTutorial={() => startPageTutorial('converter')}
        />
      {:else if activePage === 'm3u8'}
        <M3u8View
          defaultDir={settings.output_dir}
          downloads={directDownloads}
          incomingUrl={incomingM3u8Url}
          onClearIncoming={() => (incomingM3u8Url = '')}
          onNavigateDownloads={() => (activePage = 'downloads')}
          onRefresh={refreshAll}
          onStartTutorial={() => startPageTutorial('m3u8')}
          onSendToDevice={openSendToDevice}
        />
      {:else if activePage === 'library'}
        <LibraryView
          defaultDir={settings.output_dir}
          onStartTutorial={() => startPageTutorial('library')}
        />
      {:else if activePage === 'failed'}
        <FailedView
          items={failedActivities}
          onReviewActivity={handleReviewActivity}
          onRefresh={refreshAll}
          onStartTutorial={() => startPageTutorial('failed')}
        />
      {:else if activePage === 'settings'}
        <SettingsView
          {settings}
          {appInfo}
          {depReport}
          {updateStatus}
          {tutorialState}
          {dcStatus}
          initialSection={settingsInitialSection}
          onSave={saveSettings}
          onCheckDeps={checkDeps}
          onDepReportUpdated={(rep) => {
            depReport = rep;
            statusText = rep.summary;
          }}
          onUpdateStatusChange={(st) => (updateStatus = st)}
          onDcStatusChange={(st) => (dcStatus = st)}
          onReviewTransfer={(tid) => {
            const found = dcStatus?.incoming_transfers.find((t) => t.transfer_id === tid) || null;
            if (found) activeIncomingTransfer = found;
          }}
          onTestNotification={sendTestNotification}
          onThemePreview={applyTheme}
          onRequestClipboardConsent={() => (showClipboardConsent = true)}
          onStartFullTour={startFullTour}
          onStartPageTutorial={startPageTutorial}
          onResetTutorials={resetTutorials}
        />
      {/if}
    {:else}
      <div class="page-body" style="justify-content: center; align-items: center;">
        <div class="muted">Loading Intense Media Downloader…</div>
      </div>
    {/if}

    <AppUpdateBanner
      status={updateStatus}
      distributionChannel={appInfo?.distribution_channel || 'github'}
      dismissedVersion={settings?.dismissed_update_version ?? null}
      onInstall={installAppUpdateInPlace}
      onCancel={async () => { updateStatus = await api.cancelAppUpdate(); }}
      onDismiss={async (ver) => {
        if (!settings) return;
        await saveSettings({ ...settings, dismissed_update_version: ver });
      }}
      onRetry={installAppUpdateInPlace}
    />

    <footer class="status-bar" aria-label="Application status">
      <span aria-live="polite" style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{statusText}</span>
      <div class="row" style="gap: 10px;">
        {#if (settings?.show_footer_metrics ?? true) && systemMetrics}
          <button
            type="button"
            class="footer-metrics-btn"
            aria-label="App resource usage — click for metrics details"
            aria-expanded={showMetricsPopover}
            onclick={() => (showMetricsPopover = !showMetricsPopover)}
            title={systemMetrics.measurement_scope || 'App downloads (all active transfers) · App process tree CPU/RAM'}
          >
            {#if settings?.show_footer_speed ?? true}
              <span>↓ {formatCompactBps(systemMetrics.download_bytes_per_sec)}{#if systemMetrics.upload_bytes_per_sec > 0} ↑ {formatCompactBps(systemMetrics.upload_bytes_per_sec)}{/if}</span>
            {/if}
            {#if settings?.show_footer_ram ?? true}
              <span class="footer-metrics-sep hide-narrow">·</span>
              <span class="hide-narrow" title={systemMetrics.ram_status || ''}>RAM {systemMetrics.supported ? formatCompactRam(systemMetrics.total_ram_bytes) : '—'}</span>
            {/if}
            {#if settings?.show_footer_cpu ?? true}
              <span class="footer-metrics-sep hide-narrow">·</span>
              <span class="hide-narrow" title={systemMetrics.cpu_status || ''}>CPU {systemMetrics.supported && systemMetrics.cpu_percent !== null ? `${systemMetrics.cpu_percent.toFixed(1)}%` : '—'}</span>
            {/if}
          </button>
        {/if}
        {#if dcStatus?.running}
          <button
            class="btn btn-ghost btn-sm"
            style="padding: 1px 6px; font-size: 11px; color: var(--ok);"
            onclick={() => openSettingsSection('device_connect')}
            title="Device Connect is active on local Wi-Fi — click to manage"
          >
            <Icon name="wifi" size={11} /> Device Connect ON
          </button>
        {/if}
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
          <button type="button" class="btn btn-ghost btn-sm" style="padding: 2px 4px;" aria-label="Dismiss notification" onclick={() => (toasts = toasts.filter((x) => x.id !== t.id))}>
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

{#if showWelcomeModal}
  <WelcomeTutorialModal onStart={acceptWelcomeTour} onSkip={skipWelcomeTour} />
{/if}

{#if showResourceProfileModal}
  <ResourceProfileModal
    recommendation={resourceProfileRec}
    isUpgrade={resourceProfileIsUpgrade}
    onApply={handleApplyResourceProfile}
    onSkip={handleSkipResourceProfile}
  />
{/if}

{#if activeTutorial}
  <TutorialOverlay
    label={activeTutorial.label}
    steps={activeTutorial.steps}
    stepIndex={activeTutorial.index}
    onNext={advanceTutorial}
    onBack={retreatTutorial}
    onSkip={closeTutorial}
    onExit={closeTutorial}
  />
{/if}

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

{#if showMetricsPopover && systemMetrics}
  <div class="metrics-popover" role="dialog" aria-label="Metrics details">
    <div class="row" style="justify-content: space-between; margin-bottom: 8px;">
      <strong style="font-size: 12.5px;">App Metrics Details</strong>
      <button type="button" class="btn btn-ghost btn-sm" aria-label="Close metrics details" onclick={() => (showMetricsPopover = false)}>
        <Icon name="x" size={12} />
      </button>
    </div>
    <div style="display: grid; grid-template-columns: auto 1fr; gap: 4px 12px; font-size: 11.5px;">
      <span class="muted">CPU (whole app):</span>
      <span class="mono">{systemMetrics.supported && systemMetrics.cpu_percent !== null ? `${systemMetrics.cpu_percent.toFixed(1)}%` : '—'}</span>
      <span class="muted">CPU status:</span>
      <span>{systemMetrics.cpu_status || (systemMetrics.supported ? 'OK' : 'Unavailable')}</span>
      <span class="muted">RAM (working set):</span>
      <span class="mono">{systemMetrics.supported ? `${formatCompactRam(systemMetrics.total_ram_bytes)} (main ${formatCompactRam(systemMetrics.main_ram_bytes)} + child ${formatCompactRam(systemMetrics.webview_ram_bytes)})` : '—'}</span>
      <span class="muted">RAM (private):</span>
      <span class="mono">{systemMetrics.supported && (systemMetrics.total_private_bytes ?? 0) > 0 ? formatCompactRam(systemMetrics.total_private_bytes ?? 0) : '—'}</span>
      <span class="muted">Processes sampled:</span>
      <span class="mono">{systemMetrics.process_count}</span>
      <span class="muted">App downloads RX:</span>
      <span class="mono">{formatCompactBps(systemMetrics.download_bytes_per_sec)}</span>
      <span class="muted">App uploads TX:</span>
      <span class="mono">{formatCompactBps(systemMetrics.upload_bytes_per_sec)}</span>
      <span class="muted">Active transfers:</span>
      <span class="mono">{systemMetrics.active_transfer_count ?? 0}</span>
      <span class="muted">Sampled at:</span>
      <span class="mono">{systemMetrics.sampled_at_ms > 0 ? new Date(systemMetrics.sampled_at_ms).toLocaleTimeString() : '—'}</span>
    </div>
    <div class="muted" style="font-size: 10.5px; margin-top: 8px; border-top: 1px solid var(--border); padding-top: 6px;">
      Scope: {systemMetrics.measurement_scope || 'App downloads across all IMD subsystems (not whole-machine ISP traffic). Independent of selected job.'}
    </div>
  </div>
{/if}

{#if reviewJob && settings}
  <CandidateReviewModal
    job={reviewJob}
    autoThreshold={settings.match_auto_threshold}
    allowAutoApprove={settings.authorization_mode !== 'authorized_only'}
    onClose={() => (reviewJob = null)}
    onApprove={handleApproveCandidate}
    onApproveExactSource={handleApproveExactSource}
  />
{/if}

<SendToDeviceModal
  open={sendModalOpen}
  items={sendModalItems}
  sourceLabel={sendModalSource}
  {dcStatus}
  onClose={() => (sendModalOpen = false)}
  onSend={handleSendQueueToDevice}
  onOpenSettings={() => openSettingsSection('device_connect')}
/>

<DeviceConnectModals
  pairingRequest={dcStatus?.pending_pairings.find((p) => p.direction === 'incoming' && p.status === 'awaiting_confirmation') ?? null}
  incomingTransfer={activeIncomingTransfer}
  onRespondPairing={handleRespondPairing}
  onAcceptTransfer={handleAcceptTransfer}
  onRejectTransfer={handleRejectTransfer}
  onDismissTransfer={() => (activeIncomingTransfer = null)}
/>
