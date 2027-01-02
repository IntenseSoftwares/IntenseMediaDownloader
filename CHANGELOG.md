# Changelog

All notable changes to **Intense Media Downloader** are documented here.

## [7.1.0] — Social & Universal Media Filters, Pixiv & MP4 Gallery Extraction, Resource Profiles, Settings Dirty State, Quality 100 & Idle Optimization

### Added
- **Social Media multi-select live media-type filters (Windows & both Android editions):**
  - Displays dynamic filter chips (**Images**, **Videos**, **Animated GIFs**, **Audio**, **Documents**, **Other** — hiding empty categories) with **All**, live counts (provisional while discovering), **Select All / Deselect All / Select Visible / Invert Visible**, indeterminate Select Visible state, per-link group counts, click-card-to-select (keeping Preview/Open/Download isolated), and consistent filtering across Separate, ZIP, and Combine modes.
  - Android `SocialPreviewFilter` helper brings matching multi-select category filtering, live counts, and `48dp` minimum touch targets to both `Android/Uncensored/` and `Android/PlayStore/`.
- **Universal Downloader gallery extraction & rich result filter/sort UI (`src-tauri/src/art_gallery.rs`, `src-tauri/src/universal_resolver.rs`, `src/lib/universalFilter.ts`, `src/views/UniversalView.svelte`):**
  - Clean-room **Pixiv** single-work (all pages of multi-page works, real file extensions, sanitized filenames, optional metadata JSON sidecar) and paginated artist gallery support using encrypted local browser/Netscape cookie sessions (`SocialScope::Pixiv`, **zero** hardcoded credentials or raw username/password auth, cookies never sent to `i.pximg.net`).
  - Expanded generic public **MP4 / media gallery** extraction parsing HTML `<a>`, `<video>`, `<source>`, OpenGraph (`og:video`/`og:audio`), JSON-LD (`VideoObject`/`AudioObject`/`ImageObject`/`MediaObject`), ISO durations, and `rel="next"` pagination with SSRF protections, streaming downloads, Range/resume, retry, and cancel.
  - Full Universal results filter & sort toolbar (category, extension, keyword, include/exclude patterns, album/folder, min/max size, min width, min duration, sort field/direction, search, clear filters, indeterminate Select Visible, Continue Pagination, Cancel, and known-bytes / unknown-size / skipped counts). Non-destructive filename conflict policy defaults to `rename`.
- **Per-device Resource Profiles (`src-tauri/src/resource_profile.rs`, `src/components/ResourceProfileModal.svelte`, both Android `PreferencesStore`/`PlayStorePrefs` & `SettingsScreen`):**
  - Five real, hard-bounded profiles: **Battery Saver**, **Balanced**, **Performance**, **Maximum Throughput**, and **Custom** — tuning concurrent downloads, per-host concurrency, parsing/pagination, thumbnail prefetch/resolution, DB write batch size, stream buffer chunk size, conversion concurrency, UI refresh cadence, and metrics polling interval.
  - Includes a one-time optional modal on first launch / v7.1.0 upgrade (**Skip / Keep Current Settings** preserved) and never syncs desktop profiles onto Android devices.
- **Settings unsaved indicator & ARIA status announcements (`src/lib/settingsDirty.ts`, `src/views/SettingsView.svelte`):**
  - Normalized deep draft-vs-persisted comparison (immune to object identity or key order) displays **Unsaved changes**, **Saving…** (disabling duplicate submissions), **Saved** (only after backend persistence succeeds), and retains the dirty badge on save failure with ARIA live-region announcements.
- **Secret-scanning release preflight (`scripts/release/release-lib.mjs`, `scripts/release/cli.mjs`, `.github/workflows/release.yml`):**
  - `scan-secrets` scans source/config/doc files for private keys, PATs, AWS/Slack tokens, Bearer/Cookie headers, OAuth refresh tokens, `.env` files, legacy scraper archives, and hardcoded email/password assignments before signing or building releases.

### Changed
- **Default image quality raised to `100`** across Windows (`settings.rs`, `converter/registry.rs`, `converter/image_conv.rs`, `ConverterView.svelte`, `SocialView.svelte`, `UniversalView.svelte`) and both Android editions (`PreferencesStore.kt`, `PlayStorePrefs.kt`). Lossless formats (PNG, etc.) disable/ignore the lossy quality slider, Original mode never re-encodes, and existing saved user preferences are preserved during upgrades. (Note: `image` crate fallback WebP encoder writes lossless WebP; `libvips`/`ffmpeg` paths honor lossy `Q`.)
- **Raised safe discovery limits & adaptive per-host concurrency (`src-tauri/src/settings.rs`, `src-tauri/src/social/providers.rs`, `src-tauri/src/social/generic_adapter.rs`, `src-tauri/src/social/x_provider.rs`, `src-tauri/src/social/service.rs`):**
  - `x_max_profile_items` default `500` (cap `10,000`), `x_max_pages` default `100` (cap `500`), `generic_page_max_items` default `500` (cap `10,000`), `generic_page_max_pages` default `50` (cap `500`), `generic_page_concurrency` default `3` (cap `8`), global concurrency cap `12`, playlist concurrency cap `8`, conversion concurrency cap `6`.
  - Upgraded `SocialHostLimiter` to AIMD adaptive per-host concurrency reacting to `Retry-After` and HTTP 429 cooldowns without rotating cookies.
- **Larger accessible selection controls** across Windows (`18px` checkboxes, `34px+` filter chips and card check targets, full-card click-to-toggle with isolated Preview/Open/Download controls) and Android (`48dp` minimum touch targets on chips, buttons, and switch rows).
- **Windows idle efficiency (`src-tauri/src/lib.rs`, `src/App.svelte`, `src-tauri/tauri.conf.json`):**
  - Dynamic `progress_batcher` and `SystemMetricsSampler` backoff (`5 s` when idle/minimized), bounded `App.svelte` `refreshAll()` list queries, WebView2 Chromium feature trims (`Translate,MediaRouter,OptimizationHints,msWebOOUI,msPdfOOUI`), and `<video>` resource cleanup on Social lightbox close.
- **Version synchronized to `7.1.0`** across Windows and both Android editions (`versionCode 70100`).

### Fixed
- Fixed `generic_adapter.rs` erroneously clamping `generic_page_max_pages` to `1..=100` below the documented settings ceiling.
- Added `X` and `Pixiv` scopes to `BrowserCookieImportModal.svelte` (previously omitted).
- Fixed `UniversalView.svelte` `BrowserCookieImportModal` missing `onFallbackToNetscape` handler for Pixiv `cookies.txt` import.
- Fixed stale `7.0.1` fallback in `src/lib/settingsIndex.ts`.

### Security
- Supplied legacy scraper archive was audited structurally only; **zero** credentials, cookies, tokens, or personal URLs were copied, logged, tested, or committed. The `scan-secrets` preflight prevents future accidental credential commits.

## [7.0.2] — X `x-web` Discovery, Social Preview Lightbox, Mobile Image Extraction, Uncensored Updater & Persistent Signing

### Added
- **Dual-engine X web-client discovery (`src-tauri/src/social/x_provider.rs`):**
  - Supports modern X **`x-web`** pages (`<script type="importmap">`, `entry-client-*.js` / `startup-*.js`, inline public bearer extraction, and SSR `<script type="application/json" data-graphql-request-stream>` payloads) alongside fallback support for legacy `responsive-web/client-web` bundles.
  - Structurally parses HTML with `scraper::Html` (handling `script src`, `link[rel=preload|modulepreload|prefetch]`, escaped JSON URLs, and 12 MB bounded fetch with truncation detection). Strictly allowlists HTTPS `abs.twimg.com` bundle URLs and first-party X API hosts; never sends X cookies to `pbs.twimg.com` or `video.twimg.com`.
  - Adds multi-tab `x-web` GraphQL enumeration (`UserOriginalsTimeline`, `UserRepostsTimeline`, optional `UserRepliesTimeline` for **All Posts & Reposts**; `UserPhotoTimeline` for **Media Tab Only**) with encoded resume cursors (`tab_idx|cursor`) and SSR single-post resolution (`tweet_result_by_rest_id`).
  - Handles observed `x-web` JSON fields (`user_result_by_screen_name`, `TimelinePinEntry`, snake_case `module_items` and `cursor_type`, `media_entities2`, `details.full_text`, `details.created_at_ms`).
  - Adds sanitized stage diagnostics (`profile_selected`, `auth_verification`, `page_fetch`, `script_discovery`, `operation_discovery`, `cursor_continuation`, `asset_normalization`) with zero secret persistence.
- **Social Media Lightbox Preview, editable cap & safe diagnostics (`src/views/SocialView.svelte`, `src-tauri/src/social/adapter.rs`, `src-tauri/src/social/generic_adapter.rs`, `src-tauri/src/social/service.rs`, `src/lib/types.ts`):**
  - Adds full-size Lightbox Preview Modal (zoom toggle, prev/next carousel navigation, `ArrowLeft` / `ArrowRight` / `Escape` keys, `<video controls>`) completely separate from selection/download controls.
  - Exposes editable **Max items** input in the X Account Mode bar, collapsible sanitized **Diagnostics** panel, `duplicate_count` / `posts_scanned` / `unique_media_count` reporting, and **Download All** action into the shared queue.
  - Rejects HTML/JSON/XML/text magic-byte responses when expecting downloaded images or videos.
- **Mobile Instagram / Threads / Facebook image & carousel extraction and preview (both `Android/Uncensored/` and `Android/PlayStore/`):**
  - Clean-room public-first `SocialMediaExtractor` preserving original JPEG/PNG/WebP/GIF images and full carousels/albums in `Auto` mode instead of forcing them through video extraction flags.
  - Magic-byte and `BitmapFactory` dimension verification (rejecting HTML/JSON error pages, avatars, tracking pixels, and broken thumbnails) with expiring signed CDN URL refresh from the original permalink.
  - Adds `Preview Media` button, lazy bounded-resolution thumbnail carousel, `All / Images only / Videos only` filter, and full-screen zoom/pan + `VideoView` `MediaPreviewDialog` (opening a preview never starts a download).
  - Fixes Play Store `HomeScreen` single-link auto-default for Instagram, Threads, and Facebook from `MediaMode.VIDEO` to `MediaMode.AUTO`.
  - Adds JVM unit tests (`SocialMediaExtractorTest.kt` in both editions, `GitHubAppUpdaterTest.kt` in Uncensored) with `testImplementation("org.json:json:20240303")` (test scope only).
- **Android Uncensored GitHub Releases updater (`Android/Uncensored/.../updater/GitHubAppUpdater.kt`):**
  - Checks latest stable GitHub release once per foreground session (ignoring drafts, prereleases, and `-dev` artifacts) with HTTPS, SHA-256 checksum check, package ID match, `versionCode` check, and installed signing certificate verification before launching Android's Package Installer flow.
  - Never included in `Android/PlayStore/`.
- **First-launch Liquid Glass default & `yt-dlp` update banner (both Android editions):**
  - Migrates genuinely fresh installs (no saved theme preference and no existing DB jobs) to **Liquid Glass**, preserving explicit theme selections across upgrades.
  - Checks installed vs. latest `yt-dlp` version on first launch/upgrade via `YtDlpUpdateChecker` and displays an inline Home banner with **Update yt-dlp now**, progress, retry, and **Continue with current**.

### Fixed
- **X web-client metadata discovery failure:** Eliminated `"Could not locate X web client script metadata for dynamic GraphQL discovery."` on modern `x-web` HTML responses (verified live against an authorized session across All Posts & Reposts, Media Tab Only, single-post SSR, real JPEG/MP4 CDN magic bytes, and invalid-cookie rejection).
- **Android Uncensored fail-closed release signing (`.github/workflows/release.yml`, `Android/Uncensored/app/build.gradle.kts`):**
  - Replaced silent ephemeral debug-key CI signing with fail-closed `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` verification (`IMD_REQUIRE_RELEASE_SIGNING=true`), `PrivateKeyEntry` check, `zipalign` (4-byte & 16 KB page-aligned), `apksigner` cert digest verification against the configured keystore fingerprint, post-upload re-download verification, and `shred -u` temp keystore cleanup.
  - Play Store edition remains strictly isolated and is never built in GitHub Actions.
- **Bounded image preview loading (`MediaPreviewDialog.kt`):** Streams image previews with a hard 20 MB cap before decoding.

### Changed
- **Version synchronized to `7.0.2`** across Windows and both Android editions (`versionCode 70002`).

## [7.0.1] — X / Social Media Reliability, Cookie Profile Fallback, Exact YouTube Retry, Dropdown Consistency & Whole-App Metrics

### Added
- **X account media enumeration & explicit modes (`src-tauri/src/social/x_provider.rs`, `src/views/SocialView.svelte`):**
  - Supports three distinct X modes: **All Posts & Reposts** (default for profile roots, with optional **Include replies** and **Include quoted post media** toggles), **Media Tab Only** (default for `/media` URLs), and **Single Post** (`/status/<id>`).
  - Clean-room independent Rust implementation using `reqwest`, `serde_json`, and runtime-discovered web client metadata (zero hardcoded bearer tokens or GraphQL query IDs committed; zero GPL code copied; no Selenium/ChromeDriver dependency).
  - Supports original posts, repost wrappers (`retweeted_status_result`), quote posts (deduplicated), multi-image carousels (`?name=orig`), video MP4 variants, animated GIFs, media filters (`All / Images / Videos / GIFs`), bounded cursor pagination keyed by opaque `profile_id`, `Retry-After` / `x-rate-limit-reset` cooldowns, skip-on-tombstone resilience, **Continue discovery**, **Cancel**, live `x-discovery-progress` updates, and one-click bulk download into the shared `sjob_*` queue.
  - Records `media_kind`, `source_relation`, `status_id`, `post_permalink`, `author_handle`, and `published_at` per asset; quote-post items use their canonical `post_permalink` when refreshing expired ephemeral URLs.
- **Browser-based X sign-in modal (`src/components/XSignInModal.svelte`):**
  - Replaces the blank white embedded WebView2 popup (`social_open_x_login_window`) with a default-browser sign-in flow and actionable modal (**Open X in default browser**, **Import session**, **Import from browser**, **Verify session**, stored X profile status summary, and **Close**).
- **Cookie profile rename, enable/disable, priority ordering & automatic fallback (`src-tauri/src/cookies.rs`, `src-tauri/src/db.rs`, `src/views/SettingsView.svelte`):**
  - Adds backward-compatible `enabled` (existing profiles migrate to `true`), `priority`, `last_used_at`, `last_working_at`, and `last_error` fields, deterministic ordering (`priority ASC, label ASC, profile_id ASC`), transactional Tauri commands (`rename_cookie_profile`, `set_cookie_profile_enabled`, `reorder_cookie_profiles`), domain/source/status UI summary, and inline label validation.
  - Removes the single global active-profile requirement: requests automatically try all enabled compatible profiles for the target domain/provider in priority order, rotating **only** on confirmed expired/rejected/unauthorized sessions — never on HTTP 429, challenges, MFA, network errors, 5xx, or generic HTTP 403s without session-rejection evidence. X cookies are strictly never sent to `pbs.twimg.com` or `video.twimg.com`.
- **Exact original YouTube URL option in Failed / Needs Review (`src/components/CandidateReviewModal.svelte`, `src-tauri/src/pipeline.rs`, `src-tauri/src/lib.rs`):**
  - Adds **"Download exact original URL (no matching)"** (`approve_exact_source_audio` / `apply_exact_source_audio_decision`), switching the job persistently to `DirectSourceAudio` with its exact retained original URL (preserving query parameters and full duration), bypassing Aeri, SpotifyLegacy, catalogue matching, preview candidates, duplicate reuse, and saved approved-source overrides without writing a new override.
- **Footer Metrics details popover & expanded telemetry (`src-tauri/src/telemetry.rs`, `src/App.svelte`, `src/app.css`):**
  - Reports whole-app CPU%, RAM (working set + private bytes), and aggregate RX/TX transfer speed across all app-managed active transfers (`pipeline`, `direct_dl`, `universal_service`, `social/service`, `deps`, `updater`) independent of selected job, with `active_transfer_count`, `cpu_status`, `ram_status`, `measurement_scope`, and a clickable **Metrics details** popover.
