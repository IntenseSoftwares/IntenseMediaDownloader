import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  ActivityJob,
  ActivitySummary,
  AppInfo,
  AppSettings,
  AppUpdateStatus,
  BrowserImportResult,
  BrowserKind,
  BrowserProfileInfo,
  BrowserRunningStatus,
  BulkExtractResult,
  BulkImportDetail,
  BulkImportItem,
  BulkImportRecord,
  BulkQueueRequest,
  BulkQueueResult,
  CollectionMetadata,
  ConversionCapability,
  ConversionPreset,
  CookieProfile,
  DependencyReport,
  DeviceConnectStatus,
  DependencyStatus,
  DirectAudioQueueResult,
  DirectDownloadJob,
  DirectInspectResult,
  DownloadMode,
  DuplicateGroup,
  LibraryEntry,
  LocalConvertRequest,
  LocalFileInspectResult,
  LogEvent,
  MatchCandidate,
  NotifyEventPayload,
  OptionalEngineStatus,
  PairedDeviceView,
  ParsedInput,
  PreviewResult,
  SessionManifest,
  SocialBatchRecord,
  SocialBatchRequest,
  SocialDetectedUrl,
  SocialDownloadJob,
  SocialEnqueueResult,
  SocialPostPreview,
  SocialResolveBatchResult,
  SocialScope,
  SocialSessionVerificationResult,
  TagVerificationResult,
  TrackJob,
  TrackMetadata,
  TransferQueueItem,
  TransferRecord,
  TutorialState,
  UniversalDownloadRequest,
  UniversalInspectResult,
  UniversalJob,
} from './types';

