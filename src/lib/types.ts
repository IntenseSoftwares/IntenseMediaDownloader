export type DownloadMode = 'audio' | 'video';

export type ResourceType =
  | 'track'
  | 'album'
  | 'playlist'
  | 'channel'
  | 'channel_releases'
  | 'channel_playlists'
  | 'channel_videos'
  | 'channel_shorts'
  | 'channel_streams'
  | 'artist'
  | 'episode'
  | 'show'
  | 'direct_url'
  | 'search'
  | 'local_file'
  | 'unknown';

export type MetadataFreshness = 'current' | 'cached' | 'stale' | 'partial' | 'imported' | 'unavailable';

export type StageStatus =
  | 'pending'
  | 'ready'
  | 'running'
  | 'done'
  | 'skipped'
  | 'needs_review'
  | 'needs_authorization'
  | 'failed'
  | 'cancelled'
  | 'paused';

export type MatchDecision =
  | 'unmatched'
  | 'auto_approved'
  | 'user_approved'
  | 'ambiguous'
  | 'rejected'
  | 'no_match';

export type QualityMode =
  | 'best_available'
  | 'preserve_original'
  | 'fixed_bitrate'
  | 'custom_bitrate'
  | 'prefer_lossless';

export type ConflictPolicy = 'skip' | 'overwrite' | 'rename';
export type AuthorizationMode = 'authorized_only' | 'confirm_discovery';
export type UpdatePolicy = 'auto' | 'notify' | 'manual';
export type UpdateChannel = 'stable' | 'nightly';
export type NotificationChannel = 'none' | 'notification' | 'sound' | 'both';
export type MusicMediaClass =
  | 'official_art_track'
  | 'ytm_catalogue_song'
  | 'official_music_video'
  | 'user_generated_video'
  | 'unknown';

export type AppUpdateState =
  | 'idle'
  | 'checking'
  | 'no_update'
  | 'update_available'
  | 'downloading'
  | 'verifying'
  | 'installing'
  | 'restart_required'
  | 'failed';

export interface AppUpdateStatus {
  state: AppUpdateState;
  current_version: string;
  available_version: string | null;
  release_notes: string | null;
  release_date: string | null;
  downloaded_bytes: number;
  total_bytes: number | null;
  progress_percent: number;
  error_message: string | null;
  last_checked_at: string | null;
  updater_configured: boolean;
}

export type DirectDownloadStatus =
  | 'pending'
  | 'inspecting'
  | 'downloading'
  | 'paused'
  | 'completed'
  | 'failed'
  | 'cancelled';

export interface HlsVariant {
  index: number;
  url: string;
  resolution: string | null;
  width: number | null;
  height: number | null;
  bandwidth: number | null;
  codecs: string | null;
  frame_rate: number | null;
  audio_group: string | null;
  label: string;
}

export interface DirectInspectResult {
  url: string;
  final_url: string;
  kind: string;
  filename: string;
  content_type: string | null;
  content_length: number | null;
  accepts_ranges: boolean;
  is_live: boolean;
  is_encrypted: boolean;
  encryption_note: string | null;
  total_duration_seconds: number | null;
  variants: HlsVariant[];
  audio_renditions: string[];
  subtitle_renditions: string[];
  error: string | null;
  warnings: string[];
}

export interface DirectDownloadJob {
  id: string;
  url: string;
  final_url: string;
  kind: string;
  filename: string;
  destination_dir: string;
  output_path: string | null;
  temp_path: string | null;
  content_type: string | null;
  total_bytes: number | null;
  downloaded_bytes: number;
  accepts_ranges: boolean;
  variant_index: number | null;
  variant_label: string | null;
  is_live: boolean;
  progress_percent: number;
  speed_text: string;
  eta_text: string;
  status: DirectDownloadStatus;
  error_message: string | null;
  retries_used: number;
  created_at: string;
  updated_at: string;
}

export interface ParsedInput {
  raw_input: string;
  provider: string;
  route?: string;
  resource_type: ResourceType;
  resource_id: string | null;
  video_id: string | null;
  playlist_id: string | null;
  channel_tab: string | null;
  canonical_url: string | null;
  audio_mode_url: string | null;
  video_mode_url: string | null;
  spotify_uri: string | null;
  intended_mode: DownloadMode | null;
  is_valid: boolean;
  error: string | null;
  warnings: string[];
}

export interface ArtistCredit {
  name: string;
  id?: string | null;
}

export interface TrackMetadata {
  track_key: string;
  title: string;
  primary_artist: string;
  artists: string[];
  artist_credits?: ArtistCredit[];
  album: string | null;
  album_artist: string | null;
  duration_seconds: number | null;
  track_number: number | null;
  total_tracks: number | null;
  disc_number: number | null;
  total_discs: number | null;
  release_year: number | null;
  release_date: string | null;
  genre: string | null;
  isrc: string | null;
  composer: string | null;
  publisher: string | null;
  record_label: string | null;
  copyright: string | null;
  artwork_url: string | null;
  collection_position: number | null;
  source_ids: Record<string, string>;
  source_url: string | null;
  is_explicit: boolean | null;
  provenance: Record<string, string>;
  original_metadata: Record<string, unknown>;
  media_mode: DownloadMode;
  channel_name: string | null;
  playlist_title: string | null;
  selected_format_id: string | null;
  video_type: string | null;
}

export interface DiscoveredPlaylist {
  playlist_id: string;
  url: string;
  music_url: string;
  title: string;
  uploader: string | null;
  artwork_url: string | null;
  track_count: number | null;
  selected: boolean;
}

export interface CollectionMetadata {
  collection_id: string;
  name: string;
  description: string | null;
  owner: string | null;
  resource_type: ResourceType;
  source_provider: string;
  source_id: string | null;
  source_url: string | null;
  artwork_url: string | null;
  total_reported: number | null;
  tracks: TrackMetadata[];
  freshness: MetadataFreshness;
  resolved_at: string;
  resolver_notes: string[];
  is_complete: boolean;
  provenance: string[];
  media_mode: DownloadMode;
  channel_name: string | null;
  channel_url: string | null;
  channel_artwork_url: string | null;
  folder_icon_status: string | null;
  available_tabs: string[];
  selected_tab: string | null;
  sub_playlists: DiscoveredPlaylist[];
}