- **Updated contextual tutorials & Settings Search (`src/lib/tutorials.ts`, `src/lib/settingsIndex.ts`):** Covers X account modes, cookie profile enable/order/fallback, exact original URL retry, footer metrics, and updated search keywords.

### Fixed
- **X profile routing & avatar exclusion (`src/views/SocialView.svelte`, `src-tauri/src/social/service.rs`, `src-tauri/src/social/generic_adapter.rs`):** X profile URLs now always route to `XMediaAdapter` instead of generic HTML scraping; `profile_images`, `profile_banners`, `default_profile_images`, `abs.twimg.com`, emojis, and hashflags are excluded from downloadable media assets.
- **X sign-in blank white window:** Eliminated the unconfigured `x-login` child WebView2 window that hung white and had to be killed from Task Manager.
- **Footer CPU disappearance & 0 B/s speed during active downloads (`src-tauri/src/telemetry.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/pipeline.rs`, `src-tauri/src/social/service.rs`, `src-tauri/src/direct_dl.rs`, `src-tauri/src/universal_service.rs`, `src-tauri/src/deps.rs`, `src-tauri/src/updater.rs`):**
  - Fixed permanent CPU disappearance after child processes (`yt-dlp`, `ffmpeg`, WebView2) exited by tracking per-PID CPU counters instead of comparing the sum against a monotonic peak; missing CPU now shows `—` with an explanatory tooltip instead of silently disappearing.
  - Wired `AppTransferMeter` + `begin_transfer()` RAII guards across all download subsystems, handled `yt-dlp` multi-stream byte counter resets, primed CPU baseline at startup, and honored `metrics_sample_interval_ms` (default `1000 ms`).
- **Generic HTTP 403 cookie rotation safety (`src-tauri/src/social/x_provider.rs`):** Classified generic HTTP 403 responses without explicit session-expiry evidence as `SocialErrorKind::PrivateContent` without `"expired"` wording so backup cookie profiles are not rotated unnecessarily.
- **X URL routing guard in `SocialView.svelte`:** Tightened **Media Page / Paginated Gallery** routing regex to match `x.com`, `twitter.com`, `mobile.twitter.com`, `fxtwitter.com`, `vxtwitter.com` (with or without trailing slash), and `t.co` short links.
- **Test suite reliability & lint cleanup (`src-tauri/src/bulk_import.rs`, `src-tauri/tests/ytm_catalogue_upgrade.rs`, `src-tauri/src/social/x_provider.rs`):**
  - Replaced the missing untracked local ZIP fixture dependency in `regression_fixture_chatexport_zip_extracts_all_15_in_order` with a deterministic in-test synthetic 15-entry Telegram ZIP fixture (zero private user data).
  - Updated the stale `sound_volume_percent` assertion in `qualifier_and_notification_settings_invariants` from `60` to the documented product default `70` (matching `settings.rs`, `notifications.rs`, `App.svelte`, and `SettingsView.svelte`).
  - Added `media_tab_module_grid_deduplicates_across_pages_and_respects_filter` synthetic fixture test, formatted `x_provider.rs` with `rustfmt`, and cleared all 6 Clippy style lints in `x_provider.rs`.
- **Dropdown / select visual consistency across the entire UI (`src/components/CustomSelect.svelte`, `src/app.css`, all views & dialogs):** Replaced every remaining native `<select>` element in `src/` with the rounded, theme-aware, portal-positioned `CustomSelect` supporting Light, Dark, Liquid Glass, all accent palettes, `forced-colors` high contrast, reduced motion, keyboard navigation, type-to-search, and ARIA roles.

### Changed
- **Version synchronized to `7.0.1`** across all Windows and Android project files (`versionCode 70001` for both Android editions).

### Notes
- X account enumeration and error/rotation behavior are verified with deterministic synthetic fixtures and local mock HTTP tests; live owner-authorized X account testing and interactive Windows GUI inspection remain manual checks (see `docs/TESTING.md`).

### Security
- Reinforced cookie profile domain scoping, single ephemeral RAII-wiped cookie files per child process, secret redaction in profile attempt diagnostics, and zero credential persistence in logs/SQLite/source.

## [7.0.0] — Performance Architecture, One-Click Tools, Windows UX, X & Generic Media Pages, MSIX Capture

### Added
- **First-launch tool setup & one-click in-place dependency updates (`DependencySetupPanel.svelte`, `DependencyBanner.svelte`, `deps.rs`):**
  - Displays **Set up your download tools** after the welcome tutorial completes, with per-tool status, required vs. recommended labels, progress, retry, cancellation, and Skip.
  - Adds persistent inline **Install / Update** banners on active pages (including outdated `yt-dlp` >90 days warnings) so users never have to open Settings to update tools.
  - Detects `yt-dlp` installation kind (managed binary, standalone binary, pip/Python, WinGet), enforces per-tool async update locks, and keeps existing working tools intact until verification succeeds.
- **Anti-spam download notifications across Windows and both Android editions:**
  - Coalesces progress into a single ongoing notification per active session/queue (throttled by interval and percentage delta), suppresses per-item completion floods on large batches (emitting a single summary instead), adds quiet hours and secret redaction on Windows, and applies matching throttled batch suppression in both `Android/Uncensored/` and `Android/PlayStore/`.
- **Native Windows taskbar progress (`windows_taskbar.rs`):**
  - Uses `ITaskbarList3` COM (`SetProgressState` / `SetProgressValue`) on a dedicated thread with deterministic aggregation across active (green), paused/attention (yellow), error (red), indeterminate, and cleared (`TBPF_NOPROGRESS`) states.
- **Windows close-to-tray, single-instance handoff & quiet foreground auto-updates (`tray.rs`, `single_instance.rs`, `AppUpdateBanner.svelte`):**
  - Clicking close during active jobs minimizes to the system tray (configurable default ON, plus optional always-minimize-to-tray), with a single stable tray ID and Open / View Downloads / Pause All / Resume All / Exit menu.
  - Relaunching while hidden in the tray signals the existing instance via Windows named mutex + named pipe to restore and focus the original window without starting a second scheduler.
  - GitHub edition switches Tauri updater `installMode` to `quiet` (per-user NSIS), shows an in-app bottom update banner, preserves SQLite state, and relaunches in the foreground via `--show-window` / `open_foreground_on_next_launch`. Microsoft Store builds never run the GitHub updater.
- **Windows footer system metrics (`telemetry.rs`, `App.svelte`):**
  - Displays lightweight app-only transfer speed, main + WebView2 process-tree RAM, and CPU% immediately left of the Device Connect icon, configurable in Settings.
- **Settings Search, High Contrast, A11y & rounded dropdown consistency (`settingsIndex.ts`, `CustomSelect.svelte`, `app.css`):**
  - Adds cross-section Settings Search with synonyms/aliases, keyboard navigation, Escape to clear, and highlight jump-to-setting.
  - Adds High Contrast toggle, Windows `forced-colors` alignment, reduced motion, and UI scaling controls, plus rounded dropdown/menu styling across Light, Dark, System, Liquid Glass, and High Contrast themes.
- **Social Media — X support & generic public media-page adapters (`social/adapter.rs`, `social/x_provider.rs`, `social/generic_adapter.rs`):**
  - Independently implements `MediaPageAdapter` providers for public **X** posts/profiles (public-first syndication + yt-dlp fallback, original-quality image URL upgrade, optional DPAPI-encrypted isolated session login — zero raw token inputs, zero GPL code copied, zero bypasses) and **additional compatible public media pages** (static HTML/OpenGraph/JSON-LD/srcset/lazy-load/pagination extraction with SSRF guard, bounded limits, and SQLite cursor persistence).
- **Updated tutorials & Settings:** Expands contextual tutorials and settings for tool setup, notifications/quiet hours, tray behavior, Settings Search, taskbar progress, footer metrics, X & generic media pages, discovery counts, and accessibility.

### Changed
- **Large-queue performance & 3 GB RAM fix (`db.rs`, `pipeline.rs`, `VirtualList.svelte`, `App.svelte`):**
  - Eliminated O(n²) `sessions.manifest_json` rewrites for sessions exceeding 30 jobs (schema v9 adds covering indexes and `social_discovery_cursors`), coalesced 250 ms `job-progress-batch` updates, made `upsertActivity` O(1) without sorting per event, throttled `add_log` pruning, and added virtualized rendering in `DownloadsView.svelte` when filtered lists exceed 80 rows.
  - Verified benchmark: 3,000-job insert in 656 ms, manifest footprint 856 bytes (down from multi-MB per-transition rewrites), 200 job transitions in 377 ms.
- **Truthful speed/ETA & discovery lifecycle (`telemetry.rs`):**
  - Monotonic EWMA speed/ETA displays `Calculating…`, `<1 KB/s`, `Stalled (0 B/s)`, `Preparing…`, `Estimating`, or `Unavailable` honestly without invented dashes or false totals; collection queues cannot complete while producer enumeration is still active.
- **Microsoft Store packaging switched from MSI to MSIX Packaging Tool capture EXE (`.github/workflows/release.yml`, `src-tauri/tauri.microsoftstore.conf.json`, `scripts/release/`, `docs/MICROSOFT_STORE_BUILD.md`):**
  - Removed WiX/MSI generation, `scripts/release/read-msi-metadata.ps1`, and `inspect-msi` (no MSI assets generated or published in v7.0.0+).
  - Builds `Intense-Media-Downloader-7.0.0-Windows-x64-MSIX-Capture-setup.exe` in an isolated target directory with `--features microsoft-store` (no Authenticode certificate required; intended strictly as input to MSIX Packaging Tool, with Microsoft Store handling production MSIX signing).
- **Version bumped to `7.0.0` across all editions** (`versionCode 70000` for both Android editions).

### Security
- Added `.gitignore` protections for `*.cookies.json`, `x_cookies.json`, `Website Scrapers.zip`, and `browser-profile*/`; verified no cookies or third-party site credentials are present in source control.

## [6.0.1] — Direct Download Source Artwork, Store Screenshots & MSI Validation Fixes

### Added
- **Direct Download source artwork & metadata inspection across all three editions (Windows, Android Uncensored +, Android Play Store):**
  - Performs bounded metadata-only inspection (`--dump-single-json --skip-download --no-playlist`) strictly against the exact submitted URL to obtain the source `title`, best valid `thumbnail`, `duration`, and optional uploader/artist without replacing the URL or running Aeri/Spotify matching.
  - Uses title-only sanitized filenames and preserves source thumbnail aspect ratios (including 16:9 YouTube thumbnails, strictly scoped to `DirectSourceAudio` while catalogue Audio artwork rules remain unchanged), displaying and embedding artwork across Downloads, History, Recent Downloads, and Failed/Details UI with non-fatal warnings on metadata/artwork failure.
  - Persists `thumbnail_url`, `duration_seconds`, `metadata_warning`, and `artwork_warning` columns across Windows SQLite and both independent Android SQLite databases (schema v4, non-destructive migration), with expanded Rust, Kotlin JUnit, and frontend tests.
- **Microsoft Store Desktop Screenshots (`store-assets/microsoft-store/screenshots/`):** Added 7 genuine 1920×1080 desktop captures of the running Windows app with Partner Center captions (<= 200 characters each).

### Fixed
- **Microsoft Store MSI identity & validation (`.github/workflows/release.yml`, `src-tauri/tauri.microsoftstore.conf.json`, `scripts/release/read-msi-metadata.ps1`, `docs/MICROSOFT_STORE_BUILD.md`):**
  - Explicitly declared `bundle.publisher: "Intense Softwares"` in `src-tauri/tauri.microsoftstore.conf.json` and asserted effective merged identity before Stage 1/2 builds.
  - Updated MSI smoke tests to use `/qn` (`msiexec /i ... /qn /norestart /L*V ...` and `/x ... /qn`), verify Windows Installer completion status, assert exactly one Add/Remove Programs entry (`DisplayName`, `Publisher`, `DisplayVersion`, `WindowsInstaller = 1`, `UninstallString`), check for unexpected third-party bundleware entries, and confirm clean removal on uninstall.

### Changed
- **Version bumped to `6.0.1` across all editions** (`versionCode 60001` for both Android editions; Windows `package.json`, `package-lock.json`, `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `constants.rs`, Svelte fallbacks, both `SpotifyResolver.kt`, docs, wiki, and website).

## [6.0.0] — Cross-Edition Links, Play Store Access & Reviews, Microsoft Store MSI & Windows Accessibility

### Added
- **True Audio-mode Direct Download across all three editions (v6.0.0 — Windows, Android Uncensored +, Android Play Store):**
  - Added an explicit **Direct Download** button in Audio mode only (hidden in Video mode) that keeps each submitted HTTP/HTTPS URL as the exact download source without calling Aeri matching, Spotify matching, catalogue resolution, duplicate skipping, or saved approved-source overrides.
  - Performs **metadata-only inspection** (`--dump-single-json --skip-download --no-playlist`) strictly against the exact submitted URL to obtain the source's own `title`, best valid `thumbnail`, `duration`, and optional uploader/artist (never replacing the URL with `webpage_url`/`original_url`/`canonical_url`). Metadata failures/timeouts are non-fatal and fall back cleanly to the safe URL-derived filename with a recorded warning.
  - Uses a **title-only sanitized filename** (no `Unknown Artist`, provider, video ID, or `Direct Download` prefix) and sets the embedded title tag to the source title without inventing artist/album tags. Accepts and preserves the aspect ratio of the exact submitted source thumbnail (including ordinary 16:9 YouTube thumbnails, an explicit exception solely for `DirectSourceAudio` while normal catalogue Audio artwork rules remain unchanged), displays it across Downloads, History, Recent Downloads, and Failed/Details UI, and embeds it as cover artwork (respecting `embed_artwork`, with non-fatal warnings if image fetch/validation/embedding fails).
  - **Windows (`src-tauri/src/models.rs`, `url_parser.rs`, `ytdlp.rs`, `artwork.rs`, `tagger.rs`, `naming.rs`, `db.rs`, `activity.rs`, `pipeline.rs`, `lib.rs`, `src/lib/directDownload.ts`, `src/views/MusicVideoView.svelte`, `DownloadsView.svelte`, `FailedView.svelte`, `src/app.css`):** Added persisted immutable `AudioResolutionStrategy::DirectSourceAudio` (keeping honest `origin_provider`), bounded metadata inspection (`Semaphore(3)` + timeout), URL secret redaction for logs, SSRF-safe raw thumbnail fetcher (`15 MB` cap, HTML/corrupt rejection, aspect-ratio preserved), `embed_metadata_and_artwork_with_opts()`, SQLite column updates on conflict, `Direct` badges, exact-URL `build_download_audio_args()` (`--no-playlist`, `-f bestaudio/best`, no duration limits), and FFprobe `verify_duration_preserved()`.
  - **Android Uncensored + & Android Play Store:** Added persisted SQLite `direct_audio`, `thumbnail_url`, `duration_seconds`, `metadata_warning`, and `artwork_warning` columns (schema v4 in each independent DB, non-destructive migration), pure-Kotlin `DirectAudioMetadata` JSON parser / title-only sanitizer / `%`-escaping / SSRF guard / duration check, `inspectDirectAudioMetadata()`, `cacheDirectAudioThumbnail()`, `--embed-thumbnail` with safe non-fatal audio fallback, async thumbnail rendering in `QueueScreen`, Audio-mode **Direct Download** button, `Direct` queue label, and expanded JUnit tests.
  - Spotify URLs/URIs, search text, local paths, dedicated playlists, and channel pages are rejected with actionable messages; normal **Preview**, **Add to Queue**, `DirectYouTubeAeri`, `SpotifyLegacy`, and Video workflows remain unchanged.
- **Microsoft Store submission MSI pipeline & validation fix (`src-tauri/tauri.microsoftstore.conf.json`, `scripts/release/`, `.github/workflows/release.yml`, `docs/MICROSOFT_STORE_BUILD.md`):**
  - Explicitly declared `bundle.publisher: "Intense Softwares"` in `src-tauri/tauri.microsoftstore.conf.json` (matching base `tauri.conf.json`) and asserted effective merged identity in CI before Stage 1/2 builds.
  - Two-stage Tauri v2 MSI build bundling the offline WebView2 installer (`webviewInstallMode.type: "offlineInstaller"`), locked WiX `upgradeCode` (`b6a67bb2-93b8-5421-a3f4-99169fedfbba`), and `microsoft-store` Cargo feature disabling GitHub self-updates so Store-distributed builds rely on Microsoft Store updates.
  - Preserves the normal NSIS installer, `.sig`, Portable ZIP, and `latest.json` updater channel intact, attaching the Store MSI (`-UNSIGNED.msi` when Authenticode signing secrets are absent) to the exact same draft/verified GitHub Release and `SHA256SUMS.txt`.
  - Backward-compatible asset validation keeps historical releases (`< 6.0.0`) valid without an MSI while requiring it for `6.0.0+`.
  - Updated MSI smoke test to use Microsoft's documented `/qn` switch (`msiexec /i ... /qn /norestart /L*V ...` and `/x ... /qn`), verify Windows Installer completion status in the log, assert exactly one Add/Remove Programs entry (`DisplayName = "Intense Media Downloader"`, `Publisher = "Intense Softwares"`, `DisplayVersion = "6.0.0"`, `WindowsInstaller = 1`, non-empty `UninstallString`), check for unexpected third-party bundleware entries, and verify clean removal after uninstall. Corrected Partner Center docs to leave the EXE-only installer-parameters field blank for MSI packages.
- **Microsoft Store Desktop Screenshots (`store-assets/microsoft-store/screenshots/`):** Added genuine desktop screenshots of the running v6.0.0 Windows application with Partner Center captions (<= 200 characters each) and metadata manifest.
- **Windows Accessibility Upgrades (`src/app.css`, `src/lib/a11y.ts`, `src/App.svelte`, modals & views):**
  - WCAG 2.1 AA contrast compliance (`>= 4.5:1`) verified across all 9 theme × accent combinations (Dark, Light, Liquid Glass × Intense Indigo, Neutral Slate, Emerald) using dedicated `--accent-solid` primary button fills and adjusted muted/status colors.
  - Reusable `dialogFocusTrap` Svelte action for focus saving/restoring, Tab/Shift+Tab trapping, and Escape dismissal across all modal dialogs.
  - Skip-to-content link, `aria-current="page"` navigation states, `aria-live="polite"` status/toast/feedback announcements, `forced-colors: active` Windows Contrast Theme support, explicit `aria-label`s on icon-only controls, keyboard-activated table rows, and `autoLabelSettingRows` wiring `.setting-row` names/descriptions onto Settings controls.
- **Cross-edition discovery across all three apps:**
  - Windows **Settings → About & Privacy** highlights Android Google Play access with the 3-step testing instructions and buttons.
  - Android Uncensored (`+`) **Settings → Other Editions** links to Windows downloads and Google Play 3-step access instructions.
  - Android Play Store **Settings → Other Editions** links to Windows desktop and Android Uncensored (`+`) for more frequent updates.
- **Google Play In-App Review flow (`Android/PlayStore/`):**
  - Added `com.google.android.play:review-ktx:2.0.2`, policy-compliant `PlayStoreReviewHelper` (first prompt after 3 completed downloads, then >= 30 days and >= 10 new downloads, max 5 automatic prompts, no pre-gate questions), JUnit tests, and manual **Rate on Play Store** link in Settings.

### Changed
- **Version bumped to `6.0.0` across all editions** (`versionCode 60000` for both Android editions; Windows `package.json`, `package-lock.json`, `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `constants.rs`, Svelte fallbacks, both `SpotifyResolver.kt`, docs, wiki, and website).
- Documented Google Play testing access steps (Google Group → Opt-in → Play Store listing after ~1 minute) across GitHub README, release notes, docs, wiki, and website.

