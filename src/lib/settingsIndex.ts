export interface SettingsSearchEntry {
  id: string;
  section: string;
  sectionLabel: string;
  title: string;
  description: string;
  keywords: string[];
}

export const SETTINGS_SEARCH_INDEX: SettingsSearchEntry[] = [
  { id: 'default-mode', section: 'general', sectionLabel: 'General', title: 'Default Download Mode', description: 'Audio or Video mode on launch', keywords: ['startup', 'mode', 'audio', 'video'] },
  { id: 'output-dir', section: 'general', sectionLabel: 'General', title: 'Default Output Folder', description: 'Root folder for downloads', keywords: ['folder', 'path', 'destination', 'save'] },
  { id: 'tray-active', section: 'general', sectionLabel: 'General', title: 'Minimize to tray while jobs are active', description: 'Keep downloads running in the background when closing the window', keywords: ['tray', 'close', 'background', 'minimize', 'hide', 'x button'] },
  { id: 'tray-always', section: 'general', sectionLabel: 'General', title: 'Always minimize to tray on close', description: 'Hide to system tray even when idle', keywords: ['tray', 'close', 'exit', 'always', 'background'] },
  { id: 'resume-restart', section: 'general', sectionLabel: 'General', title: 'Resume downloads after restart', description: 'Recover interrupted queue jobs automatically', keywords: ['restart', 'resume', 'recovery', 'startup'] },
  { id: 'clipboard-watch', section: 'general', sectionLabel: 'General', title: 'Optional clipboard link monitoring', description: 'Consent-gated detection of copied links', keywords: ['clipboard', 'paste', 'watch', 'privacy'] },
  { id: 'check-deps-startup', section: 'general', sectionLabel: 'General', title: 'Check external tools on startup', description: 'Verify yt-dlp, Deno, FFmpeg, FFprobe at launch', keywords: ['yt-dlp', 'ffmpeg', 'deno', 'tools', 'startup', 'dependencies'] },
  { id: 'audio-format', section: 'audio', sectionLabel: 'Audio', title: 'Output Format', description: 'MP3, M4A, AAC, OPUS, FLAC, WAV', keywords: ['mp3', 'flac', 'opus', 'm4a', 'wav', 'aac', 'codec'] },
  { id: 'audio-bitrate', section: 'audio', sectionLabel: 'Audio', title: 'MP3 / Fixed Bitrate', description: '64 to 320 kbps or custom bitrate', keywords: ['bitrate', 'kbps', 'quality', '320'] },
  { id: 'embed-artwork', section: 'audio', sectionLabel: 'Audio', title: 'Embed Artwork & Metadata', description: 'Embed tags and square album cover art', keywords: ['cover', 'artwork', 'tags', 'id3', 'metadata'] },
  { id: 'video-res', section: 'video', sectionLabel: 'Video', title: 'Video Resolution & Container', description: 'MP4, MKV, WebM up to 4K 2160p', keywords: ['4k', '1080p', 'mp4', 'mkv', 'webm', 'codec', 'h264', 'av1', 'vp9'] },
  { id: 'folder-templates', section: 'folders', sectionLabel: 'Folder Organization', title: 'Folder & Naming Templates', description: 'Playlist, release, and channel folder icons', keywords: ['template', 'naming', 'folder', 'icon', 'conflict', 'overwrite', 'skip'] },
  { id: 'resource-profile', section: 'downloads', sectionLabel: 'Downloads', title: 'Device Resource Profile', description: 'Battery Saver, Balanced, Performance, Maximum Throughput, or Custom per-device limits', keywords: ['profile', 'battery saver', 'balanced', 'performance', 'maximum throughput', 'ram', 'cpu', 'low resource'] },
  { id: 'concurrency', section: 'downloads', sectionLabel: 'Downloads', title: 'Concurrency & Retries', description: 'Max parallel downloads, retries, backoff, timeout', keywords: ['parallel', 'speed', 'threads', 'retry', 'backoff', 'timeout', 'resume', 'duplicates'] },
  { id: 'footer-metrics', section: 'downloads', sectionLabel: 'Downloads', title: 'Footer System Metrics', description: 'Whole-app CPU%, RAM (working set & private bytes), and aggregate app download RX/TX speed', keywords: ['ram', 'cpu', 'memory', 'telemetry', 'footer', 'speed', 'metrics', 'performance', 'network'] },
  { id: 'metadata-enrich', section: 'metadata', sectionLabel: 'Metadata & Artwork', title: 'MusicBrainz, iTunes & CAA', description: 'Metadata enrichment and artwork cache size', keywords: ['musicbrainz', 'itunes', 'artwork', 'cache', 'enrich'] },
  { id: 'youtube-cookies', section: 'youtube', sectionLabel: 'YouTube & Cookies', title: 'YouTube Music & Cookie Profiles', description: 'Prefer YTM audio, channel tabs, exact original URL retry, DPAPI cookie rename/enable/order/fallback', keywords: ['youtube', 'ytm', 'cookies', 'releases', 'playlists', 'exact', 'original', 'rename', 'enable', 'priority', 'order', 'fallback'] },
  { id: 'spotify-settings', section: 'spotify', sectionLabel: 'Spotify', title: 'Spotify Matching Thresholds', description: 'Public fetch and match auto-approve / review thresholds', keywords: ['spotify', 'match', 'threshold', 'review'] },
  { id: 'social-x', section: 'social', sectionLabel: 'Social Media', title: 'X, Instagram, Threads, Facebook & Media Pages', description: 'X account modes, browser sign-in, cookie profile fallback, max items, concurrency, cooldown, and folder templates', keywords: ['x', 'twitter', 'instagram', 'threads', 'facebook', 'gallery', 'media page', 'media tab', 'reposts', 'session', 'rate limit', 'cooldown', 'batch', 'cookie', 'fallback', 'rename', 'priority'] },
  { id: 'device-connect', section: 'device_connect', sectionLabel: 'Device Connect', title: 'Device Connect (LAN)', description: 'Encrypted Wi-Fi pairing and queue transfers with Android', keywords: ['lan', 'wifi', 'phone', 'android', 'pin', 'pair', 'transfer'] },
  { id: 'notifications-progress', section: 'notifications', sectionLabel: 'Notifications & Sounds', title: 'Progress Notifications & Quiet Hours', description: 'Ongoing progress updates, update interval, quiet hours, completion summary, sounds', keywords: ['toast', 'notification', 'spam', 'quiet hours', 'dnd', 'sound', 'chime', 'volume', 'interval'] },
  { id: 'dependencies-channel', section: 'dependencies', sectionLabel: 'Updates & Dependencies', title: 'yt-dlp Channel & Tool Updates', description: 'Stable/Nightly channel, auto-check frequency, one-click installs, app updater', keywords: ['yt-dlp', 'nightly', 'stable', 'ffmpeg', 'ffprobe', 'deno', 'update', 'outdated', '90 days', 'dependencies', 'microsoft store'] },
  { id: 'appearance-theme', section: 'appearance', sectionLabel: 'Appearance', title: 'Theme & Accent', description: 'System, Light, Dark, Liquid Glass, Intense Indigo, Slate, Emerald', keywords: ['theme', 'dark', 'light', 'liquid glass', 'accent', 'color'] },
  { id: 'a11y-high-contrast', section: 'appearance', sectionLabel: 'Appearance', title: 'High Contrast, Reduced Motion & Scale', description: 'WCAG AA contrast mode, Windows forced-colors support, reduced motion, UI text scale', keywords: ['accessibility', 'a11y', 'high contrast', 'contrast', 'reduced motion', 'text scale', 'zoom', 'narrator', 'keyboard'] },
  { id: 'tutorials-help', section: 'tutorials', sectionLabel: 'Tutorials & Help', title: 'Tutorials & First-Launch Setup', description: 'Replay tour, page tutorials, or dependency setup wizard', keywords: ['tutorial', 'help', 'onboarding', 'guide', 'wizard', 'tour'] },
  { id: 'advanced-logs', section: 'advanced', sectionLabel: 'Advanced & Logs', title: 'Custom Tool Paths, Proxy & Logs', description: 'FFmpeg/yt-dlp/Deno overrides, proxy URL, log level, cache size, thumbnail cache', keywords: ['proxy', 'logs', 'cache', 'custom path', 'thumbnail', 'refresh', 'advanced'] },
  { id: 'about-privacy', section: 'about', sectionLabel: 'About & Privacy', title: 'Version, Privacy & Distribution', description: 'App version 7.1.0, edition channel, privacy policy, licenses', keywords: ['about', 'version', '7.1.0', 'license', 'privacy', 'store', 'github'] },
];

export function searchSettings(query: string): SettingsSearchEntry[] {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  const terms = q.split(/\s+/).filter(Boolean);
  return SETTINGS_SEARCH_INDEX.filter((entry) => {
    const hay = `${entry.sectionLabel} ${entry.title} ${entry.description} ${entry.keywords.join(' ')}`.toLowerCase();
    return terms.every((t) => hay.includes(t));
  });
}