export interface VideoFormatOption {
  format_id: string;
  ext: string;
  resolution: string;
  width: number | null;
  height: number | null;
  fps: number | null;
  vcodec: string | null;
  acodec: string | null;
  abr_kbps: number | null;
  tbr_kbps: number | null;
  filesize_bytes: number | null;
  note: string;
  is_video_only: boolean;
  is_audio_only: boolean;
  requires_merge: boolean;
}

export interface CatalogueValidationDiagnostics {
  original_source_title: string;
  normalized_source_title: string;
  parsed_artist: string;
  known_source_artists?: string[];
  parsed_title: string;
  candidate_title: string;
  candidate_artist: string;
  inferred_title_prefix?: string | null;
  inferred_prefix_evidence?: string | null;
  target_duration_seconds: number | null;
  candidate_duration_seconds: number | null;
  duration_diff_seconds: number | null;
  normalized_target_base_title: string;
  normalized_candidate_base_title: string;
  title_validation_passed?: boolean;
  title_validation_detail?: string;
  artist_validation_passed: boolean;
  artist_validation_detail: string;
  qualifier_validation_passed: boolean;
  qualifier_validation_detail: string;
  variant_validation_passed: boolean;
  variant_validation_detail: string;
  duration_validation_passed: boolean;
  duration_validation_detail: string;
  source_classification: string;
  source_provenance: string;
  collection_suffix_stripped: boolean;
  validation_passed: boolean;
  final_decision?: string;
  rejection_reason: string | null;
}

export interface MatchCandidate {
  candidate_id: string;
  url: string;
  title: string;
  uploader: string;
  channel: string;
  duration_seconds: number | null;
  album: string | null;
  artist: string | null;
  release_year: number | null;
  license: string | null;
  provider: string;
  thumbnail_url: string | null;
  source_codec: string | null;
  source_bitrate_kbps: number | null;
  source_sample_rate: number | null;
  source_channels: number | null;
  source_is_lossless: boolean;
  is_authorized_source: boolean;
  authorization_basis: string;
  confidence: number;
  score_breakdown: Record<string, number>;
  rejection_reasons: string[];
  warnings: string[];
  music_video_type?: string | null;
  media_class?: MusicMediaClass;
  source_provenance?: string;
  artists?: string[];
  artist_credits?: ArtistCredit[];
  album_id?: string | null;
  is_explicit?: boolean;
  search_rank?: number | null;
  matching_basis?: string | null;
  is_fallback_source?: boolean;
  selection_note?: string | null;
  catalogue_validation_passed?: boolean | null;
  catalogue_validation_reasons?: string[];
  validation_diagnostics?: CatalogueValidationDiagnostics | null;
}

export interface QualityComparison {
  source_codec: string;
  source_bitrate_kbps: number | null;
  source_sample_rate: number | null;
  source_is_lossless: boolean;
  output_format: string;
  output_codec: string;
  output_bitrate_kbps: number | null;
  output_sample_rate: number | null;
  output_is_lossless: boolean;
  is_upscaled_lossy: boolean;
  is_transcoded_lossy_to_lossless: boolean;
  honest_note: string;
}

export interface StageTracker {
  metadata: StageStatus;
  matching: StageStatus;
  downloading: StageStatus;
  conversion: StageStatus;
  tagging: StageStatus;
  artwork: StageStatus;
  verification: StageStatus;
}

export interface TrackJob {
  job_id: string;
  session_id: string;
  track: TrackMetadata;
  stages: StageTracker;
  match_decision: MatchDecision;
  selected_candidate: MatchCandidate | null;
  candidates: MatchCandidate[];
  user_authorized: boolean;
  authorization_note: string;
  progress_percent: number;
  speed_text: string;
  eta_text: string;
  current_stage: string;
  output_path: string | null;
  temp_path: string | null;
  quality: QualityComparison | null;
  artwork_status: string;
  verification_errors: string[];
  error_message: string | null;
  retries_used: number;
  is_complete: boolean;
  updated_at: string;
  media_mode: DownloadMode;
  provider: string;
  origin_provider?: string | null;
  resolution_strategy?: 'direct_youtube_aeri' | 'spotify_legacy' | 'direct_url' | 'direct_source_audio' | 'video_pipeline' | null;
  collection_name: string | null;
  target_dir: string | null;
  folder_icon_status: string | null;
  source_kind?: string | null;
  media_class?: MusicMediaClass | null;
  matching_basis?: string | null;
  artwork_provenance?: string | null;
  is_fallback_source?: boolean;
  selection_note?: string | null;
  catalogue_validation_passed?: boolean | null;
  catalogue_validation_reasons?: string[];
  validation_diagnostics?: CatalogueValidationDiagnostics | null;
}

export interface SessionManifest {
  session_id: string;
  collection: CollectionMetadata;
  jobs: TrackJob[];
  created_at: string;
  updated_at: string;
  status: string;
  output_dir: string;
  audio_format: string;
  bitrate_kbps: number;
  quality_mode: string;
  media_mode: DownloadMode;
}

export interface LibraryEntry {
  entry_id: string;
  file_path: string;
  file_name: string;
  file_size_bytes: number;
  file_mtime: number;
  sha256_prefix: string;
  format: string;
  codec: string;
  bitrate_kbps: number | null;
  sample_rate: number | null;
  duration_seconds: number | null;
  is_lossless: boolean;
  title: string;
  artist: string;
  album: string;
  album_artist: string;
  track_number: number | null;
  disc_number: number | null;
  release_date: string;
  genre: string;
  composer: string;
  publisher: string;
  isrc: string;
  has_artwork: boolean;
  artwork_mime: string;
  artwork_size_bytes: number;
  metadata_issues: string[];
  scanned_at: string;
}