## [Unreleased]

### Added
- **Clean edition brand marks & Android Uncensored `+` adaptive icon:**
  - Removed the green dot completely from `Android/PlayStore/` (`ic_launcher_foreground.xml` and all density square/round mipmaps) and fixed round-icon border clipping.
  - Added integrated **`IMD+`** vector master (`docs/assets/imd-plus-icon.svg`), Android adaptive icon (`ic_launcher_foreground.xml`, `ic_launcher_monochrome.xml`, `colors.xml`, `mipmap-anydpi-v26/`), and all density mipmaps for `Android/Uncensored/` (**Intense Media Downloader +**).
  - Verified Windows, Play Store, and website base icons remain dot-free and `+`-free.
- **Android Play Store legitimate feature-parity restoration & universal one-input UX (`Android/PlayStore/`):**
  - Minimal 5-tab layout (**Home**, **Queue**, **Tools**, **Connect**, **Settings**) with neutral one-input link workflow (`Paste or enter a link` + `Download`).
  - Local SQLite database (`imd_playstore.db`), persistent queue/history recovery, HTTP `Range` + `If-Range` pause/resume, retry/cancel, configurable concurrency (1–3), and duplicate skipping.
  - Finite non-DRM HTTPS HLS downloading including `#EXT-X-MAP`, `#EXT-X-BYTERANGE`, variant selection, and separate non-DRM audio muxing via built-in Android `MediaExtractor`/`MediaMuxer`.
  - Bulk link file import (`.txt`, `.csv`, `.md`, `.html`, `.json`, `.zip`) via SAF with strict entry/size guards.
  - On-device zero-binary **Tools**: image conversion (`PNG`, `JPG`, `WebP`), Android codec media conversion/remux (`M4A`, `WAV`, `MP4`), and pure-Java archive extraction/creation (`ZIP`, `TAR.GZ` via `commons-compress`).
  - Public `Download/IntenseMediaDownloader/` saving via `MediaStore.Downloads` (API 29+) with optional app storage mode, versioned notification channels/custom sounds, and in-process `IMD-DC-v1` Device Connect (no idle background foreground service).
  - Remains strictly compliant: zero `yt-dlp`, zero `youtubedl-android`, zero bundled FFmpeg binaries, zero YouTube/Spotify/Meta extractors, zero cookie extraction, and zero DRM bypasses.

### Changed
- **Documentation, README, Wiki, and website refresh:**
  - Centered and streamlined `README.md` with balanced SVG download buttons, clean hero monogram, and side-by-side edition marks.
  - Removed stale references to deleted `Android/PlayStore/keystore.properties.example` in `README.md`, `BUILDING.md`, and `docs/wiki/Android-Play-Store.md`.
  - Synced `docs/wiki/Android-Play-Store.md`, `docs/wiki/Android-Uncensored.md`, `docs/wiki/Privacy-and-Security.md`, and `TROUBLESHOOTING.md` with actual v5.1.0+ code.

### Fixed
- **Android Uncensored APK packaging & CI verification (`Android/Uncensored/app/build.gradle.kts`, `.github/workflows/release.yml`):**
  - Removed conflicting `ndk.abiFilters` alongside `splits.abi`, excluded unused 32-bit `lib/x86/**` via `packaging.jniLibs.excludes`, enabled V1/V2/V3 signing config flags, increased Gradle JVM heap to `4096m`, and added `zipalign -c 4` + `apksigner verify` gates refusing to substitute split APKs for the universal APK.
- Removed visible legacy `IntenseLinkDownloader` label from Play Store `SaveLocationMode.APP_STORAGE` description (while keeping internal directory compatibility).

## [5.1.0] — Liquid Glass Theme, Distinct Android IDs, Play Store Upgrade & Legal Pages

### Added
- **Liquid Glass theme across all three editions (Windows, Android Uncensored +, Android Play Store):**
  - Preserves **System**, **Light**, and **Dark** theme modes and adds **Liquid Glass** as a persisted selectable option in Settings.
  - **Windows (`src/app.css`, `src/App.svelte`, `src/views/SettingsView.svelte`, `src-tauri/src/settings.rs`):** Layered translucent surfaces with subtle radial backdrop gradients across all 3 accents (**Intense Indigo**, **Neutral Slate**, **Emerald**), specular inner highlights, low-contrast hairline borders, restrained `backdrop-filter` blur strictly on structural chrome/panels/modals/toasts, and automatic `@supports` + `prefers-reduced-transparency` high-contrast fallbacks.
  - **Android Uncensored + & Play Store (`Theme.kt`, `PlayStoreTheme.kt`):** Seamless layered radial `Canvas` backdrop with translucent specular-bordered surfaces, frosted bottom navigation bar and dialogs, higher translucency on Android 12+ (`API 31+`), and an automatic higher-opacity fallback on Android 8–11. Fixed state reset when switching between Liquid Glass and Light/Dark/System by keeping a single stable backdrop container.
- **Android Play Store (`Intense Media Downloader`) UI & feature upgrades:**
  - Polished 4-tab Jetpack Compose layout (**Link**, **Downloads**, **Connect**, **Settings**) while preserving all Android Studio AI local improvements (API 36 target, finite non-DRM HLS downloading & parser tests, `build-release.ps1`, `PLAY_STORE_RELEASE_CHECKLIST.md`).
  - Added **Downloads** tab listing real saved files from app-specific storage with **Details** dialog, zero-permission `FileProvider` **Open** / **Share**, and **Delete** with confirmation.
  - Added **Appearance** theme picker (System, Light, Dark, **Liquid Glass**), notification toggles/sound/volume controls, and clickable **Privacy Policy** & **Terms and Conditions** links in Settings opening the public pages in the user's browser.
- **Public Play Store legal pages on the Intense Softwares website:**
  - Privacy Policy: `https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy-policy/` (verified against actual manifest permissions, dependencies, local storage, encryption, direct HTTPS downloads, and local Wi-Fi Device Connect).
  - Terms and Conditions: `https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms-and-conditions/` (accurately documents Play Store edition restrictions and non-DRM/non-platform scope).
- **Abstract README hero illustration (`docs/assets/imd-readme-hero.svg`):**
  - Self-contained SVG illustrating Windows + Android availability, Liquid Glass UI, media/link downloading, and local Wi-Fi Device Connect.
- **Prominent README downloads section:**
  - Added top-of-README download badges for Windows Installer (`.exe`), Windows Portable (`.zip`), Android Uncensored + (`.apk`), and Play Store edition source/info.

