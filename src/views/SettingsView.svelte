<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import UpdaterPanel from '../components/UpdaterPanel.svelte';
  import DeviceConnectSettingsPanel from '../components/DeviceConnectSettingsPanel.svelte';
  import InstagramCookieTutorial from '../components/InstagramCookieTutorial.svelte';
  import BrowserCookieImportModal from '../components/BrowserCookieImportModal.svelte';
  import XSignInModal from '../components/XSignInModal.svelte';
  import imdIcon from '../assets/imd-icon.svg';
  import { api } from '../lib/api';
  import { autoLabelSettingRows } from '../lib/a11y';
  import {
    clearRemovedCookieProfile,
  } from '../lib/cookieProfile';
  import { areSettingsEqual } from '../lib/settingsDirty';
  import { formatBytes } from '../lib/format';
  import { searchSettings, type SettingsSearchEntry } from '../lib/settingsIndex';
  import { PAGE_TUTORIALS } from '../lib/tutorials';
  import type {
    AppInfo,
    AppPage,
    AppSettings,
    AppUpdateStatus,
    CookieProfile,
    DependencyReport,
    DeviceConnectStatus,
    HardwareProfileRecommendation,
    LogEvent,
    NotificationChannel,
    OptionalEngineStatus,
    ResourceProfileId,
    SocialSessionVerificationResult,
    TutorialState,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    appInfo: AppInfo | null;
    depReport: DependencyReport | null;
    updateStatus: AppUpdateStatus | null;
    tutorialState: TutorialState;
    dcStatus: DeviceConnectStatus | null;
    onSave: (next: AppSettings) => Promise<void>;
    onCheckDeps: (force: boolean) => Promise<void>;
    onDepReportUpdated?: (rep: DependencyReport) => void;
    onUpdateStatusChange: (next: AppUpdateStatus) => void;
    onDcStatusChange: (next: DeviceConnectStatus) => void;
    onReviewTransfer: (transferId: string) => void;
    onTestNotification: () => Promise<void>;
    onThemePreview: (theme: string, accent: string) => void;
    onRequestClipboardConsent?: () => void;
    onStartFullTour: () => void;
    onStartPageTutorial: (page: AppPage) => void;
    onResetTutorials: (resetFirstRun: boolean) => Promise<void>;
    initialSection?: string;
  }

  let {
    settings,
    appInfo,
    depReport,
    updateStatus,
    tutorialState,
    dcStatus,
    onSave,
    onCheckDeps,
    onDepReportUpdated,
    onUpdateStatusChange,
    onDcStatusChange,
    onReviewTransfer,
    onTestNotification,
    onThemePreview,
    onRequestClipboardConsent,
    onStartFullTour,
    onStartPageTutorial,
    onResetTutorials,
    initialSection = 'general',
  }: Props = $props();

  const sections = [
    { id: 'general', label: 'General' },
    { id: 'audio', label: 'Audio' },
    { id: 'video', label: 'Video' },
    { id: 'folders', label: 'Folder Organization' },
    { id: 'downloads', label: 'Downloads' },
    { id: 'metadata', label: 'Metadata & Artwork' },
    { id: 'youtube', label: 'YouTube & Cookies' },
    { id: 'spotify', label: 'Spotify' },
    { id: 'social', label: 'Social Media' },
    { id: 'device_connect', label: 'Device Connect' },
    { id: 'notifications', label: 'Notifications & Sounds' },
    { id: 'dependencies', label: 'Updates & Dependencies' },
    { id: 'appearance', label: 'Appearance' },
    { id: 'tutorials', label: 'Tutorials & Help' },
    { id: 'advanced', label: 'Advanced & Logs' },
    { id: 'about', label: 'About & Privacy' },
  ];

  const themeSwatches = [
    {
      id: 'intense',
      name: 'Intense Indigo',
      desc: 'Crisp indigo-cobalt brand palette',
      dark: ['#13161c', '#1c2129', '#5d78ff'],
      light: ['#f2f4f8', '#ffffff', '#3159cf'],
    },
    {
      id: 'slate',
      name: 'Neutral Slate',
      desc: 'Restrained cool architectural gray',
      dark: ['#14171a', '#1e2328', '#6c829d'],
      light: ['#f3f4f6', '#ffffff', '#44586e'],
    },
    {
      id: 'emerald',
      name: 'Emerald',
      desc: 'Balanced botanical green accent',
      dark: ['#111716', '#1a2320', '#22a868'],
      light: ['#f1f6f4', '#ffffff', '#147a49'],
    },
  ];

  let activeSection = $state('general');
  let draft = $state<AppSettings>(JSON.parse(JSON.stringify($state.snapshot(settings))));
  let persistedSnapshot = $state<AppSettings>(JSON.parse(JSON.stringify($state.snapshot(settings))));
  let resourceProfileRec = $state<HardwareProfileRecommendation | null>(null);
  let saving = $state(false);
  let saveState = $state<'idle' | 'saved' | 'error'>('idle');
  let feedback = $state('');
  let feedbackKind = $state<'info' | 'ok' | 'err'>('info');
  let isDirty = $derived(!areSettingsEqual($state.snapshot(draft), $state.snapshot(persistedSnapshot)));
  let audioPreview = $state('');
  let videoPreview = $state('');
  let checkingDeps = $state(false);
  let installingDep = $state<string | null>(null);
  let retryingDep = $state(false);
  let depErrors = $state<Record<string, string>>({});
  let depMessages = $state<Record<string, string>>({});
  let optionalEngines = $state<OptionalEngineStatus[]>([]);
  let checkingOptional = $state(false);
  let cookies = $state<CookieProfile[]>([]);
  let editingCookieId = $state<string | null>(null);
  let editingCookieLabel = $state('');
  let showXSignInModal = $state(false);
  let browserCookieScopes = $state<import('../lib/types').SocialScope[]>(['instagram', 'facebook', 'threads', 'x']);
  const notifChannelOptions = [
    { value: 'none', label: 'Off' },
    { value: 'notification', label: 'Notification' },
    { value: 'sound', label: 'Sound' },
    { value: 'both', label: 'Notification + Sound' },
  ];
  let socialCookieLabel = $state('');
  let verifyPostUrl = $state('');
  let verifyingSession = $state(false);
  let verifyResult = $state<SocialSessionVerificationResult | null>(null);
  let showBrowserCookieModal = $state(false);
  let logs = $state<LogEvent[]>([]);
  let logFilter = $state('');
  let cacheSize = $state(0);

  // Settings Search
  let settingsQuery = $state('');
  let settingsSearchMatches = $state<SettingsSearchEntry[]>([]);
  let settingsSearchIdx = $state(0);
  let settingsSearchTimer: ReturnType<typeof setTimeout> | null = null;

  function onSettingsQueryInput() {
    if (settingsSearchTimer) clearTimeout(settingsSearchTimer);
    settingsSearchTimer = setTimeout(() => {
      settingsSearchMatches = searchSettings(settingsQuery);
      settingsSearchIdx = 0;
    }, 100);
  }

  function jumpToSearchResult(entry: SettingsSearchEntry) {
    activeSection = entry.section;
    settingsQuery = '';
    settingsSearchMatches = [];
    setTimeout(() => {
      const container = document.querySelector('.settings-content');
      if (!container) return;
      const rows = Array.from(container.querySelectorAll('.setting-row'));
      const needle = entry.title.toLowerCase().split(' ')[0];
      const match = rows.find((r) => (r.textContent || '').toLowerCase().includes(needle)) ?? rows[0];
      if (match) {
        match.scrollIntoView({ behavior: 'smooth', block: 'center' });
        match.classList.add('setting-row-highlight');
        setTimeout(() => match.classList.remove('setting-row-highlight'), 2200);
      }
    }, 60);
  }

  function handleSearchKeyDown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      settingsQuery = '';
      settingsSearchMatches = [];
      return;
    }
    if (settingsSearchMatches.length === 0) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      settingsSearchIdx = Math.min(settingsSearchMatches.length - 1, settingsSearchIdx + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      settingsSearchIdx = Math.max(0, settingsSearchIdx - 1);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const pick = settingsSearchMatches[settingsSearchIdx];
      if (pick) jumpToSearchResult(pick);
    }
  }

  $effect(() => {
    if (initialSection) activeSection = initialSection;
  });

  $effect(() => {
    const snap = JSON.parse(JSON.stringify($state.snapshot(settings))) as AppSettings;
    persistedSnapshot = snap;
    draft = JSON.parse(JSON.stringify(snap)) as AppSettings;
  });

  $effect(() => {
    if (activeSection === 'downloads' && !resourceProfileRec) {
      api.getResourceProfileInfo().then((r) => (resourceProfileRec = r)).catch(() => {});
    }
  });

  $effect(() => {
    api.previewFilename(draft.filename_template, draft.audio_format, 'audio').then((v) => (audioPreview = v)).catch(() => {});
  });
  $effect(() => {
    api.previewFilename(draft.video_filename_template, draft.video_container, 'video').then((v) => (videoPreview = v)).catch(() => {});
  });

  $effect(() => {
    if (activeSection === 'youtube' || activeSection === 'social') {
      api.listCookieProfiles().then((r) => (cookies = r)).catch(() => {});
    }
    if (activeSection === 'advanced') {
      refreshLogs();
      api.getAppInfo().then((i) => (cacheSize = i.cache_size_bytes)).catch(() => {});
    }
    if (activeSection === 'dependencies') {
      refreshOptionalEngines();
    }
  });

  async function refreshOptionalEngines(force = false) {
    checkingOptional = true;
    try {
      optionalEngines = await api.universalCheckOptionalEngines(force);
    } catch {
      // Non-fatal
    } finally {
      checkingOptional = false;
    }
  }

  function setNote(msg: string, kind: 'info' | 'ok' | 'err' = 'info') {
    feedback = msg;
    feedbackKind = kind;
  }

  async function save() {
    if (saving) return;
    saving = true;
    saveState = 'idle';
    feedback = '';
    try {
      const payload = JSON.parse(JSON.stringify($state.snapshot(draft))) as AppSettings;
      await onSave(payload);
      persistedSnapshot = JSON.parse(JSON.stringify(payload)) as AppSettings;
      saveState = 'saved';
      setNote('Settings saved and applied.', 'ok');
    } catch (e) {
      saveState = 'error';
      setNote(`Failed to save: ${e}`, 'err');
    } finally {
      saving = false;
    }
  }

  async function applyProfileInSettings(profile: ResourceProfileId) {
    saving = true;
    saveState = 'idle';
    feedback = '';
    try {
      const saved = await api.applyResourceProfile(profile, true);
      persistedSnapshot = JSON.parse(JSON.stringify(saved)) as AppSettings;
      draft = JSON.parse(JSON.stringify(saved)) as AppSettings;
      await onSave(saved);
      saveState = 'saved';
      setNote(`Applied resource profile: ${profile.replace(/_/g, ' ')}.`, 'ok');
    } catch (e) {
      saveState = 'error';
      setNote(`Failed applying profile: ${e}`, 'err');
    } finally {
      saving = false;
    }
  }

  async function applyAppearanceImmediately(theme: 'system' | 'light' | 'dark' | 'liquid_glass', accent: string) {
    draft.theme = theme;
    draft.accent = accent;
    onThemePreview(theme, accent);
    await onSave(JSON.parse(JSON.stringify($state.snapshot(draft))));
  }

  async function pickDir(field: 'output_dir' | 'ffmpeg_dir') {
    const selected = await open({ directory: true, defaultPath: draft[field] || undefined });
    if (typeof selected === 'string') {
      draft[field] = selected;
    }
  }

  async function pickFile(
    field:
      | 'ytdlp_path'
      | 'deno_path'
      | 'sevenzip_path'
      | 'pandoc_path'
      | 'libreoffice_path'
      | 'libvips_path',
  ) {
    const selected = await open({
      filters: [{ name: 'Executable', extensions: ['exe', 'com'] }],
    });
    if (typeof selected === 'string') {
      draft[field] = selected;
    }
  }

  async function pickCustomSound() {
    const selected = await open({
      filters: [{ name: 'Audio Sound', extensions: ['wav', 'mp3', 'ogg', 'm4a', 'flac'] }],
    });
    if (typeof selected === 'string') {
      try {
        const storedPath = await api.importCustomSoundFile(selected);
        draft.custom_sound_path = storedPath;
        draft.sound_choice = 'custom';
        setNote('Custom sound validated and imported into app storage.', 'ok');
      } catch (e) {
        setNote(`Custom sound rejected: ${e}`, 'err');
      }
    }
  }

  async function previewSound() {
    const rawVol = typeof draft.sound_volume_percent === 'number' ? draft.sound_volume_percent : 70;
    const vol = Math.max(0, Math.min(100, Math.round(rawVol)));
    if (vol === 0) {
      setNote('Volume is 0% (silent). Raise the slider to hear a preview.', 'info');
      return;
    }
    try {
      const playedNatively = await api.playNotificationSound(
        draft.sound_choice,
        draft.sound_choice === 'custom' ? draft.custom_sound_path : null,
        vol,
      );
      if (!playedNatively) {
        const uri = await api.getSoundDataUri(
          draft.sound_choice,
          draft.sound_choice === 'custom' ? draft.custom_sound_path : null,
        );
        const audio = new Audio(uri);
        audio.volume = vol / 100;
        await audio.play();
      }
      setNote('Preview played.', 'ok');
    } catch (e) {
      setNote(`Could not preview sound: ${e}`, 'err');
    }
  }

  async function restoreNotifDefaults() {
    try {
      const saved = await api.restoreNotificationDefaults();
      draft = JSON.parse(JSON.stringify(saved));
      await onSave(saved);
      setNote('Notification and sound settings restored to defaults.', 'ok');
    } catch (e) {
      setNote(`Could not restore defaults: ${e}`, 'err');
    }
  }

  function hasSound(ch: NotificationChannel): boolean {
    return ch === 'sound' || ch === 'both';
  }

  function toggleSoundBit(ch: NotificationChannel, checked: boolean): NotificationChannel {
    const hasNotif = ch === 'notification' || ch === 'both';
    if (checked) return hasNotif ? 'both' : 'sound';
    return hasNotif ? 'notification' : 'none';
  }

  async function runDepCheck() {
    checkingDeps = true;
    depErrors = {};
    depMessages = {};
    try {
      await onCheckDeps(true);
      setNote('Dependency check complete.', 'ok');
    } catch (e) {
      setNote(`Dependency check failed: ${e}`, 'err');
    } finally {
      checkingDeps = false;
    }
  }

  function clearDepError(id: string) {
    const nextErr = { ...depErrors };
    delete nextErr[id];
    depErrors = nextErr;
  }

  async function installDep(id: string) {
    const isRetry = Boolean(depErrors[id]);
    installingDep = id;
    retryingDep = isRetry;
    clearDepError(id);
    depMessages = {
      ...depMessages,
      [id]: isRetry ? 'Retrying with refreshed release metadata…' : 'Downloading and verifying…',
    };
    try {
      const res = await api.installDependency(id);
      const fresh = await api.getCachedDependencies().catch(() => null);
      if (fresh) {
        onDepReportUpdated?.(fresh);
      }
      clearDepError(id);
      const nextMsg = { ...depMessages };
      nextMsg[id] = `Updated to ${res.version || 'verified'} (${res.source})`;
      depMessages = nextMsg;
      setNote(`${res.name} updated successfully.`, 'ok');
    } catch (e) {
      depErrors = { ...depErrors, [id]: String(e) };
      const cleaned = { ...depMessages };
      delete cleaned[id];
      depMessages = cleaned;
      setNote(`Update failed for ${id}. See inline details.`, 'err');
    } finally {
      installingDep = null;
      retryingDep = false;
    }
  }

  async function importYouTubeCookie() {
    const selected = await open({
      filters: [{ name: 'Cookie Export', extensions: ['txt', 'json'] }],
    });
    if (typeof selected !== 'string') return;
    try {
      const prof = await api.importCookieFile(selected, '');
      cookies = await api.listCookieProfiles();
      setNote(`Imported cookie profile "${prof.label}" (enabled automatically). ${prof.notes} Raw values are never shown or logged.`, 'ok');
    } catch (e) {
      setNote(`Cookie import failed: ${e}`, 'err');
    }
  }

  async function importSocialCookie() {
    const selected = await open({
      filters: [{ name: 'Netscape cookies.txt / JSON', extensions: ['txt', 'json'] }],
    });
    if (typeof selected !== 'string') return;
    try {
      const label = socialCookieLabel.trim() || '';
      const prof = await api.importSocialCookieFile(selected, label, [
        'instagram',
        'facebook',
        'threads',
        'x',
      ]);
      cookies = await api.listCookieProfiles();
      socialCookieLabel = '';
      verifyResult = null;
      setNote(
        `Imported social session "${prof.label}" (enabled automatically). ${prof.notes} Raw values are never shown or logged.`,
        'ok',
      );
    } catch (e) {
      setNote(`Social session import failed: ${e}`, 'err');
    }
  }

  async function handleBrowserSocialImported(prof: CookieProfile) {
    showBrowserCookieModal = false;
    cookies = await api.listCookieProfiles();
    verifyResult = null;
    setNote(
      `Imported social session "${prof.label}" (enabled automatically). ${prof.notes}`,
      'ok',
    );
  }

  async function verifySocialSession(targetProfileId?: string | null) {
    verifyingSession = true;
    verifyResult = null;
    try {
      const res = await api.socialVerifySession(
        targetProfileId ?? null,
        verifyPostUrl.trim() || null,
      );
      verifyResult = res;
      cookies = await api.listCookieProfiles();
      const kind =
        res.status === 'session_accepted'
          ? 'ok'
          : res.status === 'session_available'
            ? 'info'
            : 'err';
      setNote(`${res.label}: ${res.message}`, kind);
    } catch (e) {
      setNote(`Session verification failed: ${e}`, 'err');
    } finally {
      verifyingSession = false;
    }
  }

  async function toggleCookieEnabled(profileId: string, enabled: boolean) {
    try {
      await api.setCookieProfileEnabled(profileId, enabled);
      cookies = await api.listCookieProfiles();
      setNote(enabled ? 'Cookie profile enabled.' : 'Cookie profile disabled (will be skipped).', 'info');
    } catch (e) {
      setNote(String(e), 'err');
    }
  }

  function startRenameCookie(ck: CookieProfile) {
    editingCookieId = ck.profile_id;
    editingCookieLabel = ck.label;
  }

  async function saveRenameCookie(profileId: string) {
    try {
      const updated = await api.renameCookieProfile(profileId, editingCookieLabel);
      editingCookieId = null;
      editingCookieLabel = '';
      cookies = await api.listCookieProfiles();
      setNote(`Renamed cookie profile to "${updated.label}".`, 'ok');
    } catch (e) {
      setNote(String(e), 'err');
    }
  }

  async function moveCookieProfile(index: number, delta: -1 | 1) {
    const nextIdx = index + delta;
    if (nextIdx < 0 || nextIdx >= cookies.length) return;
    const ids = cookies.map((c) => c.profile_id);
    const [moved] = ids.splice(index, 1);
    ids.splice(nextIdx, 0, moved);
    try {
      cookies = await api.reorderCookieProfiles(ids);
      setNote('Updated cookie profile priority order.', 'ok');
    } catch (e) {
      setNote(String(e), 'err');
    }
  }

  async function removeCookie(id: string) {
    await api.removeCookieProfile(id);
    draft = clearRemovedCookieProfile(draft, id);
    cookies = await api.listCookieProfiles();
  }

  async function testCookie(id: string) {
    const updated = await api.testCookieProfile(id);
    cookies = await api.listCookieProfiles();
    setNote(updated.notes, 'info');
  }

  async function refreshLogs() {
    logs = await api.listLogs('ALL', 'all', logFilter || undefined, 250);
  }

  async function clearCaches() {
    const freed = await api.clearCaches();
    cacheSize = 0;
    setNote(`Cleared ${formatBytes(freed)} of cached artwork and temporary files.`, 'ok');
  }

  async function handleDismissUpdateVersion(ver: string) {
    draft.dismissed_update_version = ver;
    await onSave(JSON.parse(JSON.stringify($state.snapshot(draft))));
    setNote(`Dismissed prompt for v${ver}. You can still update anytime.`, 'info');
  }