export interface DuplicateGroup {
  reason: string;
  entries: LibraryEntry[];
}

export interface LogEvent {
  timestamp: string;
  level: string;
  category: string;
  message: string;
  details: string;
  job_id: string | null;
}

export interface CookieProfile {
  profile_id: string;
  label: string;
  source_type: string;
  provider_scope: string;
  file_path: string | null;
  browser_name: string | null;
  browser_profile: string | null;
  cookie_count: number;
  domains: string[];
  status: string;
  last_tested_at: string | null;
  notes: string;
  enabled?: boolean;
  priority?: number;
  last_used_at?: string | null;
  last_working_at?: string | null;
  last_error?: string | null;
}

export type BrowserKind = 'chrome' | 'edge' | 'brave' | 'firefox';
export type SocialScope = 'instagram' | 'facebook' | 'threads' | 'x' | 'pixiv';

export interface BrowserProfileInfo {
  browser: BrowserKind;
  browser_label: string;
  profile_id: string;
  display_name: string;
  is_default: boolean;
  cookie_db_exists: boolean;
  running: boolean;
  encryption_hint: string;
  encryption_note: string | null;
}

export interface BrowserRunningStatus {
  browser: BrowserKind;
  browser_label: string;
  running: boolean;
  message: string;
}

export type BrowserImportErrorCode =
  | 'consent_required'
  | 'invalid_input'
  | 'profile_not_found'
  | 'browser_running'
  | 'database_locked'
  | 'unsupported_browser_encryption'
  | 'no_matching_cookies'
  | 'permission_denied'
  | 'io_error';

export interface BrowserImportError {
  code: BrowserImportErrorCode;
  message: string;
  suggest_manual_export: boolean;
  reference_url: string | null;
}

export interface BrowserImportResult {
  ok: boolean;
  profile: CookieProfile | null;
  discarded_expired: number;
  discarded_unselected: number;
  error: BrowserImportError | null;
}

export type SessionVerifyStatus =
  | 'session_available'
  | 'session_accepted'
  | 'session_expired'
  | 'login_required'
  | 'verification_required'
  | 'unsupported_browser_encryption'
  | 'no_matching_cookies'
  | 'rate_limited'
  | 'error';

export interface SocialSessionVerificationResult {
  status: SessionVerifyStatus;
  label: string;
  message: string;
  profile_id: string | null;
  profile_label: string | null;
  cookie_count: number;
  expired_count: number;
  matching_domains: string[];
  post_url: string | null;
  preview: SocialPostPreview | null;
}

export interface DependencyStatus {
  id: string;
  name: string;
  installed: boolean;
  working: boolean;
  source: string;
  path: string | null;
  version: string | null;
  latest_version: string | null;
  update_available: boolean;
  outdated: boolean;
  status_text: string;
  detail: string;
  checked_at: string | null;
  release_url: string | null;
  asset_url: string | null;
  asset_sha256?: string | null;
  checksum_url: string | null;
}

export interface DependencyReport {
  dependencies: DependencyStatus[];
  checked_at: string;
  offline: boolean;
  summary: string;
}

export interface MigrationReport {
  legacy_dir_found: boolean;
  migrated: boolean;
  sessions_migrated: number;
  jobs_migrated: number;
  approved_sources_migrated: number;
  cached_collections_migrated: number;
  manifests_copied: number;
  artwork_files_copied: number;
  settings_migrated: boolean;
  backup_path: string | null;
  notes: string[];
}

export interface AppInfo {
  app_name: string;
  company_name: string;
  version: string;
  distribution_channel?: 'github' | 'microsoft_store';
  repo_url: string;
  website_url: string;
  data_dir: string;
  cache_size_bytes: number;
  db_stats: Record<string, number>;
  migration_report: MigrationReport | null;
  incomplete_queue_count: number;
}

export interface PreviewResult {
  parsed: ParsedInput;
  collection: CollectionMetadata;
  available_formats: VideoFormatOption[];
  destination_preview: string;
  mode_mismatch_message: string | null;
}

export interface DirectAudioQueueItemResult {
  raw_input: string;
  ok: boolean;
  session_id: string | null;
  job_id: string | null;
  provider: string | null;
  title?: string | null;
  thumbnail_url?: string | null;
  metadata_warning?: string | null;
  error: string | null;
  warning: string | null;
}

export interface DirectAudioQueueResult {
  queued_count: number;
  failed_count: number;
  last_session_id: string | null;
  items: DirectAudioQueueItemResult[];
}

export interface NotifyEventPayload {
  event_key?: string;
  kind:
    | 'individual'
    | 'playlist'
    | 'batch'
    | 'queue_complete'
    | 'failure'
    | 'attention'
    | 'social_batch'
    | 'universal'
    | 'conversion'
    | 'app_update'
    | 'tool_update'
    | 'device_connect';
  title: string;
  body: string;
  session_id?: string;
  provider?: string;
  sound_played_natively?: boolean;
}

export interface ActivitySummary {
  track_total: number;
  track_running: number;
  track_ready: number;
  track_pending: number;
  track_awaiting_approval: number;
  track_paused: number;
  track_completed: number;
  track_failed: number;
  track_cancelled: number;
  direct_running: number;
  direct_pending: number;
  universal_running?: number;
  universal_pending?: number;
  social_running?: number;
  social_pending?: number;
  conversion_running?: number;
  failed_total?: number;
  attention_total?: number;
  scheduler_running: number;
  scheduler_queued: number;
}

export interface AppSettings {
  default_mode: DownloadMode;
  output_dir: string;
  check_deps_on_startup: boolean;
  confirm_before_cancel: boolean;
  confirm_before_modify_library: boolean;
  auto_open_output_on_complete: boolean;

  audio_format: string;
  bitrate_kbps: number;
  custom_bitrate_kbps: number;
  quality_mode: QualityMode;
  embed_metadata: boolean;
  embed_artwork: boolean;
  filename_template: string;

  video_container: string;
  video_resolution: string;
  video_codec_pref: string;
  video_audio_pref: string;
  video_merge_no_reencode: boolean;
  video_embed_thumbnail: boolean;
  video_filename_template: string;