### Changed
- **Version bumped to `5.1.0` across all editions** (`versionCode 50100` for both Android editions; `package.json`, `package-lock.json`, `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `constants.rs`, Svelte fallbacks, `SpotifyResolver.kt`, and both Gradle builds).
- **Distinct Android application IDs:**
  - Android Uncensored (`+`): `com.intensesoftwares.intensemediadownloader.uncensored` (keeps `+` branding and existing Kotlin namespace).
  - Android Play Store (`Intense Media Downloader`): `com.intensesoftwares.intensemediadownloader` (keeps standard non-`+` branding, `compileSdk/targetSdk 36`, manual signing, and CI exclusion).
- **Updated documentation, website, and Play Store release checklist** for v5.1.0, Liquid Glass, legal links, and edition separation.

### Fixed
- Removed obsolete `4.2.0` tutorial version fallbacks in `src/App.svelte`.
- Fixed CSS root selector (`:root[data-theme='liquid-glass']`) so the Liquid Glass backdrop spans the full viewport properly.

## [5.0.2] — Device Connect Auto-Accept, Android Crash Fix, Public Downloads & Final Polish

### Added
- **Independent Device Connect auto-accept settings (Windows + Android, both default OFF):**
  - `Automatically accept incoming pairing requests`: shows a trust warning confirmation before enabling; still enforces PIN-derived HMAC proof, Ed25519 identity signature verification, replay protection, rate limiting, protocol version checks, and local-network restrictions.
  - Per-device `Automatically accept incoming download requests from this device`: persisted independently per paired device, reset on PIN rotation, re-validates payloads and re-classifies every URL locally before queuing into the centralized scheduler, and sends status updates back to the sender.
- **Android public Downloads storage (`MediaStorageHelper.kt`):**
  - Saves completed downloads and conversions into `Internal Storage/Download/IMD/` (`YouTube`, `YouTube Music`, `Spotify`, `Instagram`, `Threads`, `Facebook`, `Universal`, `M3U8`, and `Converted`) using Android Scoped Storage (`MediaStore.Downloads` with `IS_PENDING` handling on Android 10+, FileProvider fallback on Android 8–9) with no `MANAGE_EXTERNAL_STORAGE` permission.
  - Uses an internal temporary working directory for `yt-dlp`, FFmpeg, HLS, and archive operations, publishing final files atomically and persisting `output_uri`, `mime_type`, and `relative_path` in SQLite schema v2 (preserving existing rows).
- **Android completed download actions & completion notification action (`QueueScreen.kt`, `NotificationHelper.kt`):**
  - Added **Open File**, **Open Location** (with an informative fallback dialog showing exact folder + file name + Open File action when no folder-capable file manager is available), and **Share** using secure content URIs and temporary read grants.
  - Added per-job **Open** action directly on completion notifications pointing to that exact job's downloaded URI.
- **Android Uncensored `+` branding (`Intense Media Downloader +`):**
  - Applied consistently across app launcher name, app heading, Settings About, notifications, Device Connect copy, and release artifact names (`Intense-Media-Downloader-Plus-*-Android-Uncensored*.apk`), keeping package/protocol/database IDs unchanged and leaving `Android/PlayStore/` branding untouched.
- **Android startup notification permission & live Settings refresh:**
  - Shows a one-time rationale dialog on first launch (Android 13+) before requesting `POST_NOTIFICATIONS`.
  - Refreshes permission state immediately on permission callback and on `ON_RESUME` from system settings; handles permanently denied state with **Open App Settings**.
- **Android on-demand Music Library permission (`ToolsScreen.kt`):**
  - Requests only `READ_MEDIA_AUDIO` (Android 13+) or `READ_EXTERNAL_STORAGE` (Android 12 and below) when tapping **Scan Device Music**, handles empty libraries and denial with **Try Again** / **Open App Settings**, and removes unnecessary `READ_MEDIA_VIDEO` / `READ_MEDIA_IMAGES` manifest declarations.
- **Android Play Store signing template (`Android/PlayStore/keystore.properties.example`):**
  - Added gitignored `keystore.properties` and `IMD_PLAYSTORE_*` environment variable signing support without committing keys or passwords.

### Fixed
- **Critical Android post-pairing crash (`DeviceConnectScreen.kt`):**
  - Reproduced live on API 35 emulator: `java.lang.IllegalArgumentException: Key "IMD-..." was already used` in `LazyColumn` because both `discoveredDevices` and `pairedDevices` shared the same bare `deviceId` key. Fixed with distinct prefixed keys (`disc:`, `paired:`, `tx:`) and deduplication in `PreferencesStore` and `publishSnapshot()`.
- **Android Device Connect lifecycle, threading, and safe diagnostics (`DeviceConnectService.kt`, `Discovery.kt`, `PreferencesStore.kt`, `DeviceConnectHostService.kt`):**
  - Replaced silent `handleClient()` exception swallowing with safe sanitized diagnostics (never logging PINs, keys, or secrets) and separate `CancellationException` rethrow.
  - Guarded `NsdManager.ResolveListener` callbacks, serialized `resolveService` calls, synchronized paired-device storage mutations with corrupted-entry validation, validated 32-byte `shared_pairing_secret_b64` length before acknowledging pairing, moved Argon2id/`enable`/`setPin` off the main thread, added outgoing SAS verification dialog on Android, and added Android 15 `onTimeout` handling.
- **Windows Device Connect modals & notice styling (`DeviceConnectModals.svelte`, `SendToDeviceModal.svelte`, `DeviceConnectSettingsPanel.svelte`):**
  - Refactored incoming download queue, pairing confirmation, and send-to-device modals to use the shared `.modal-header` / `.modal-body` / `.modal-footer` layout for consistent padding, spacing, and responsiveness.
  - Replaced undefined `.banner*` classes with the design system's `.notice*` classes.

## [5.0.0] — Multi-Platform Ecosystem, Device Connect & Notification Engine Overhaul

### Added
- **Device Connect (`IMD-DC-v1`) local-network pairing & queue transfers (`src-tauri/src/device_connect/`, `docs/device-connect-protocol.md`):**
  - Off by default with zero listening sockets or broadcasts while disabled.
  - Unique random device identity (`IMD-DESKTOP-XXXXXX` / `IMD-ANDROID-XXXXXX`) with Ed25519 keypair, editable friendly name, and 6–12 digit PIN stored only as an Argon2id hash (pairing secret DPAPI-sealed on Windows / Android Keystore-protected on Android; never plaintext, logged, or broadcast).
  - mDNS/DNS-SD discovery (`_imd-connect._tcp.local.`) with private-subnet UDP fallback beacon (port `47832`).
  - Authenticated pairing handshake (ephemeral X25519 DH + PIN-derived HKDF-SHA256 + Ed25519 signatures + constant-time HMAC-SHA256 proof + 6-digit SAS verification code + explicit mutual confirmation on both devices + per-IP exponential rate limiting after 5 failed attempts).
  - ChaCha20-Poly1305 AEAD encrypted sessions with monotonic counter nonces, replay nonce cache, and strict local-network IP boundaries.
  - Idempotent queue transfers (`transfer_id`), explicit **Review Queue / Accept / Reject** prompt on the receiver, offline-device explanations, PIN-change re-pairing invalidation, device trust revocation, and transfer history.
  - **Send to Device** integrated into Music & Video, Social Media, Universal Downloader, M3U8 & Direct, and Bulk Import. Incoming URLs are always re-classified locally by the receiving device's own router (client category hints are never trusted) and queued into the existing centralized scheduler.
- **Two strictly separate Android editions (`Android/`):**
  - `Android/Uncensored/` (`com.intensesoftwares.intensemediadownloader`) — Full-featured native Kotlin + Jetpack Compose Material 3 mobile-first app with `youtubedl-android` (`yt-dlp` + FFmpeg), Spotify public oEmbed resolution, direct HTTPS & non-DRM HLS downloads, Telegram/bulk export link extraction, local image/media/archive conversion, MediaStore music library scanner, foreground download service, persistent SQLite queue recovery, Android 8+ Notification Channels & custom sounds, and Device Connect. Compiled automatically by GitHub Actions.
  - `Android/PlayStore/` (`com.intensesoftwares.intensemediadownloader.playstore`) — Completely separate Google Play compliant Android Studio project focused on direct publicly accessible HTTPS downloads, non-DRM HLS streams, notifications, and pairing with Windows IMD over local Wi-Fi to forward links. Source-only; excluded from GitHub Actions.
- **ICM Architect workspace structure:**
  - Added root `AGENTS.md` routing table and scoped `CONTEXT.md` contracts for `src-tauri/src/device_connect/`, `Android/`, `Android/Uncensored/`, and `Android/PlayStore/`.
- **GitHub Actions multi-platform release workflow (`.github/workflows/release.yml`, `scripts/release/release-lib.mjs`):**
  - Extended the existing release workflow with an `android_uncensored` job that compiles `Android/Uncensored/` ONLY, packages universal + arm64-v8a APKs (and AAB when release signing secrets are configured), generates `SHA256SUMS-Android-Uncensored.txt`, and attaches assets to the corresponding GitHub Release. Clearly labels debug-signed dev APKs when signing secrets are absent.
  - Synchronizes version metadata across Windows and both Android Gradle projects.
- **Expanded README & Wiki documentation:**
  - Added accurate Windows 10/11 x64, Android, top-language, language count, stars, release, downloads, license, build status, citation, and externally hosted `hits.sh` views badges (with explicit disclosure that `hits.sh` is not official GitHub traffic analytics).
  - Added Wiki pages for Windows Application, Android Uncensored, Android Play Store, Device Connect, Device Pairing, Queue Transfers, Notification Settings, Notification Sounds, Security and Privacy, and GitHub Releases.

### Fixed
- **Notifications & Windows sound playback overhaul (`src-tauri/src/notifications.rs`, `src-tauri/src/settings.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/pipeline.rs`, `src/App.svelte`, `src/views/SettingsView.svelte`):**
  - Fixed silent defaults: previously all event channels defaulted to `Notification` (without sound) even when `sound_enabled` was `true`. One-time migration upgrades legacy silent defaults cleanly.
  - Replaced fragile WebView2-only `new Audio().play()` (silently caught errors, autoplay blocks, and background throttling) with a native non-blocking Windows background audio worker thread powered by `rodio` (supports built-in chimes + `.wav`, `.mp3`, `.ogg`, `.m4a`, `.flac` at `0–100%` volume with burst debouncing and device-change retry).
  - Added validated custom sound import copying files into `%APPDATA%\Intense Media Downloader\sounds\` so moving source files never breaks playback.
  - Added missing required notification events: **Entire queue completed** (debounced across all subsystems), **Download requires user attention** (single and collection review/auth holds), **Application update available**, **External tools update available**, and **Device Connect queue received**.
  - Added dedicated **Notification Sounds** section in Settings with master toggle, per-event sound toggles, 4 built-in chimes (`Soft Chime`, `Crystal Bell`, `Warm Tone`, `Subtle Drop`), custom file import, native **Preview**, **Test Notification**, volume slider, and **Restore Defaults**.

## [4.4.2] — Guided Instagram Session Import & Direct Browser Cookie Extraction

### Added
- **Guided Instagram session import tutorial (`src/components/InstagramCookieTutorial.svelte`, `src/views/SocialView.svelte`, `src/views/SettingsView.svelte`):**
  - Added step-by-step **How to import your Instagram session** guide covering **Method 1 — Export cookies.txt (recommended)** using the third-party `Get cookies.txt LOCALLY` Chrome Web Store extension (with direct clickable link, explicit non-affiliation notice, Netscape export instructions, and visual reference card) and **Method 2 — Import directly from browser**.
  - Added contextual **Having trouble downloading this post?** recovery section inside Social Media preview cards (shown only when login or browser verification is required, or when opened manually) with direct **Import cookies.txt**, **Import from Browser**, **Verify Session**, and **How to import your Instagram session** controls — without leaving the preview card or losing the post URL.
  - Added a small **How to import cookies** link in the Social Media header and persistent **Authentication Help** panel under **Settings → Social Media**.
- **Modular consent-gated Rust browser cookie import service (`src-tauri/src/browser_cookies/`):**
  - Created `mod.rs`, `discovery.rs`, `profiles.rs`, `chromium.rs`, `firefox.rs`, `cookie_filter.rs`, and `import.rs` without touching `providers.rs`.
  - Discovers only standard OS profile locations for **Google Chrome**, **Microsoft Edge**, **Brave**, and **Firefox** (including `profiles.ini` + `cookies.sqlite`).
  - Detects running browsers read-only via Windows ToolHelp snapshot and asks the user to close them completely with a **Check Again** button (never terminates processes automatically).
  - Strictly enforces Chrome 127+ **Application-Bound Encryption (`v20`)** boundaries — never bypasses ABE, never injects code, never impersonates browser executables, and never reads `app_bound_encrypted_key`, passwords, autofill, history, bookmarks, or unrelated site cookies. Reports `unsupported_browser_encryption` cleanly and directs users to Method 1.
  - Supports legacy Windows Chromium `v10` AES-256-GCM cookies (via documented Windows DPAPI `CryptUnprotectData` + CNG `BCryptDecrypt` and Chrome v24+ `host_key` hash stripping) and Firefox `cookies.sqlite` via zero-overwritten temporary read-only snapshots.
- **Strict social-domain cookie filtering & `CookieManager` integration (`src-tauri/src/cookies.rs`, `src-tauri/src/lib.rs`):**
  - Added `import_social_netscape_file()`, `import_social_json_export()`, `import_social_browser_cookies()`, and `inspect_social_profile()` routing all imports through the existing Windows DPAPI-encrypted `CookieManager` (no new authentication database).
  - Enforces strict per-platform domain allowlists (`instagram.com`/`cdninstagram.com`, `facebook.com`/`fb.com`/`fb.watch`/`fbcdn.net`, `threads.com`/`threads.net`/`instagram.com`), preserves `#HttpOnly_`, `Secure`, `path`, host-only vs domain-cookie status, and session cookies (`expiry = 0`), discards expired cookies, and always excludes Spotify, YouTube, Google, and unselected sites.
  - Added `browser_cookie_list_profiles`, `browser_cookie_check_running`, `import_social_cookie_file`, `import_social_browser_cookies`, and `social_verify_session` Tauri commands.
- **Explicit browser-import permission dialog (`src/components/BrowserCookieImportModal.svelte`):**
  - Lists only actually detected browsers/profiles, lets the user pick social platforms explicitly, discloses exactly what will and will not be accessed, requires an unchecked consent checkbox before reading any profile, and handles running browsers and unsupported encryption honestly.
- **Improved session verification & results:**
  - Added **Verify Session** in both **Settings → Social Media → Authentication** and Social Media recovery cards reporting distinct statuses: **Session available**, **Session accepted**, **Session expired**, **Login required**, **Verification still required**, **Unsupported browser encryption**, and **No matching social cookies found** without exposing cookie values.
- **Regression tests & documentation (`src-tauri/src/browser_cookies/`, `src-tauri/src/cookies.rs`, `src/lib/cookieProfile.test.mjs`):**
  - Added unit tests for strict allowlist/expiry/session-cookie filtering, `v20` refusal, Firefox `profiles.ini` and `cookies.sqlite` reading, Chromium profile discovery, consent gating, DPAPI social-import round-trips, and YouTube vs Social cookie profile isolation.
  - Updated `README.md`, `CHANGELOG.md`, `CITATION.cff`, `SECURITY.md`, `TROUBLESHOOTING.md`, and Wiki pages (`Home`, `Social-Media`, `Privacy-and-Security`, `Settings`, `Troubleshooting`).

### Fixed
- **Separated YouTube and Social cookie import helpers (`src/views/SettingsView.svelte`, `src/lib/cookieProfile.ts`):**
  - Split into `importYouTubeCookie()` (updates `active_cookie_profile_id`) and `importSocialCookie()` (updates `active_social_cookie_profile_id` via strict social importer without touching YouTube selection), refreshed profile lists after import, and cleared removed profile IDs from both slots cleanly.

## [4.4.1] — Instagram Extraction Repair: Carousel Support, Precise Challenge Detection & Session Recovery

### Fixed
- **Eliminated false-positive CAPTCHA classification (`src-tauri/src/social/html_parser.rs`):**
  - Replaced bare `body_low.contains("captcha")` matching in `classify_response_error()` with `detect_genuine_challenge()`, which requires strong corroborating evidence: redirect URL path containing `/checkpoint`, `/challenge`, or `/captcha`; interactive challenge DOM widgets/forms (`.g-recaptcha`, `.h-captcha`, `.cf-turnstile`, `form[action*='/checkpoint']`, etc.); challenge `<title>` or visible body text (excluding `<script>`, `<style>`, `<noscript>`, `<template>`, and `<svg>`); or explicit structured JSON checkpoint payloads (`checkpoint_required`, `challenge_required`, `checkpoint_url`).
  - Verified against the reported screenshot URL `https://www.instagram.com/reels/DhT4mBCRdhe/`: Instagram's HTTP 200 HTML embeds benign allowlist/telemetry strings (`arkose_captcha`, `google_recaptcha`, `AuthPlatformReCaptcha`, `CAAReCaptchaDialog`, `--challenge-width`, `\/checkpoint\/`) that previously aborted extraction before `yt-dlp` ran. After removing the false positive, `yt-dlp` reports the actual restriction honestly: *"This content isn't available to everyone: It can't be seen by certain audiences."*
  - Added `@username` fallback extraction from `og:url` / `og:description` and trimmed trailing `".` / `”.` cleanly in `clean_social_caption()`.
- **Instagram-specific `yt-dlp` invocation & carousel enumeration (`src-tauri/src/social/providers.rs`, `src-tauri/src/social/service.rs`):**
  - Probed and cached installed `yt-dlp` CLI flags (`--ignore-config`, `--no-plugin-dirs`, `--no-update`, `--no-remote-components`, `--dump-single-json`, `--skip-download`, `--ignore-no-formats-error`, `--js-runtimes`, `--socket-timeout`, `--playlist-items`) via `probe_ytdlp_capabilities()`.
  - Omitted `--no-playlist` specifically for Instagram posts and Reels so multi-item carousels enumerate every accessible entry while preserving `--no-playlist` for Facebook, YouTube, and Spotify.
  - Updated `parse_ytdlp_social_json()` to return `YtdlpSocialResult` preserving `playlist_index` order, `playlist_count` partial-carousel reporting, metadata fallbacks from `entries[0]`, and skipping video entries lacking playable streams instead of turning thumbnails into downloads.
  - Updated `download_with_ytdlp()` to reuse validated isolation flags and pass `--playlist-items <asset_index>` for Instagram instead of `--no-playlist`.
  - Added `classify_ytdlp_error()` so audience-restricted, login-required, private, deleted, geo-restricted, rate-limited, and challenge errors propagate accurately with secret redaction.
- **Conservative HTTP 429 rate limiting (`src-tauri/src/social/providers.rs`):**
  - Added per-host cooldown tracking to `SocialHostLimiter` (isolated per host so Threads/Facebook are unaffected by Instagram 429s).
  - Updated `fetch_html_with_mode()` to honour both numeric and RFC 2822 HTTP-date `Retry-After` headers, stop immediately on HTTP 429 without retry storms, and keep bounded exponential backoff strictly for transient network/5xx errors.
  - Stopped anonymous extraction immediately (skipping page fetches, `yt-dlp`, `gallery-dl`, and oEmbed) upon a genuine challenge or rate limit, and prevented caching challenge/rate-limit states.
- **Hardened optional `gallery-dl` integration (`src-tauri/src/social/providers.rs`):**
  - Detected and cached `gallery-dl` version and supported flags (`--ignore-config`, `--no-colors`, `--http-timeout`, `--retries`).
  - Checked exit code bitmasks (e.g., bit `16` = auth required), captured and redacted `stderr`, parsed JSONL including `ytdl:` video references (when `yt-dlp` is available), deduplicated by URL and asset ID, reported partial-carousel warnings, and classified errors via `classify_gallerydl_error()`.
- **Social session import isolation (`src/views/SettingsView.svelte`):**
  - Fixed **Settings → Social Media → Import Session File** so it updates `active_social_cookie_profile_id` independently instead of overwriting YouTube's `active_cookie_profile_id`.

### Added
- **Explicit browser verification & authorized-session retry (`src-tauri/src/social/mod.rs`, `src-tauri/src/social/providers.rs`, `src-tauri/src/social/service.rs`, `src-tauri/src/lib.rs`):**
  - Added `SocialResolutionState::AwaitingVerification` and `SocialResolutionState::RateLimited`, plus `SocialErrorKind::is_challenge()` (keeping `ChallengeOrAntiBot` distinct from `requires_auth()`).
  - Added `resolve_detected_with_authorized_session()` / `resolve_url_with_authorized_session()` and the `social_retry_with_authorized_session` Tauri command — invoked solely by the user's explicit **Retry with Authorized Session** action, refusing to run unless optional authenticated fallback is enabled with a valid social cookie profile, performing a single non-looping attempt, and preserving challenge states if still restricted.
- **Social Media UI state clarity (`src/views/SocialView.svelte`, `src/lib/types.ts`, `src/lib/api.ts`):**
  - Distinguished **Public download-ready**, **Original media resolved**, **Preview only**, **Awaiting browser verification**, **Awaiting authorization**, **Rate limited**, and **Media unavailable** states cleanly.
  - Added compact browser-verification recovery controls (**Open in Browser**, **Import Session**, **Retry with Authorized Session** when configured, and **Cancel**) with preview-only thumbnails and no Download button on unavailable/poster-only items.
- **Regression tests & documentation (`src-tauri/tests/social_integration.rs`, `src-tauri/src/social/html_parser.rs`, `src-tauri/src/social/providers.rs`):**
  - Added negative/positive CAPTCHA classification tests, sanitized `DhT4mBCRdhe` fixture, multi-image carousel/single-video/single-image/deleted/private/login-wall/429/expired-session tests, authorized-session opt-in & per-host cooldown tests, and Threads/Facebook regressions.
  - Updated `README.md`, `TROUBLESHOOTING.md`, `docs/wiki/Social-Media.md`, `docs/wiki/Dependencies.md`, `docs/wiki/Troubleshooting.md`, and `docs/wiki/Home.md`.

## [4.4.0] — Native YouTube Music Collection Resolution, Zero Direct-Audio Fallback & Dedicated Converter Tab

### Added
- **Native YouTube Music collection architecture (`src-tauri/src/ytm_scraper.rs`, `src-tauri/src/pipeline.rs`):**
  - Added `YtmTarget`, `normalize_url_for_ytm_resolve()`, `parse_ytm_resolve_url_response()`, and `YouTubeMusicScraper::resolve_url()` using public InnerTube `navigation/resolve_url` (rewriting `youtube.com` hosts to `music.youtube.com`, stripping trailing channel tabs so `/@artist/releases` resolves cleanly to `UC...`, and rejecting system destinations like `FEmusic_home`).
  - Added `fetch_artist()`, `parse_ytm_artist_page()`, `fetch_artist_releases_page()`, `parse_ytm_artist_releases_page()`, and `fetch_all_artist_releases()` to load artist names, browse IDs, square avatars, top songs, playlists, and **paginated** Albums / Singles & EPs grids beyond the first page while preserving original catalogue order and official release artwork.
  - Added `fetch_album()` and `parse_ytm_album_page()` to load official `MPRE...` albums, singles, and EPs with track ordering, artist credits & IDs, durations, explicit metadata, release year, and official square album artwork — automatically applying the strict Android VR `album_queue` song replacement for `OLAK*` album playlists when rows are explicit music videos, counts match identically, and titles agree (ignoring trailing guest tags), preserving `original_video_id` on `MusicTrackRow` and `TrackMetadata.original_metadata`.
  - Upgraded `fetch_music_playlist_info()` with `parse_ytm_playlist_page()` and `parse_ytm_playlist_continuation()` to paginate sequentially across long playlists, skip greyed-out unplayable rows, preserve official playlist artwork, and exclude recommendation/suggestion shelves.
  - Added direct single-song fast path in `resolve_preview()` for verified `MUSIC_VIDEO_TYPE_ATV` YouTube Music URLs without running `yt-dlp` pre-inspection.
- **Native Aeri provenance & direct passthrough (`src-tauri/src/ytm_aeri_resolver.rs`, `src-tauri/src/pipeline.rs`):**
  - Added `PROVENANCE_NATIVE_ARTIST_RELEASE`, `PROVENANCE_NATIVE_ALBUM`, `PROVENANCE_NATIVE_PLAYLIST`, `PROVENANCE_NATIVE_SONG`, `PROVENANCE_SEARCHED_SONG`, and `is_native_aeri_song_track()`.
  - Tracks arriving directly from native YouTube Music collections are queued immediately with their exact song ID, Music URL, metadata, and artwork — zero rematching through `SpotifyLegacyMatcher`, `CandidateMatcher`, or `evaluate_ytm_catalogue_upgrade()`.
- **Dedicated Converter tab in the left sidebar (`src/views/ConverterView.svelte`, `src/components/ConversionOptionsPanel.svelte`, `src/App.svelte`, `src/lib/types.ts`, `src/lib/tutorials.ts`):**
  - Extracted local batch file & folder conversion out of `UniversalView.svelte` into its own top-level **Converter** tab (`#converter`) with live badge count, drag-and-drop routing, presets, output destination mode, batch format apply, shared `ConversionOptionsPanel`, and dedicated conversion queue (`kind === 'local_convert'`).
  - Kept `UniversalView.svelte` focused cleanly on URL/webpage/HLS downloads and optional download-and-convert, reusing the single existing `UniversalService` backend queue.
- **Comprehensive regression suite (`src-tauri/tests/native_ytm_collections.rs`):**
  - Covers exact Part 1 artist-array regressions (`["Black Atlas", "OVERWERK"]` vs `["OVERWERK", "Black Atlas"]`, `["OVERWERK"]` vs `["MASH (EG)"]`, subset rejection, substring rejection), Example A (`Moments ft. Black Atlas`) & Example B (`Move Your Body (Sia Cover) ft. MARS`), original-video fallback elimination even with `allow_youtube_video_fallback = true`, native provenance passthrough, `navigation/resolve_url` normalization/guards, paginated artist releases, Android VR album queue swap on `MPREb_18o8kxzs0Kw` (`xfV6iqmw70g` → `fN5y4imt2rc`), multi-page playlist continuation with greyed-out & suggestion exclusion, and live network verification for `@OVERWERK/releases` and `SpotifyLegacy`.

### Fixed
- **Removed extra `primary_guest_only` rejection from `DirectYouTubeAeri` (`src-tauri/src/ytm_aeri_resolver.rs`):**
  - Added order-independent `aeri_artists_match()` matching Aeri's actual `same_song()` semantics (every credited source artist must match a candidate artist via exact normalized identity or linked YouTube Music artist ID, with no substring matching and no artist-order rejection).
- **Eliminated original YouTube video fallback from `DirectYouTubeAeri` Audio mode (`src-tauri/src/ytm_aeri_resolver.rs`, `src-tauri/src/pipeline.rs`, `src/components/CandidateReviewModal.svelte`):**
  - `apply_resolved_song_to_job()` no longer constructs, appends, or selects `fallback_cand` and ignores `allow_youtube_video_fallback` on `DirectYouTubeAeri` jobs. Unresolved items stay in `NeedsReview` with `selected_candidate = None`, `source_kind = "aeri_unresolved"`, and genuine Aeri search candidates/reasons only.
  - `CandidateReviewModal.svelte` hides any legacy cached original-video fallback entries on `DirectYouTubeAeri` jobs and clearly explains the policy.
  - `SpotifyLegacy` and Video Mode remain completely unchanged and independent.
- **Release preview artwork (`src/views/MusicVideoView.svelte`):** Displays official square YouTube Music release/playlist artwork thumbnails in the channel release selector.

## [4.3.4] — Separate Direct YouTube Aeri Resolver from Original Spotify-to-YTM Matching

### Changed
- **Immutable source-origin routing (`src-tauri/src/models.rs`, `src-tauri/src/pipeline.rs`, `src/lib/types.ts`):**
  - Added `AudioResolutionStrategy` (`DirectYouTubeAeri`, `SpotifyLegacy`, `DirectUrl`, `VideoPipeline`) with explicit snake-case serde names (`direct_youtube_aeri`, `spotify_legacy`, `direct_url`, `video_pipeline`) and `classify_audio_resolution_strategy()`.
  - Persisted immutable `origin_provider` and `resolution_strategy` on `TrackJob` (both `#[serde(default)]` for full backward compatibility with existing SQLite rows). Assigned at job creation across channels, playlists, single URLs, and bulk imports — never inferred later from mutable download URLs, and preserved across queue transitions, retries, restarts, review approvals, and metadata updates.
  - Split `PipelineService::resolve_audio_match()` into two completely independent execution paths: `resolve_direct_youtube_aeri()` (for direct YouTube videos, channels, releases, playlists, and YouTube Music songs in Audio mode) and `resolve_spotify_to_ytm()` (for Spotify tracks, albums, and playlists, plus Spotify-style structured metadata).
- **Restored original Spotify-to-YouTube Music matching (`src-tauri/src/matcher.rs`, `src-tauri/src/pipeline.rs`):**
  - Added `SpotifyLegacyMatcher` and `build_spotify_ytm_query()` restoring the proven original matching logic from commit `3bd8d3c` (structured Spotify artist/title query, original artist/title/duration/album/qualifier/negative-term weighting, full result-list evaluation without Aeri's first-five cap, and original decision thresholds), while retaining post-`3bd8d3c` reliability improvements including honest `OfficialArtTrack` vs `YtmCatalogueSong` classification and duration/album `yt-dlp` inspection.
  - Removed Aeri's `same_song()`, `qualifiers_agree()`, `VARIANT_TOKENS`, video-title prefix normalization, and `Original Mix` rules from the Spotify path. Spotify jobs never enter `resolve_song_with_aeri()`, and direct YouTube jobs no longer invoke `CandidateMatcher` for gating or reordering.
- **Structured strategy logging (`src-tauri/src/ytm_aeri_resolver.rs`, `src-tauri/src/pipeline.rs`):**
  - Added `resolve_song_with_aeri_for_source()` and concise logs showing `Audio resolution strategy`, originating source label, resolver name, query/alternate query, parsed count, selected track, validation result, decision, or exact rejection reason.

### Fixed
- **Direct YouTube `Exist (Original Mix)` resolution (`src-tauri/src/ytm_aeri_resolver.rs`):**
  - Side-by-side comparison against upstream Aeri (`searched_song()` → `search_songs_in_english()` → `same_song()`) and live YouTube Music `WEB_REMIX` searches confirmed two causes for `OVERWERK - Exist (Original Mix)` failing:
    1. Searching `"Exist (Original Mix) OVERWERK"` can rank unrelated tracks in positions #1–#5 depending on region (`gl`), whereas the canonical query `"Exist OVERWERK"` consistently returns the official Art Track `Exist` (`GBZkNo0jfsk`, `4:57`, `MUSIC_VIDEO_TYPE_ATV`) at rank #1.
    2. Even when `GBZkNo0jfsk` appears in the first five results, Aeri's `variants()` includes `"mix"` and `qualifiers_agree()` rejects unmatched `[original mix]`.
  - Added a narrow direct-YouTube-only canonical equivalence rule allowing `Song (Original Mix)` / `[Original Mix]` ↔ unqualified `Song` only when normalized base titles match exactly, actual artist credits match, no other recording qualifier or variant token conflicts, the candidate is a genuine validated YouTube Music song / official Art Track, and both durations are present within `5` seconds (`ORIGINAL_MIX_CANONICAL_DURATION_TOLERANCE_SECS`). Explicitly continues to reject `Remix`, `Live`, `Club Mix`, `Extended Mix`, `Radio Mix`, `Instrumental Mix`, `[piano]`, >5s duration drift, missing durations, wrong artists, and non-song/unverified sources.
  - Added one controlled secondary search query (`build_original_mix_alternate_query()`) strictly for direct YouTube titles containing an exact neutral `(Original Mix)` / `[Original Mix]` qualifier when the primary Aeri query finds no valid match in its first five results; evaluates only the first five results of the alternate query against the original prepared source metadata.

### Added
- **Sanitized `Exist` fixtures & strategy-separation regression suite (`src-tauri/tests/audio_strategy_separation.rs`, `src-tauri/tests/fixtures/`):**
  - Added sanitized real YouTube Music fixtures `exist_original_mix_songs_search.json` and `exist_canonical_songs_search.json` (zero cookies, credentials, or tracking tokens).
  - Covers immutable strategy routing across all input types and SQLite persistence/restart, `OVERWERK - Feedback [Piano]`, `URUBU - Heritage (OVERWERK Remix)`, `OVERWERK - Exist (Original Mix)` (both direct top-5 and controlled alternate query), strict `Original Mix` negative matrix, Spotify legacy matcher isolation & restored behavior (including candidates ranked past position 5), and live end-to-end verification tests.

## [4.3.3] — Fix Multi-Artist Title Prefixes & Source Artist Metadata in YTM Matching

### Fixed
- **Source artist extraction for non-ATV videos (`src-tauri/src/ytm_scraper.rs`, `src-tauri/src/pipeline.rs`):**
  - Updated `parse_ytm_next_track_info()` to extract both linked YouTube Music artist credits (preserving `browseId` values) and unlinked co-artists in the artist zone before the first bullet separator (e.g., `"OVERWERK & Pilotpriest • 213K views"`), matching `parse_list_item_metadata()`.
  - Updated `resolve_preview()`, `resolve_youtube_playlist()`, `submit_bulk_import()`, and `resolve_audio_match()` to preserve legitimate YouTube Music artist credits and linked IDs even for OMV/UGC/non-ATV videos, without overwriting true source video titles with Content-ID titles, without committing non-ATV artwork, and while keeping `channel_name` strictly separate from artist credits.
  - Added `extract_ytdlp_artist_credits()` to read structured `artists`, `artist`, `creator`, and `album_artist` fields without substituting `uploader` or `channel` when real artist metadata exists, and recorded artist provenance (`ytm_next`, `ytm_playlist_row`, `ytdlp_artist`, `channel_fallback`) so channel-name placeholders can be upgraded safely when linked YTM artist credits are available.
- **Compatible source credit merging (`src-tauri/src/ytm_aeri_resolver.rs`):**
  - Added `merge_artist_credits()` and removed the early return in `source_artist_credits()` so `artist_credits`, `primary_artist`, and `artists` are merged without discarding compatible credits or downgrading linked YouTube Music artist IDs.
- **Compound & candidate-confirmed leading artist-prefix handling (`src-tauri/src/ytm_aeri_resolver.rs`):**
  - Extended `strip_matching_artist_prefix()` to strip compound separated leading artist prefixes (such as `"OVERWERK, Pilotpriest - Parallel"`, `"OVERWERK, Ego Son - US"`, and `"OVERWERK, CODEUNIT - Ascend"`) only when every separated artist segment exactly matches an identified credited artist.
  - Added strictly guarded candidate-confirmed leading artist-prefix matching inside `evaluate_same_song()` (e.g., `"URUBU - Heritage (OVERWERK Remix)"` with incomplete source artist `[OVERWERK]` against candidate `Heritage (OVERWERK Remix)` by `[OVERWERK, URUBU]`, ID `exNCrG3T7Y0`, 270s vs 269s). Requires exact normalized identity against actual candidate YTM artist credits (preferring linked artist IDs), preserved recording variants and bracketed qualifiers, all known source artists credited by the candidate, non-guest primary artist verification, compatible duration, valid Songs-filter provenance, and eligible song classification.
  - Extended `evaluate_same_song()` with position-corroborated leading track-number prefix handling (e.g., `"OVERWERK - 01 - The Nth º"` when `collection_position`/`track_number` equals `1`) and guest-corroborated unbracketed `ft.`/`feat.`/`featuring` clause handling (e.g., `"Control ft. Nick Nikon"` vs `"Control (feat. Nick Nikon)"`, while continuing to reject uncorroborated guests and recording-variant mismatches such as `(Sia Cover)`).
  - Updated `is_only_featured_in_title()` to also detect unbracketed `feat.`/`ft.`/`featuring` clauses.
- **Validation diagnostics (`src-tauri/src/models.rs`, `src-tauri/src/ytm_aeri_resolver.rs`, `src-tauri/src/matcher.rs`, `src/lib/types.ts`, `src/components/CandidateReviewModal.svelte`):**
  - Added backward-compatible diagnostic fields (`known_source_artists`, `inferred_title_prefix`, `inferred_prefix_evidence`, `title_validation_passed`, `title_validation_detail`, `final_decision`) to `CatalogueValidationDiagnostics`.
  - Emits full structured per-candidate logs (original source title, known source artists, candidate artists, candidate-confirmed title prefix and linked artist ID evidence, normalized title, base title, title/artist/variant/qualifier/duration checks, source classification, Songs provenance, and final decision) and displays them in Candidate Review.
- **Regression suite & real fixtures (`src-tauri/tests/ytm_aeri_resolver_tests.rs`, `src-tauri/tests/fixtures/`):**
  - Added sanitized real API fixtures `urubu_heritage_songs_search.json` and `urubu_heritage_next_omv.json` (zero tracking tokens or credentials).
  - Added `overwerk_urubu_heritage_remix_artist_prefix`, `candidate_confirmed_prefix_negative_guards` (11 negative cases), `parses_unlinked_coartists_and_merges_source_credits`, and `real_overwerk_batch_patterns_compound_feat_and_track_numbers`.
  - Replaying the real 140-item `OVERWERK (releases)` batch improved from 28 items in review to 7 honest review items (all 21 valid official Art Tracks now resolve automatically with zero regressions and zero invalid artwork; the remaining 7 have genuine `[interlude]`, `[outro]`, `[alt]`, `[cover]`, `[daft punk tribute]`, or `(Original Mix)` differences).

## [4.3.2] — Aeri-Style YouTube Music Song Discovery

### Added
- **Dedicated Independent Aeri-Equivalent Resolver (`src-tauri/src/ytm_aeri_resolver.rs`):**
  - Implements an independent clean-room Rust song-discovery and matching workflow matching Aeri's `searched_song()` → `search_songs_in_english()` → first-five-results → `same_song()` algorithm (zero GPL-3.0-only code copied).
  - Strips video-specific markers (`(Official Video)`, `[4K]`, `| Lyric Video`, trailing `Official Audio`, etc.) and IMD's anchored trailing collection-position annotations (`INDEX : 12/14`, `TRACK 12 OF 14`, trailing `#12`) while preserving meaningful recording qualifiers (`[Piano]`, `(Acoustic)`, `(Remix)`, `(Live)`, `(2022 Remaster)`, etc.) and removing repeated leading artist prefixes only when they match an identified credited artist.
  - Builds queries in Aeri order: cleaned song title followed by the first credited artist (e.g. `Feedback [Piano] OVERWERK`).
  - Evaluates the first five Songs-filter results in YouTube Music's original order and selects the first candidate passing all `same_song` predicates without letting weighted scoring thresholds reject or reorder a valid match.
  - Matches exact Aeri recording-variant tokens across the full title, bracketed qualifier agreement (`[Piano]` ≡ `(piano)` while rejecting unmatched non-harmless qualifiers), artist identity (preferring linked YouTube Music artist page IDs, supporting compound credit separators, requiring every source artist to be credited, and blocking featured-only primary-artist collisions), and asymmetric duration tolerance (`s + max(30, v / 5) >= v && s <= v * 2`).
  - Adds concise structured diagnostics per query (normalized title, artist credits, query, language, parsed count, first five candidates, predicate outcome, selected rank, or exact failure reason) without dumping API payloads or session data.
- **Android VR Album Song-List Substitution (`src-tauri/src/ytm_scraper.rs`, `src-tauri/src/ytm_aeri_resolver.rs`, `src-tauri/src/pipeline.rs`):**
  - Added anonymous `ANDROID_VR` (`1.73.21`) `next` queue fetching (`fetch_android_vr_album_queue`) for official `OLAK*` album playlists containing explicit music video rows.
  - Enforces strict all-or-nothing safeguards: requires queue title starting with `Album`, valid parsing of every item, exact track-count alignment, matching titles (ignoring trailing guest tags), never overwrites valid songs, and records `original_video_id` provenance without inventing ATV labels prior to `next` verification.
- **Sanitized Real API Fixtures & End-to-End Regression Suite (`src-tauri/tests/ytm_aeri_resolver_tests.rs`, `src-tauri/tests/fixtures/`):**
  - Added sanitized live-captured `overwerk_songs_search.json` and `overwerk_next_atv.json` fixtures (zero cookies, credentials, or tracking tokens).
  - Covers the complete `OVERWERK - OVERWERK - Feedback [Piano] - INDEX : 12/14` → `bn3AfvjX8Cg` (`Feedback (piano)`, `OfficialArtTrack`, `Ready` in SQLite) pipeline, first-five ordering guarantees, positive/negative matching cases, linked artist ID parsing, podcast-row filtering, Android VR album queue safeguards, and a live network test.

### Changed
- **Upgraded InnerTube `WEB_REMIX` Client & List Parser (`src-tauri/src/ytm_scraper.rs`, `src-tauri/src/models.rs`, `src/lib/types.ts`):**
  - Added backward-compatible `ArtistCredit` (`name` + optional linked YouTube Music `browseId`) to `TrackMetadata` and `MatchCandidate`, plus `album_id` and `is_explicit` on `MatchCandidate`.
  - Preserved homepage `INNERTUBE_CONTEXT_GL` during anonymous English requests (`search_songs_in_english`, `hl: "en"`), aligned retry timing (`500`/`1500`/`3000` ms + jitter, refreshing context on HTTP 400 or final retry), and upgraded list-item parsing to capture linked artist/album IDs, explicit badges, fixed-column durations, localized separators, and podcast-episode exclusion.
- **Pipeline Routing (`src-tauri/src/pipeline.rs`):**
  - Replaced the weighted `CandidateMatcher` gate on YouTube-to-YouTube-Music Audio mode upgrades with `resolve_song_with_aeri()` + `apply_resolved_song_to_job()` (keeping `CandidateMatcher` for Spotify, generic search, and supplemental display scores).
- **Version bumped to `4.3.2`:** Synchronized via `scripts/release/cli.mjs` across repository metadata, `CITATION.cff`, `CHANGELOG.md`, `README.md`, `ARCHITECTURE.md`, and Wiki docs.

### Fixed
- **Content-ID Title Overwriting on Non-ATV Videos (`src-tauri/src/pipeline.rs`):** Single-video preview, playlist resolution, and bulk-import short-circuiting now prefer YouTube Music `next`/row titles only when the item is already a verified Art Track (`MUSIC_VIDEO_TYPE_ATV`), preserving the true source video title (e.g., `OVERWERK - Feedback [Piano] - INDEX : 12/14` instead of mislabeled Content-ID metadata) before Aeri song discovery.
- **False Rejection of Valid Catalogue Matches:** Matches accepted by Aeri's `same_song` predicate within the first five Songs-filter results are selected immediately and marked `Ready`, eliminating interference from unrelated weighted-scoring thresholds.

## [4.3.1] — Fix False Rejection of YouTube Music Catalogue Matches

### Fixed
- **Source-title normalization (`src-tauri/src/text.rs`, `src-tauri/src/matcher.rs`, `src-tauri/src/pipeline.rs`):**
  - Added `normalize_source_track_title()`, `strip_collection_position_suffixes()`, `has_collection_position_suffix()`, and `strip_redundant_artist_prefixes()` used consistently before artist/title splitting, YouTube Music query construction, title similarity scoring, base-title comparison, and strict `same_song_check()` validation.
  - Strips anchored, trailing source-generated collection-position annotations (`INDEX : 12/14`, `INDEX: 12/14`, `INDEX 12/14`, `INDEX #12`, `TRACK : 12/14`, `TRACK 12 OF 14`, trailing `#4`) without modifying genuine titles containing words like `Index` or stripping meaningful mid-title text or qualifiers (`Remix`, `Piano`, `Acoustic`, `Live`, `Instrumental`, `Clean`, `Explicit`).
  - Safely strips repeated redundant leading artist prefixes (e.g. `OVERWERK - OVERWERK - Feedback [Piano] - INDEX : 12/14` → `Feedback [Piano]`) only when matching a known/verified artist hint, preserving original raw metadata separately (`original_metadata.source_title`).
  - Fixed `BRACKETED_ID_RE` inside `strip_video_noise()` so 8–16 letter pure-alphabetic recording qualifiers such as `[Acoustic]`, `[Instrumental]`, `[Extended]`, `[Explicit]`, `[Remastered]`, `[Original]`, and `[Unplugged]` are no longer mistakenly stripped as YouTube video IDs.
  - Fixed `split_artist_title()` so `"Feedback [Piano] - INDEX : 12/14"` no longer splits `Feedback [Piano]` as the artist and `INDEX : 12/14` as the title, and handles dash-separated pure variant suffixes safely.
- **Bracket/parenthesis equivalence & strict validation invariants (`src-tauri/src/matcher.rs`):**
  - Normalized both sides before comparing bracketed qualifiers (`Feedback [Piano]` ≡ `Feedback (Piano)` ≡ `Feedback (piano)`) while continuing to reject unmatched recording qualifiers (`[Piano]` vs none, `(Remix)` vs `(Original)`, `(Acoustic)` vs none, `(Live)` vs studio, wrong artist, large duration mismatch).
  - Enforced explicit `ytm_songs_*` provenance validation for missing-MVT `YtmCatalogueSong` entries (blocking empty or unfiltered provenance from automatic approval) and kept `OMV`, `UGC`, and `Unknown` candidates ineligible for automatic catalogue approval.
- **Separated match score from strict validation status (`src-tauri/src/models.rs`, `src-tauri/src/matcher.rs`, `src-tauri/src/pipeline.rs`, `src/lib/types.ts`, `src/components/CandidateReviewModal.svelte`):**
  - Added backward-compatible `catalogue_validation_passed`, `catalogue_validation_reasons`, and structured `validation_diagnostics` (`CatalogueValidationDiagnostics`) fields to `MatchCandidate` with `#[serde(default)]`.
  - Updated `evaluate_ytm_catalogue_upgrade()` (and `evaluate_ytm_catalogue_upgrade_with_context()`) to evaluate and store strict validation results and exact rejection reasons on every candidate instead of discarding `same_song_check()` failures behind `Official Art Track (MUSIC_VIDEO_TYPE_ATV)`.
  - Differentiated pipeline review diagnostics across no candidates discovered, eligible catalogue candidate rejected by identity validation (naming the exact reason), ineligible-only candidates, approved catalogue match, and explicit fallback video.
  - Renamed the Candidate Review column from `Conf.` to `Score` with an explanatory tooltip, avoided green badges for rejected candidates even at 100% score, required explicit confirmation when manually approving a validation-rejected candidate, and displayed structured `Match score`, `Source`, `Validation`, and `Reason` notes without hiding rejection text.

### Added
- **Regression tests (`src-tauri/tests/ytm_catalogue_upgrade.rs`):**
  - Added exact `OVERWERK - Feedback [Piano] - INDEX : 12/14` vs `Feedback (piano)` (`OVERWERK - Topic`, `OfficialArtTrack`, `4:56` vs `4:55`) auto-approval regression tests, negative invariant tests (wrong artist, Live/Remix/Acoustic/Piano mismatch, large duration drift, OMV/UGC/Unknown/missing-provenance rejection), and channel-generated naming/legitimate `Index` title tests.

### Changed
- **Version bumped to `4.3.1`:** Synchronized across repository version files via `scripts/release/cli.mjs` plus `CITATION.cff`, `CHANGELOG.md`, `README.md`, and Wiki docs.

## [4.3.0] — Aeri-Inspired YouTube Music Catalogue Matching & Notification Upgrade

### Added
- **Dynamic InnerTube `WEB_REMIX` Client (`src-tauri/src/ytm_scraper.rs`):**
  - Dynamically retrieves and caches the live YouTube Music `clientVersion` and anonymous `visitorData` (from `__Secure-YEC` cookie or `VISITOR_DATA`, with `responseContext.visitorData` fallback) on disk (`cache/ytm_client.json`, 24-hour TTL, fallback `1.20261006.10.00` only when unavailable).
  - Sends full desktop `WEB_REMIX` context (`platform: "DESKTOP"`, `originalUrl`, `visitorData`, UTC offset, `request.useSsl`, `user.lockedSafetyMode`) and headers (`X-Origin`, `X-YouTube-Client-Name: 67`, `X-YouTube-Client-Version`, `X-Goog-Visitor-Id`, anonymous `SOCS=CAISAiAD` cookie).
  - Structured error taxonomy (`YtmApiError`) covering HTTP 401/403/429, consent/verification gates, region unavailability stubs, invalid JSON, and stale context (`400`), with bounded jittered retries only on transient errors (never bypassing CAPTCHAs, auth, or region limits).
- **Songs Search Filtering, Continuation & Media Classification (`src-tauri/src/ytm_scraper.rs`, `src-tauri/src/models.rs`):**
  - Promoted the verified Songs filter (`EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D`) to primary, retaining `EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D` as a controlled fallback.
  - Added shelf category validation (ignoring non-song shelves during Songs searches), parsing across primary, `appendContinuationItemsAction`, `musicShelfContinuation`, and `sectionListContinuation` responses, video-ID deduplication, preserved search ordering, linked multi-artist credits, and configurable continuation paging (fetched on demand when page 1 lacks a match).
  - Introduced `MusicMediaClass` (`official_art_track`, `ytm_catalogue_song`, `official_music_video`, `user_generated_video`, `unknown`) plus `source_provenance`, `artists`, `search_rank`, `matching_basis`, and `artwork_provenance` fields (backward-compatible with existing SQLite JSON via `#[serde(default)]`).
- **Clean-Room `same_song` & `qualifiers_agree` Verification (`src-tauri/src/matcher.rs`, `src-tauri/src/text.rs`):**
  - Normalizes curly/prime apostrophes (`Marvel83’` vs `Marvel83'`), strips leading artist prefixes and video noise, compares full-title recording variants (`live`, `acoustic`, `remix`, `cover`, `instrumental`, `karaoke`, `clean`, `explicit`, `slowed`, `sped up`, `nightcore`, `extended`, `demo`, `edit`, etc.), validates bracketed qualifier agreement, prevents guest-artist collisions, and applies asymmetric duration tolerance when upgrading edited music videos to full-length catalogue songs.
  - Prioritizes: 1) verified `OfficialArtTrack` (`MUSIC_VIDEO_TYPE_ATV`), 2) validated `YtmCatalogueSong` (dedicated Songs-filter result with absent MVT — never falsely labeled as ATV), 3) other verified sources, 4) explicit fallback videos.