export const api = {
  getAppInfo: () => invoke<AppInfo>('get_app_info'),
  getSettings: () => invoke<AppSettings>('get_settings'),
  saveSettings: (next: AppSettings) => invoke<AppSettings>('save_settings', { next }),
  getActivitySummary: () => invoke<ActivitySummary>('get_activity_summary'),

  // Unified Activity Manager (all providers)
  activityList: (limit = 1000) => invoke<ActivityJob[]>('activity_list', { limit }),
  activityListFailed: (limit = 500) => invoke<ActivityJob[]>('activity_list_failed', { limit }),
  activityListHistory: (limit = 1000) => invoke<ActivityJob[]>('activity_list_history', { limit }),
  activityGetDetails: (id: string) => invoke<ActivityJob | null>('activity_get_details', { id }),
  activityPause: (id: string) => invoke<void>('activity_pause', { id }),
  activityResume: (id: string) => invoke<void>('activity_resume', { id }),
  activityCancel: (id: string) => invoke<void>('activity_cancel', { id }),
  activityRetry: (id: string) => invoke<void>('activity_retry', { id }),
  activityRetryBulk: (ids: string[]) => invoke<number>('activity_retry_bulk', { ids }),
  activityRetryAllFailed: () => invoke<number>('activity_retry_all_failed'),
  activityRemove: (id: string) => invoke<boolean>('activity_remove', { id }),
  activityRemoveBulk: (ids: string[]) => invoke<number>('activity_remove_bulk', { ids }),
  activityClearByStatus: (statuses: string[]) =>
    invoke<number>('activity_clear_by_status', { statuses }),
  activityClearHistory: () => invoke<number>('activity_clear_history'),
  activityPauseAll: () => invoke<void>('activity_pause_all'),
  activityCancelAll: () => invoke<void>('activity_cancel_all'),
  activityDeleteFile: (id: string) => invoke<boolean>('activity_delete_file', { id }),

  // Guided Tutorials
  getTutorialState: () => invoke<TutorialState>('get_tutorial_state'),
  saveTutorialState: (next: TutorialState) => invoke<TutorialState>('save_tutorial_state', { next }),
  resetTutorialState: (resetFirstRun = false) =>
    invoke<TutorialState>('reset_tutorial_state', { resetFirstRun }),
  readClipboardText: () => invoke<string | null>('read_clipboard_text_explicit'),
  readClipboardUrlIfEnabled: () => invoke<string | null>('read_clipboard_url_if_enabled'),
  writeClipboardText: (text: string) => invoke<void>('write_clipboard_text', { text }),
  previewFilename: (template: string, format: string, mode: DownloadMode) =>
    invoke<string>('preview_filename', { template, format, mode }),

  classifyInputs: (rawText: string, mode: DownloadMode) =>
    invoke<ParsedInput[]>('classify_inputs', { rawText, mode }),

  // Bulk Import (Telegram exports, pasted text, batch URLs)
  bulkExtractFromPath: (path: string, mode: DownloadMode) =>
    invoke<BulkExtractResult>('bulk_extract_from_path', { path, mode }),
  bulkExtractFromText: (text: string, mode: DownloadMode, sourceLabel?: string | null) =>
    invoke<BulkExtractResult>('bulk_extract_from_text', {
      text,
      mode,
      sourceLabel: sourceLabel ?? null,
    }),
  bulkResolveItemMetadata: (item: BulkImportItem, mode: DownloadMode) =>
    invoke<BulkImportItem>('bulk_resolve_item_metadata', { item, mode }),
  bulkSubmitImport: (request: BulkQueueRequest) =>
    invoke<BulkQueueResult>('bulk_submit_import', { request }),
  bulkListImports: (limit = 100) =>
    invoke<BulkImportRecord[]>('bulk_list_imports', { limit }),
  bulkGetImport: (importId: string) =>
    invoke<BulkImportDetail | null>('bulk_get_import', { importId }),
  bulkDeleteImports: (importIds: string[]) =>
    invoke<number>('bulk_delete_imports', { importIds }),
  bulkClearImports: () => invoke<number>('bulk_clear_imports'),

  resolvePreview: (
    rawInput: string,
    mode: DownloadMode,
    selectedChannelTab?: string | null,
    forceRefresh = false,
  ) =>
    invoke<PreviewResult>('resolve_preview', {
      rawInput,
      mode,
      selectedChannelTab: selectedChannelTab ?? null,
      forceRefresh,
    }),

  queueCollection: (
    collection: CollectionMetadata,
    selectedIndices?: number[] | null,
    selectedPlaylistIds?: string[] | null,
    selectedFormatId?: string | null,
  ) =>
    invoke<SessionManifest>('queue_collection', {
      collection,
      selectedIndices: selectedIndices ?? null,
      selectedPlaylistIds: selectedPlaylistIds ?? null,
      selectedFormatId: selectedFormatId ?? null,
    }),

  queueDirectAudio: (rawInputs: string[]) =>
    invoke<DirectAudioQueueResult>('queue_direct_audio', { rawInputs }),

  pauseJob: (jobId: string) => invoke<void>('pause_job', { jobId }),
  cancelJob: (jobId: string) => invoke<void>('cancel_job', { jobId }),
  pauseAll: () => invoke<void>('pause_all'),
  cancelAll: () => invoke<void>('cancel_all'),
  retryJob: (jobId: string) => invoke<void>('retry_job', { jobId }),
  retryJobsBulk: (jobIds: string[]) => invoke<number>('retry_jobs_bulk', { jobIds }),
  retryAllFailed: () => invoke<number>('retry_all_failed'),
  removeJobs: (jobIds: string[]) => invoke<number>('remove_jobs', { jobIds }),
  clearJobsByStatus: (statuses: string[]) => invoke<number>('clear_jobs_by_status', { statuses }),
  deleteSessions: (sessionIds: string[]) => invoke<number>('delete_sessions', { sessionIds }),
  clearHistory: () => invoke<number>('clear_history'),
  deleteDownloadedFile: (jobId: string) => invoke<boolean>('delete_downloaded_file', { jobId }),
  resumeInterruptedQueue: () => invoke<number>('resume_interrupted_queue'),

  approveCandidate: (
    jobId: string,
    candidate: MatchCandidate,
    authorized: boolean,
    remember: boolean,
  ) => invoke<void>('approve_candidate', { jobId, candidate, authorized, remember }),
  approveExactSourceAudio: (jobId: string) =>
    invoke<TrackJob>('approve_exact_source_audio', { jobId }),

  listSessions: (limit = 200) => invoke<SessionManifest[]>('list_sessions', { limit }),
  getSession: (sessionId: string) => invoke<SessionManifest | null>('get_session', { sessionId }),
  listRecentJobs: (limit = 500) => invoke<TrackJob[]>('list_recent_jobs', { limit }),
  listFailedJobs: (limit = 500) => invoke<TrackJob[]>('list_failed_jobs', { limit }),

  listLogs: (level?: string, category?: string, search?: string, limit = 400) =>
    invoke<LogEvent[]>('list_logs', {
      level: level ?? null,
      category: category ?? null,
      search: search ?? null,
      limit,
    }),
  clearLogs: () => invoke<void>('clear_logs'),
  openFolder: (path: string) => invoke<void>('open_folder', { path }),
  openExternalUrl: (url: string) => invoke<void>('open_external_url', { url }),
  getSoundDataUri: (choice: string, customPath?: string | null) =>
    invoke<string>('get_sound_data_uri', { choice, customPath: customPath ?? null }),
  playNotificationSound: (choice: string, customPath: string | null, volumePercent: number) =>
    invoke<boolean>('play_notification_sound', {
      choice,
      customPath: customPath ?? null,
      volumePercent,
    }),
  importCustomSoundFile: (path: string) =>
    invoke<string>('import_custom_sound_file', { path }),
  restoreNotificationDefaults: () =>
    invoke<AppSettings>('restore_notification_defaults_cmd'),

  // Device Connect (local-network pairing & queue transfer)
  dcGetStatus: () => invoke<DeviceConnectStatus>('dc_get_status'),
  dcEnable: (deviceName: string, pin?: string | null, port?: number | null) =>
    invoke<DeviceConnectStatus>('dc_enable', {
      deviceName,
      pin: pin ?? null,
      port: port ?? null,
    }),
  dcDisable: () => invoke<DeviceConnectStatus>('dc_disable'),
  dcUpdateName: (name: string) => invoke<DeviceConnectStatus>('dc_update_name', { name }),
  dcChangePin: (newPin: string) => invoke<DeviceConnectStatus>('dc_change_pin', { newPin }),
  dcSetAutoAcceptPairing: (enabled: boolean) =>
    invoke<DeviceConnectStatus>('dc_set_auto_accept_pairing', { enabled }),
  dcSetDeviceAutoAcceptDownloads: (deviceId: string, enabled: boolean) =>
    invoke<DeviceConnectStatus>('dc_set_device_auto_accept_downloads', { deviceId, enabled }),
  dcPairDevice: (
    deviceId: string,
    pin: string,
    host?: string | null,
    port?: number | null,
  ) =>
    invoke<PairedDeviceView>('dc_pair_device', {
      deviceId,
      pin,
      host: host ?? null,
      port: port ?? null,
    }),
  dcRespondPairing: (requestId: string, accept: boolean) =>
    invoke<void>('dc_respond_pairing', { requestId, accept }),
  dcRemoveDevice: (deviceId: string) => invoke<boolean>('dc_remove_device', { deviceId }),
  dcPingDevice: (deviceId: string) => invoke<boolean>('dc_ping_device', { deviceId }),
  dcSendQueue: (
    deviceId: string,
    items: TransferQueueItem[],
    transferId?: string | null,
  ) =>
    invoke<TransferRecord>('dc_send_queue', {
      deviceId,
      items,
      transferId: transferId ?? null,
    }),
  dcAcceptIncomingTransfer: (transferId: string) =>
    invoke<TransferRecord>('dc_accept_incoming_transfer', { transferId }),
  dcRejectIncomingTransfer: (transferId: string) =>
    invoke<TransferRecord>('dc_reject_incoming_transfer', { transferId }),
  dcClearTransferHistory: () => invoke<void>('dc_clear_transfer_history'),

  // M3U8 / Direct Downloads
  directInspectUrl: (url: string) => invoke<DirectInspectResult>('direct_inspect_url', { url }),
  directEnqueue: (
    url: string,
    destinationDir?: string | null,
    variantIndex?: number | null,
    filenameOverride?: string | null,
  ) =>
    invoke<DirectDownloadJob>('direct_enqueue', {
      url,
      destinationDir: destinationDir ?? null,
      variantIndex: variantIndex ?? null,
      filenameOverride: filenameOverride ?? null,
    }),
  directListDownloads: (limit = 200) =>
    invoke<DirectDownloadJob[]>('direct_list_downloads', { limit }),
  directPause: (id: string) => invoke<void>('direct_pause', { id }),
  directCancel: (id: string) => invoke<void>('direct_cancel', { id }),
  directRetry: (id: string) => invoke<DirectDownloadJob>('direct_retry', { id }),
  directRemoveBulk: (ids: string[]) => invoke<number>('direct_remove_bulk', { ids }),
  directClearHistory: () => invoke<number>('direct_clear_history'),

  // Universal Downloader & Converter
  universalInspectUrl: (url: string, cursor?: string | null, maxItems?: number | null) =>
    invoke<UniversalInspectResult>('universal_inspect_url', {
      url,
      cursor: cursor ?? null,
      maxItems: maxItems ?? null,
    }),
  universalCancelDiscovery: () => invoke<void>('universal_cancel_discovery'),
  universalWriteSidecar: (payload: {
    destinationDir: string;
    filename: string;
    title?: string | null;
    creator?: string | null;
    permalink: string;
    width?: number | null;
    height?: number | null;
    pageIndex?: number | null;
    publishedAt?: string | null;
  }) =>
    invoke<string>('universal_write_sidecar', {
      destinationDir: payload.destinationDir,
      filename: payload.filename,
      title: payload.title ?? null,
      creator: payload.creator ?? null,
      permalink: payload.permalink,
      width: payload.width ?? null,
      height: payload.height ?? null,
      pageIndex: payload.pageIndex ?? null,
      publishedAt: payload.publishedAt ?? null,
    }),
  universalInspectLocalFile: (path: string) =>
    invoke<LocalFileInspectResult>('universal_inspect_local_file', { path }),
  universalScanLocalFolder: (folder: string) =>
    invoke<LocalFileInspectResult[]>('universal_scan_local_folder', { folder }),
  universalListPresets: () => invoke<ConversionPreset[]>('universal_list_presets'),
  universalListValidOutputs: (inputFormat: string, includeUnavailable = false) =>
    invoke<ConversionCapability[]>('universal_list_valid_outputs', {
      inputFormat,
      includeUnavailable,
    }),
  universalCheckOptionalEngines: (forceRefresh = false) =>
    invoke<OptionalEngineStatus[]>('universal_check_optional_engines', { forceRefresh }),
  universalEnqueueDownload: (request: UniversalDownloadRequest) =>
    invoke<UniversalJob>('universal_enqueue_download', { request }),
  universalEnqueueLocalConvert: (request: LocalConvertRequest) =>
    invoke<UniversalJob>('universal_enqueue_local_convert', { request }),
  universalListJobs: (limit = 300) => invoke<UniversalJob[]>('universal_list_jobs', { limit }),
  universalPause: (id: string) => invoke<void>('universal_pause', { id }),
  universalCancel: (id: string) => invoke<void>('universal_cancel', { id }),
  universalRetry: (id: string) => invoke<UniversalJob>('universal_retry', { id }),
  universalRemoveBulk: (ids: string[]) => invoke<number>('universal_remove_bulk', { ids }),
  universalClearHistory: () => invoke<number>('universal_clear_history'),

  // Social Media Downloader (Instagram, Threads, Facebook)
  socialDetectUrls: (rawText: string) =>
    invoke<[SocialDetectedUrl[], string[]]>('social_detect_urls', { rawText }),
  socialResolveText: (
    rawText: string,
    forceRefresh = false,
    allowAuthenticatedRetry = true,
  ) =>
    invoke<SocialResolveBatchResult>('social_resolve_text', {
      rawText,
      forceRefresh,
      allowAuthenticatedRetry,
    }),
  socialRetryWithAuthorizedSession: (url: string) =>
    invoke<SocialPostPreview>('social_retry_with_authorized_session', { url }),
  socialEnqueueBatch: (request: SocialBatchRequest) =>
    invoke<SocialEnqueueResult>('social_enqueue_batch', { request }),
  socialListJobs: (limit = 300) => invoke<SocialDownloadJob[]>('social_list_jobs', { limit }),
  socialListBatches: (limit = 100) =>
    invoke<SocialBatchRecord[]>('social_list_batches', { limit }),
  socialCancelJob: (jobId: string) => invoke<void>('social_cancel_job', { jobId }),
  socialRetryJob: (jobId: string) => invoke<SocialDownloadJob>('social_retry_job', { jobId }),
  socialRemoveJobs: (ids: string[]) => invoke<number>('social_remove_jobs', { ids }),
  socialClearHistory: () => invoke<number>('social_clear_history'),
  socialClearPreviewCache: () => invoke<number>('social_clear_preview_cache'),
  socialClearSessions: () => invoke<number>('social_clear_sessions'),

  // Music Library
  listLibrary: () => invoke<LibraryEntry[]>('list_library'),
  scanLibrary: (dir?: string) => invoke<LibraryEntry[]>('scan_library', { dir: dir ?? null }),
  detectLibraryDuplicates: () => invoke<DuplicateGroup[]>('detect_library_duplicates'),
  updateLibraryTags: (
    filePath: string,
    track: TrackMetadata,
    artworkSource: string | null,
    confirmed: boolean,
  ) =>
    invoke<TagVerificationResult>('update_library_tags', {
      filePath,
      track,
      artworkSource,
      confirmed,
    }),
  renameLibraryFile: (entry: LibraryEntry, template: string | null, confirmed: boolean) =>
    invoke<string>('rename_library_file', { entry, template, confirmed }),
  repairLibraryEntry: (entry: LibraryEntry, confirmed: boolean) =>
    invoke<TagVerificationResult>('repair_library_entry', { entry, confirmed }),

  // Cookies
  listCookieProfiles: () => invoke<CookieProfile[]>('list_cookie_profiles'),
  importCookieFile: (path: string, label: string) =>
    invoke<CookieProfile>('import_cookie_file', { path, label }),
  importSocialCookieFile: (path: string, label: string, scopes?: SocialScope[]) =>
    invoke<CookieProfile>('import_social_cookie_file', {
      path,
      label,
      scopes: scopes ?? null,
    }),
  browserCookieListProfiles: () =>
    invoke<BrowserProfileInfo[]>('browser_cookie_list_profiles'),
  browserCookieCheckRunning: (browser: BrowserKind) =>
    invoke<BrowserRunningStatus>('browser_cookie_check_running', { browser }),
  importSocialBrowserCookies: (
    browser: BrowserKind,
    profileId: string,
    scopes: SocialScope[],
    consentGranted: boolean,
    label: string,
  ) =>
    invoke<BrowserImportResult>('import_social_browser_cookies', {
      browser,
      profileId,
      scopes,
      consentGranted,
      label,
    }),
  socialVerifySession: (profileId?: string | null, postUrl?: string | null) =>
    invoke<SocialSessionVerificationResult>('social_verify_session', {
      profileId: profileId ?? null,
      postUrl: postUrl ?? null,
    }),
  testCookieProfile: (profileId: string) =>
    invoke<CookieProfile>('test_cookie_profile', { profileId }),
  removeCookieProfile: (profileId: string) =>
    invoke<void>('remove_cookie_profile', { profileId }),
  renameCookieProfile: (profileId: string, label: string) =>
    invoke<CookieProfile>('rename_cookie_profile', { profileId, label }),
  setCookieProfileEnabled: (profileId: string, enabled: boolean) =>
    invoke<CookieProfile>('set_cookie_profile_enabled', { profileId, enabled }),
  reorderCookieProfiles: (orderedIds: string[]) =>
    invoke<CookieProfile[]>('reorder_cookie_profiles', { orderedIds }),

  // Dependencies
  getCachedDependencies: () => invoke<DependencyReport | null>('get_cached_dependencies'),
  checkDependencies: (forceRemote = false) =>
    invoke<DependencyReport>('check_dependencies', { forceRemote }),
  installDependency: (depId: string) =>
    invoke<DependencyStatus>('install_dependency', { depId }),
  installRecommendedDependencies: (depIds: string[]) =>
    invoke<DependencyReport>('install_recommended_dependencies', { depIds }),
  cancelDependencyInstall: () => invoke<void>('cancel_dependency_install'),
  clearCaches: () => invoke<number>('clear_caches'),

  // v7.0.0 System metrics, discovery, tray, X & generic media-page adapters
  getSystemMetrics: () => invoke<import('./types').SystemMetricsSnapshot>('get_system_metrics'),
  getDiscoverySnapshots: () =>
    invoke<import('./types').CollectionDiscoverySnapshot[]>('get_discovery_snapshots'),
  activityListPage: (limit = 100, offset = 0) =>
    invoke<TrackJob[]>('activity_list_page', { limit, offset }),
  appExitExplicit: () => invoke<void>('app_exit_explicit'),
  socialResolveGenericPage: (url: string, paginate = false) =>
    invoke<import('./types').EnumerationPageResult>('social_resolve_generic_page', { url, paginate }),
  socialOpenXLoginWindow: () => invoke<void>('social_open_x_login_window'),
  socialClearXSession: () => invoke<number>('social_clear_x_session'),
  socialEnumerateXProfile: (opts: {
    url: string;
    mode?: 'all_posts_and_reposts' | 'media_tab_only' | 'single_post';
    mediaFilter?: 'all' | 'images' | 'videos' | 'gifs';
    includeReplies?: boolean;
    includeQuotes?: boolean;
    maxItems?: number;
    resumeFromSaved?: boolean;
    cursorOverride?: string | null;
  }) =>
    invoke<import('./types').EnumerationPageResult>('social_enumerate_x_profile', {
      url: opts.url,
      mode: opts.mode ?? null,
      mediaFilter: opts.mediaFilter ?? null,
      includeReplies: opts.includeReplies ?? false,
      includeQuotes: opts.includeQuotes ?? true,
      maxItems: opts.maxItems ?? null,
      resumeFromSaved: opts.resumeFromSaved ?? false,
      cursorOverride: opts.cursorOverride ?? null,
    }),
  socialCancelXDiscovery: (handle: string) =>
    invoke<boolean>('social_cancel_x_discovery', { handle }),

  // v7.1.0 Resource Profiles
  getResourceProfileInfo: () =>
    invoke<import('./types').HardwareProfileRecommendation>('get_resource_profile_info'),
  applyResourceProfile: (profile: import('./types').ResourceProfileId, markPrompted = false) =>
    invoke<AppSettings>('apply_resource_profile', { profile, markPrompted }),

  // App Updater (separate from dependency updates!)
  getAppUpdateStatus: () => invoke<AppUpdateStatus>('get_app_update_status'),
  checkAppUpdate: () => invoke<AppUpdateStatus>('check_app_update'),
  cancelAppUpdate: () => invoke<AppUpdateStatus>('cancel_app_update'),
  installAppUpdate: () => invoke<AppUpdateStatus>('install_app_update'),
};