  folder_structure: string;
  playlist_folder_template: string;
  release_folder_template: string;
  video_channel_folder_template: string;
  create_folder_icons: boolean;
  icon_prefer_artwork_over_frame: boolean;
  icon_first_frame_fallback: boolean;
  icon_first_frame_max_height: number;
  conflict_policy: ConflictPolicy;

  concurrency: number;
  playlist_concurrency: number;
  max_retries: number;
  retry_backoff_seconds: number;
  network_timeout_seconds: number;
  resume_partial: boolean;
  detect_duplicates: boolean;

  enrich_metadata: boolean;
  enable_musicbrainz: boolean;
  enable_itunes: boolean;
  enable_cover_art_archive: boolean;
  prefer_front_cover: boolean;
  max_artwork_size_px: number;
  cache_ttl_hours: number;

  prefer_youtube_music_audio: boolean;
  allow_youtube_video_fallback: boolean;
  default_audio_channel_tab: string;
  default_video_channel_tab: string;
  active_cookie_profile_id: string | null;
  cookie_storage_dir: string;
  ytdlp_extra_notes: string;
  keep_omv_ugc_in_music_playlists: boolean;
  use_ytm_html_fallback: boolean;

  enable_public_spotify_fetch: boolean;
  enable_browser_playlist_fallback: boolean;
  search_provider: string;
  search_result_limit: number;
  match_auto_threshold: number;
  match_review_threshold: number;
  authorization_mode: AuthorizationMode;

  dep_update_policy: UpdatePolicy;
  ytdlp_channel: UpdateChannel;
  check_updates_interval_hours: number;
  allow_intense_repo_ffmpeg_fallback: boolean;
  check_app_updates_on_startup: boolean;
  dismissed_update_version: string | null;

  notify_individual: NotificationChannel;
  notify_playlist: NotificationChannel;
  notify_batch: NotificationChannel;
  notify_queue_complete: NotificationChannel;
  notify_failure: NotificationChannel;
  notify_attention: NotificationChannel;
  notify_social_batch: NotificationChannel;
  notify_universal: NotificationChannel;
  notify_conversion: NotificationChannel;
  notify_app_update: NotificationChannel;
  notify_tool_update: NotificationChannel;
  notify_device_connect: NotificationChannel;
  notification_defaults_v2_migrated?: boolean;
  sound_enabled: boolean;
  sound_choice: string;
  sound_volume_percent: number;
  custom_sound_path: string;

  device_connect_enabled: boolean;
  device_connect_name: string;
  device_connect_port: number;
  device_connect_auto_accept_pairing?: boolean;

  clipboard_watch_enabled: boolean;
  clipboard_consent_granted: boolean;
  recent_output_dirs: string[];

  theme: 'system' | 'light' | 'dark' | 'liquid_glass';
  accent: string;

  log_level: string;
  ffmpeg_dir: string;
  ytdlp_path: string;
  deno_path: string;
  proxy_url: string;
  user_agent_override: string;

  max_concurrent_conversions: number;
  universal_keep_original: boolean;
  universal_delete_temp: boolean;
  universal_allow_local_network: boolean;
  universal_max_download_mb: number;
  universal_default_dest: string;
  sevenzip_path: string;
  pandoc_path: string;
  libreoffice_path: string;
  libvips_path: string;

  social_public_resolution_enabled: boolean;
  social_oembed_enabled: boolean;
  social_preview_cache_enabled: boolean;
  social_preview_cache_ttl_minutes: number;
  social_min_request_interval_ms: number;
  social_oembed_max_per_hour: number;
  social_max_retries: number;
  social_concurrency: number;
  social_default_image_format: string;
  social_default_image_quality: number;
  social_default_video_format: string;
  social_default_video_resolution: string;
  social_folder_template: string;
  social_save_metadata_sidecar: boolean;
  social_auth_enabled: boolean;
  active_social_cookie_profile_id: string | null;
  social_output_dir: string;

  // v7.0.0 optional fields for backward compatibility
  minimize_to_tray_on_close_active?: boolean;
  minimize_to_tray_on_close_always?: boolean;
  resume_after_restart?: boolean;
  notify_progress_enabled?: boolean;
  notify_progress_interval_secs?: number;
  notify_queue_started?: boolean;
  notify_quiet_hours_enabled?: boolean;
  notify_quiet_start?: string;
  notify_quiet_end?: string;
  show_footer_metrics?: boolean;
  show_footer_speed?: boolean;
  show_footer_ram?: boolean;
  show_footer_cpu?: boolean;
  metrics_sample_interval_ms?: number;
  thumbnail_cache_mb?: number;
  ui_refresh_interval_ms?: number;
  high_contrast?: boolean;
  reduced_motion?: boolean;
  ui_scale_percent?: number;
  dep_auto_prompt_missing?: boolean;
  x_public_only?: boolean;
  x_max_profile_items?: number;
  x_max_pages?: number;
  x_default_media_filter?: 'all' | 'images' | 'videos' | 'gifs';
  x_folder_template?: string;
  active_x_cookie_profile_id?: string | null;
  generic_page_max_items?: number;
  generic_page_max_pages?: number;
  generic_page_concurrency?: number;
  generic_page_host_cooldown_ms?: number;
  generic_page_folder_template?: string;
  // v7.1.0 optional fields for backward compatibility
  resource_profile?: ResourceProfileId;
  resource_profile_prompted_v710?: boolean;
  thumbnail_prefetch_count?: number;
  thumbnail_max_px?: number;
  db_write_batch_size?: number;
  stream_chunk_kb?: number;
  pixiv_max_works?: number;
  pixiv_save_metadata_sidecar?: boolean;
}

export type ResourceProfileId =
  | 'battery_saver'
  | 'balanced'
  | 'performance'
  | 'max_throughput'
  | 'custom';