- **Adjustable Notification Volume & Universal Provider Notifications (`src-tauri/src/notifications.rs`, `src-tauri/src/settings.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/pipeline.rs`, `src/App.svelte`, `src/views/SettingsView.svelte`):**
  - Added persisted `sound_volume_percent` (`0–100`, default `60`) applied at playback time across built-in chimes, custom files, previews, and real notifications (`0%` produces silence without altering encoded file gain).
  - Hardened custom sound loading (`.wav`, `.mp3`, `.ogg`, `.m4a`, non-empty, bounded ≤ 5 MB read).
  - Added `notify_social_batch`, `notify_universal`, and `notify_conversion` preferences alongside existing individual, playlist/release, batch, and failure settings (`Neither`, `Windows notification`, `Sound`, `Both`).
  - Added `prepare_unique_notification` backed by SQLite `app_meta` (`notified_events_v1`) to prevent duplicate notifications across views and restarts without blocking the scheduler, wired consistently across Spotify, YouTube Music, YouTube, Instagram, Threads, Facebook, Universal, Direct HTTP, M3U8/HLS, and local Conversions.
- **Regression Suite (`src-tauri/tests/ytm_catalogue_upgrade.rs`):**
  - Covers `One Last Dance` (`Marvel83'`, `Arcade Dreams`, `3:54`, live ID `IPqnDXZ_5eo` vs OCR-misread `IPqnDXZ_Seo`), missing-MVT `YtmCatalogueSong` provenance, `Unknown` rejection, qualifier/artist/variant invariants, sound volume bounds, custom sound validation, and persistent notification deduplication.