export function onJobUpdated(cb: (job: TrackJob) => void): Promise<UnlistenFn> {
  return listen<TrackJob>('job-updated', (ev) => cb(ev.payload));
}

export function onSessionUpdated(cb: (manifest: SessionManifest) => void): Promise<UnlistenFn> {
  return listen<SessionManifest>('session-updated', (ev) => cb(ev.payload));
}

export function onDirectJobUpdated(cb: (job: DirectDownloadJob) => void): Promise<UnlistenFn> {
  return listen<DirectDownloadJob>('direct-job-updated', (ev) => cb(ev.payload));
}

export function onLogEvent(cb: (ev: LogEvent) => void): Promise<UnlistenFn> {
  return listen<LogEvent>('log-event', (ev) => cb(ev.payload));
}

export function onDepsUpdated(cb: (rep: DependencyReport) => void): Promise<UnlistenFn> {
  return listen<DependencyReport>('deps-updated', (ev) => cb(ev.payload));
}

export function onUpdaterStatus(cb: (status: AppUpdateStatus) => void): Promise<UnlistenFn> {
  return listen<AppUpdateStatus>('updater-status', (ev) => cb(ev.payload));
}

export function onNotifyEvent(cb: (ev: NotifyEventPayload) => void): Promise<UnlistenFn> {
  return listen<NotifyEventPayload>('notify-event', (ev) => cb(ev.payload));
}