export interface ResourceProfilePreset {
  id: ResourceProfileId;
  label: string;
  description: string;
  concurrency: number;
  playlist_concurrency: number;
  social_concurrency: number;
  generic_page_concurrency: number;
  generic_page_max_items: number;
  generic_page_max_pages: number;
  x_max_profile_items: number;
  x_max_pages: number;
  max_concurrent_conversions: number;
  thumbnail_prefetch_count: number;
  thumbnail_max_px: number;
  thumbnail_cache_mb: number;
  ui_refresh_interval_ms: number;
  metrics_sample_interval_ms: number;
  db_write_batch_size: number;
  stream_chunk_kb: number;
  notify_progress_interval_secs: number;
}

export interface HardwareProfileRecommendation {
  logical_cpus: number;
  recommended_profile: ResourceProfileId;
  presets: ResourceProfilePreset[];
}

export interface TagVerificationResult {
  ok: boolean;
  artwork_verified: boolean;
  artwork_is_square: boolean;
  artwork_width: number | null;
  artwork_height: number | null;
  artwork_mime: string;
  artwork_size_bytes: number;
  errors: string[];
  warnings: string[];
  read_tags: Record<string, string>;
}

// ── Bulk Import (Telegram exports, pasted text, batch URLs) ─────────────────
export type BulkDuplicateMode = 'skip_duplicates' | 'only_new' | 'include_duplicates';

export type BulkItemStatus =
  | 'valid'
  | 'resolving'
  | 'unsupported'
  | 'duplicate'
  | 'queued'
  | 'skipped'
  | 'completed'
  | 'failed'
  | 'needs_review'
  | 'needs_authorization';

export interface BulkImportItem {
  item_id: string;
  item_order: number;
  original_url: string;
  canonical_url: string | null;
  canonical_key: string | null;
  provider: string;
  route?: string;
  resource_type: ResourceType;
  display_type: string;
  title: string | null;
  artist: string | null;
  duration_seconds: number | null;
  artwork_url: string | null;
  status: BulkItemStatus;
  duplicate_reason: string | null;
  message_date: string | null;
  error_message: string | null;
  selected: boolean;
  session_id: string | null;
  job_id: string | null;
}

export interface BulkExtractResult {
  source_type: string;
  source_label: string;
  chat_title: string | null;
  media_mode: DownloadMode;
  total_found: number;
  supported_count: number;
  valid_count: number;
  duplicate_count: number;
  unsupported_count: number;
  messages_scanned: number;
  messages_skipped: number;
  items: BulkImportItem[];
  warnings: string[];
}

export interface BulkImportRecord {
  import_id: string;
  source_type: string;
  source_label: string;
  chat_title: string | null;
  media_mode: DownloadMode;
  total_found: number;
  supported_count: number;
  unsupported_count: number;
  duplicate_count: number;
  accepted_count: number;
  skipped_count: number;
  completed_count: number;
  failed_count: number;
  active_count: number;
  review_count: number;
  created_at: string;
  updated_at: string;
}

export interface BulkImportDetail {
  record: BulkImportRecord;
  items: BulkImportItem[];
}

export interface BulkQueueRequest {
  import_id: string | null;
  source_type: string;
  source_label: string;
  chat_title: string | null;
  media_mode: DownloadMode;
  duplicate_mode: BulkDuplicateMode;
  items: BulkImportItem[];
}

export interface BulkQueueResult {
  import_record: BulkImportRecord;
  batch_session_id: string | null;
  collection_session_ids: string[];
  queued_items: number;
  queued_jobs: number;
  skipped_duplicates: number;
  skipped_active: number;
  failed_items: number;
  items: BulkImportItem[];
  warnings: string[];
}

// ── Universal Downloader & Converter ────────────────────────────────────────
export type FileCategory = 'image' | 'video' | 'audio' | 'document' | 'archive' | 'other';

export type UniversalJobStatus =
  | 'pending'
  | 'inspecting_url'
  | 'resolving_resource'
  | 'downloading'
  | 'download_completed'
  | 'preparing_conversion'
  | 'converting'
  | 'verifying_output'
  | 'paused'
  | 'completed'
  | 'failed'
  | 'cancelled';

export type UniversalJobKind = 'direct_url' | 'hls' | 'generic_media' | 'local_convert';

export interface DetectedFormat {
  format: string;
  category: FileCategory;
  mime: string;
  display_name: string;
  detected_by: string;
  extension_mismatch: boolean;
  declared_extension: string | null;
  is_animated: boolean;
  notes: string[];
}

export interface DiscoveredResource {
  url: string;
  label: string;
  filename: string;
  category: FileCategory;
  format_hint: string | null;
  mime_hint: string | null;
  source_tag: string;
  is_direct_download: boolean;
  selected: boolean;
  size_bytes?: number | null;
  width?: number | null;
  height?: number | null;
  duration_seconds?: number | null;
  published_at?: string | null;
  album_or_folder?: string | null;
  dedupe_key?: string | null;
  page_index?: number | null;
  source_permalink?: string | null;
}

export interface UniversalInspectResult {
  input_url: string;
  final_url: string;
  kind: 'specialized' | 'direct' | 'hls_master' | 'hls_media' | 'webpage' | 'art_gallery' | 'generic_media' | 'encrypted_unsupported' | 'unsupported';
  specialized: ParsedInput | null;
  title: string | null;
  filename: string;
  detected: DetectedFormat | null;
  content_type: string | null;
  content_length: number | null;
  accepts_ranges: boolean;
  is_live: boolean;
  is_encrypted: boolean;
  variants: HlsVariant[];
  resources: DiscoveredResource[];
  extractor_name: string | null;
  extractor_formats_note: string | null;
  error: string | null;
  warnings: string[];
  next_cursor?: string | null;
  exhausted?: boolean;
  known_total?: number | null;
  used_auth_session?: boolean;
  auth_status?: string | null;
  skipped_count?: number;
  duplicate_count?: number;
  creator?: string | null;
}

