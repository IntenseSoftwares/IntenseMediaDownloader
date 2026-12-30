import type { AppPage } from './types';

export interface TutorialStep {
  id: string;
  page: AppPage;
  title: string;
  description: string;
  target?: string; // matches `data-tour="<value>"`
  settingsSection?: string;
}

export interface PageTutorial {
  page: AppPage;
  label: string;
  shortDesc: string;
  steps: TutorialStep[];
}

export const PAGE_TUTORIALS: PageTutorial[] = [
  {
    page: 'music_video',
    label: 'Music & Video',
    shortDesc: 'Spotify tracks, albums, playlists and YouTube/YouTube Music downloads',
    steps: [
      {
        id: 'mv-mode',
        page: 'music_video',
        title: 'Choose Audio or Video mode',
        description:
          'Switch between Audio mode (Spotify & YouTube Music Art Tracks) and Video mode (regular YouTube with resolution picker).',
        target: 'mv-mode-toggle',
      },
      {
        id: 'mv-input',
        page: 'music_video',
        title: 'Paste links or import playlists',
        description:
          'Paste one or more Spotify tracks, albums, playlists, YouTube videos, playlists, or channel URLs — or import local CSV/M3U files.',
        target: 'mv-link-input',
      },
      {
        id: 'mv-options',
        page: 'music_video',
        title: 'Select output folder and format',
        description:
          'Pick your destination directory, audio format & bitrate, or video resolution & container before downloading.',
        target: 'mv-output-settings',
      },
      {
        id: 'mv-preview',
        page: 'music_video',
        title: 'Preview metadata first',
        description:
          'Click Preview to inspect track lists, channel tabs, artwork, and available yt-dlp formats before adding to the queue.',
        target: 'mv-preview-btn',
      },
      {
        id: 'mv-queue',
        page: 'music_video',
        title: 'Add to unified Downloads queue',
        description:
          'Queue selected items or paste links directly. Track progress for everything inside Downloads.',
        target: 'mv-queue-btn',
      },
    ],
  },
  {
    page: 'bulk',
    label: 'Bulk Import',
    shortDesc: 'Telegram exports, pasted paragraphs, and multi-provider link lists',
    steps: [
      {
        id: 'bulk-tabs',
        page: 'bulk',
        title: 'Import files or paste text',
        description:
          'Drop a Telegram Desktop export (ZIP, HTML folder, or result.json), select TXT/MD/CSV files, or paste paragraphs containing mixed URLs.',
        target: 'bulk-source-tabs',
      },
      {
        id: 'bulk-input',
        page: 'bulk',
        title: 'Local-only universal extraction',
        description:
          'Every HTTP/HTTPS link is extracted safely on your device (scripts never execute) and routed to Music & Video, Social Media, HLS, or Universal Downloader.',
        target: 'bulk-drop-or-text',
      },
      {
        id: 'bulk-dups',
        page: 'bulk',
        title: 'Duplicate detection & review',
        description:
          'Duplicate links are flagged automatically. Review previews, choose duplicate handling, and select the exact entries you want.',
        target: 'bulk-mode-toggle',
      },
      {
        id: 'bulk-history',
        page: 'bulk',
        title: 'Batch import history',
        description:
          'Open past import batches anytime to check completion, failures, and items requiring review without duplicating active downloads.',
        target: 'bulk-history-tab',
      },
    ],
  },
  {
    page: 'social',
    label: 'Social Media',
    shortDesc: 'Public Instagram, Threads, and Facebook posts, reels, and carousels',
    steps: [
      {
        id: 'social-providers',
        page: 'social',
        title: 'Public Instagram, Threads & Facebook',
        description:
          'Paste public Reels, videos, photos, or carousel links. Public content is always fetched anonymously — no Meta login or API keys required.',
        target: 'social-input',
      },
      {
        id: 'social-resolve',
        page: 'social',
        title: 'Preview before downloading',
        description:
          'Resolve metadata to inspect each photo or video inside a post or carousel before choosing what to save.',
        target: 'social-resolve-btn',
      },
      {
        id: 'social-options',
        page: 'social',
        title: 'Individual media, conversion & batches',
        description:
          'Download items individually, convert image/video formats, or package carousels as ZIP, PDF, contact sheet, GIF, or combined video.',
        target: 'social-batch-bar',
      },
      {
        id: 'social-auth',
        page: 'social',
        title: 'Optional authentication only when needed',
        description:
          'Only private or follower-only posts ask for an optional DPAPI-encrypted session cookie configured in Settings → Social Media.',
        target: 'social-auth-link',
      },
    ],
  },
  {
    page: 'downloads',
    label: 'Downloads',
    shortDesc: 'Single unified download manager for every category and provider',
    steps: [
      {
        id: 'dl-overview',
        page: 'downloads',
        title: 'One queue for the entire app',
        description:
          'Every Spotify, YouTube, Instagram, Threads, Facebook, Direct HTTP, HLS/M3U8, Universal, and Local Conversion job appears right here automatically.',
        target: 'downloads-header',
      },
      {
        id: 'dl-filters',
        page: 'downloads',
        title: 'Filter by category, provider & status',
        description:
          'Narrow the table by Music, Video, Images, Documents, Archives, provider, operation (Download / Convert), status, or date.',
        target: 'downloads-filters',
      },
      {
        id: 'dl-controls',
        page: 'downloads',
        title: 'Global pause & cancel controls',
        description:
          'Pause or cancel all active jobs at once, or manage individual entries with Pause, Resume, Cancel, Retry, Open File, and Details.',
        target: 'downloads-global-actions',
      },
      {
        id: 'dl-cleanup',
        page: 'downloads',
        title: 'Safe bulk removal',
        description:
          'Removing entries or clearing completed/pending records only removes queue entries. Deleting files on disk is always a separate confirmed action.',
        target: 'downloads-clear-actions',
      },
    ],
  },
  {
    page: 'universal',
    label: 'Universal Downloader',
    shortDesc: 'Direct URLs, webpage inspection, download-and-convert, and local converter',
    steps: [
      {
        id: 'uni-tabs',
        page: 'universal',
        title: 'Download URLs or convert local files',
        description:
          'Switch between Download & Convert for web links and Local Convert for files or folders already on your computer.',
        target: 'uni-tabs',
      },
      {
        id: 'uni-input',
        page: 'universal',
        title: 'Inspect URLs or webpages',
        description:
          'Paste a direct file URL or webpage URL to detect its real format and discover downloadable images, audio, videos, documents, or archives.',
        target: 'uni-main-panel',
      },
      {
        id: 'uni-conv',
        page: 'universal',
        title: 'Capability-verified conversion',
        description:
          'Only valid conversions supported by built-in engines or installed optional tools (FFmpeg, LibreOffice, Pandoc, 7-Zip, libvips) are offered.',
        target: 'uni-header',
      },
      {
        id: 'uni-unified',
        page: 'universal',
        title: 'Tracked in unified Downloads',
        description:
          'Download, download-and-convert, and local conversion jobs all stream live progress to Downloads, History, and Failed.',
        target: 'uni-downloads-link',
      },
    ],
  },
  {
    page: 'm3u8',
    label: 'M3U8 & Direct',
    shortDesc: 'Direct HTTP files and HLS (.m3u8) playlists with variant selection',
    steps: [
      {
        id: 'm3u8-input',
        page: 'm3u8',
        title: 'Direct links & HLS playlists',
        description:
          'Paste an HTTP/HTTPS file link or an .m3u8 URL, or open a local .m3u8 playlist file from disk.',
        target: 'm3u8-input',
      },
      {
        id: 'm3u8-inspect',
        page: 'm3u8',
        title: 'Inspect format & stream qualities',
        description:
          'Click Inspect to detect file size, Range resume support, HLS quality variants, or live stream / DRM status.',
        target: 'm3u8-inspect-btn',
      },
      {
        id: 'm3u8-queue',
        page: 'm3u8',
        title: 'Monitor in Downloads',
        description:
          'Enqueued direct and HLS downloads appear in both this quick view and the unified Downloads manager.',
        target: 'm3u8-header',
      },
    ],
  },
  {
    page: 'library',
    label: 'Music Library',
    shortDesc: 'Scan folders, inspect metadata, artwork, duplicates, and rename files',
    steps: [
      {
        id: 'lib-scan',
        page: 'library',
        title: 'Scan your music folder',
        description:
          'Scan the default output directory or pick any local folder to read embedded tags, codecs, bitrates, and album artwork.',
        target: 'lib-actions',
      },
      {
        id: 'lib-filters',
        page: 'library',
        title: 'Filter & find metadata issues',
        description:
          'Search tracks, filter by audio format, or show only entries missing tags or artwork.',
        target: 'lib-filters',
      },
      {
        id: 'lib-dups',
        page: 'library',
        title: 'Detect duplicates & edit safely',
        description:
          'Run duplicate detection, repair metadata via MusicBrainz/iTunes/CAA, or edit tags and rename files with explicit confirmation.',
        target: 'lib-dups-btn',
      },
    ],
  },
  {
    page: 'history',
    label: 'History',
    shortDesc: 'Unified completed, skipped, failed, and cancelled history across all providers',
    steps: [
      {
        id: 'hist-tabs',
        page: 'history',
        title: 'All records or grouped batches',
        description:
          'Browse every completed download and conversion in one All Records view, or switch to Sessions & Batches for grouped collections.',
        target: 'history-tabs',
      },
      {
        id: 'hist-filters',
        page: 'history',
        title: 'Search & filter across everything',
        description:
          'Filter by provider, category, operation (Download / Convert), status, or completion date.',
        target: 'history-filters',
      },
      {
        id: 'hist-safe',
        page: 'history',
        title: 'Safe history deletion',
        description:
          'Removing history records never deletes media files on disk. Deleting a file is a separate confirmed action inside Details.',
        target: 'history-clear-btn',
      },
    ],
  },
  {
    page: 'failed',
    label: 'Failed',
    shortDesc: 'Cross-provider failure diagnostics, retry, review, and bulk cleanup',
    steps: [
      {
        id: 'fail-overview',
        page: 'failed',
        title: 'Failures & review separated clearly',
        description:
          'Actual errors are separated from items awaiting candidate review or login authorization, across Music & Video, Social, Universal, Direct, HLS, and Conversions.',
        target: 'failed-filters',
      },
      {
        id: 'fail-retry',
        page: 'failed',
        title: 'Retry using the original engine',
        description:
          'Retrying a job always routes back to its original subsystem and preserves URL, format, destination, and conversion settings.',
        target: 'failed-actions',
      },
      {
        id: 'fail-diag',
        page: 'failed',
        title: 'Inspect diagnostics & clean up',
        description:
          'Expand any entry for stage, error kind, and actual error details, or clear resolved failure records without deleting files.',
        target: 'failed-header',
      },
    ],
  },
  {
    page: 'settings',
    label: 'Settings',
    shortDesc: 'Audio, video, downloads, appearance, dependencies, privacy, and tutorials',
    steps: [
      {
        id: 'set-nav',
        page: 'settings',
        title: 'All preferences organized by section',
        description:
          'Configure General, Audio, Video, Folders, Downloads, Metadata, YouTube & Cookies, Spotify, Social Media, Notifications, Dependencies, Appearance, and Privacy.',
        target: 'settings-nav',
      },
      {
        id: 'set-deps',
        page: 'settings',
        title: 'Dependencies & app updates',
        description:
          'Check and update yt-dlp, Deno, FFmpeg/FFprobe, inspect optional engines (LibreOffice, Pandoc, 7-Zip, libvips), and install signed app updates.',
        target: 'settings-nav-deps',
      },
      {
        id: 'set-tutorials',
        page: 'settings',
        title: 'Tutorials & Help anytime',
        description:
          'Replay the full application tour, launch any page tutorial, or reset tutorial progress right here whenever needed.',
        target: 'settings-nav-tutorials',
        settingsSection: 'tutorials',
      },
    ],
  },
];