export function onBulkImportUpdated(cb: (rec: BulkImportRecord) => void): Promise<UnlistenFn> {
  return listen<BulkImportRecord>('bulk-import-updated', (ev) => cb(ev.payload));
}

export function onUniversalJobUpdated(cb: (job: UniversalJob) => void): Promise<UnlistenFn> {
  return listen<UniversalJob>('universal-job-updated', (ev) => cb(ev.payload));
}

export function onSocialJobUpdated(cb: (job: SocialDownloadJob) => void): Promise<UnlistenFn> {
  return listen<SocialDownloadJob>('social-job-updated', (ev) => cb(ev.payload));
}

export function onSocialBatchUpdated(cb: (batch: SocialBatchRecord) => void): Promise<UnlistenFn> {
  return listen<SocialBatchRecord>('social-batch-updated', (ev) => cb(ev.payload));
}

export function onActivityUpdated(cb: (job: ActivityJob) => void): Promise<UnlistenFn> {
  return listen<ActivityJob>('activity-updated', (ev) => cb(ev.payload));
}

export function onDcStatusUpdated(cb: (status: DeviceConnectStatus) => void): Promise<UnlistenFn> {
  return listen<DeviceConnectStatus>('dc-status-updated', (ev) => cb(ev.payload));
}

export function onDcIncomingTransfer(cb: (rec: TransferRecord) => void): Promise<UnlistenFn> {
  return listen<TransferRecord>('dc-incoming-transfer', (ev) => cb(ev.payload));
}

export function onJobProgressBatch(
  cb: (batch: import('./types').JobProgressLite[]) => void,
): Promise<UnlistenFn> {
  return listen<import('./types').JobProgressLite[]>('job-progress-batch', (ev) => cb(ev.payload));
}

export function onSystemMetrics(
  cb: (snap: import('./types').SystemMetricsSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<import('./types').SystemMetricsSnapshot>('system-metrics', (ev) => cb(ev.payload));
}

export function onDepInstallProgress(
  cb: (ev: { dep_id: string; phase: string; index: number; total: number; version?: string; message: string }) => void,
): Promise<UnlistenFn> {
  return listen('dep-install-progress', (ev) =>
    cb(ev.payload as { dep_id: string; phase: string; index: number; total: number; version?: string; message: string }),
  );
}

export function onNavigateTo(cb: (page: string) => void): Promise<UnlistenFn> {
  return listen<string>('navigate-to', (ev) => cb(ev.payload));
}

export function onXDiscoveryProgress(
  cb: (prog: import('./types').XDiscoveryProgress) => void,
): Promise<UnlistenFn> {
  return listen<import('./types').XDiscoveryProgress>('x-discovery-progress', (ev) => cb(ev.payload));
}