### Changed
- **UI Provenance Badges (`src/components/CandidateReviewModal.svelte`, `src/views/MusicVideoView.svelte`, `src/views/DownloadsView.svelte`):**
  - Clearly distinguishes **Official Art Track** (`ATV`), **YTM Catalogue Song** (`Song`), **Music Video (Fallback)**, **User Upload (Fallback)**, and `source_provenance` / `matching_basis`.
- **Version bumped to `4.3.0`:** Synchronized across repository version files via `scripts/release/cli.mjs` plus `CITATION.cff`, `README.md`, `THIRD_PARTY_NOTICES.md`, and Wiki pages.

### Fixed
- **Missing-MVT & Apostrophe Matching:** Valid YouTube Music Songs-filter results without explicit `musicVideoType` are no longer automatically downgraded to video fallbacks, while unfiltered results lacking MVT remain `unknown`. Curly/trailing apostrophes (e.g., `Marvel83'` vs `Marvel83’`) normalize cleanly.
- **`One Last Dance` Investigation Finding:** Live probing against `music.youtube.com` (client `1.20261213.16.00`) confirmed that `IPqnDXZ_Seo` (capital `S`) returns an empty `musicQueueRenderer`, whereas `IPqnDXZ_5eo` (digit `5`) is the exact live `MUSIC_VIDEO_TYPE_ATV` Art Track (`One Last Dance`, `Marvel83'`, `Arcade Dreams`, `2022`, `3:54`, 544×544 square album art) returned at rank #0 by the Songs filter. No video ID is hardcoded.

## [4.2.0] — Strict Tutorial Ordering, YouTube Music Artwork Eligibility, Unified Downloads & Wiki