export interface ConversionOptions {
  image_quality: number | null;
  image_width: number | null;
  image_height: number | null;
  preserve_aspect_ratio: boolean;
  allow_upscale: boolean;
  background_color: string | null;
  preserve_transparency: boolean;
  lossless: boolean;
  preserve_animation: boolean;
  video_codec: string | null;
  audio_codec: string | null;
  video_crf: number | null;
  video_bitrate_kbps: number | null;
  video_resolution: string | null;
  video_fps: number | null;
  remux_if_compatible: boolean;
  keep_subtitles: boolean;
  preserve_chapters: boolean;
  audio_track_index: number | null;
  subtitle_track_index: number | null;
  audio_bitrate_kbps: number | null;
  audio_sample_rate: number | null;
  audio_channels: number | null;
  preserve_metadata: boolean;
  pdf_page_size: string | null;
  doc_standalone_html: boolean;
  doc_sanitize_html: boolean;
  compression_level: number | null;
  preserve_dir_structure: boolean;
  archive_password: string | null;
}

export interface ConversionCapability {
  input_format: string;
  output_format: string;
  output_display_name: string;
  input_category: FileCategory;
  output_category: FileCategory;
  required_tool: string;
  required_tool_label: string;
  available: boolean;
  is_lossless: boolean;
  requires_reencode: boolean;
  potentially_lossy: boolean;
  preserves_vector: boolean;
  support_level: 'full' | 'best_effort';
  quality_options: string[];
  warning: string | null;
}

export interface ConversionPreset {
  id: string;
  label: string;
  category: FileCategory;
  input_formats: string[];
  output_format: string;
  required_tool: string;
  description: string;
  available: boolean;
  options: ConversionOptions;
}

export interface MediaStreamSummary {
  index: number;
  codec_type: string;
  codec_name: string;
  language: string | null;
  title: string | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  sample_rate: number | null;
  channels: number | null;
  bitrate_kbps: number | null;
  rotation: number | null;
}

export interface MediaProbeDetails {
  format_name: string;
  duration_seconds: number | null;
  file_size_bytes: number;
  bitrate_kbps: number | null;
  video_streams: MediaStreamSummary[];
  audio_streams: MediaStreamSummary[];
  subtitle_streams: MediaStreamSummary[];
  chapters_count: number;
  error: string | null;
}

export interface LocalFileInspectResult {
  path: string;
  filename: string;
  size_bytes: number;
  relative_subpath: string | null;
  detected: DetectedFormat;
  valid_outputs: ConversionCapability[];
  media_probe: MediaProbeDetails | null;
}

export interface UniversalJob {
  id: string;
  kind: UniversalJobKind;
  source: string;
  final_url: string | null;
  filename: string;
  destination_dir: string;
  relative_subpath: string | null;
  detected_format: string | null;
  detected_category: string | null;
  detected_mime: string | null;
  target_format: string | null;
  convert_after_download: boolean;
  keep_original: boolean;
  delete_temp_on_success: boolean;
  conflict_policy: ConflictPolicy;
  variant_index: number | null;
  variant_label: string | null;
  is_live: boolean;
  total_bytes: number | null;
  downloaded_bytes: number;
  accepts_ranges: boolean;
  download_progress: number;
  conversion_progress: number | null;
  speed_text: string;
  eta_text: string;
  status: UniversalJobStatus;
  tool_used: string | null;
  mode_note: string | null;
  temp_path: string | null;
  original_path: string | null;
  output_path: string | null;
  warnings: string[];
  error_message: string | null;
  retries_used: number;
  conversion_options_json: string | null;
  created_at: string;
  updated_at: string;
}

// ── Social Media Downloader (Instagram, Threads, Facebook) ──────────────────
export type SocialPlatform = 'instagram' | 'threads' | 'facebook' | 'x' | 'generic_web';

export type SocialContentType =
  | 'reel'
  | 'video'
  | 'image'
  | 'carousel'
  | 'album'
  | 'text_post'
  | 'profile'
  | 'story'
  | 'highlight'
  | 'post';

export type SocialErrorKind =
  | 'none'
  | 'login_required'
  | 'private_content'
  | 'authorized_follower_required'
  | 'deleted_or_not_found'
  | 'unsupported_content'
  | 'network_error'
  | 'rate_limited'
  | 'geo_restricted'
  | 'challenge_or_anti_bot'
  | 'parser_failure'
  | 'media_unavailable';

export type SocialResolutionState =
  | 'post_identified'
  | 'preview_only'
  | 'media_resolved'
  | 'download_ready'
  | 'awaiting_verification'
  | 'login_required'
  | 'rate_limited'
  | 'unsupported'
  | 'media_unavailable';

export type SocialJobStatus =
  | 'resolving'
  | 'preview_ready'
  | 'awaiting_authorization'
  | 'pending'
  | 'downloading'
  | 'converting'
  | 'verifying'
  | 'paused'
  | 'completed'
  | 'failed'
  | 'cancelled';

export type SocialOutputStrategy =
  | 'separate'
  | 'zip_package'
  | 'combine_pdf'
  | 'combine_contact_sheet'
  | 'combine_video'
  | 'combine_animated_gif';

export interface SocialMediaVariant {
  variant_id: string;
  label: string;
  url?: string | null;
  format: string | null;
  width: number | null;
  height: number | null;
  bitrate_kbps: number | null;
  filesize_bytes: number | null;
  has_audio: boolean | null;
  video_codec: string | null;
  audio_codec: string | null;
  is_ytdlp_format: boolean;
  ytdlp_format_id: string | null;
}

export interface SocialMediaAsset {
  index: number;
  asset_id: string;
  media_type: 'image' | 'video';
  thumbnail_url: string | null;
  media_url?: string | null;
  width: number | null;
  height: number | null;
  duration_seconds: number | null;
  resolution_label: string | null;
  filesize_bytes: number | null;
  original_format: string;
  filename_hint: string;
  variants: SocialMediaVariant[];
  downloadable: boolean;
  validated?: boolean;
  content_type_header?: string | null;
  is_poster_only?: boolean;
  unavailable_reason: string | null;
  media_kind?: 'image' | 'video' | 'gif' | string | null;
  source_relation?: 'original' | 'repost' | 'quote' | 'reply' | string | null;
  status_id?: string | null;
  post_permalink?: string | null;
  author_handle?: string | null;
  published_at?: string | null;
}