export const FULL_TOUR_STEPS: TutorialStep[] = [
  {
    id: 'tour-music-video',
    page: 'music_video',
    title: 'Music & Video',
    description:
      'Download music and videos from Spotify, YouTube, and YouTube Music. Switch between Audio and Video modes, preview metadata, and queue items.',
    target: 'nav-music_video',
  },
  {
    id: 'tour-bulk',
    page: 'bulk',
    title: 'Bulk Import',
    description:
      'Import Telegram exports (ZIP, HTML, JSON), CSV/text files, or paste paragraphs containing mixed URLs from any supported provider.',
    target: 'nav-bulk',
  },
  {
    id: 'tour-social',
    page: 'social',
    title: 'Social Media',
    description:
      'Preview and download public Instagram, Threads, and Facebook posts, Reels, and carousels anonymously — no login required for public content.',
    target: 'nav-social',
  },
  {
    id: 'tour-downloads',
    page: 'downloads',
    title: 'Unified Downloads',
    description:
      'Your single queue for the entire application: Music & Video, Social Media, Universal, Direct HTTP, HLS/M3U8, and local conversions all live here.',
    target: 'nav-downloads',
  },
  {
    id: 'tour-universal',
    page: 'universal',
    title: 'Universal Downloader',
    description:
      'Inspect arbitrary URLs and webpages, download and convert files in one step, or batch-convert local images, media, documents, and archives.',
    target: 'nav-universal',
  },
  {
    id: 'tour-m3u8',
    page: 'm3u8',
    title: 'M3U8 & Direct',
    description:
      'Inspect direct HTTP downloads and HLS (.m3u8) playlists, pick stream quality variants, and record live unencrypted streams.',
    target: 'nav-m3u8',
  },
  {
    id: 'tour-library',
    page: 'library',
    title: 'Music Library',
    description:
      'Scan local music folders to inspect codecs and tags, detect duplicates, repair missing metadata and artwork, and rename files safely.',
    target: 'nav-library',
  },
  {
    id: 'tour-history',
    page: 'history',
    title: 'Unified History',
    description:
      'Review completed, skipped, failed, and cancelled items across every provider. Deleting history records never deletes files on disk.',
    target: 'nav-history',
  },
  {
    id: 'tour-failed',
    page: 'failed',
    title: 'Unified Failed & Review',
    description:
      'Diagnose errors from every subsystem and retry using the original provider engine. Review-required and login-required items stay clearly separated.',
    target: 'nav-failed',
  },
  {
    id: 'tour-settings',
    page: 'settings',
    title: 'Settings & Tutorials',
    description:
      'Customize formats, folders, appearance, notifications, privacy, dependencies, and replay any guided tutorial here in Tutorials & Help.',
    target: 'nav-settings',
    settingsSection: 'tutorials',
  },
];

export function getPageTutorial(page: AppPage): PageTutorial | undefined {
  return PAGE_TUTORIALS.find((t) => t.page === page);
}