### Added
- **Expanded Top-to-Bottom Guided Tutorials (`src/lib/tutorials.ts`, `src/components/TutorialOverlay.svelte`):**
  - Rebuilt every page tutorial (`Music & Video`, `Bulk Import`, `Social Media`, `Universal Downloader`, `M3U8 & Direct`, `Downloads`, `Failed`, `Music Library`, `Settings`) to cover all user-facing controls, filters, settings subsections, error handling, and advanced features in strict visual top-to-bottom order.
  - Added container-aware smooth scrolling with fixed-header clearance, zero-overlap tooltip placement, and graceful skipping/explanation when conditional controls are not currently visible.
  - Aligned the complete 9-page application tour with the exact top-to-bottom sidebar navigation order.
- **Structured Wiki Documentation (`docs/wiki/`):**
  - Added 19 factual, cross-linked Wiki pages plus `_Sidebar.md` covering installation, every application feature, conversion engines, settings, tutorials, dependencies, architecture, SQLite schema/migrations, troubleshooting, development/building, privacy/security, and licensing/attribution.
  - Note: GitHub Wiki remote (`.wiki.git`) requires creating the initial page once in the GitHub web UI before Git pushes are accepted.
- **YouTube Music Artwork Regression Suite (`src-tauri/tests/ytm_artwork_regression.rs`):**
  - Tests official Art Track matching, rejection of ordinary `i.ytimg.com` and 16:9 Google CDN video thumbnails, remix mismatch review gating, channel avatar vs. release artwork separation, icon reuse consistency, and safe cleanup of legacy thumbnail `.sha256` sidecars.

### Changed
- **Unified Downloads Activity Page (`src/views/DownloadsView.svelte`, `src/App.svelte`, `src/lib/types.ts`, `src/lib/format.ts`, `src-tauri/src/activity.rs`):**
  - Removed the separate **History** sidebar navigation item and redundant `HistoryView.svelte` UI without deleting any SQLite history data or backend history commands.
  - Consolidated activity into three lifecycle views inside **Downloads**: **Active** (pending, resolving, awaiting approval, ready, downloading, converting, verifying, paused), **Completed** (successfully completed/skipped jobs automatically moved out of Active), and **All**, plus a **Sessions & Batches** toggle preserving access to grouped Music & Video sessions, Social batches, and Bulk Import batches.
  - Exposed explicit `resolving` and `verifying` statuses in `ActivityJob`, normalized `Universal`, `Direct`, `M3U8`, and `Conversion` provider filters across **Downloads** and **Failed**, and mapped legacy `#history` routes to **Downloads → Completed**.
- **Version bumped to `4.2.0`:** Synchronized across `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, `src/App.svelte`, `src/components/UpdaterPanel.svelte`, and `src/views/SettingsView.svelte`.
- **Website product page & docs:** Updated Intense Softwares product page for v4.2.0, linked the primary **Download for Windows** button to `#downloads` with smooth scrolling, removed Email from Support & Bug Reports (retaining GitHub Issues and Telegram), linked to the Wiki, and referenced existing repository Privacy Policy and Terms files.