</script>

<div class="page-header" data-tour="settings-header">
  <div>
    <h1 class="page-title">Settings</h1>
    <p class="page-subtitle">All preferences validate and save persistently without restarting</p>
  </div>
  <div class="row" style="flex-wrap: wrap; justify-content: flex-end;">
    {#if isDirty}
      <span role="status" aria-live="polite" class="dirty-pill">
        <Icon name="alert" size={12} /> Unsaved changes
      </span>
    {:else if saveState === 'saved' && !saving}
      <span role="status" aria-live="polite" class="saved-pill">
        <Icon name="check" size={12} /> Saved
      </span>
    {/if}
    {#if feedback && !(saveState === 'saved' && !isDirty && feedbackKind === 'ok')}
      <span role={feedbackKind === 'err' ? 'alert' : 'status'} aria-live="polite" class="badge {feedbackKind === 'ok' ? 'badge-ok' : feedbackKind === 'err' ? 'badge-err' : 'badge-info'}" style="max-width: 340px; overflow: hidden; text-overflow: ellipsis;">
        {feedback}
      </span>
    {/if}
    <button class="btn btn-ghost btn-sm" onclick={() => onStartPageTutorial('settings')} title="Open Settings tutorial">
      <Icon name="help" size={14} /> Tutorial
    </button>
    <button class="btn btn-primary" onclick={save} disabled={saving}>
      <Icon name="check" size={14} /> {saving ? 'Saving…' : 'Save Settings'}
    </button>
  </div>
</div>

<div class="settings-layout">
  <nav class="settings-nav" aria-label="Settings categories" data-tour="settings-nav">
    <div class="settings-search-wrap" data-tour="settings-search">
      <input
        class="input"
        type="search"
        placeholder="Search settings…"
        aria-label="Search all settings"
        role="combobox"
        aria-expanded={settingsSearchMatches.length > 0}
        aria-controls="settings-search-listbox"
        bind:value={settingsQuery}
        oninput={onSettingsQueryInput}
        onkeydown={handleSearchKeyDown}
        style="width: 100%; font-size: 12px; padding: 6px 8px;"
      />
      {#if settingsQuery.trim()}
        <div id="settings-search-listbox" class="settings-search-results" role="listbox" aria-label="Matching settings">
          {#if settingsSearchMatches.length === 0}
            <div class="muted" style="padding: 8px 10px; font-size: 12px;">No matching settings for "{settingsQuery}".</div>
          {:else}
            {#each settingsSearchMatches as entry, idx (entry.id)}
              <button
                type="button"
                role="option"
                aria-selected={idx === settingsSearchIdx}
                class="settings-search-item {idx === settingsSearchIdx ? 'active' : ''}"
                onclick={() => jumpToSearchResult(entry)}
              >
                <span style="font-weight: 600; font-size: 12px;">{entry.title}</span>
                <span class="muted" style="font-size: 11px;">{entry.sectionLabel} — {entry.description}</span>
              </button>
            {/each}
          {/if}
        </div>
      {/if}
    </div>
    {#each sections as sec}
      <button
        type="button"
        class:active={activeSection === sec.id}
        aria-current={activeSection === sec.id ? 'true' : undefined}
        data-tour="settings-nav-{sec.id}"
        onclick={() => (activeSection = sec.id)}
      >
        {sec.label}
      </button>
    {/each}
  </nav>

  <div class="settings-content" use:autoLabelSettingRows>
    {#if activeSection === 'general'}
      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Default Download Mode</div><div class="desc">Mode selected when Intense Media Downloader launches.</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.default_mode}
              ariaLabel="Default download mode"
              options={[
                { value: 'audio', label: 'Audio (YouTube Music & Spotify)' },
                { value: 'video', label: 'Video (Regular YouTube)' },
              ]}
              onChange={(v) => (draft.default_mode = v as typeof draft.default_mode)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Default Output Folder</div><div class="desc">Root folder for downloaded audio, video, channels, and playlists.</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.output_dir} />
            <button class="btn" onclick={() => pickDir('output_dir')}>Browse</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Check external tools on startup</div><div class="desc">Non-blocking lightweight version check for yt-dlp, Deno, FFmpeg, FFprobe.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.check_deps_on_startup} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">
              Optional clipboard link monitoring
              {#if draft.clipboard_watch_enabled && draft.clipboard_consent_granted}
                <span class="badge badge-accent" style="margin-left: 6px;">Enabled</span>
              {:else}
                <span class="badge" style="margin-left: 6px;">Off</span>
              {/if}
            </div>
            <div class="desc">Disabled by default. When enabled with your consent, checks copied text locally for supported Spotify, YouTube, and direct links when you switch back to the app. Never uploads data, stores clipboard history, or starts downloads automatically.</div>
          </div>
          <div class="setting-ctrl">
            <input
              type="checkbox"
              checked={draft.clipboard_watch_enabled && draft.clipboard_consent_granted}
              onchange={async (e) => {
                const wantOn = (e.currentTarget as HTMLInputElement).checked;
                if (wantOn && !draft.clipboard_consent_granted) {
                  (e.currentTarget as HTMLInputElement).checked = false;
                  onRequestClipboardConsent?.();
                  return;
                }
                draft.clipboard_watch_enabled = wantOn;
                await onSave(JSON.parse(JSON.stringify($state.snapshot(draft))));
                setNote(
                  wantOn ? 'Clipboard monitoring enabled.' : 'Clipboard monitoring disabled.',
                  'info',
                );
              }}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Confirm before modifying library files</div><div class="desc">Never edit tags or rename existing files without explicit confirmation.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.confirm_before_modify_library} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Open output folder when complete</div><div class="desc">Automatically open Explorer after a batch completes cleanly.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.auto_open_output_on_complete} /></div>
        </div>
        <div class="setting-row" data-tour="settings-tray">
          <div class="setting-meta"><div class="name">Minimize to tray when closing during active jobs</div><div class="desc">Clicking X hides to the system tray so downloads continue in the background instead of exiting.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.minimize_to_tray_on_close_active} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Always minimize to tray on close</div><div class="desc">Hide to system tray even when idle. Use Tray → Exit to close completely.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.minimize_to_tray_on_close_always} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Resume downloads after restart</div><div class="desc">Restore incomplete jobs safely from SQLite after app or updater restarts.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.resume_after_restart} /></div>
        </div>
      </div>

    {:else if activeSection === 'audio'}
      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Output Format</div><div class="desc">Audio container/codec written by FFmpeg and verified by FFprobe.</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.audio_format}
              ariaLabel="Audio output format"
              options={[
                { value: 'mp3', label: 'MP3' },
                { value: 'm4a', label: 'M4A' },
                { value: 'aac', label: 'AAC' },
                { value: 'opus', label: 'OPUS' },
                { value: 'flac', label: 'FLAC' },
                { value: 'wav', label: 'WAV' },
              ]}
              onChange={(v) => (draft.audio_format = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Quality Mode</div><div class="desc">Lossy-to-lossless conversions are always disclosed honestly.</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.quality_mode}
              ariaLabel="Audio quality mode"
              options={[
                { value: 'best_available', label: 'Best Available' },
                { value: 'preserve_original', label: 'Preserve Original' },
                { value: 'fixed_bitrate', label: 'Fixed Bitrate' },
                { value: 'custom_bitrate', label: 'Custom Bitrate' },
                { value: 'prefer_lossless', label: 'Prefer Lossless Sources' },
              ]}
              onChange={(v) => (draft.quality_mode = v as typeof draft.quality_mode)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">MP3 / Fixed Bitrate</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={String(draft.bitrate_kbps)}
              ariaLabel="Fixed audio bitrate"
              options={[
                { value: '64', label: '64 kbps' },
                { value: '96', label: '96 kbps' },
                { value: '128', label: '128 kbps' },
                { value: '192', label: '192 kbps' },
                { value: '256', label: '256 kbps' },
                { value: '320', label: '320 kbps' },
              ]}
              onChange={(v) => (draft.bitrate_kbps = Number(v))}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom Bitrate (kbps)</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="32" max="512" bind:value={draft.custom_bitrate_kbps} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Embed Metadata Tags</div><div class="desc">Title, artist, album, track/disc, date, genre, ISRC, composer, publisher, copyright.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.embed_metadata} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Embed Square 1:1 Album Artwork</div><div class="desc">Strictly embeds verified official square music artwork (album, playlist, official Art Track, or verified catalogue). Ordinary YouTube video thumbnails are never committed as album artwork.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.embed_artwork} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Audio Filename Template</div>
            <div class="desc mono">Preview: {audioPreview}</div>
          </div>
          <div class="setting-ctrl"><input class="input" bind:value={draft.filename_template} /></div>
        </div>
      </div>

    {:else if activeSection === 'video'}
      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Preferred Resolution</div><div class="desc">YouTube video downloads always route through regular www.youtube.com.</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.video_resolution}
              ariaLabel="Preferred video resolution"
              options={[
                { value: 'best', label: 'Best Available' },
                { value: '2160', label: '2160p / 4K' },
                { value: '1440', label: '1440p / 2K' },
                { value: '1080', label: '1080p Full HD' },
                { value: '720', label: '720p HD' },
                { value: '480', label: '480p' },
                { value: '360', label: '360p' },
              ]}
              onChange={(v) => (draft.video_resolution = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Output Container</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.video_container}
              ariaLabel="Video container"
              options={[
                { value: 'mp4', label: 'MP4' },
                { value: 'mkv', label: 'MKV' },
                { value: 'webm', label: 'WebM' },
              ]}
              onChange={(v) => (draft.video_container = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Codec Preference</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.video_codec_pref}
              ariaLabel="Video codec preference"
              options={[
                { value: 'auto', label: 'Auto (best compatible)' },
                { value: 'h264', label: 'H.264 / AVC' },
                { value: 'vp9', label: 'VP9' },
                { value: 'av1', label: 'AV1' },
              ]}
              onChange={(v) => (draft.video_codec_pref = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Audio Stream Preference</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.video_audio_pref}
              ariaLabel="Video audio stream preference"
              options={[
                { value: 'm4a', label: 'M4A / AAC (best MP4 compat)' },
                { value: 'opus', label: 'Opus (best efficiency)' },
                { value: 'best', label: 'Best Available' },
              ]}
              onChange={(v) => (draft.video_audio_pref = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Merge streams without re-encoding</div><div class="desc">Uses FFmpeg stream copy when container supports selected codecs.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.video_merge_no_reencode} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Embed thumbnail in video file</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.video_embed_thumbnail} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Video Filename Template</div>
            <div class="desc mono">Preview: {videoPreview}</div>
          </div>
          <div class="setting-ctrl"><input class="input" bind:value={draft.video_filename_template} /></div>
        </div>
      </div>

    {:else if activeSection === 'folders'}
      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Spotify Folder Template</div><div class="desc">Optional override. Default albums organize as Artist Name / Album Name.</div></div>
          <div class="setting-ctrl"><input class="input" bind:value={draft.folder_structure} placeholder="Default: Artist/Album" /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Playlist Folder Template</div></div>
          <div class="setting-ctrl"><input class="input" bind:value={draft.playlist_folder_template} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Channel Release Folder Template</div><div class="desc">Default: {'{channel_name}/{release_title}'}</div></div>
          <div class="setting-ctrl"><input class="input" bind:value={draft.release_folder_template} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Video Channel Folder Template</div></div>
          <div class="setting-ctrl"><input class="input" bind:value={draft.video_channel_folder_template} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Generate Windows folder icons early</div><div class="desc">Sets verified channel avatar on artist folder and official release artwork on each release folder BEFORE downloads begin. Audio mode never uses ordinary video thumbnails or first video frames.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.create_folder_icons} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Prefer release/playlist artwork over video frame</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.icon_prefer_artwork_over_frame} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">First-frame extraction fallback (Video mode only)</div><div class="desc">In Video mode only, decodes the first video frame when square artwork is unavailable. Disabled for Audio mode so video frames never become album artwork.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.icon_first_frame_fallback} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Duplicate File Policy</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.conflict_policy}
              ariaLabel="Duplicate file policy"
              options={[
                { value: 'skip', label: 'Skip existing verified file' },
                { value: 'rename', label: 'Keep both (rename with (2), (3)…)' },
                { value: 'overwrite', label: 'Overwrite existing file' },
              ]}
              onChange={(v) => (draft.conflict_policy = v as typeof draft.conflict_policy)}
            />
          </div>
        </div>
      </div>

    {:else if activeSection === 'downloads'}
      <div class="panel" data-tour="settings-resource-profile" style="display: flex; flex-direction: column; gap: 10px;">
        <div class="section-head" style="margin-bottom: 0;">
          <div>
            <h3 class="section-title">Device Resource Profile</h3>
            <p class="muted" style="margin: 2px 0 0;">
              Per-device tuning for downloads, parsing, thumbnail cache, stream buffers, conversion concurrency, and UI refresh. Never disables verification or provider rate limits.
            </p>
          </div>
          <button type="button" class="btn btn-sm" disabled={saving} onclick={() => applyProfileInSettings('balanced')}>
            Reset to Balanced
          </button>
        </div>
        <div class="grid-2" style="gap: 8px;">
          {#each [
            { id: 'battery_saver', label: 'Battery Saver / Low Resource', desc: '1 download · 1 conversion · 32 MB cache · 1s UI refresh' },
            { id: 'balanced', label: 'Balanced', desc: '3 downloads · 2 conversions · 64 MB cache · 400ms UI refresh' },
            { id: 'performance', label: 'Performance', desc: '6 downloads · 3 conversions · 128 MB cache · 250ms UI refresh' },
            { id: 'max_throughput', label: 'Maximum Throughput', desc: '10 downloads · 4 conversions · 256 MB cache · 256 KB buffer' },
          ] as prof (prof.id)}
            <button
              type="button"
              class="swatch-card"
              class:active={(draft.resource_profile || 'balanced') === prof.id}
              aria-pressed={(draft.resource_profile || 'balanced') === prof.id}
              disabled={saving}
              onclick={() => applyProfileInSettings(prof.id as ResourceProfileId)}
            >
              <div class="row" style="justify-content: space-between; width: 100%;">
                <strong style="font-size: 12.5px;">{prof.label}</strong>
                {#if resourceProfileRec?.recommended_profile === prof.id}
                  <span class="badge badge-ok">Recommended</span>
                {/if}
              </div>
              <div class="muted" style="font-size: 11px;">{prof.desc}</div>
            </button>
          {/each}
        </div>
        <div class="muted mono" style="font-size: 11px;">
          Active: {(draft.resource_profile || 'balanced').replace(/_/g, ' ')} · Chunk {draft.stream_chunk_kb ?? 64} KB · Thumb cache {draft.thumbnail_cache_mb} MB (max {draft.thumbnail_max_px ?? 480}px, prefetch {draft.thumbnail_prefetch_count ?? 12}) · DB batch {draft.db_write_batch_size ?? 25} · UI {draft.ui_refresh_interval_ms}ms · Metrics {draft.metrics_sample_interval_ms}ms
        </div>
      </div>

      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Simultaneous Downloads</div><div class="desc">Global concurrency for individual items and Spotify sessions (1–12).</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="12" bind:value={draft.concurrency} oninput={() => (draft.resource_profile = 'custom')} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Playlist Concurrency</div><div class="desc">Concurrent tracks inside a playlist or release (1–8).</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="8" bind:value={draft.playlist_concurrency} oninput={() => (draft.resource_profile = 'custom')} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Retry Attempts</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="0" max="10" bind:value={draft.max_retries} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Retry Backoff Delay (seconds)</div></div>
          <div class="setting-ctrl"><input class="input" type="number" step="0.5" min="0.5" max="30" bind:value={draft.retry_backoff_seconds} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Connection Timeout (seconds)</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="5" max="120" bind:value={draft.network_timeout_seconds} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Resume partial downloads</div><div class="desc">Preserves .part files when paused or interrupted.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.resume_partial} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Detect duplicate downloads</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.detect_duplicates} /></div>
        </div>
        <div class="setting-row" data-tour="settings-footer-metrics">
          <div class="setting-meta"><div class="name">Show Footer System Metrics</div><div class="desc">Display app transfer speed, RAM (main + WebView2), and CPU% left of Device Connect.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.show_footer_metrics} /></div>
        </div>
        {#if draft.show_footer_metrics}
          <div class="setting-row">
            <div class="setting-meta"><div class="name">Footer Metrics Detail</div><div class="desc">Choose which counters appear in the footer bar.</div></div>
            <div class="setting-ctrl" style="gap: 10px; flex-wrap: wrap;">
              <label class="row" style="gap: 4px; font-size: 12px;"><input type="checkbox" bind:checked={draft.show_footer_speed} /> Speed</label>
              <label class="row" style="gap: 4px; font-size: 12px;"><input type="checkbox" bind:checked={draft.show_footer_ram} /> RAM</label>
              <label class="row" style="gap: 4px; font-size: 12px;"><input type="checkbox" bind:checked={draft.show_footer_cpu} /> CPU</label>
            </div>
          </div>
        {/if}
      </div>

    {:else if activeSection === 'metadata'}
      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Enrich missing metadata</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.enrich_metadata} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">MusicBrainz WS/2 (rate-limited 1 req/s)</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.enable_musicbrainz} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Cover Art Archive</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.enable_cover_art_archive} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">iTunes Search API (high-resolution square covers)</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.enable_itunes} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Max Artwork Dimension (px)</div><div class="desc">Downscales larger square art without upscaling smaller covers.</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="300" max="3000" step="100" bind:value={draft.max_artwork_size_px} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Collection Cache TTL (hours)</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="720" bind:value={draft.cache_ttl_hours} /></div>
        </div>
      </div>

    {:else if activeSection === 'youtube'}
      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Prioritize official YouTube Music Art Tracks (ATV)</div>
            <div class="desc">Upgrades music videos / ordinary uploads inside playlists and channel releases to genuine label-distributed Art Tracks with square album covers.</div>
          </div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.prefer_youtube_music_audio} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Allow automatic fallback to ordinary YouTube videos</div>
            <div class="desc">Off by default: tracks without an official Art Track pause in Review so you decide explicitly instead of silently downloading video audio.</div>
          </div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.allow_youtube_video_fallback} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Default Audio Channel Tab</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.default_audio_channel_tab}
              ariaLabel="Default audio channel tab"
              options={[
                { value: 'releases', label: 'Releases (recommended for music)' },
                { value: 'playlists', label: 'Playlists' },
              ]}
              onChange={(v) => (draft.default_audio_channel_tab = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Default Video Channel Tab</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.default_video_channel_tab}
              ariaLabel="Default video channel tab"
              options={[
                { value: 'videos', label: 'Videos' },
                { value: 'shorts', label: 'Shorts' },
                { value: 'streams', label: 'Streams' },
                { value: 'playlists', label: 'Playlists' },
              ]}
              onChange={(v) => (draft.default_video_channel_tab = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">YouTube Music InnerTube / HTML fallback</div><div class="desc">Recovers playlist rows and release artwork when yt-dlp omits them.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.use_ytm_html_fallback} /></div>
        </div>
      </div>

      <div class="panel">
        <div class="section-head">
          <div>
            <h3 class="section-title">Optional Cookie Profiles (Non-Spotify Only)</h3>
            <p class="muted" style="margin: 2px 0 0;">Spotify domains are stripped automatically. Raw cookie values are never displayed or logged.</p>
          </div>
          <button class="btn" onclick={importYouTubeCookie}>Import cookies.txt / JSON</button>
        </div>
        {#if cookies.length === 0}
          <div class="muted">No optional cookie profiles configured.</div>
        {:else}
          <div class="table-wrap">
            <table class="data-table">
              <thead><tr><th>Active</th><th>Label</th><th>Count</th><th>Domains</th><th>Status</th><th>Actions</th></tr></thead>
              <tbody>
                {#each cookies as ck (ck.profile_id)}
                  <tr>
                    <td>
                      <input
                        type="radio"
                        name="activeCookie"
                        checked={draft.active_cookie_profile_id === ck.profile_id}
                        onchange={() => (draft.active_cookie_profile_id = ck.profile_id)}
                      />
                    </td>
                    <td>{ck.label}</td>
                    <td>{ck.cookie_count}</td>
                    <td class="muted cell-truncate">{ck.domains.join(', ') || '—'}</td>
                    <td><span class="badge {ck.status === 'valid' ? 'badge-ok' : 'badge-warn'}">{ck.status}</span></td>
                    <td>
                      <div class="row" style="gap: 4px;">
                        <button class="btn btn-sm" onclick={() => testCookie(ck.profile_id)}>Verify</button>
                        <button class="btn btn-danger btn-sm" onclick={() => removeCookie(ck.profile_id)}>Remove</button>
                      </div>
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </div>

    {:else if activeSection === 'spotify'}
      <div class="panel">
        <div class="notice notice-info" style="margin-bottom: 10px;">
          Zero Spotify Developer Credentials required. Public oEmbed, embed JSON, local cache, and JSON / CSV / M3U imports work with no API keys or login.
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Fetch public Spotify metadata</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.enable_public_spotify_fetch} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Discovery Search Provider</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.search_provider}
              ariaLabel="Discovery search provider"
              options={[
                { value: 'ytmsearch', label: 'YouTube Music Songs (ATV catalogue)' },
                { value: 'ytsearch', label: 'YouTube Search (yt-dlp)' },
              ]}
              onChange={(v) => (draft.search_provider = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Auto-Match Confidence Threshold</div><div class="desc">Default: 0.90 (90%). Matches below pause in Candidate Review.</div></div>
          <div class="setting-ctrl">
            <input class="input" type="number" step="0.01" min="0.50" max="0.99" bind:value={draft.match_auto_threshold} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Candidate Authorization Mode</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.authorization_mode}
              ariaLabel="Candidate authorization mode"
              options={[
                { value: 'confirm_discovery', label: 'Auto-download ≥ threshold (review below)' },
                { value: 'authorized_only', label: 'Require manual confirmation / authorized only' },
              ]}
              onChange={(v) => (draft.authorization_mode = v as typeof draft.authorization_mode)}
            />
          </div>
        </div>
      </div>

    {:else if activeSection === 'social'}
      <div class="panel">
        <div class="notice notice-info" style="margin-bottom: 10px;">
          Public Instagram, Threads &amp; Facebook posts are resolved anonymously first. No Meta login, cookies, API keys, or developer credentials are required for public content.
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Anonymous public page resolution</div>
            <div class="desc">Fetch canonical public webpages and inspect Open Graph, Twitter Card, JSON-LD, and publicly exposed media metadata without logging in.</div>
          </div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.social_public_resolution_enabled} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Official Meta tokenless oEmbed preview assistance</div>
            <div class="desc">Uses Meta's tokenless oEmbed endpoints (June 2026) strictly for public preview metadata, respecting the 1,000 req/hr/endpoint limit.</div>
          </div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.social_oembed_enabled} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Cache public preview metadata</div>
            <div class="desc">Stores metadata only (never expiring signed CDN URLs or cookies) with TTL expiry.</div>
          </div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.social_preview_cache_enabled} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Preview Cache TTL (minutes)</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="5" max="1440" bind:value={draft.social_preview_cache_ttl_minutes} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Minimum Request Interval per Host (ms)</div><div class="desc">Prevents aggressive bursts against Meta hosts.</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="300" max="10000" step="100" bind:value={draft.social_min_request_interval_ms} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">oEmbed Rate Limit per Endpoint (req/hr)</div><div class="desc">Capped at Meta's documented 1,000/hr tokenless limit.</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="10" max="1000" bind:value={draft.social_oembed_max_per_hour} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Retry Limit (transient errors)</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="0" max="6" bind:value={draft.social_max_retries} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Per-Host Social Concurrency</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="4" bind:value={draft.social_concurrency} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Default Image Format</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.social_default_image_format}
              ariaLabel="Default social image format"
              options={[
                { value: 'original', label: 'Original (no re-encode)' },
                { value: 'jpg', label: 'JPG' },
                { value: 'png', label: 'PNG' },
                { value: 'webp', label: 'WebP' },
                { value: 'tiff', label: 'TIFF' },
              ]}
              onChange={(v) => (draft.social_default_image_format = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Default Image Quality (1–100)</div><div class="desc">Default 100 (best quality) for lossy outputs like JPEG/WebP. Original mode keeps files byte-for-byte; lossless formats like PNG ignore this slider.</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="100" bind:value={draft.social_default_image_quality} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Default Video Container</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.social_default_video_format}
              ariaLabel="Default social video format"
              options={[
                { value: 'original', label: 'Original (no re-encode)' },
                { value: 'mp4', label: 'MP4' },
                { value: 'mkv', label: 'MKV' },
                { value: 'webm', label: 'WebM' },
              ]}
              onChange={(v) => (draft.social_default_video_format = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Folder Structure Template</div>
            <div class="desc">Tokens: <code>&#123;platform&#125;</code>, <code>&#123;author&#125;</code>, <code>&#123;date&#125;</code>, <code>&#123;post_id&#125;</code></div>
          </div>
          <div class="setting-ctrl"><input class="input mono" bind:value={draft.social_folder_template} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Save clean metadata JSON sidecar</div><div class="desc">Stores caption, author, permalink &amp; date — never tokens or signed CDN URLs.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.social_save_metadata_sidecar} /></div>
        </div>
      </div>

      <div class="panel" id="social-authentication-panel">
        <div class="section-head">
          <div>
            <h3 class="section-title">Authentication — Cookie Profiles &amp; Automatic Fallback</h3>
            <p class="muted" style="margin: 2px 0 0;">
              All <strong>enabled</strong> profiles that match the target site's domain are tried automatically in priority order — no single global active profile required. Unrelated profiles are skipped, and cookies are never sent to media CDNs or across domains. Rate limits (429) and challenges never rotate profiles. Encrypted at rest with Windows DPAPI.
            </p>
          </div>
        </div>

        <div class="row" style="gap: 8px; flex-wrap: wrap; margin-bottom: 10px;">
          <input
            class="input"
            style="min-width: 220px; max-width: 280px;"
            bind:value={socialCookieLabel}
            placeholder="Optional profile label (e.g. X Primary)"
            aria-label="Social session profile label"
          />
          <button class="btn btn-primary btn-sm" onclick={importSocialCookie}>
            <Icon name="upload" size={13} /> Import Netscape cookies.txt
          </button>
          <button class="btn btn-sm" onclick={() => { browserCookieScopes = ['instagram', 'facebook', 'threads', 'x']; showBrowserCookieModal = true; }}>
            <Icon name="globe" size={13} /> Import from Browser
          </button>
          <button class="btn btn-sm" onclick={async () => { const n = await api.socialClearPreviewCache(); setNote(`Cleared ${n} cached preview(s).`, 'ok'); }}>
            Clear Preview Cache
          </button>
          <button class="btn btn-danger btn-sm" onclick={async () => {
            const n = await api.socialClearSessions();
            draft.social_auth_enabled = false;
            draft.active_social_cookie_profile_id = null;
            draft.active_x_cookie_profile_id = null;
            verifyResult = null;
            cookies = await api.listCookieProfiles();
            setNote(`Cleared ${n} social session cookie(s); authentication disabled.`, 'ok');
          }}>
            Clear Social Session Data
          </button>
        </div>

        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Enable optional authenticated fallback</div>
            <div class="desc">When enabled, requests needing login automatically try enabled matching profiles in priority order and move to the next profile only if a session is confirmed expired/invalid.</div>
          </div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.social_auth_enabled} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Verify Enabled Session</div>
            <div class="desc">Optional post URL (X, Instagram, FB, or Threads) to verify whether a compatible enabled profile is accepted. Cookie existence alone does not confirm access.</div>
          </div>
          <div class="setting-ctrl" style="width: 380px; gap: 6px;">
            <input
              class="input"
              bind:value={verifyPostUrl}
              placeholder="Optional X / Instagram / FB / Threads URL"
              aria-label="Post URL for session verification"
            />
            <button
              class="btn btn-sm"
              disabled={verifyingSession || cookies.filter((c) => c.enabled !== false).length === 0}
              onclick={() => verifySocialSession(null)}
            >
              {verifyingSession ? 'Verifying…' : 'Verify Session'}
            </button>
          </div>
        </div>

        {#if verifyResult}
          <div
            class="notice {verifyResult.status === 'session_accepted' ? 'notice-ok' : verifyResult.status === 'session_available' ? 'notice-info' : 'notice-warn'}"
            style="margin-top: 8px; font-size: 12.5px;"
          >
            <div>
              <strong>{verifyResult.label}</strong> — {verifyResult.message}
              {#if verifyResult.matching_domains.length > 0}
                <div class="muted mono" style="font-size: 11px; margin-top: 2px;">
                  Domains: {verifyResult.matching_domains.join(', ')} ({verifyResult.cookie_count} active{verifyResult.expired_count > 0 ? `, ${verifyResult.expired_count} expired` : ''})
                </div>
              {/if}
            </div>
          </div>
        {/if}

        {#if cookies.length > 0}
          <div class="table-wrap" style="margin-top: 12px;">
            <table class="data-table">
              <thead><tr><th>On</th><th>Order</th><th>Label</th><th>Source</th><th>Scope / Domains</th><th>Status &amp; Verified</th><th>Actions</th></tr></thead>
              <tbody>
                {#each cookies as ck, idx (ck.profile_id)}
                  <tr style="opacity: {ck.enabled === false ? 0.6 : 1};">
                    <td>
                      <input
                        type="checkbox"
                        class="row-check"
                        aria-label={`Enable cookie profile ${ck.label}`}
                        checked={ck.enabled !== false}
                        onchange={(e) => toggleCookieEnabled(ck.profile_id, (e.currentTarget as HTMLInputElement).checked)}
                      />
                    </td>
                    <td style="white-space: nowrap;">
                      <div class="row" style="gap: 2px;">
                        <button type="button" class="btn btn-ghost btn-sm" style="padding: 2px 4px;" aria-label={`Move ${ck.label} up`} disabled={idx === 0} onclick={() => moveCookieProfile(idx, -1)}>▲</button>
                        <button type="button" class="btn btn-ghost btn-sm" style="padding: 2px 4px;" aria-label={`Move ${ck.label} down`} disabled={idx === cookies.length - 1} onclick={() => moveCookieProfile(idx, 1)}>▼</button>
                      </div>
                    </td>
                    <td>
                      {#if editingCookieId === ck.profile_id}
                        <div class="row" style="gap: 4px;">
                          <input class="input" style="min-width: 120px; padding: 3px 6px;" bind:value={editingCookieLabel} maxlength="64" aria-label="New profile label" />
                          <button type="button" class="btn btn-primary btn-sm" onclick={() => saveRenameCookie(ck.profile_id)}>Save</button>
                          <button type="button" class="btn btn-ghost btn-sm" onclick={() => (editingCookieId = null)}>Cancel</button>
                        </div>
                      {:else}
                        <span style="font-weight: 500;">{ck.label}</span>
                      {/if}
                    </td>
                    <td class="muted">{ck.browser_name ? `${ck.browser_name}${ck.browser_profile ? ` (${ck.browser_profile})` : ''}` : ck.source_type}</td>
                    <td class="muted cell-truncate" style="max-width: 210px;" title={ck.domains.join(', ')}>
                      {ck.domains.join(', ') || '—'} · {ck.cookie_count} cookie(s)
                    </td>
                    <td>
                      <div>
                        <span class="badge {ck.status === 'working' || ck.status === 'valid' ? 'badge-ok' : ck.status === 'expired' || ck.status === 'rate_limited' || ck.status === 'blocked' ? 'badge-err' : 'badge-warn'}">{ck.status}</span>
                        {#if ck.last_tested_at}
                          <span class="muted" style="font-size: 10.5px; margin-left: 4px;">{ck.last_tested_at.slice(0, 16).replace('T', ' ')}</span>
                        {/if}
                      </div>
                      {#if ck.last_error}
                        <div class="muted" style="font-size: 10.5px; max-width: 200px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;" title={ck.last_error}>{ck.last_error}</div>
                      {/if}
                    </td>
                    <td>
                      <div class="row" style="gap: 4px; flex-wrap: nowrap;">
                        <button type="button" class="btn btn-sm" onclick={() => testCookie(ck.profile_id)}>Verify</button>
                        <button type="button" class="btn btn-sm" onclick={() => startRenameCookie(ck)}>Rename</button>
                        <button type="button" class="btn btn-danger btn-sm" onclick={() => removeCookie(ck.profile_id)}>Remove</button>
                      </div>
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </div>

      <div class="panel" id="social-authentication-help">
        <div class="section-head" style="margin-bottom: 10px;">
          <div>
            <h3 class="section-title">X &amp; Compatible Public Media Pages</h3>
            <p class="muted" style="margin: 2px 0 0;">Public-first extraction settings with bounded concurrency and host cooldowns. Never asks for raw auth tokens.</p>
          </div>
          <div class="row">
            <button type="button" class="btn btn-sm" onclick={() => (showXSignInModal = true)}>Sign in to X</button>
            <button type="button" class="btn btn-ghost btn-sm" onclick={async () => { const n = await api.socialClearXSession(); cookies = await api.listCookieProfiles(); setNote(`Cleared ${n} stored X cookie profile(s).`, 'ok'); }}>Clear X Session</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">X public-only mode</div><div class="desc">Never use stored session cookies for X requests.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.x_public_only} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">X max items / pages per profile batch</div><div class="desc">Higher limits take longer and can trigger provider rate limits (up to 10,000 items / 500 pages). Adaptive pacing and Retry-After are always enforced.</div></div>
          <div class="setting-ctrl" style="gap: 6px;">
            <input class="input" type="number" min="10" max="10000" style="width: 100px;" bind:value={draft.x_max_profile_items} aria-label="X max items" />
            <input class="input" type="number" min="1" max="500" style="width: 80px;" bind:value={draft.x_max_pages} aria-label="X max pages" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Generic media page max items / pages</div><div class="desc">Bounds for additional compatible public media pages (up to 10,000 items / 500 pages).</div></div>
          <div class="setting-ctrl" style="gap: 6px;">
            <input class="input" type="number" min="10" max="10000" style="width: 100px;" bind:value={draft.generic_page_max_items} aria-label="Max items" />
            <input class="input" type="number" min="1" max="500" style="width: 80px;" bind:value={draft.generic_page_max_pages} aria-label="Max pages" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Generic media page adaptive concurrency cap</div><div class="desc">Maximum concurrent requests per host (1–8). Drops automatically on slow or 429 responses.</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="8" style="width: 90px;" bind:value={draft.generic_page_concurrency} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Art gallery / Pixiv max works &amp; metadata sidecar</div><div class="desc">Maximum works per artist gallery batch (1–5000). Use encrypted Pixiv cookie import in Social Media / Browser Import for authorized works.</div></div>
          <div class="setting-ctrl" style="gap: 8px;">
            <input class="input" type="number" min="1" max="5000" style="width: 90px;" bind:value={draft.pixiv_max_works} aria-label="Pixiv max works" />
            <label class="check-row" style="font-size: 11.5px; white-space: nowrap;">
              <input type="checkbox" bind:checked={draft.pixiv_save_metadata_sidecar} /> Sidecar
            </label>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Generic media page host cooldown (ms)</div><div class="desc">Minimum delay between requests to the same host.</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="250" max="15000" step="250" style="width: 100px;" bind:value={draft.generic_page_host_cooldown_ms} /></div>
        </div>
      </div>

      <div class="panel" id="social-authentication-help-meta">
        <div class="section-head" style="margin-bottom: 10px;">
          <div>
            <h3 class="section-title">Authentication Help</h3>
            <p class="muted" style="margin: 2px 0 0;">Step-by-step instructions for exporting or importing your own social browser session.</p>
          </div>
        </div>
        <InstagramCookieTutorial
          onImportNetscape={importSocialCookie}
          onImportBrowser={() => (showBrowserCookieModal = true)}
        />
      </div>

    {:else if activeSection === 'device_connect'}
      <DeviceConnectSettingsPanel
        {dcStatus}
        defaultDeviceName={draft.device_connect_name}
        onStatusChange={onDcStatusChange}
        {onReviewTransfer}
      />

    {:else if activeSection === 'notifications'}
      <div class="panel">
        <div class="section-head">
          <div>
            <h3 class="section-title">Notifications</h3>
            <p class="muted" style="margin: 2px 0 0;">Applies across Music &amp; Video, Social Media, Universal, Direct, M3U8, Conversions, Updates, and Device Connect. Duplicate events are suppressed persistently.</p>
          </div>
          <div style="display: flex; gap: 8px;">
            <button class="btn btn-sm" onclick={onTestNotification}>
              <Icon name="bell" size={13} /> Test Notification
            </button>
            <button class="btn btn-ghost btn-sm" onclick={restoreNotifDefaults}>
              Restore Defaults
            </button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Individual download completed</div><div class="desc">Configurable. Default: Off (avoids ringing on every song in a playlist).</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_individual} ariaLabel="Individual download completed notification" options={notifChannelOptions} onChange={(v) => (draft.notify_individual = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Ongoing progress notifications</div><div class="desc">Reuse one throttled notification per active queue instead of sending per-item alerts.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.notify_progress_enabled} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Progress update interval (seconds)</div><div class="desc">Minimum spacing between progress refreshes (1–30s).</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="30" style="width: 90px;" bind:value={draft.notify_progress_interval_secs} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Quiet hours (suppress non-urgent alerts)</div><div class="desc">Silence completion and update popups during configured hours; failures still alert.</div></div>
          <div class="setting-ctrl" style="gap: 6px;">
            <input type="checkbox" bind:checked={draft.notify_quiet_hours_enabled} />
            <input class="input" type="time" style="width: 100px;" bind:value={draft.notify_quiet_start} aria-label="Quiet hours start" />
            <span class="muted">–</span>
            <input class="input" type="time" style="width: 100px;" bind:value={draft.notify_quiet_end} aria-label="Quiet hours end" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Individual download failed</div><div class="desc">Configurable alert when any download or conversion fails.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_failure} ariaLabel="Individual download failed notification" options={notifChannelOptions} onChange={(v) => (draft.notify_failure = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Entire queue completed</div><div class="desc">Enabled by default. Fires once after all active downloads settle.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_queue_complete} ariaLabel="Queue completed notification" options={notifChannelOptions} onChange={(v) => (draft.notify_queue_complete = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Download requires user attention</div><div class="desc">Enabled by default for candidate review or login/authorization holds.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_attention} ariaLabel="User attention notification" options={notifChannelOptions} onChange={(v) => (draft.notify_attention = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Playlist or release completed</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_playlist} ariaLabel="Playlist completed notification" options={notifChannelOptions} onChange={(v) => (draft.notify_playlist = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Bulk batch completed</div><div class="desc">Bulk imports and multi-item batches.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_batch} ariaLabel="Bulk batch notification" options={notifChannelOptions} onChange={(v) => (draft.notify_batch = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Social media batch completed</div><div class="desc">Instagram, Threads, Facebook, and X combined packages (ZIP/PDF/video).</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_social_batch} ariaLabel="Social batch notification" options={notifChannelOptions} onChange={(v) => (draft.notify_social_batch = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Universal / Direct / M3U8 download completed</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_universal} ariaLabel="Universal download notification" options={notifChannelOptions} onChange={(v) => (draft.notify_universal = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Conversion completed</div><div class="desc">Local file and folder conversions.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_conversion} ariaLabel="Conversion completed notification" options={notifChannelOptions} onChange={(v) => (draft.notify_conversion = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Application update available</div><div class="desc">Enabled by default when a newer signed release is found.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_app_update} ariaLabel="App update notification" options={notifChannelOptions} onChange={(v) => (draft.notify_app_update = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">External tools update available</div><div class="desc">Configurable alerts for yt-dlp, Deno, FFmpeg, and FFprobe updates.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_tool_update} ariaLabel="Tool update notification" options={notifChannelOptions} onChange={(v) => (draft.notify_tool_update = v as NotificationChannel)} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Device Connect queue received</div><div class="desc">When a paired device sends downloads for review.</div></div>
          <div class="setting-ctrl">
            <CustomSelect value={draft.notify_device_connect} ariaLabel="Device Connect notification" options={notifChannelOptions} onChange={(v) => (draft.notify_device_connect = v as NotificationChannel)} />
          </div>
        </div>
      </div>

      <div class="panel">
        <div class="section-head">
          <div>
            <h3 class="section-title">Notification Sounds</h3>
            <p class="muted" style="margin: 2px 0 0;">Played natively on a dedicated background audio thread on Windows (works while minimized and never blocks downloads).</p>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Enable notification sounds</div><div class="desc">Master switch for all alert chimes.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.sound_enabled} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Built-in / custom sound</div></div>
          <div class="setting-ctrl" style="width: 360px; gap: 8px;">
            <CustomSelect
              value={draft.sound_choice}
              flex="1"
              ariaLabel="Notification sound"
              options={[
                { value: 'soft_chime', label: 'Soft Chime (built-in)' },
                { value: 'crystal_bell', label: 'Crystal Bell (built-in)' },
                { value: 'warm_tone', label: 'Warm Tone (built-in)' },
                { value: 'subtle_drop', label: 'Subtle Drop (built-in)' },
                { value: 'custom', label: 'Custom sound file…' },
              ]}
              onChange={(v) => (draft.sound_choice = v)}
            />
            <button class="btn" onclick={previewSound} title="Preview sound at selected volume">
              <Icon name="volume" size={14} /> Preview
            </button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Sound volume</div>
            <div class="desc">Applies to built-in chimes, custom files, previews, and alerts. 0% is silent.</div>
          </div>
          <div class="setting-ctrl" style="width: 280px; gap: 10px;">
            <input
              type="range"
              min="0"
              max="100"
              step="1"
              bind:value={draft.sound_volume_percent}
              aria-label="Notification sound volume"
              style="flex: 1; accent-color: var(--accent);"
            />
            <span class="mono" style="width: 42px; text-align: right;">{draft.sound_volume_percent ?? 70}%</span>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Import custom sound (.wav, .mp3, .ogg, .m4a, .flac · max 5 MB)</div>
            <div class="desc mono" style="word-break: break-all;">{draft.custom_sound_path || 'No custom sound imported'}</div>
          </div>
          <div class="setting-ctrl" style="gap: 6px;">
            <button class="btn" onclick={pickCustomSound}>Import File…</button>
            {#if draft.custom_sound_path}
              <button class="btn btn-ghost" onclick={() => { draft.custom_sound_path = ''; if (draft.sound_choice === 'custom') draft.sound_choice = 'soft_chime'; }}>Clear</button>
            {/if}
          </div>
        </div>
        <div class="setting-row" style="align-items: flex-start;">
          <div class="setting-meta">
            <div class="name">Individual sound events</div>
            <div class="desc">Toggle sound per event directly (synced with Notifications above).</div>
          </div>
          <div class="setting-ctrl" style="display: grid; grid-template-columns: repeat(2, minmax(180px, 1fr)); gap: 6px 14px; font-size: 12.5px;">
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_queue_complete)} onchange={(e) => (draft.notify_queue_complete = toggleSoundBit(draft.notify_queue_complete, e.currentTarget.checked))} /> Queue completed</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_failure)} onchange={(e) => (draft.notify_failure = toggleSoundBit(draft.notify_failure, e.currentTarget.checked))} /> Download failed</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_attention)} onchange={(e) => (draft.notify_attention = toggleSoundBit(draft.notify_attention, e.currentTarget.checked))} /> Attention needed</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_individual)} onchange={(e) => (draft.notify_individual = toggleSoundBit(draft.notify_individual, e.currentTarget.checked))} /> Individual completed</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_batch)} onchange={(e) => (draft.notify_batch = toggleSoundBit(draft.notify_batch, e.currentTarget.checked))} /> Bulk batch completed</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_social_batch)} onchange={(e) => (draft.notify_social_batch = toggleSoundBit(draft.notify_social_batch, e.currentTarget.checked))} /> Social batch completed</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_universal)} onchange={(e) => (draft.notify_universal = toggleSoundBit(draft.notify_universal, e.currentTarget.checked))} /> Universal / M3U8</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_conversion)} onchange={(e) => (draft.notify_conversion = toggleSoundBit(draft.notify_conversion, e.currentTarget.checked))} /> Conversion completed</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_app_update)} onchange={(e) => (draft.notify_app_update = toggleSoundBit(draft.notify_app_update, e.currentTarget.checked))} /> App update</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_tool_update)} onchange={(e) => (draft.notify_tool_update = toggleSoundBit(draft.notify_tool_update, e.currentTarget.checked))} /> Tool update</label>
            <label style="display: flex; align-items: center; gap: 6px;"><input type="checkbox" checked={hasSound(draft.notify_device_connect)} onchange={(e) => (draft.notify_device_connect = toggleSoundBit(draft.notify_device_connect, e.currentTarget.checked))} /> Device Connect</label>
          </div>
        </div>
      </div>

    {:else if activeSection === 'dependencies'}
      <UpdaterPanel
        status={updateStatus}
        repoUrl={appInfo?.repo_url || 'https://github.com/IntenseSoftwares/IntenseMediaDownloader'}
        distributionChannel={appInfo?.distribution_channel || 'github'}
        dismissedVersion={draft.dismissed_update_version}
        onDismissVersion={handleDismissUpdateVersion}
        onStatusChange={onUpdateStatusChange}
      />

      <div class="panel">
        <div class="section-head">
          <div>
            <h3 class="section-title">External Media Tools (Managed Separately)</h3>
            <p class="muted" style="margin: 2px 0 0;">{depReport?.summary || 'Checking local tools…'}</p>
          </div>
          <button class="btn btn-sm" onclick={runDepCheck} disabled={checkingDeps}>
            <Icon name="refresh" size={13} /> {checkingDeps ? 'Checking…' : 'Check Tools'}
          </button>
        </div>

        <div class="table-wrap">
          <table class="data-table">
            <thead><tr><th>Tool</th><th>Installed</th><th>Latest</th><th>Source</th><th>Status</th><th>Action</th></tr></thead>
            <tbody>
              {#each depReport?.dependencies ?? [] as dep (dep.id)}
                <tr>
                  <td>
                    <div style="font-weight: 600;">{dep.name}</div>
                    <div class="muted mono" style="font-size: 11px;" title={dep.path || ''}>{dep.path || 'Not found'}</div>
                  </td>
                  <td class="mono">{dep.version || '—'}</td>
                  <td class="mono muted">{dep.latest_version || (dep.id === 'ffmpeg' || dep.id === 'ffprobe' ? 'Latest build' : '—')}</td>
                  <td><span class="badge">{dep.source}</span></td>
                  <td>
                    <span
                      class="badge {!dep.working ? 'badge-err' : dep.update_available || dep.outdated || dep.status_text.includes('offline') ? 'badge-warn' : 'badge-ok'}"
                      title={dep.detail}
                    >
                      {dep.status_text}
                    </span>
                    {#if dep.update_available && dep.version && dep.latest_version}
                      <div class="muted mono" style="font-size: 11px; margin-top: 2px;">{dep.version} → {dep.latest_version}</div>
                    {/if}
                    {#if depMessages[dep.id]}
                      <div
                        style="font-size: 11px; margin-top: 2px; color: {installingDep === dep.id ? 'var(--text-muted)' : 'var(--ok)'};"
                      >
                        {depMessages[dep.id]}
                      </div>
                    {/if}
                    {#if depErrors[dep.id]}
                      <div
                        role="alert"
                        style="font-size: 11px; color: var(--err); margin-top: 4px; word-break: break-word; line-height: 1.4;"
                      >
                        {depErrors[dep.id]}
                        <button
                          class="btn btn-ghost btn-sm"
                          style="padding: 0 4px; font-size: 10.5px; margin-left: 4px;"
                          onclick={() => clearDepError(dep.id)}
                          disabled={installingDep === dep.id}
                        >
                          Dismiss
                        </button>
                      </div>
                    {/if}
                  </td>
                  <td>
                    <button
                      class="btn btn-sm {dep.update_available || dep.outdated || !dep.working ? 'btn-primary' : ''}"
                      disabled={installingDep !== null}
                      onclick={() => installDep(dep.id)}
                    >
                      {installingDep === dep.id
                        ? (retryingDep ? 'Retrying…' : 'Installing…')
                        : depErrors[dep.id]
                          ? 'Retry'
                          : !dep.working
                            ? 'Install'
                            : dep.update_available || dep.outdated
                              ? 'Update'
                              : 'Reinstall'}
                    </button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>

      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Check app updates on startup</div><div class="desc">Checks GitHub Releases silently in the background.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.check_app_updates_on_startup} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Prompt for missing or outdated tools</div><div class="desc">Show the setup panel and one-click update banners outside Settings when required tools need attention.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.dep_auto_prompt_missing} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">External Tool Update Policy</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.dep_update_policy}
              ariaLabel="External tool update policy"
              options={[
                { value: 'notify', label: 'Notify when updates are available' },
                { value: 'auto', label: 'Automatically update (when idle)' },
                { value: 'manual', label: 'Manual updates only' },
              ]}
              onChange={(v) => (draft.dep_update_policy = v as typeof draft.dep_update_policy)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">yt-dlp Update Channel</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.ytdlp_channel}
              ariaLabel="yt-dlp update channel"
              options={[
                { value: 'stable', label: 'Stable (recommended)' },
                { value: 'nightly', label: 'Nightly (bleeding edge)' },
              ]}
              onChange={(v) => (draft.ytdlp_channel = v as typeof draft.ytdlp_channel)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Allow Intense Softwares FFmpeg fallback</div><div class="desc">Verified with SHA-256 checksums before replacing existing binaries.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.allow_intense_repo_ffmpeg_fallback} /></div>
        </div>
      </div>

      <div class="panel">
        <div class="section-head">
          <div>
            <h3 class="section-title">Optional Conversion Engines (Universal Downloader)</h3>
            <p class="muted" style="margin: 2px 0 0;">Optional tools are never downloaded automatically at startup. Existing system or WinGet installs are detected automatically.</p>
          </div>
          <button class="btn btn-sm" onclick={() => refreshOptionalEngines(true)} disabled={checkingOptional}>
            <Icon name="refresh" size={13} /> {checkingOptional ? 'Checking…' : 'Detect Engines'}
          </button>
        </div>

        <div class="table-wrap">
          <table class="data-table">
            <thead><tr><th>Engine</th><th>Version</th><th>Source</th><th>Status</th><th>What it enables</th></tr></thead>
            <tbody>
              {#each optionalEngines as eng (eng.id)}
                <tr>
                  <td>
                    <div style="font-weight: 600;">{eng.name}</div>
                    <div class="muted mono" style="font-size: 10.5px;" title={eng.path || eng.install_hint}>{eng.path || 'Not installed'}</div>
                  </td>
                  <td class="mono">{eng.version || '—'}</td>
                  <td><span class="badge">{eng.source}</span></td>
                  <td>
                    <span class="badge {eng.working ? 'badge-ok' : 'badge-warn'}">{eng.working ? 'Ready' : eng.installed ? 'Error' : 'Optional'}</span>
                  </td>
                  <td style="font-size: 11.5px;">
                    <div>{eng.enables}</div>
                    <div class="muted" style="font-size: 10.5px; margin-top: 2px;">
                      License: {eng.license} ·
                      <button class="btn btn-ghost btn-sm" style="padding: 0 3px; font-size: 10.5px;" onclick={() => api.openExternalUrl(eng.website_url)}>Official site</button>
                      {#if !eng.working} · {eng.install_hint}{/if}
                    </div>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>

      <div class="panel">
        <div class="section-head"><h3 class="section-title">Universal Downloader &amp; Converter Settings</h3></div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Max concurrent conversions</div><div class="desc">Separate from download concurrency to keep CPU/memory responsive (1–6).</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="1" max="6" style="width: 90px;" bind:value={draft.max_concurrent_conversions} oninput={() => (draft.resource_profile = 'custom')} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Keep original file after Download &amp; Convert</div><div class="desc">Originals are never removed until converted outputs pass verification.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.universal_keep_original} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Clean up temporary staging files on success</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.universal_delete_temp} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Max direct download size (MB, 0 = unlimited)</div><div class="desc">Abort downloads larger than this safety cap.</div></div>
          <div class="setting-ctrl"><input class="input" type="number" min="0" max="102400" style="width: 120px;" bind:value={draft.universal_max_download_mb} /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Allow local/private network URLs</div><div class="desc">Off by default for SSRF protection. Enable only to access your own localhost/LAN servers.</div></div>
          <div class="setting-ctrl"><input type="checkbox" bind:checked={draft.universal_allow_local_network} /></div>
        </div>
      </div>

    {:else if activeSection === 'appearance'}
      <div class="panel" style="display: flex; flex-direction: column; gap: 14px;">
        <div class="setting-row" style="padding-top: 0;">
          <div class="setting-meta">
            <div class="name">Theme Mode</div>
            <div class="desc">Choose System, Light, Dark, or translucent Liquid Glass across all accents — switches immediately with high-contrast fallbacks.</div>
          </div>
          <div class="segmented" role="group" aria-label="Theme mode">
            <button class:active={draft.theme === 'system'} onclick={() => applyAppearanceImmediately('system', draft.accent)}>System</button>
            <button class:active={draft.theme === 'light'} onclick={() => applyAppearanceImmediately('light', draft.accent)}>Light</button>
            <button class:active={draft.theme === 'dark'} onclick={() => applyAppearanceImmediately('dark', draft.accent)}>Dark</button>
            <button class:active={draft.theme === 'liquid_glass'} onclick={() => applyAppearanceImmediately('liquid_glass', draft.accent)}>Liquid Glass</button>
          </div>
        </div>

        <div>
          <div class="field-label" style="margin-bottom: 8px;">Color Theme (Light &amp; Dark variants)</div>
          <div class="swatch-grid">
            {#each themeSwatches as sw}
              <button
                class="swatch-card"
                class:active={draft.accent === sw.id}
                onclick={() => applyAppearanceImmediately(draft.theme, sw.id)}
              >
                <div style="font-weight: 600; font-size: 13px;">{sw.name}</div>
                <div class="muted" style="font-size: 11.5px;">{sw.desc}</div>
                <div style="display: flex; gap: 6px; margin-top: 2px;">
                  <div style="flex: 1;">
                    <div class="swatch-bar">
                      {#each sw.dark as c}<span style="flex: 1; background: {c};"></span>{/each}
                    </div>
                    <div class="muted" style="font-size: 10px; margin-top: 2px;">Dark</div>
                  </div>
                  <div style="flex: 1;">
                    <div class="swatch-bar">
                      {#each sw.light as c}<span style="flex: 1; background: {c};"></span>{/each}
                    </div>
                    <div class="muted" style="font-size: 10px; margin-top: 2px;">Light</div>
                  </div>
                </div>
              </button>
            {/each}
          </div>
        </div>

        <div style="border-top: 1px solid var(--border); padding-top: 10px;" data-tour="settings-accessibility">
          <div class="setting-row">
            <div class="setting-meta"><div class="name">High Contrast Mode</div><div class="desc">Strong WCAG AA/AAA borders, high-visibility focus rings, and forced-colors compatibility.</div></div>
            <div class="setting-ctrl">
              <input
                type="checkbox"
                bind:checked={draft.high_contrast}
                onchange={() => onSave(JSON.parse(JSON.stringify($state.snapshot(draft))))}
              />
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-meta"><div class="name">Reduced Motion</div><div class="desc">Minimize animations and transitions across the interface.</div></div>
            <div class="setting-ctrl">
              <input
                type="checkbox"
                bind:checked={draft.reduced_motion}
                onchange={() => onSave(JSON.parse(JSON.stringify($state.snapshot(draft))))}
              />
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-meta"><div class="name">Text &amp; UI Scale (%)</div><div class="desc">Adjust base text scaling from 90% to 150%.</div></div>
            <div class="setting-ctrl">
              <input
                class="input"
                type="number"
                min="90"
                max="150"
                step="5"
                style="width: 90px;"
                bind:value={draft.ui_scale_percent}
                onchange={() => onSave(JSON.parse(JSON.stringify($state.snapshot(draft))))}
              />
            </div>
          </div>
        </div>
      </div>

    {:else if activeSection === 'advanced'}
      <div class="panel">
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Logging Level</div></div>
          <div class="setting-ctrl">
            <CustomSelect
              value={draft.log_level}
              ariaLabel="Logging level"
              options={[
                { value: 'DEBUG', label: 'DEBUG' },
                { value: 'INFO', label: 'INFO' },
                { value: 'WARNING', label: 'WARNING' },
                { value: 'ERROR', label: 'ERROR' },
              ]}
              onChange={(v) => (draft.log_level = v)}
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom yt-dlp Executable</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.ytdlp_path} placeholder="Auto-detect" />
            <button class="btn" onclick={() => pickFile('ytdlp_path')}>File</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom Deno Executable</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.deno_path} placeholder="Auto-detect" />
            <button class="btn" onclick={() => pickFile('deno_path')}>File</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom FFmpeg / FFprobe Directory</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.ffmpeg_dir} placeholder="Auto-detect" />
            <button class="btn" onclick={() => pickDir('ffmpeg_dir')}>Folder</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom 7-Zip Executable (optional)</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.sevenzip_path} placeholder="Auto-detect" />
            <button class="btn" onclick={() => pickFile('sevenzip_path')}>File</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom Pandoc Executable (optional)</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.pandoc_path} placeholder="Auto-detect" />
            <button class="btn" onclick={() => pickFile('pandoc_path')}>File</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom LibreOffice soffice.exe (optional)</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.libreoffice_path} placeholder="Auto-detect" />
            <button class="btn" onclick={() => pickFile('libreoffice_path')}>File</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Custom libvips vips.exe (optional)</div></div>
          <div class="setting-ctrl" style="width: 340px;">
            <input class="input" bind:value={draft.libvips_path} placeholder="Auto-detect" />
            <button class="btn" onclick={() => pickFile('libvips_path')}>File</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">HTTP/SOCKS Proxy (optional)</div></div>
          <div class="setting-ctrl"><input class="input" bind:value={draft.proxy_url} placeholder="http://127.0.0.1:8080" /></div>
        </div>
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">Application Data Directory</div>
            <div class="desc mono">{appInfo?.data_dir || '—'}</div>
          </div>
          <div class="setting-ctrl">
            <button class="btn" onclick={() => appInfo && api.openFolder(appInfo.data_dir)}>Open Folder</button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-meta"><div class="name">Artwork &amp; Temporary Cache</div><div class="desc">{formatBytes(cacheSize)} currently used.</div></div>
          <div class="setting-ctrl"><button class="btn" onclick={clearCaches}>Clear Cache</button></div>
        </div>
      </div>

      <div class="panel">
        <div class="section-head">
          <h3 class="section-title">Diagnostic Logs</h3>
          <div class="row">
            <input class="input" style="width: 180px;" bind:value={logFilter} placeholder="Filter logs…" oninput={refreshLogs} />
            <button class="btn btn-sm" onclick={refreshLogs}>Refresh</button>
            <button class="btn btn-danger btn-sm" onclick={async () => { await api.clearLogs(); logs = []; }}>Clear</button>
          </div>
        </div>
        <div class="table-wrap" style="max-height: 280px; overflow-y: auto;">
          <table class="data-table">
            <thead><tr><th>Time</th><th>Level</th><th>Category</th><th>Message</th></tr></thead>
            <tbody>
              {#each logs.slice().reverse() as ev}
                <tr>
                  <td class="mono muted" style="white-space: nowrap; font-size: 11px;">{ev.timestamp.slice(11, 19)}</td>
                  <td><span class="badge {ev.level === 'ERROR' ? 'badge-err' : ev.level === 'WARNING' ? 'badge-warn' : 'badge-info'}">{ev.level}</span></td>
                  <td class="muted">{ev.category}</td>
                  <td class="mono" style="font-size: 11.5px; word-break: break-word;">{ev.message}{ev.details ? ` — ${ev.details}` : ''}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>

    {:else if activeSection === 'tutorials'}
      <div class="panel" style="display: flex; flex-direction: column; gap: 12px;">
        <div class="section-head" style="margin-bottom: 0;">
          <div>
            <h3 class="section-title"><Icon name="compass" size={14} /> Complete Application Tour</h3>
            <p class="muted" style="margin: 2px 0 0;">
              Walks through all 9 sections of Intense Media Downloader in strict top-to-bottom order.
              {#if tutorialState.full_tutorial_completed}
                <strong style="color: var(--ok);">Completed</strong>
              {:else}
                {tutorialState.completed_tutorials.length} of {PAGE_TUTORIALS.length} page tutorial(s) completed
              {/if}
            </p>
          </div>
          <button class="btn btn-primary" onclick={onStartFullTour}>
            <Icon name="compass" size={14} /> {tutorialState.full_tutorial_completed ? 'Replay Full Tour' : 'Start Complete Application Tour'}
          </button>
        </div>
        <div class="row-wrap" style="border-top: 1px solid var(--border); padding-top: 10px; justify-content: space-between;">
          <span class="muted">
            First-launch prompt: {tutorialState.first_run_completed ? (tutorialState.initial_tutorial_choice === 'started' ? 'Started on first launch' : 'Skipped on first launch') : 'Will show on next launch'}
          </span>
          <div class="row">
            <button class="btn btn-sm" onclick={async () => { await onResetTutorials(false); setNote('All tutorial completion flags cleared.', 'ok'); }}>
              Restart All Tutorials
            </button>
            <button class="btn btn-sm" onclick={async () => { await onResetTutorials(true); setNote('First-launch welcome prompt will show again on next restart.', 'ok'); }}>
              Reset First-Launch Prompt
            </button>
          </div>
        </div>
      </div>

      <div class="panel">
        <div class="section-head">
          <h3 class="section-title">Page Tutorials</h3>
          <span class="muted" style="font-size: 11.5px;">Launch or replay any section's guided walkthrough</span>
        </div>
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr><th>Section</th><th>What it covers</th><th>Status</th><th>Action</th></tr>
            </thead>
            <tbody>
              {#each PAGE_TUTORIALS as pt (pt.page)}
                {@const isDone = tutorialState.completed_tutorials.includes(pt.page)}
                <tr>
                  <td style="font-weight: 500; white-space: nowrap;">{pt.label}</td>
                  <td class="muted">{pt.shortDesc}</td>
                  <td>
                    <span class="badge {isDone ? 'badge-ok' : ''}">{isDone ? 'Completed' : 'Not started'}</span>
                  </td>
                  <td>
                    <button class="btn btn-sm" onclick={() => onStartPageTutorial(pt.page)}>
                      {isDone ? 'Replay' : 'Start'}
                    </button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>

    {:else if activeSection === 'about'}
      <div class="panel" style="display: flex; align-items: center; gap: 16px;">
        <img src={imdIcon} alt="Intense Media Downloader" style="width: 64px; height: 64px; border-radius: 14px;" />
        <div style="flex: 1;">
          <h2 style="margin: 0; font-size: 18px;">{appInfo?.app_name || 'Intense Media Downloader'}</h2>
          <div class="muted" style="margin-top: 2px;">
            Version {appInfo?.version || '7.1.0'} · Author: Parijat Das, {appInfo?.company_name || 'Intense Softwares'}
          </div>
          <div class="row-wrap" style="margin-top: 10px;">
            <button class="btn btn-sm" onclick={() => api.openExternalUrl(appInfo?.website_url || 'https://intensesoftwares.github.io/IntenseSoftwares/')}>
              <Icon name="external" size={13} /> Official Website
            </button>
            <button class="btn btn-sm" onclick={() => api.openExternalUrl(appInfo?.repo_url || 'https://github.com/IntenseSoftwares/IntenseMediaDownloader')}>
              <Icon name="external" size={13} /> GitHub Repository
            </button>
          </div>
        </div>
      </div>

      <UpdaterPanel
        status={updateStatus}
        repoUrl={appInfo?.repo_url || 'https://github.com/IntenseSoftwares/IntenseMediaDownloader'}
        distributionChannel={appInfo?.distribution_channel || 'github'}
        dismissedVersion={draft.dismissed_update_version}
        onDismissVersion={handleDismissUpdateVersion}
        onStatusChange={onUpdateStatusChange}
      />

      <div class="panel" aria-labelledby="other-editions-heading">
        <div class="section-head">
          <h3 id="other-editions-heading" class="section-title"><Icon name="devices" size={14} /> Also Available on Android</h3>
        </div>
        <p class="muted" style="margin: 0 0 10px; line-height: 1.55;">
          Get <strong>Intense Media Downloader</strong> on Android via Google Play Store. While testing access is active, follow these three steps to install:
        </p>
        <ol class="muted" style="margin: 0 0 12px; padding-left: 20px; line-height: 1.65;">
          <li>Join the Google Group first.</li>
          <li>Visit the testing opt-in page to register your Google account.</li>
          <li>Wait about a minute, then open the Google Play Store listing to install.</li>
        </ol>
        <div class="row-wrap">
          <button
            type="button"
            class="btn btn-sm btn-primary"
            onclick={() => api.openExternalUrl('https://groups.google.com/g/intensemediadownloader')}
          >
            <Icon name="external" size={13} /> 1. Join Google Group
          </button>
          <button
            type="button"
            class="btn btn-sm"
            onclick={() => api.openExternalUrl('https://play.google.com/apps/testing/com.intensesoftwares.intensemediadownloader')}
          >
            <Icon name="external" size={13} /> 2. Opt In for Testing
          </button>
          <button
            type="button"
            class="btn btn-sm"
            onclick={() => api.openExternalUrl('https://play.google.com/store/apps/details?id=com.intensesoftwares.intensemediadownloader')}
          >
            <Icon name="external" size={13} /> 3. Open Play Store
          </button>
        </div>
      </div>

      <div class="panel">
        <div class="section-head"><h3 class="section-title"><Icon name="shield" size={14} /> Privacy &amp; Local Storage</h3></div>
        <p class="muted" style="margin: 0; line-height: 1.55;">
          Intense Media Downloader includes <strong>no analytics, no telemetry, and no cloud accounts</strong>.
          Your download history, settings, artwork cache, logs, and optional sanitized cookie profiles remain strictly
          local inside <span class="mono">{appInfo?.data_dir || '%APPDATA%\\Intense Media Downloader'}</span>.
          Cookie values are never sent to Spotify hosts, displayed, logged, or transmitted to Intense Softwares.
        </p>
      </div>

      <div class="panel">
        <div class="section-head"><h3 class="section-title">License &amp; Third-Party Notices</h3></div>
        <div class="muted" style="line-height: 1.6;">
          • <strong>Intense Media Downloader</strong> (original source &amp; docs) — MIT Attribution License (credit required: <strong>Parijat Das, Intense Softwares</strong>)<br />
          • <strong>Tauri 2, Svelte 5, Vite, TypeScript</strong> — MIT / Apache-2.0<br />
          • <strong>Rust crates</strong> (tokio, reqwest, rusqlite, lofty, image, ico, scraper, tracing) — MIT / Apache-2.0 / ISC<br />
          • <strong>yt-dlp</strong> (external binary) — The Unlicense<br />
          • <strong>Deno</strong> (external binary) — MIT<br />
          • <strong>FFmpeg / FFprobe</strong> (external binary) — LGPL 2.1+ / GPL 2+ depending on build<br />
          See <span class="mono">LICENSE</span>, <span class="mono">NOTICE.md</span>, and <span class="mono">THIRD_PARTY_NOTICES.md</span> in the repository for full terms and attributions.
        </div>
      </div>
    {/if}
  </div>
</div>

{#if showBrowserCookieModal}
  <BrowserCookieImportModal
    initialScopes={browserCookieScopes}
    onImported={handleBrowserSocialImported}
    onFallbackToNetscape={() => {
      showBrowserCookieModal = false;
      importSocialCookie();
    }}
    onClose={() => (showBrowserCookieModal = false)}
  />
{/if}

<XSignInModal
  open={showXSignInModal}
  onClose={() => (showXSignInModal = false)}
  onImported={async (prof) => {
    cookies = await api.listCookieProfiles();
    setNote(`Imported X session "${prof.label}" (enabled automatically).`, 'ok');
  }}
  onOpenBrowserImport={() => {
    browserCookieScopes = ['x'];
    showBrowserCookieModal = true;
  }}
/>
