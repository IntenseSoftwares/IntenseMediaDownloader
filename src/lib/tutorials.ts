import type { AppPage } from './types';

export interface TutorialStep {
  id: string;
  page: AppPage;
  title: string;
  description: string;
  /** Matches `data-tour="<value>"` in strict visual top-to-bottom page order. */
  target?: string;
  /** Optional safe anchor to highlight when a conditional element is not currently visible. */
  fallbackTarget?: string;
  /** Behavior when `target` (and `fallbackTarget`) are absent: `'skip'` or `'explain'`. */
  whenMissing?: 'skip' | 'explain';
  /** Helpful explanation shown if the control is conditional or currently hidden. */
  missingReason?: string;
  settingsSection?: string;
}

export interface PageTutorial {
  page: AppPage;
  label: string;
  shortDesc: string;
  steps: TutorialStep[];
}

/**
 * Every page tutorial is explicitly authored in strict visual TOP-TO-BOTTOM order
 * following the logical page layout:
 * 1. Heading & description
 * 2. Primary mode / input controls
 * 3. Secondary input options
 * 4. Output / conversion settings
 * 5. Main action buttons
 * 6. Preview / selection / filtering controls
 * 7. Queue / progress / results
 * 8. Review, diagnostics, and recovery options
 */
export const PAGE_TUTORIALS: PageTutorial[] = [
  {
    page: 'music_video',
    label: 'Music & Video',
    shortDesc: 'Spotify & YouTube/YTM URLs, modes, preview, metadata, formats, queue & review',
    steps: [
      {
        id: 'mv-header',
        page: 'music_video',
        title: 'Music & Video overview',
        description:
          'Download music and videos from Spotify, YouTube, and YouTube Music with zero Spotify developer credentials required.',
        target: 'mv-header',
      },
      {
        id: 'mv-mode',
        page: 'music_video',
        title: 'Audio vs. Video mode',
        description:
          'Switch between Audio mode (Spotify tracks/albums/playlists and official YouTube Music Art Tracks with strict square album covers) and Video mode (regular www.youtube.com with real format selection).',
        target: 'mv-mode-toggle',
      },
      {
        id: 'mv-secondary',
        page: 'music_video',
        title: 'Paste, import playlists & clear',
        description:
          'Use Paste for explicit one-click clipboard import (no background prompt), Import List to load local JSON/CSV/M3U/M3U8 files, or Clear to reset the box.',
        target: 'mv-secondary-inputs',
      },
      {
        id: 'mv-input',
        page: 'music_video',
        title: 'Spotify & YouTube URL input (multiple URLs)',
        description:
          'Enter one or more URLs — one per line — including Spotify tracks/albums/playlists/links, YouTube videos, playlists, or channel tabs (@handle/releases, /playlists, /videos). Each line is classified live below the box.',
        target: 'mv-link-input',
      },
      {
        id: 'mv-settings',
        page: 'music_video',
        title: 'Output folder, format & quality',
        description:
          'Choose your destination folder (or pick a recent folder / open it directly). In Audio mode set Format (MP3, M4A, AAC, OPUS, FLAC, WAV) and Bitrate; in Video mode set Max Resolution (up to 4K) and Container (MP4, MKV, WebM).',
        target: 'mv-output-settings',
      },
      {
        id: 'mv-actions',
        page: 'music_video',
        title: 'Preview, Direct Download & Add to Queue',
        description:
          'Click Preview to inspect metadata, channel sections, artwork, and available yt-dlp video formats. In Audio mode, click Direct Download to fetch the source title/thumbnail only and extract the complete audio directly from the exact submitted URL(s) — saving with a title-only filename and embedded source thumbnail while bypassing song matching, saved matches, and preview (Spotify links require Add to Queue instead). Click Add to Queue for the normal resolved workflow.',
        target: 'mv-action-buttons',
      },
      {
        id: 'mv-preview',
        page: 'music_video',
        title: 'Metadata preview & item selection',
        description:
          'When Preview is loaded, you can switch channel tabs (Releases, Playlists, Videos, Shorts, Streams), choose a specific yt-dlp format in Video mode, and select or deselect individual tracks or releases before queueing.',
        target: 'mv-preview-area',
        whenMissing: 'explain',
        missingReason:
          'No preview is open yet. Paste a link and click Preview to inspect tracks, channel releases, and format options here.',
      },
      {
        id: 'mv-recent',
        page: 'music_video',
        title: 'Recent Downloads & queue link',
        description:
          'Monitor the latest queued items right here — notice Direct badges for explicit Direct Download jobs, ATV badges for verified official YouTube Music Art Tracks, and Fallback badges for non-ATV sources. Click View All to open the unified Downloads page.',
        target: 'mv-recent-downloads',
      },
      {
        id: 'mv-review',
        page: 'music_video',
        title: 'Candidate Review & Exact Original URL',
        description:
          'If an Audio track cannot be matched confidently to an official YouTube Music Art Track (or is a remix/live mismatch), it pauses safely in Review. Open Review from Downloads or Failed to approve a matched source, enter a custom URL, or choose "Download exact original URL (no matching)" to fetch the exact retained YouTube URL via DirectSourceAudio without Aeri, Spotify, catalogue matching, or saved overrides.',
        whenMissing: 'explain',
      },
    ],
  },
  {
    page: 'bulk',
    label: 'Bulk Import',
    shortDesc: 'Telegram exports, HTML/JSON/text files, multi-link extraction, dedup & queueing',
    steps: [
      {
        id: 'bulk-header',
        page: 'bulk',
        title: 'Bulk Import overview',
        description:
          'Extract links locally from Telegram Desktop exports, text/CSV/Markdown files, or pasted paragraphs and route every supported URL to the right downloader automatically.',
        target: 'bulk-header',
      },
      {
        id: 'bulk-mode',
        page: 'bulk',
        title: 'Default Audio or Video mode',
        description:
          'Choose whether Spotify and YouTube links extracted from this import should resolve in Audio mode or Video mode. Changing mode re-classifies your active preview automatically.',
        target: 'bulk-mode-toggle',
      },
      {
        id: 'bulk-tabs',
        page: 'bulk',
        title: 'Import File, Paste Text & Import History',
        description:
          'Switch between importing files/folders, pasting ordinary paragraphs with mixed URLs, or reopening past Import History batches (storing link metadata only — never full chat transcripts).',
        target: 'bulk-source-tabs',
      },
      {
        id: 'bulk-input',
        page: 'bulk',
        title: 'Telegram exports, folders & multi-link extraction',
        description:
          'Drop or select Telegram ZIP archives (read safely in memory), extracted HTML folders (messages.html, messages2.html…), result.json exports, or TXT/MD/CSV files — or paste mixed paragraphs. Scripts never execute and every HTTP/HTTPS URL is classified by provider.',
        target: 'bulk-drop-or-text',
      },
      {
        id: 'bulk-output',
        page: 'bulk',
        title: 'Output settings & duplicate detection',
        description:
          'After extraction, configure your output folder, audio/video format, and duplicate policy: Skip duplicates, Import only new, or Include duplicates. Already-active queue jobs are never duplicated.',
        target: 'bulk-output-settings',
        whenMissing: 'explain',
        missingReason:
          'These controls appear right below once you extract links from a file or pasted text.',
      },
      {
        id: 'bulk-toolbar',
        page: 'bulk',
        title: 'Filtering, selection, metadata resolution & queueing',
        description:
          'Filter by Valid, Duplicates, Queued/Done, or Failed/Review; use Select All, Deselect All, Valid Only, Remove Selected, or Remove Duplicates; click Retry Metadata to fetch missing titles; then submit with Add Selected or Add All Valid.',
        target: 'bulk-preview-toolbar',
        whenMissing: 'explain',
        missingReason:
          'Load an export or extract pasted text to use the filter, selection, metadata resolution, and Add to Queue buttons.',
      },
      {
        id: 'bulk-table',
        page: 'bulk',
        title: 'Provider classification & unsupported URLs',
        description:
          'Supported rows display provider, detected route (Music & Video, Social Media, HLS, or Universal), status, and message dates. Unsupported websites are listed separately below so they never block valid items.',
        target: 'bulk-preview-table',
        whenMissing: 'explain',
        missingReason:
          'Extracted links and any unsupported URLs appear in structured tables here after extraction.',
      },
    ],
  },
  {
    page: 'social',
    label: 'Social Media',
    shortDesc: 'Instagram, Threads, Facebook & X account modes, cookie fallback & batching',
    steps: [
      {
        id: 'social-header',
        page: 'social',
        title: 'Social Media overview',
        description:
          'Preview and download public Instagram, Threads, Facebook, and X posts, plus additional compatible public media pages, anonymously first — login is requested only when the platform requires it.',
        target: 'social-header',
      },
      {
        id: 'social-auth',
        page: 'social',
        title: 'Sign in to X & Cookie Profile Fallback',
        description:
          'Jump to Manage in Downloads, refresh results, or click Sign in to X to open X in your default browser and import/verify an authorized cookie profile (no blank embedded login window). Multiple enabled profiles matching the target domain are tried automatically in priority order — rotating only on confirmed expired/rejected sessions, never on HTTP 429 or challenges.',
        target: 'social-header-actions',
      },
      {
        id: 'social-input',
        page: 'social',
        title: 'Instagram, Threads, Facebook & X URLs',
        description:
          'Paste one or more public links — or ordinary text containing them. X profile roots default to All Posts & Reposts, /media URLs default to Media Tab Only, and /status/<id> URLs run Single Post mode. Profile avatars, banners, and UI icons are never treated as downloadable media.',
        target: 'social-input',
      },
      {
        id: 'social-resolve',
        page: 'social',
        title: 'X Account Modes, Pagination & Discovery',
        description:
          'Choose All Posts & Reposts (with optional Include replies and Include quoted post media toggles), Media Tab Only, or Single Post, and pick All / Images / Videos / GIFs. Click Continue discovery to resume saved cursor checkpoints up to your configured maximum item cap, or Cancel at any time.',
        target: 'social-resolve-btn',
      },
      {
        id: 'social-batch',
        page: 'social',
        title: 'Live media-type filter strip, selection & packaging',
        description:
          'Once media resolves, filter instantly across Images, Videos, Animated GIFs, Audio, Documents, and Other (only available types shown, with live provisional counts during discovery). Click any media card to select or deselect it, use the indeterminate Select Visible checkbox or Invert Visible, keep individual settings or apply one format, and choose Separate, ZIP Package, or Combine compatible media.',
        target: 'social-batch-bar',
        whenMissing: 'explain',
        missingReason:
          'The batch selection and packaging bar appears automatically after resolving a post or X account with downloadable media.',
      },
      {
        id: 'social-previews',
        page: 'social',
        title: 'Preview states, source badges & per-item conversion',
        description:
          'Each post explicitly distinguishes Download-ready, Original media resolved, Preview only (oEmbed thumbnail — not original media), Login required, Rate limited, Challenge required, and Media unavailable. X cards show Original, Repost, Quote, or Reply badges alongside image/video/GIF labels.',
        whenMissing: 'explain',
      },
      {
        id: 'social-queue',
        page: 'social',
        title: 'Shared Social Download Queue & Rate Limits',
        description:
          'All single posts, X account discoveries, and compatible public media galleries flow through the shared scheduler (sjob_*) with bounded concurrency, Retry-After cooldowns, deduplication, and automatic canonical-permalink refresh for expired media URLs.',
        target: 'social-queue-section',
      },
    ],
  },
  {
    page: 'universal',
    label: 'Universal Downloader',
    shortDesc: 'URL inspection, webpage resource discovery, and download & convert',
    steps: [
      {
        id: 'uni-header',
        page: 'universal',
        title: 'Universal Downloader',
        description:
          'Download arbitrary HTTP/HTTPS files (including extensionless links), inspect webpages for downloadable assets, and optionally convert right after download. For local files already on disk, use the Converter tab in the sidebar.',
        target: 'uni-header',
      },
      {
        id: 'uni-url',
        page: 'universal',
        title: 'Universal URL input',
        description:
          'Paste one or more HTTP/HTTPS links (direct files, webpages, or .m3u8 streams). Specialized Spotify and YouTube links are automatically directed back to Music & Video.',
        target: 'uni-url-input',
        fallbackTarget: 'uni-main-panel',
      },
      {
        id: 'uni-dest',
        page: 'universal',
        title: 'Destination & filename override',
        description:
          'Pick a destination folder and optionally override the filename for single-URL downloads (otherwise detected from server headers and magic-byte signatures).',
        target: 'uni-dest-row',
        fallbackTarget: 'uni-main-panel',
      },
      {
        id: 'uni-mode',
        page: 'universal',
        title: 'Download original vs. Download & convert',
        description:
          'Choose Download original or Download & convert, select a capability-verified output format, decide whether to Keep original, and toggle Quality Options for codecs, CRF, resolution, image quality, compression, or HTML sanitization.',
        target: 'uni-mode-row',
        fallbackTarget: 'uni-main-panel',
      },
      {
        id: 'uni-actions',
        page: 'universal',
        title: 'Inspect URL, art galleries & result filters',
        description:
          'Click Inspect URL to verify magic-byte file types, Range resumability, HLS quality variants, public MP4/media galleries (HTML, video/source, OpenGraph, JSON-LD), or Pixiv single-work multi-page illustrations & artist galleries (with encrypted browser-session import — never passwords). Filter discovered results by category, extension, size, dimensions, duration, album, keyword, or include/exclude patterns, and sort before queueing.',
        target: 'uni-action-btns',
        fallbackTarget: 'uni-main-panel',
      },
      {
        id: 'uni-queue',
        page: 'universal',
        title: 'Universal Download Queue progress & details',
        description:
          'Tracks separate download and conversion progress bars with independent concurrency bounds. Expand Details on any job to inspect errors, warnings, engine used, and output path, or manage all jobs inside Downloads.',
        target: 'uni-queue-section',
      },
    ],
  },
  {
    page: 'converter',
    label: 'Converter',
    shortDesc: 'Dedicated local file & folder converter with presets and signature detection',
    steps: [
      {
        id: 'conv-header',
        page: 'converter',
        title: 'Local Converter overview',
        description:
          'Convert local images, video, audio, documents, and archives privately on your machine with zero cloud uploads. Powered by built-in Rust engines, FFmpeg, and any detected optional tools (libvips, Pandoc, LibreOffice, 7-Zip).',
        target: 'conv-header',
      },
      {
        id: 'conv-add',
        page: 'converter',
        title: 'Add files or folders (or drag & drop)',
        description:
          'Click Add Files or Add Folder, or drag files directly into the window. Real file types are detected by magic-byte signature rather than just extension.',
        target: 'conv-add-btns',
        fallbackTarget: 'conv-main-panel',
      },
      {
        id: 'conv-presets',
        page: 'converter',
        title: 'Quick presets & output options',
        description:
          'Pick a preset to configure compatible staged files at once, choose Same as source or a Custom folder, preserve folder hierarchy, and pick a conflict policy.',
        target: 'conv-output-opts',
        fallbackTarget: 'conv-main-panel',
      },
      {
        id: 'conv-queue',
        page: 'converter',
        title: 'Conversion Queue & safety',
        description:
          'Monitors bounded local conversions with live progress. Original source files are preserved until converted outputs are verified complete.',
        target: 'conv-queue-section',
      },
    ],
  },
  {
    page: 'm3u8',
    label: 'M3U8 & Direct',
    shortDesc: 'Direct HTTP files, HLS playlists, format recognition, variants & output options',
    steps: [
      {
        id: 'm3u8-header',
        page: 'm3u8',
        title: 'M3U8 & Direct overview',
        description:
          'Stream direct HTTP/HTTPS files and HLS (.m3u8) playlists via FFmpeg, with live stream recording controls and honest refusal of encrypted/DRM-protected streams.',
        target: 'm3u8-header',
      },
      {
        id: 'm3u8-input-actions',
        page: 'm3u8',
        title: 'Paste or open local .m3u8 file',
        description:
          'Use Paste for clipboard URLs or Open Local .m3u8 to inspect and download an HLS playlist saved on your computer.',
        target: 'm3u8-input-actions',
      },
      {
        id: 'm3u8-input',
        page: 'm3u8',
        title: 'Direct file & HLS playlist URLs',
        description:
          'Enter one or more direct HTTP/HTTPS file URLs (.mp4, .mkv, .mp3, .flac, .zip, .pdf, images…) or .m3u8 URLs, one per line.',
        target: 'm3u8-input',
      },
      {
        id: 'm3u8-output',
        page: 'm3u8',
        title: 'Output folder & filename override',
        description:
          'Select your destination folder and optionally override the output filename for single-URL downloads.',
        target: 'm3u8-output-opts',
      },
      {
        id: 'm3u8-actions',
        page: 'm3u8',
        title: 'Inspect URL & download controls',
        description:
          'Click Inspect URL to detect direct file vs. HLS Master/Media playlist, MIME type, size, Range resume support, live status, audio/subtitle renditions, and resolution variants — then click Download.',
        target: 'm3u8-inspect-btn',
      },
      {
        id: 'm3u8-queue',
        page: 'm3u8',
        title: 'Queue status & actions',
        description:
          'Monitor progress, speed, and ETA; pause resumable direct files; stop & save live HLS recordings; retry failed jobs; or clear finished records without deleting saved files.',
        target: 'm3u8-queue-section',
      },
    ],
  },
  {
    page: 'downloads',
    label: 'Downloads',
    shortDesc: 'Unified Active, Completed & All views, filters, actions, details & safe cleanup',
    steps: [
      {
        id: 'dl-header',
        page: 'downloads',
        title: 'One unified Downloads activity page',
        description:
          'Replaces separate Downloads and History pages with one unified lifecycle view covering Music & Video, Bulk Import, Social Media, Universal Downloader, M3U8 & Direct, and Local Conversions.',
        target: 'downloads-header',
      },
      {
        id: 'dl-global',
        page: 'downloads',
        title: 'Global Pause, Cancel & Refresh',
        description:
          'Pause or cancel all running jobs at once, or click Refresh. Live events update progress bars, badges, and the window title automatically.',
        target: 'downloads-global-actions',
      },
      {
        id: 'dl-tabs',
        page: 'downloads',
        title: 'Active, Completed, All & Sessions',
        description:
          'Active shows Pending, Resolving, Awaiting approval, Ready, Downloading, Converting, Verifying, and Paused items. Completed holds successfully finished jobs (automatically moved out of Active). All shows every record. Use Sessions & Batches to inspect grouped collections and imports.',
        target: 'downloads-lifecycle-tabs',
      },
      {
        id: 'dl-clear',
        page: 'downloads',
        title: 'Safe record-only cleanup',
        description:
          'Clear Pending, Clear Completed, Clear Cancelled, or Clear Failed removes database records only — active processes are never terminated and files on disk are never deleted.',
        target: 'downloads-clear-actions',
        whenMissing: 'explain',
        missingReason:
          'Contextual Clear buttons appear here automatically whenever matching removable records exist in the active view.',
      },
      {
        id: 'dl-filters',
        page: 'downloads',
        title: 'Search, category, provider, status, operation & date',
        description:
          'Combine search with Media Category (Music, Video, Image, Document, Archive, Other), Provider (Spotify, YouTube Music, YouTube, Instagram, Threads, Facebook, Universal, Direct, M3U8, Conversion), Status, Operation, and Date filters.',
        target: 'downloads-filters',
      },
      {
        id: 'dl-table',
        page: 'downloads',
        title: 'Item actions, bulk operations & file deletion',
        description:
          'Select multiple removable rows for bulk Retry or Remove. Each row provides contextual Pause, Resume, Cancel, Retry, Review, Open File, Open Folder, Copy URL, Info (details & diagnostics), and Trash. Permanently deleting a file on disk is a separate confirmed action inside Info.',
        target: 'downloads-table-section',
      },
    ],
  },
  {
    page: 'failed',
    label: 'Failed',
    shortDesc: 'Cross-provider errors, review/auth separation, diagnostics, retry & cleanup',
    steps: [
      {
        id: 'fail-header',
        page: 'failed',
        title: 'Failed & Pending Review overview',
        description:
          'Collects failures and items awaiting manual review or login authorization from every subsystem in one place.',
        target: 'failed-header',
      },
      {
        id: 'fail-actions',
        page: 'failed',
        title: 'Retry all eligible & clear failures',
        description:
          'Retry All Eligible re-runs failed items through their original engine with saved settings. Clear Failures removes error records only — never files on disk, and never items waiting for review/approval.',
        target: 'failed-actions',
      },
      {
        id: 'fail-filters',
        page: 'failed',
        title: 'Separate Failures from Needs Review / Auth',
        description:
          'Use All, Failures, and Needs Review / Auth tabs alongside search and provider filtering to keep real errors clearly separated from candidate approvals or private-post logins.',
        target: 'failed-filters',
      },
      {
        id: 'fail-list',
        page: 'failed',
        title: 'Diagnostics, Retry, Exact Original URL & selection',
        description:
          'Click Info on any row to expand stage, error kind, retry count, URL, and full diagnostic message. Review opens Candidate Review where you can approve a match, paste a custom URL, or pick "Download exact original URL (no matching)" to bypass catalogue matching while preserving full original duration. Retry resumes using saved settings; checkboxes enable bulk Retry or Remove.',
        target: 'failed-list-section',
      },
    ],
  },
  {
    page: 'library',
    label: 'Music Library',
    shortDesc: 'Folder scanning, metadata editing, artwork repair, duplicates & safe renaming',
    steps: [
      {
        id: 'lib-header',
        page: 'library',
        title: 'Music Library overview',
        description:
          'Index your local audio files with FFprobe and tag read-back. Existing files are never modified, renamed, or overwritten without explicit confirmation.',
        target: 'lib-header',
      },
      {
        id: 'lib-actions',
        page: 'library',
        title: 'Scan folders & detect duplicates',
        description:
          'Click Scan Library to index your default output folder, Choose Folder… for any directory, or Find Duplicates to catch duplicate audio fingerprints and matching artist/title pairs.',
        target: 'lib-actions',
      },
      {
        id: 'lib-filters',
        page: 'library',
        title: 'Search, format & metadata issues filter',
        description:
          'Search by title, artist, album, or filename, filter by audio format (MP3, M4A, AAC, OPUS, FLAC, WAV), or show only files missing tags or square artwork.',
        target: 'lib-filters',
      },
      {
        id: 'lib-list',
        page: 'library',
        title: 'Edit tags, repair artwork, rename & open folder',
        description:
          'Inspect codecs, bitrates, lossless status, and metadata issues per row. Use Edit to update tags and artwork manually, Repair to enrich missing metadata via MusicBrainz/iTunes/CAA, Rename to apply tag-based filenames, or Folder to reveal the file in Explorer.',
        target: 'lib-list-section',
      },
    ],
  },
  {
    page: 'settings',
    label: 'Settings',
    shortDesc: 'Complete walkthrough of every settings category in top-to-bottom order',
    steps: [
      {
        id: 'set-header',
        page: 'settings',
        title: 'Settings, Search & Save button',
        description:
          'Use the Settings Search box at the top of the sidebar to jump directly to any setting across all categories (try "tray", "yt-dlp", "contrast", or "RAM"). Press Escape to clear. All preferences persist without restarting.',
        target: 'settings-header',
      },
      {
        id: 'set-search',
        page: 'settings',
        title: 'Settings Search',
        description:
          'Filter settings by name, description, or synonym from any category using keyboard arrows, Enter to jump and highlight, or Escape to close.',
        target: 'settings-search',
      },
      {
        id: 'set-general',
        page: 'settings',
        title: 'General, Tray & Reopening',
        description:
          'Default Audio/Video mode, output folder, startup tool checks, opt-in clipboard monitoring, and close-to-tray controls. When active downloads are running, clicking X hides to the system tray; click the tray icon or relaunch the app shortcut to restore the original window in the foreground.',
        target: 'settings-nav-general',
        settingsSection: 'general',
      },
      {
        id: 'set-audio',
        page: 'settings',
        title: 'Audio',
        description:
          'Default audio format, quality mode (Best Available, Preserve Original, Fixed/Custom Bitrate, Prefer Lossless), bitrate, metadata tag embedding, verified square 1:1 album artwork embedding, and live filename template preview.',
        target: 'settings-nav-audio',
        settingsSection: 'audio',
      },
      {
        id: 'set-video',
        page: 'settings',
        title: 'Video',
        description:
          'Preferred resolution, container (MP4, MKV, WebM), codec preference (Auto, H.264, VP9, AV1), audio stream preference, stream-copy merging without re-encoding, optional thumbnail embedding, and video filename template.',
        target: 'settings-nav-video',
        settingsSection: 'video',
      },
      {
        id: 'set-folders',
        page: 'settings',
        title: 'Folder Organization',
        description:
          'Custom folder templates for Spotify, playlists, channel releases, and video channels; early Windows folder icons (Audio mode strictly uses official artwork, never ordinary video thumbnails or first frames); and duplicate file policy.',
        target: 'settings-nav-folders',
        settingsSection: 'folders',
      },
      {
        id: 'set-downloads',
        page: 'settings',
        title: 'Downloads',
        description:
          'Simultaneous downloads, per-playlist concurrency, retry attempts and backoff delay, connection timeout, partial .part file resumption, and duplicate download detection.',
        target: 'settings-nav-downloads',
        settingsSection: 'downloads',
      },
      {
        id: 'set-metadata',
        page: 'settings',
        title: 'Metadata & Artwork',
        description:
          'Toggle metadata enrichment via MusicBrainz WS/2 (rate-limited 1 req/s), Cover Art Archive, and iTunes Search; set max artwork pixel dimension and collection cache TTL.',
        target: 'settings-nav-metadata',
        settingsSection: 'metadata',
      },
      {
        id: 'set-youtube',
        page: 'settings',
        title: 'YouTube & Cookies',
        description:
          'Prioritize official YouTube Music Art Tracks (ATV), control whether fallback to ordinary videos is allowed (off by default so non-ATV tracks pause in Review), default channel tabs, InnerTube/HTML fallback, and optional DPAPI-encrypted cookie profiles (Spotify domains stripped).',
        target: 'settings-nav-youtube',
        settingsSection: 'youtube',
      },
      {
        id: 'set-spotify',
        page: 'settings',
        title: 'Spotify',
        description:
          'Zero-credential public Spotify metadata fetching, discovery search provider (YouTube Music Songs ATV catalogue or yt-dlp), auto-match confidence threshold, and candidate authorization mode.',
        target: 'settings-nav-spotify',
        settingsSection: 'spotify',
      },
      {
        id: 'set-social',
        page: 'settings',
        title: 'Social Media & Cookie Profile Fallback',
        description:
          'Manage DPAPI-encrypted cookie profiles with editable labels, enable/disable toggles, Up/Down priority order, domain scope summary, and Verify checks. Enabled compatible profiles are tried automatically in priority order (never across unrelated domains, and never rotating on HTTP 429 or challenges). Also configure X max items, default media filter, request pacing, conversion defaults, folder template, and metadata sidecars.',
        target: 'settings-nav-social',
        settingsSection: 'social',
      },
      {
        id: 'set-notifications',
        page: 'settings',
        title: 'Notifications & Sounds',
        description:
          'Choose Windows notification, sound, both, or neither independently for individual items, playlists/releases, whole batches, and failures. Pick or preview built-in chimes or select a custom audio file.',
        target: 'settings-nav-notifications',
        settingsSection: 'notifications',
      },
      {
        id: 'set-dependencies',
        page: 'settings',
        title: 'Updates & Dependencies',
        description:
          'Signed GitHub Releases app updater, SHA-256 verified yt-dlp/Deno/FFmpeg/FFprobe manager, update channel/policy controls, silent detection for optional conversion engines (libvips, Pandoc, LibreOffice, 7-Zip), and Universal Downloader safety/concurrency limits.',
        target: 'settings-nav-dependencies',
        settingsSection: 'dependencies',
      },
      {
        id: 'set-appearance',
        page: 'settings',
        title: 'Appearance',
        description:
          'Switch instantly between System, Light, Dark, and translucent Liquid Glass modes across three complete accents (Intense Indigo, Neutral Slate, Emerald). Text inputs, borders, surfaces, and scrollbars adapt automatically with readable high-contrast fallbacks.',
        target: 'settings-nav-appearance',
        settingsSection: 'appearance',
      },
      {
        id: 'set-tutorials',
        page: 'settings',
        title: 'Tutorials & Help',
        description:
          'Replay the complete application tour, launch or replay any individual page tutorial, inspect completion status, restart all tutorials, or reset the first-launch welcome prompt.',
        target: 'settings-nav-tutorials',
        settingsSection: 'tutorials',
      },
      {
        id: 'set-advanced',
        page: 'settings',
        title: 'Advanced & Logs',
        description:
          'Logging level, custom executable paths for required and optional tools, HTTP/SOCKS proxy, app data directory, cache clearing, and live redacted diagnostic log viewer.',
        target: 'settings-nav-advanced',
        settingsSection: 'advanced',
      },
      {
        id: 'set-about',
        page: 'settings',
        title: 'About & Privacy',
        description:
          'Version info, official website and GitHub repository links, signed app updater status, local-only zero-telemetry privacy summary, MIT Attribution License, and third-party notices.',
        target: 'settings-nav-about',
        settingsSection: 'about',
      },
    ],
  },
];