### Fixed
- **Audio-mode YouTube Music artwork eligibility (`src-tauri/src/artwork.rs`, `src-tauri/src/ytm_scraper.rs`, `src-tauri/src/matcher.rs`, `src-tauri/src/pipeline.rs`, `src-tauri/src/folder_icon.rs`):**
  - Strictly separated official album art, official playlist art, official artist/channel avatars, validated official Art Track (`MUSIC_VIDEO_TYPE_ATV`) artwork, verified square catalogue art, and ordinary YouTube video thumbnails.
  - Fixed `upgrade_ytm_square_artwork_url` so non-square Google CDN thumbnails (e.g. `=w320-h180-l90-rj`) are never rewritten to `=w1200-h1200`.
  - Enforced strict square aspect validation (`max/min <= 1.12`) in Audio mode and blocked `i.ytimg.com` / `img.youtube.com` / `fcrop64` / first-frame extraction fallback from becoming album, release, playlist, or channel artwork in Audio mode.
  - Treated artwork assignment as a validated commit transaction: candidates awaiting manual review never commit or overwrite release folder icons, rejected candidates discard provisional artwork, and missing official artwork preserves existing icons without blocking downloads.
  - Tightened clean-room YouTube Music ATV upgrade matching (studied Aeri's public API behavior; zero GPL code copied) with strict recording-variant parity (`remix`, `live`, `acoustic`, `cover`, `instrumental`, `edit`, etc.) and `SOCS=CAISAiAD` consent cookie + alternate Songs filter param for anonymous InnerTube catalogue searches.
- **Textarea sizing and theme consistency (`src/app.css`, `src/views/SocialView.svelte`):**
  - Disabled default native resize handles (`resize: none` and hidden `::-webkit-resizer`) on all textareas, set bounded min/max heights with overflow scrolling, and applied theme-aware colors (text, placeholder, background, border, focus ring, caret, scrollbar, disabled state) across all Dark and Light theme variants.
- **Removed unnecessary thumbnail SHA-256 sidecars (`src-tauri/src/folder_icon.rs`, `src-tauri/src/lib.rs`):**
  - Stopped generating `.imd_icon.sha256` sidecar files for folder icons and added safe cleanup of legacy thumbnail/icon `.sha256` sidecars (never deleting actual images or security-critical installer/executable checksum verification in `deps.rs` and `updater.rs`).

## [4.1.0] — Music & Video, Unified Activity Management, Guided Tutorials & LibreOffice Fix

### Added
- **Unified Activity Model & Aggregation (`src-tauri/src/activity.rs`, `src-tauri/src/lib.rs`, `src/lib/types.ts`, `src/lib/api.ts`):**
  - Introduced normalized `ActivityJob` projection with namespaced composite IDs (`music_video:*`, `social:*`, `universal:*`, `direct:*`, `m3u8:*`, `conversion:*`) aggregating all existing specialized job systems without creating duplicate queues or database tables.
  - Added `activity_list`, `activity_list_failed`, `activity_list_history`, `activity_get_details`, `activity_pause`, `activity_resume`, `activity_cancel`, `activity_retry`, `activity_retry_bulk`, `activity_retry_all_failed`, `activity_remove`, `activity_remove_bulk`, `activity_clear_by_status`, `activity_clear_history`, `activity_pause_all`, `activity_cancel_all`, and `activity_delete_file`.
  - Emits real-time `activity-updated` events whenever any subsystem updates a job so **Downloads**, **History**, **Failed**, sidebar badges, and the window title stay live without polling or manual refresh.
- **Guided Onboarding & Per-Page Tutorials (`src/lib/tutorials.ts`, `src/components/WelcomeTutorialModal.svelte`, `src/components/TutorialOverlay.svelte`, `src/views/SettingsView.svelte`):**
  - First-launch welcome prompt offering **Start Tutorial** or **Skip for Now** (persisted in SQLite `tutorial_state` via schema migration v8).
  - Complete 10-page guided application tour across actual views with anchored spotlight overlays, missing-element fallback positioning, keyboard navigation (`ArrowLeft`/`ArrowRight`/`Escape`), and reduced-motion support.
  - Dedicated contextual **Tutorial** button and walkthrough on every main page (`Music & Video`, `Bulk Import`, `Social Media`, `Downloads`, `Universal Downloader`, `M3U8 & Direct`, `Music Library`, `History`, `Failed`, `Settings`).
  - Added **Settings → Tutorials & Help** subsection with completion progress, full tour replay, individual page tutorials, **Restart All Tutorials**, and **Reset First-Launch Prompt**.
- **Universal Bulk Import (`src-tauri/src/bulk_import.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/db.rs`):**
  - Extended generic URL extraction and classification to route Spotify/YouTube to **Music & Video**, Instagram/Threads/Facebook to **Social Media**, `.m3u8` to **HLS**, direct downloadable files to **Universal Downloader**, and unknown HTTP/HTTPS webpages to **Universal URL inspection**.
  - Added `bulk_import_items.route` column via idempotent SQLite migration v8 and reconciled live status for social, universal, and direct job IDs.

### Changed
- **Renamed Dashboard to Music & Video:** Renamed page view (`MusicVideoView.svelte`), sidebar label, heading, description (`"Download music and videos from Spotify, YouTube and YouTube Music."`), tooltips, and docs while normalizing legacy `dashboard` route IDs cleanly.
- **Grouped Sidebar Navigation (`src/App.svelte`, `src/app.css`):** Organized navigation into subtle **Sources**, **Activity**, **Library**, and **Application** sections with scrollable usability on smaller window heights.
- **Unified Downloads, History & Failed Views (`src/views/DownloadsView.svelte`, `HistoryView.svelte`, `FailedView.svelte`):**
  - **Downloads** now shows every category and provider with thumbnails/category icons, category/provider/operation/status/date filters, dynamic per-job actions, safe queue-only removal, and explicit confirmed disk deletion in Details.
  - **History** defaults to unified **All Records** across all providers (plus **Sessions & Batches** tab for grouped collections and imports) with no duplicates when jobs transition from active to terminal.
  - **Failed** aggregates failures and review/auth items across all subsystems, separates ordinary errors from **Needs Review / Auth**, and dispatches retries to the original owning subsystem preserving all options.
- **Website product page:** Updated Intense Softwares product page copy for v4.1.0 and linked Privacy Policy & Terms directly to existing GitHub repository files (`README.md#privacy`, `LICENSE`, `NOTICE.md`, `THIRD_PARTY_NOTICES.md`) without creating duplicate policy pages.
- **Version bumped to `4.1.0`:** Synchronized across `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, `src/App.svelte`, `src/components/UpdaterPanel.svelte`, and `src/views/SettingsView.svelte`.

### Fixed
- **LibreOffice console/shell window on Windows (`src-tauri/src/deps.rs`, `src-tauri/src/converter/doc_conv.rs`, `src-tauri/src/lib.rs`):**
  - Replaced `soffice.exe --version` subprocess probing during optional engine inspection with pure-filesystem version metadata reading (`bootstrap.ini` / `version.ini`) on Windows so LibreOffice never opens a visible shell or GUI window.
  - Added optional-engine result caching in `AppState` (invalidated when custom paths change or on manual re-check).
  - Updated headless conversion execution to prefer sibling `soffice.com` on Windows with `CREATE_NO_WINDOW`, `stdin(Stdio::null())`, isolated temp user profiles, `--headless --nologo --nofirststartwizard --norestore --nodefault --nolockcheck`, and synchronous stderr capture.

## [4.0.1] — Social Media Extraction Repair & Attribution License

### Fixed
- **Instagram public extraction (`src-tauri/src/social/html_parser.rs`, `providers.rs`, `url.rs`):**
  - Added browser navigation headers (`Sec-Fetch-Dest`, `Sec-Fetch-Mode`, `Sec-Fetch-Site`, `Sec-Fetch-User`) on public Meta page fetches so Instagram and Threads return SSR HTML instead of empty SPA shells.
  - Added Instagram public embed-page resolver (`/p/{code}/embed/captioned/`) parsing `contextJSON` (`gql_data.shortcode_media`, `video_url`, `display_url`, `display_resources`, `edge_sidecar_to_children`, `carousel_media`).
  - Enabled `--ignore-no-formats-error` on `yt-dlp` probes to capture formatless Instagram carousel images and fixed DASH video-only formats to merge `+bestaudio` with `--merge-output-format` so Reels retain audio.
  - Added pre-flight media URL validation (`HEAD` / `Range: bytes=0-0`) checking redirect safety, `Content-Type` (rejecting HTML/JSON interstitials), and byte size before marking assets download-ready.
  - Prevented `og:image` poster thumbnails from being exposed as downloadable assets for videos and Reels.
  - Added share-link redirect expansion (`/share/reel/`, `/share/p/`, `/share/tv/`, `/share/`), `/embed/captioned` suffix normalization, and `instagram_shortcode_to_media_id`.
- **Threads & Facebook extraction (`html_parser.rs`, `providers.rs`):**
  - Restricted Threads `<script data-sjs>` matching strictly to the requested post `code` and added traversal of `text_post_app_info.linked_inline_media`, `quoted_post`, and `reposted_post` (no Googlebot impersonation).
  - Isolated Facebook `<script type="application/json">` parsing to `data.node_v2` (`Story`) to avoid picking media from `recent_posts`, with support for `attached_story`, `all_subattachments`, `creation_time`, and accurate `"This content isn't available right now"` / `id="login_form"` classification.
  - Added optional detection of already user-installed `gallery-dl` on `PATH` as a fallback subprocess for public Instagram/Facebook posts (never bundled or auto-installed).
- **Direct download headers & fallback (`src-tauri/src/social/service.rs`):**
  - Added platform `Referer` / `Origin` headers and HTML/JSON content-type rejection to `download_direct_http`, with automatic permalink refresh and `yt-dlp` fallback for Instagram/Facebook.
  - Added Deno `--js-runtimes`, `--encoding utf-8`, `--referer`, and `stderr` error reporting to `download_with_ytdlp`.
- **Preview vs. download-ready UI states (`src/views/SocialView.svelte`, `src/lib/types.ts`, `social/mod.rs`):**
  - Added explicit `SocialResolutionState` (`post_identified`, `preview_only`, `media_resolved`, `download_ready`, `login_required`, `unsupported`, `media_unavailable`) so oEmbed-only previews are never confused with downloadable original media.
  - Replaced misleading `"Resolved 1 post(s) (0 ready to download)."` feedback with exact per-state counts and displayed preview-only thumbnails separately without download checkboxes.

### Changed
- **License & Attribution:** Replaced standard MIT license text with the custom **MIT Attribution License (Intense Softwares)** requiring credit to **Parijat Das, Intense Softwares** with repository link for reused original code. Added root `NOTICE.md` and `CITATION.cff` (Citation File Format 1.2.0), updated `Cargo.toml` (`license-file`), `package.json` (`SEE LICENSE IN LICENSE`), `tauri.conf.json`, `SettingsView.svelte` About section, and `THIRD_PARTY_NOTICES.md` with accurate attribution status for Arroxy, OmniGet, instagrapi, and Youwee.
- **README & version:** Added live Shields.io release/downloads/license/workflow/last-commit badges (no misleading test badge), removed promotional filler copy, and bumped version to `4.0.1` across repository metadata files.

## [4.0.0] — Public Social Media Downloader (Instagram, Threads & Facebook)

### Added
- **Social Media workspace (`src/views/SocialView.svelte`):** Added a dedicated **Social Media** navigation section supporting public **Instagram**, **Threads**, and **Facebook** URLs (single, multiple, or embedded in paragraphs/Markdown) with live platform detection, unified post previews, responsive mixed-media gallery grids, individual asset selection, per-item conversion controls, batch settings, and an integrated queue view.
- **Public-first anonymous resolution (`src-tauri/src/social/`):**
  - `url.rs`: Recognizes and normalizes Instagram (`/p/`, `/reel/`, `/reels/`, `/tv/`, stories/highlights/profiles), Threads (`threads.com`/`threads.net` `/@user/post/`, `/t/`, `/share/`, `/@user`), and Facebook (`/reel/`, `/watch/?v=`, `/videos/`, `/permalink.php`, `/photo/`, `/share/{r,v,p}/`, `/media/set/`, `fb.watch/`) URLs while stripping tracking parameters.
  - `oembed.rs`: Official Meta **tokenless oEmbed API** client (June 15, 2026 update) for `instagram_oembed`, `threads_oembed`, `oembed_post`, and `oembed_video`, enforcing rolling-window hourly caps (≤ 1,000 req/hr/endpoint), in-flight request deduplication, SQLite TTL caching, and strictly optional parsing of deprecated legacy fields (`author_*`, `thumbnail_*`).
  - `html_parser.rs`: Pure-Rust `scraper` parser inspecting Open Graph, Twitter Card, JSON-LD (`@graph`, `VideoObject`, `ImageObject`, ISO 8601 duration), and publicly returned inline sidecar/carousel/album payloads (modeled after Instaloader's `PostSidecarNode` structure). Strictly distinguishes `LoginRequired`, `PrivateContent`, `AuthorizedFollowerRequired`, `RateLimited` (HTTP 429), `DeletedOrNotFound`, `GeoRestricted`, `ChallengeOrAntiBot`, `NetworkError`, `ParserFailure`, and `MediaUnavailable`.
  - `providers.rs`: Platform adapters always attempting anonymous public access first (no Meta login, API keys, or developer app required for public posts), with per-host throttling, concurrency bounds, and HTTP 429 backoff. Uses `yt-dlp` for supported Instagram/Facebook videos and Reels (never Instagram's profile extractor, and never the unofficial Threads plugin or crawler impersonation).
- **Combined outputs (`src-tauri/src/social/combine.rs`):** Supports **Download separately**, **Package together (ZIP)**, and **Combine compatible media** (pure-Rust multi-page PDF 1.4 from images, aspect-preserving contact sheet grid, animated GIF from 2+ images, and FFmpeg video concatenation attempting lossless stream copy first with honest opt-in re-encoding fallback). Refuses mixed image/video combinations.
- **Centralized scheduler & SQLite schema v7 (`src-tauri/src/social/service.rs`, `db.rs`):** Shares IMD's single `JobScheduler` (`sjob_*` IDs routed by `PipelineJobRunner`), adds `social_preview_cache`, `social_jobs`, and `social_batches` tables, prevents duplicates by `(platform, post_id, asset_id)`, never persists expiring signed CDN URLs in SQLite or sidecars, automatically refreshes expired URLs from original permalinks, and reuses the existing `converter` capability registry for per-item conversions.
- **Windows DPAPI cookie protection (`src-tauri/src/cookies.rs`, `logging.rs`):** Encrypts imported cookie profiles at rest on Windows via `CryptProtectData` (`IMDDPAPI1:` prefix, backward-compatible with legacy plaintext profiles), decrypts into RAII-wiped ephemeral files only during child-process execution, adds `Clear Social Session Data`, and expands secret redaction for Meta session cookies and signed CDN query tokens.
- **Social Media Settings (`src/views/SettingsView.svelte`):** Added a **Social Media** subsection covering public resolution, oEmbed toggle, preview cache TTL, per-host request interval, oEmbed hourly cap, retries, concurrency, default image/video formats, folder template, optional metadata JSON sidecar, and opt-in DPAPI-protected authenticated session management.

### Changed
- **Version bumped to `4.0.0`:** Synchronized across `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, `src/App.svelte`, `src/components/UpdaterPanel.svelte`, and `src/views/SettingsView.svelte`.
- **Documentation & website:** Updated `README.md`, `USER_GUIDE.md`, `SETTINGS.md`, `ARCHITECTURE.md`, `SECURITY.md`, `THIRD_PARTY_NOTICES.md`, and the Intense Softwares product & privacy pages for v4.0.0.

## [3.0.0] — Universal Downloader & Converter + Verified Dependency Updater Fixes

### Added
- **Universal Downloader & Converter workspace (`src/views/UniversalView.svelte`):** Added a dedicated **Universal** navigation section with **Download** and **Convert** tabs and a persistent shared **Universal Queue** keeping the Spotify/YouTube **Dashboard** clean and focused.
- **Real file-format detection (`src-tauri/src/file_detect.rs`):** Detects true input formats via magic-byte signatures, ZIP container inspection (`DOCX`/`ODT`/`EPUB`/`XLSX`/`PPTX`), animated GIF frame checks, MIME types, and compound extensions (`.tar.gz`, `.tar.bz2`, `.tar.xz`), flagging extension mismatches.
- **Universal URL resolver (`src-tauri/src/universal_resolver.rs`):** Preserves specialized Spotify/YouTube/YouTube Music routing, validates URLs against SSRF/private-network redirects by default (with opt-in setting), probes extensionless direct files with Range magic-byte inspection, parses HLS `.m3u8` manifests, discovers downloadable webpage resources safely via `scraper` (filtering scripts/tracking pixels), and probes generic `yt-dlp` extractors once without looping.
- **Central Conversion Capability Registry & Modular Engines (`src-tauri/src/converter/`):**
  - `registry.rs`: Central `(input, output)` registry with tool requirements, lossless/lossy flags, `full` vs `best_effort` support levels, honest warnings, and dynamically filtered presets.
  - `image_conv.rs`: Native Rust raster conversions (`JPG`, `PNG`, `WebP`, `GIF`, `BMP`, `TIFF`, `ICO`), secure SVG rasterization (`resvg` with JS/external hrefs blocked), vector-preserving `SVG → PDF` (`svg2pdf`), optional `libvips` adapter (`AVIF`/`HEIC`/`JXL`), and FFmpeg image fallback.
  - `media_conv.rs`: FFmpeg/FFprobe audio & video conversion with stream probing, lossless remuxing (`stream copy`) when compatible, transcoding fallback, subtitle/chapter/metadata preservation, 2-pass Video → GIF, real `-progress pipe:1` progress tracking, and clean cancellation.
  - `doc_conv.rs`: Built-in pure-Rust **Markdown → sanitized HTML** (`pulldown-cmark`), plus optional **LibreOffice** headless and **Pandoc** (`--sandbox`) adapters.
  - `archive_conv.rs`: Safe archive extraction/repacking (`ZIP`, `TAR`, `TAR.GZ`, `GZ`, `TAR.BZ2`, `BZ2`, `TAR.XZ`, `XZ`) with zip-bomb, path-traversal, symlink, and verification guards, plus optional **7-Zip** adapter (`7Z`/`RAR`, password-respecting).
- **Unified job manager & SQLite schema v6 (`src-tauri/src/universal_service.rs`, `db.rs`):** Separate bounded concurrency semaphores for downloads vs conversions, distinct staged statuses (`Inspecting URL` through `Verifying Output` / `Completed`), temp-staging download-and-convert preserving originals until output verification, restart recovery, and disk-space checks.
- **Optional conversion engine detection (`src-tauri/src/deps.rs`, `SettingsView.svelte`):** Detects `libvips`, `Pandoc`, `LibreOffice`, and `7-Zip` automatically (custom path, managed dir, PATH, WinGet, standard Windows folders) without auto-installing large runtimes at startup.
- **End-to-end integration tests (`src-tauri/tests/universal_integration.rs`):** Covers animated GIF detection/warnings, real FFmpeg remux/transcode/audio/GIF/cancellation, ZIP path-traversal guards, optional-engine honesty checks, HTTP extensionless download-and-convert, failed conversion recovery, local batch conversion, SSRF blocking, webpage discovery, and restart recovery.
- **Website & documentation:** Updated `README.md`, `USER_GUIDE.md`, `THIRD_PARTY_NOTICES.md`, and the Intense Softwares website product & home pages (with live GitHub Releases version fetching so the website stays current automatically).

### Fixed
- **Dependency manager checksum verification & safe rollback (`src-tauri/src/deps.rs`, `db.rs`, `lib.rs`, `models.rs`):**
  - Added SQLite schema v5 (`asset_sha256` column in `dependency_cache`) to persist GitHub release asset SHA-256 digests alongside checksum sidecar URLs.
  - Hardened SHA-256 parsing across BSD/OpenSSL, GNU `sha256sum`, PowerShell `Format-Table`/`Format-List`, and GitHub digest formats; fails closed on missing, invalid, wrong-algorithm, unrelated, or conflicting checksums.
  - Added HTTPS downgrade checks, safe ZIP extraction limits, executable & expected-version verification (`pick_deno_asset` explicitly rejects `denort`), backup-and-rollback on failed swaps, and automatic post-install status refresh.
  - Improved inline retry/dismiss error UI and sidebar status label synchronization in `SettingsView.svelte`, `App.svelte`, and `src/lib/format.ts`.

### Changed
- **Version bumped to `3.0.0`:** Synchronized across `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, and UI fallbacks.

## [2.1.0] — Bulk Import, Telegram Export Support & Batch Downloading

### Added
- **Bulk Import view & navigation (`src/views/BulkImportView.svelte`):** Added a dedicated **Bulk Import** section with **Import File**, **Paste Text / Links**, and **Import History** tabs, OS file drag-and-drop support (`onDragDropEvent`) for Telegram export ZIPs/folders/files, Audio/Video mode toggle, output location & format controls, duplicate-handling policy selector, and compact tabular preview.
- **Secure Telegram export & URL extraction engine (`src-tauri/src/bulk_import.rs`):**
  - Parses Telegram Desktop HTML exports (`messages.html` and numerically sorted multi-page `messages2.html`, `messages10.html`, etc.) using the real `scraper` (html5ever) DOM parser — never fragile full-document regexes and never executing exported JavaScript or loading exported HTML into a WebView.
  - Supports ZIP archives with or without an enclosing folder (read directly in memory with zero extraction to disk), extracted HTML folders, Telegram JSON exports (`result.json`, multi-chat `chats.list`, structured `text` & `text_entities` with `link` / `text_link` entities, `date` / `date_unixtime`), plain-text/Markdown/CSV files, and pasted paragraphs.
  - Protects against path traversal, symlinks, zip bombs (entry count, single-file size, total read size, and compression ratio guards), malformed HTML/JSON/ZIP archives, and oversized payloads.
  - Handles Markdown links, Markdown-escaped underscores (preserving YouTube video IDs such as `_xe_4INI6mI`), concatenated comma/space/newline-separated URLs, trailing sentence punctuation, query parameters, Unicode, empty/media-only/service messages, and preserves original message order and optional message timestamps.
  - Separately reports unsupported website URLs instead of silently discarding them.
- **Canonical multi-level duplicate detection:** Deduplicates identical URLs, equivalent YouTube/YouTube Music/youtu.be URLs, equivalent Spotify URLs/URIs, already-active queue jobs, previously completed downloads (mode-aware for YouTube), and previously imported URLs. Supports **Skip duplicates**, **Import only new**, and **Include duplicates** while unconditionally blocking duplicate active jobs.
- **Centralized batch submission (`PipelineService::submit_bulk_import`):** Routes individual songs/videos into one ordered batch session preserving exact input order and expands playlists, albums, channels, and channel releases through the existing collection & folder-icon pipeline inside the single centralized `JobScheduler`. Approval-required or unresolved items never block eligible siblings.
- **Import History (SQLite schema v4):** Added `bulk_imports` and `bulk_import_items` tables storing link metadata only (no full Telegram conversations), with live status reconciliation, reopening without duplicating active jobs, and independent clearing that never touches download history or downloaded media files.
- **Regression fixture & test suite:** Added `src-tauri/tests/fixtures/ChatExport_2026-12-29.zip` (15 distinct YouTube Music links from `Download songs`) plus comprehensive unit and integration tests in `bulk_import.rs` and `tests/bulk_import_integration.rs`.
- **Stable latest-release asset aliases:** Updated release automation (`scripts/release/`) to publish versionless `Intense-Media-Downloader-Windows-x64-setup.exe` and `Intense-Media-Downloader-Windows-x64-Portable.zip` copies alongside versioned assets for permanent README direct-download links (while keeping `latest.json` on versioned URLs).

### Changed
- **Version bumped to `2.1.0`:** Synchronized across `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, and UI fallbacks.
- **README download experience:** Added a prominent **Download for Windows** section near the top with clear installer vs. portable choices, plain-language installation & update instructions, and complete Bulk Import documentation.
- **Automated `main` release workflow:**
  - **Fully automated GitHub Releases on `main`:** Pushes and merged pull requests to `main` (including documentation-only updates) now automatically run CI validation, increment the semantic version, synchronize version metadata across `package.json`, `package-lock.json`, `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `constants.rs`, and UI fallbacks, commit the version update with `[skip ci]` loop protection, compile and sign the Windows x64 Tauri application on GitHub-hosted runners, stage and verify all release assets and `latest.json`, and publish the GitHub Release immediately (`draft: false`, `prerelease: false`).
  - **Release automation toolkit (`scripts/release/`):** Added modular Node.js helpers and unit tests covering automatic semver incrementing, major/minor override preservation, tag/release collision prevention, rerun idempotency, incomplete release/tag recovery, signing preflight checks, categorized release notes, `latest.json` validation (using rate-limit-free public `releases/download/` URLs), and `SHA256SUMS.txt` generation.
  - **Release configuration files:** Added `src-tauri/tauri.release.conf.json` (enabling `createUpdaterArtifacts: true` in CI without breaking local unsigned builds) and `.github/release.yml` (categorized GitHub-generated release notes excluding automated bump commits).
  - **Consolidated CI & Release workflows:** Updated `.github/workflows/ci.yml` to run read-only validation on pull requests and feature branches (plus reusable `workflow_call` execution for releases), added frontend/release unit tests and CI-safe integration tests, upgraded actions to Node 24 majors (`checkout@v7`, `setup-node@v7`, `tauri-action@v1`), removed conflicting tag triggers from `.github/workflows/release.yml`, and updated versioned asset filenames (`Intense-Media-Downloader-<ver>-Windows-x64-setup.exe`, `Intense-Media-Downloader-<ver>-Windows-x64-Portable.zip`).
  - **Documentation:** Updated `README.md`, `docs/RELEASING.md`, `BUILDING.md`, `docs/PACKAGING.md`, `docs/INSTALLATION_WINDOWS.md`, and `INSTALLATION.md` to document automated `main`-branch releases and one-time signing secret configuration.

## [2.0.0] — Final Stabilization & Source-Only Cleanup

### Fixed
- **Centralized download scheduler & approval deadlock fix:** Replaced per-session `session_locks` and competing `run_session` tasks with a single centralized `JobScheduler` (`src-tauri/src/scheduler.rs`). Approving a candidate no longer blocks behind another job in the same session, never restarts the rest of the playlist, deduplicates job executions, enforces bounded global & per-session concurrency, frees permits even on errors/panics, and wakes immediately via `tokio::sync::Notify`.
- **Explicit authorization & `ready` lifecycle:** Added `StageStatus::Ready` and distinct `ready` status across Rust, SQLite, and Svelte UI. Jobs awaiting review or authorization remain `needs_review` / `needs_authorization`; approved jobs transition to `ready` before executing immediately.
- **Transactional persistent queue consistency:** Added `save_session_with_queue`, `sync_job_transition`, and `reconcile_interrupted_jobs` in `db.rs`. Every state transition atomically updates `track_jobs`, `persistent_queue`, and the single matching job inside `sessions.manifest_json` (preventing stale sibling overwrites). Restart recovery reads authoritative `track_jobs` rows (never stale queue JSON), reconciles orphaned `running` jobs to `paused`, and never auto-restarts jobs awaiting approval or already completed.
- **Window title & activity counts:** Replaced mutable `batchJobIds` tracking in `App.svelte` with pure deduplicated helpers in `src/lib/windowTitle.ts`. Pending, failed, cancelled, paused, and awaiting-approval items are never counted as downloading; deleted/historical jobs cannot inflate denominators; completed counts display only when finished in the background and clear when returning to foreground.
- **Branded native clipboard workflow:** Removed all WebView `navigator.clipboard.readText()` calls that caused the `http://tauri.localhost` browser permission prompt. Added native Win32 clipboard commands (`src-tauri/src/clipboard.rs`), explicit **Paste** buttons on **Dashboard** and **M3U8 & Direct**, an opt-in **Intense Media Downloader — Clipboard Access** consent modal, and a backend-enforced consent gate with monitoring defaulting to **OFF**.
- **Shutdown & child process cleanup:** Added `kill_on_drop(true)` and `child.wait()` reaping across `ytdlp.rs`, `direct_dl.rs`, `ffmpeg.rs`, and `deps.rs`. Window close pauses active direct downloads and calls `pipeline.shutdown()`.
- **Direct/HLS resume & emit throttling:** Preserved `.part` filenames when resuming paused direct downloads, reconciled orphaned `downloading`/`inspecting` direct downloads on startup, and throttled HLS progress emits.
- **README merge conflict resolved** and documentation updated across the repository.
- **YouTube Music official Art Track (ATV) selection:** Preserved InnerTube `browse`/`next`/`search` Songs filter routing (`MUSIC_VIDEO_TYPE_ATV`), early staged folder icon creation, and mandatory 1:1 square album artwork embedding and verification.

### Added
- Unit and integration test suites for `JobScheduler` (including multi-session stress testing), `Database` transactional sync & stale-queue recovery, `PipelineService` approval/authorization lifecycle, native clipboard URL filtering & consent defaults, and window title/activity counting (`src/lib/windowTitle.test.mjs`).
- `ClipboardConsentModal.svelte`, `get_activity_summary` IPC command, and `clipboard_consent_granted` setting.

### Removed
- Removed locally generated release packages, installers, portable ZIPs, build caches, and `dist`/`target` outputs so the project remains a clean source-only repository.
