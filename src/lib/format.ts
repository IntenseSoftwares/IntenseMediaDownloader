import type { DependencyReport, TrackJob } from './types';

export function formatDuration(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return '--:--';
  const total = Math.round(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return '—';
  const units = ['B', 'KB', 'MB', 'GB'];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val.toFixed(val >= 100 || idx === 0 ? 0 : 1)} ${units[idx]}`;
}

export function jobOverallStatus(job: TrackJob): string {
  if (job.stages.downloading === 'skipped' && job.output_path) return 'skipped';
  if (job.is_complete && job.stages.verification === 'done') return 'completed';
  if (job.stages.downloading === 'paused') return 'paused';
  if (job.stages.downloading === 'cancelled') return 'cancelled';
  const vals = [
    job.stages.metadata,
    job.stages.matching,
    job.stages.downloading,
    job.stages.conversion,
    job.stages.tagging,
    job.stages.verification,
  ];
  if (vals.includes('failed')) return 'failed';
  if (job.stages.matching === 'needs_review') return 'needs_review';
  if (job.stages.matching === 'needs_authorization') return 'needs_authorization';
  if ([...vals, job.stages.artwork].includes('running')) return 'running';
  if (job.stages.downloading === 'ready') return 'ready';
  return 'pending';
}

export function providerLabel(provider: string): string {
  switch (provider) {
    case 'spotify': return 'Spotify';
    case 'youtube_music': return 'YouTube Music';
    case 'youtube': return 'YouTube';
    case 'soundcloud': return 'SoundCloud';
    case 'bandcamp': return 'Bandcamp';
    case 'internet_archive': return 'Internet Archive';
    case 'jamendo': return 'Jamendo';
    case 'instagram': return 'Instagram';
    case 'threads': return 'Threads';
    case 'facebook': return 'Facebook';
    case 'x': return 'X';
    case 'generic_web': return 'Public Media Page';
    case 'hls':
    case 'm3u8': return 'HLS / M3U8';
    case 'direct': return 'Direct HTTP';
    case 'local': return 'Local File';
    case 'universal': return 'Universal';
    case 'local_file':
    case 'legacy_spotdl':
    case 'local_csv':
    case 'local_m3u':
      return 'Local Import';
    case 'search': return 'Search';
    default: return provider || 'Unknown';
  }
}

export function categoryLabel(category: string): string {
  switch (category) {
    case 'music':
    case 'audio': return 'Music';
    case 'video': return 'Video';
    case 'image': return 'Image';
    case 'document': return 'Document';
    case 'archive': return 'Archive';
    default: return 'Other';
  }
}

export function operationLabel(operation: string): string {
  switch (operation) {
    case 'convert': return 'Convert';
    case 'download_convert': return 'Download + Convert';
    default: return 'Download';
  }
}

export function sourceLabel(source: string): string {
  switch (source) {
    case 'music_video': return 'Music & Video';
    case 'social': return 'Social Media';
    case 'universal': return 'Universal Downloader';
    case 'direct': return 'Direct HTTP';
    case 'm3u8': return 'M3U8 / HLS';
    case 'conversion': return 'Local Conversion';
    default: return statusLabel(source);
  }
}

export function normalizePageId(raw: string | null | undefined): string {
  if (!raw) return 'music_video';
  if (raw === 'dashboard') return 'music_video';
  if (raw === 'history') return 'downloads';
  return raw;
}

export function statusLabel(status: string): string {
  return status.replace(/_/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase());
}

export function resourceTypeLabel(rt: string): string {
  switch (rt) {
    case 'channel_releases': return 'Channel Releases';
    case 'channel_playlists': return 'Channel Playlists';
    case 'channel_videos': return 'Channel Videos';
    case 'channel_shorts': return 'Channel Shorts';
    case 'channel_streams': return 'Channel Streams';
    case 'direct_url': return 'Direct Media URL';
    case 'local_file': return 'Local Playlist';
    default: return statusLabel(rt);
  }
}

export function formatTimeShort(iso: string): string {
  try {
    const d = new Date(iso);
    return d.toLocaleString(undefined, {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    });
  } catch {
    return iso;
  }
}

/**
 * Returns true only when `candidate` is a valid stable X.Y.Z SemVer strictly greater than `current`.
 * Rejects prereleases, equal versions, older versions, and invalid tags like "latest".
 */
export function isNewerStableSemver(
  candidate: string | null | undefined,
  current: string | null | undefined,
): boolean {
  if (!candidate || !current) return false;
  const parse = (raw: string): [number, number, number] | null => {
    const clean = raw.trim().replace(/^[vV]/, '');
    if (!/^\d+\.\d+\.\d+$/.test(clean)) return null;
    const [a, b, c] = clean.split('.').map(Number);
    if (![a, b, c].every(Number.isFinite)) return null;
    return [a, b, c];
  };
  const cand = parse(candidate);
  const cur = parse(current);
  if (!cand || !cur) return false;
  for (let i = 0; i < 3; i++) {
    if (cand[i] !== cur[i]) return cand[i] > cur[i];
  }
  return false;
}

/**
 * Derives the concise sidebar dependency label directly from the same authoritative
 * `DependencyReport` rendered in Settings so the two surfaces never disagree.
 */
export function formatDepSidebarLabel(report: DependencyReport | null): string {
  if (!report) return 'Checking tools…';
  const broken = report.dependencies.filter((d) => !d.working);
  if (broken.length === 1) {
    return `${broken[0].name} ${broken[0].installed ? 'broken' : 'missing'}`;
  }
  if (broken.length > 1) {
    const allMissing = broken.every((d) => !d.installed);
    const allBroken = broken.every((d) => d.installed);
    const suffix = allMissing ? 'missing' : allBroken ? 'broken' : 'missing/broken';
    return `${broken.length} tools ${suffix}`;
  }

  const outdated = report.dependencies.filter((d) => d.working && d.outdated);
  if (outdated.length === 1) return `${outdated[0].name} outdated`;
  if (outdated.length > 1) return `${outdated.length} tools outdated`;

  const updates = report.dependencies.filter((d) => d.working && d.update_available);
  if (updates.length === 1) {
    const d = updates[0];
    if (d.version && d.latest_version) return `${d.name}: ${d.version} → ${d.latest_version}`;
    return `${d.name} update available`;
  }
  if (updates.length > 1) return `${updates.length} tool updates`;

  if (report.offline) return 'Update check failed';
  return report.summary.toLowerCase().includes('up to date') ? 'Tools up to date' : 'Tools ready';
}