export interface SocialPostPreview {
  platform: SocialPlatform;
  content_type: SocialContentType;
  post_id: string;
  original_url: string;
  permalink: string;
  author_name: string | null;
  username: string | null;
  profile_image_url: string | null;
  caption: string | null;
  published_at: string | null;
  thumbnail_url: string | null;
  reported_media_count: number | null;
  assets: SocialMediaAsset[];
  oembed_provider_url?: string | null;
  oembed_available: boolean;
  resolution_method: string;
  used_authenticated_session: boolean;
  status: SocialJobStatus;
  resolution_state?: SocialResolutionState;
  media_validated?: boolean;
  error_kind: SocialErrorKind;
  error_message: string | null;
  warnings: string[];
  media_downloadable: boolean;
  from_cache: boolean;
  resolved_at: string;
}

export interface SocialDetectedUrl {
  raw_url: string;
  normalized_url: string;
  platform: SocialPlatform;
  content_type: SocialContentType;
  post_id: string;
  username: string | null;
  is_short_link: boolean;
  is_profile_url: boolean;
  unsupported_reason: string | null;
}

export interface SocialResolveBatchResult {
  detected: SocialDetectedUrl[];
  previews: SocialPostPreview[];
  unsupported_urls: string[];
}

export interface SocialItemDownloadSpec {
  post_permalink: string;
  platform: SocialPlatform;
  post_id: string;
  author_name: string | null;
  username: string | null;
  caption: string | null;
  published_at: string | null;
  asset_index: number;
  asset_id: string;
  media_type: 'image' | 'video';
  original_format: string;
  filename_hint: string;
  variant_id: string | null;
  target_format: string;
  conversion_options: ConversionOptions | null;
  ephemeral_url: string | null;
  is_ytdlp_source: boolean;
  ytdlp_format_id: string | null;
}

export interface SocialBatchRequest {
  items: SocialItemDownloadSpec[];
  strategy: SocialOutputStrategy;
  retain_individual_files: boolean;
  destination_dir: string | null;
  folder_template: string | null;
  conflict_policy: ConflictPolicy | null;
  save_metadata_sidecar: boolean | null;
  package_name: string | null;
  allow_reencode_combine: boolean;
  use_authenticated_session: boolean;
}

export interface SocialDownloadJob {
  job_id: string;
  session_id: string;
  batch_id: string | null;
  platform: SocialPlatform;
  post_id: string;
  asset_id: string;
  asset_index: number;
  permalink: string;
  author_label: string;
  caption_snippet: string | null;
  published_at: string | null;
  media_type: string;
  original_format: string;
  target_format: string;
  variant_id: string | null;
  ytdlp_format_id: string | null;
  is_ytdlp_source: boolean;
  conversion_options_json: string | null;
  destination_dir: string;
  folder_template: string;
  filename_hint: string;
  conflict_policy: ConflictPolicy;
  save_metadata_sidecar: boolean;
  use_authenticated_session: boolean;
  status: SocialJobStatus;
  resolution_state?: SocialResolutionState;
  media_validated?: boolean;
  error_kind: SocialErrorKind;
  error_message: string | null;
  progress_percent: number;
  downloaded_bytes: number;
  total_bytes: number | null;
  speed_text: string;
  output_path: string | null;
  tool_used: string | null;
  mode_note: string | null;
  warnings: string[];
  retries_used: number;
  refreshed_url_once: boolean;
  created_at: string;
  updated_at: string;
}

export interface SocialBatchRecord {
  batch_id: string;
  strategy: SocialOutputStrategy;
  package_name: string;
  destination_dir: string;
  retain_individual_files: boolean;
  allow_reencode_combine: boolean;
  child_job_ids: string[];
  status: SocialJobStatus;
  combined_output_path: string | null;
  error_message: string | null;
  warnings: string[];
  created_at: string;
  updated_at: string;
}

export interface SocialEnqueueResult {
  batch: SocialBatchRecord | null;
  jobs: SocialDownloadJob[];
  skipped_duplicates: number;
  warnings: string[];
}

export interface UniversalDownloadRequest {
  url: string;
  destination_dir?: string | null;
  filename_override?: string | null;
  target_format?: string | null;
  convert_after_download: boolean;
  keep_original?: boolean | null;
  delete_temp_on_success?: boolean | null;
  conflict_policy?: ConflictPolicy | null;
  variant_index?: number | null;
  conversion_options?: ConversionOptions | null;
}

export interface LocalConvertRequest {
  input_path: string;
  destination_dir?: string | null;
  relative_subpath?: string | null;
  target_format: string;
  keep_original?: boolean | null;
  conflict_policy?: ConflictPolicy | null;
  conversion_options?: ConversionOptions | null;
}

export interface OptionalEngineStatus {
  id: string;
  name: string;
  installed: boolean;
  working: boolean;
  source: string;
  path: string | null;
  version: string | null;
  enables: string;
  license: string;
  website_url: string;
  install_hint: string;
}

// ── Unified Activity Manager & Guided Tutorials ─────────────────────────────
export type ActivitySource =
  | 'music_video'
  | 'social'
  | 'universal'
  | 'direct'
  | 'm3u8'
  | 'conversion';

export type ActivityCategory = 'music' | 'video' | 'image' | 'document' | 'archive' | 'other';
export type ActivityOperation = 'download' | 'convert' | 'download_convert';