/**
 * Full application tour ordered strictly TOP-TO-BOTTOM matching the sidebar navigation.
 * History is unified inside Downloads (Active, Completed, All) and is no longer a separate page.
 */
export const FULL_TOUR_STEPS: TutorialStep[] = [
  {
    id: 'tour-music-video',
    page: 'music_video',
    title: 'Music & Video',
    description:
      'Download music and videos from Spotify, YouTube, and YouTube Music. Switch Audio/Video modes, inspect previews, choose formats, and route non-ATV audio tracks safely through Review.',
    target: 'nav-music_video',
  },
  {
    id: 'tour-bulk',
    page: 'bulk',
    title: 'Bulk Import',
    description:
      'Import Telegram exports (ZIP, HTML folder, result.json), CSV/text files, or pasted paragraphs with mixed URLs. Duplicates are detected and every link routes automatically.',
    target: 'nav-bulk',
  },
  {
    id: 'tour-social',
    page: 'social',
    title: 'Social Media (Instagram, Threads, Facebook & X)',
    description:
      'Preview and download public Instagram, Threads, Facebook, and X posts, plus additional compatible public media pages anonymously — login is requested only when genuinely required.',
    target: 'nav-social',
  },
  {
    id: 'tour-universal',
    page: 'universal',
    title: 'Universal Downloader',
    description:
      'Inspect arbitrary URLs and webpages, download files or HLS streams, and optionally convert right after download.',
    target: 'nav-universal',
  },
  {
    id: 'tour-converter',
    page: 'converter',
    title: 'Converter',
    description:
      'Dedicated local file & folder converter — batch-convert images, video, audio, documents, and archives privately with zero cloud uploads.',
    target: 'nav-converter',
  },
  {
    id: 'tour-m3u8',
    page: 'm3u8',
    title: 'M3U8 & Direct',
    description:
      'Inspect direct HTTP downloads and HLS (.m3u8) playlists, select quality variants, and record live unencrypted streams via FFmpeg.',
    target: 'nav-m3u8',
  },
  {
    id: 'tour-downloads',
    page: 'downloads',
    title: 'Unified Downloads, Discovery Counts & Taskbar Progress',
    description:
      'One virtualized activity center for the entire app. Large collections show "Discovering items — N found so far" until enumeration closes. Windows taskbar shows active (green), paused/attention (yellow), or error (red) progress, and footer metrics display real app speed, RAM, and CPU% left of Device Connect.',
    target: 'nav-downloads',
  },
  {
    id: 'tour-failed',
    page: 'failed',
    title: 'Failed & Pending Review',
    description:
      'Diagnose errors from every subsystem and retry with the original engine. Items needing candidate approval or login authorization remain clearly separated from real failures.',
    target: 'nav-failed',
  },
  {
    id: 'tour-library',
    page: 'library',
    title: 'Music Library',
    description:
      'Scan local music folders to inspect codecs and tags, detect duplicates, repair missing metadata and square artwork, and rename files with explicit confirmation.',
    target: 'nav-library',
  },
  {
    id: 'tour-settings',
    page: 'settings',
    title: 'Settings & Tutorials',
    description:
      'Configure audio, video, folders, downloads, metadata, providers, notifications, dependencies, appearance, privacy, and replay any detailed tutorial from Tutorials & Help.',
    target: 'nav-settings',
    settingsSection: 'tutorials',
  },
];

export function getPageTutorial(page: AppPage): PageTutorial | undefined {
  return PAGE_TUTORIALS.find((t) => t.page === page);
}