export interface ActivityJob {
  id: string;
  source_job_id: string;
  source: ActivitySource | string;
  provider: string;
  provider_label: string;
  original_url: string;
  title: string;
  subtitle: string;
  description: string;
  thumbnail_url: string | null;
  media_category: ActivityCategory | string;
  input_format: string | null;
  output_format: string | null;
  operation: ActivityOperation | string;
  download_mode: string;
  status: string;
  stage: string;
  progress_percent: number;
  speed_text: string;
  eta_text: string;
  total_bytes: number | null;
  downloaded_bytes: number;
  output_path: string | null;
  destination_dir: string | null;
  created_at: string;
  updated_at: string;
  completed_at: string | null;
  error_message: string | null;
  error_kind: string | null;
  conversion_state: string | null;
  retries_used: number;
  can_retry: boolean;
  can_pause: boolean;
  can_resume: boolean;
  can_cancel: boolean;
  can_review: boolean;
  can_remove: boolean;
  can_open_file: boolean;
  can_open_folder: boolean;
  can_delete_file: boolean;
  collection_name: string | null;
  source_kind: string | null;
  is_fallback_source: boolean;
  selection_note: string | null;
  mode_note: string | null;
  tool_used: string | null;
  warnings: string[];
  session_id: string | null;
  batch_id: string | null;
}

export interface TutorialState {
  first_run_completed: boolean;
  initial_tutorial_choice: 'started' | 'skipped' | string | null;
  full_tutorial_completed: boolean;
  completed_tutorials: string[];
  last_tutorial_version: string | null;
  dep_setup_completed?: boolean;
  dep_setup_skipped?: boolean;
}

export interface SystemMetricsSnapshot {
  supported: boolean;
  process_count: number;
  main_ram_bytes: number;
  webview_ram_bytes: number;
  total_ram_bytes: number;
  main_private_bytes?: number;
  total_private_bytes?: number;
  cpu_percent: number | null;
  cpu_status?: string;
  ram_status?: string;
  download_bytes_per_sec: number;
  upload_bytes_per_sec: number;
  active_transfer_count?: number;
  measurement_scope?: string;
  sampled_at_ms: number;
}

export interface JobProgressLite {
  id: string;
  source_job_id: string;
  progress_percent: number;
  speed_text: string;
  eta_text: string;
  stage: string;
  downloaded_bytes: number;
  total_bytes: number | null;
}

export interface CollectionDiscoverySnapshot {
  session_id: string;
  label: string;
  phase: 'idle' | 'discovering_unknown_total' | 'discovering_known_total' | 'frozen_complete' | 'partial_failed';
  known_total: number | null;
  discovered_count: number;
  queued_count: number;
  active_count: number;
  completed_count: number;
  failed_count: number;
  skipped_count: number;
  cancelled_count: number;
  is_closed: boolean;
  partial_error: string | null;
  cursor: string | null;
  status_label: string;
}

export interface ProfileAttemptSummary {
  profile_id: string;
  label: string;
  outcome: string;
  reason: string;
}

export interface XDiscoveryProgress {
  handle: string;
  mode: string;
  phase: string;
  pages_fetched: number;
  posts_scanned: number;
  items_discovered: number;
  skipped_count: number;
  message: string;
}

export interface EnumerationPageResult {
  items: SocialPostPreview[];
  next_cursor: string | null;
  exhausted: boolean;
  known_total: number | null;
  partial_error: string | null;
  warnings: string[];
  pages_fetched?: number;
  items_discovered?: number;
  skipped_count?: number;
  duplicate_count?: number;
  posts_scanned?: number;
  unique_media_count?: number;
  cap_reached?: boolean;
  mode?: string | null;
  used_profile_id?: string | null;
  used_profile_label?: string | null;
  profile_attempts?: ProfileAttemptSummary[];
  status_reason?: string | null;
  error_kind?: SocialErrorKind | null;
  progress_phase?: string | null;
  diagnostics?: string[] | null;
}

// ── Device Connect (Local-Network Pairing & Queue Transfer) ─────────────────
export type TransferStatus =
  | 'sending'
  | 'received'
  | 'awaiting_approval'
  | 'accepted'
  | 'rejected'
  | 'failed'
  | 'device_disconnected';

export interface DiscoveredDevice {
  device_id: string;
  device_name: string;
  device_type: string;
  host: string;
  port: number;
  fingerprint: string;
  source: string;
  last_seen_at: string;
  paired: boolean;
  online: boolean;
}

export interface PairedDeviceView {
  device_id: string;
  device_name: string;
  device_type: string;
  fingerprint: string;
  last_host: string | null;
  last_port: number | null;
  paired_at: string;
  last_connected_at: string | null;
  online: boolean;
  requires_repair: boolean;
  auto_accept_downloads: boolean;
}

export interface PendingPairingRequest {
  request_id: string;
  direction: 'incoming' | 'outgoing' | string;
  peer_device_id: string;
  peer_device_name: string;
  peer_device_type: string;
  peer_fingerprint: string;
  peer_host: string;
  sas_code: string;
  created_at: string;
  expires_at: string;
  status: string;
  message: string | null;
}

export interface TransferQueueItem {
  item_id: string;
  url: string;
  title?: string | null;
  mode: 'audio' | 'video' | 'auto' | string;
  output_format?: string | null;
  quality_hint?: string | null;
  destination_hint?: string | null;
  collection_name?: string | null;
  client_category_hint?: string | null;
}

export interface TransferRecord {
  transfer_id: string;
  direction: 'incoming' | 'outgoing' | string;
  peer_device_id: string;
  peer_device_name: string;
  status: TransferStatus;
  items: TransferQueueItem[];
  item_count: number;
  created_at: string;
  updated_at: string;
  message: string | null;
  queued_count: number | null;
  route_summary: string[] | null;
}

export interface DeviceConnectStatus {
  enabled: boolean;
  running: boolean;
  device_id: string;
  device_name: string;
  device_type: string;
  fingerprint: string;
  port: number;
  pin_configured: boolean;
  auto_accept_pairing: boolean;
  last_error: string | null;
  discovered_devices: DiscoveredDevice[];
  paired_devices: PairedDeviceView[];
  pending_pairings: PendingPairingRequest[];
  incoming_transfers: TransferRecord[];
  outgoing_transfers: TransferRecord[];
}

export type AppPage =
  | 'music_video'
  | 'bulk'
  | 'social'
  | 'downloads'
  | 'universal'
  | 'converter'
  | 'm3u8'
  | 'library'
  | 'failed'
  | 'settings';
