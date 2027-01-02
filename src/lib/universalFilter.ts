import type { DiscoveredResource, FileCategory } from './types';

export type UniversalSortField =
  | 'order'
  | 'name'
  | 'size'
  | 'type'
  | 'date'
  | 'duration'
  | 'dimensions';

export interface UniversalFilterState {
  categories: Set<FileCategory>;
  extension: string;
  mime: string;
  keyword: string;
  includePattern: string;
  excludePattern: string;
  minSizeMb: string;
  maxSizeMb: string;
  album: string;
  minWidth: string;
  minDurationSec: string;
  sortBy: UniversalSortField;
  sortDir: 'asc' | 'desc';
}

export function defaultUniversalFilter(): UniversalFilterState {
  return {
    categories: new Set<FileCategory>(),
    extension: '',
    mime: '',
    keyword: '',
    includePattern: '',
    excludePattern: '',
    minSizeMb: '',
    maxSizeMb: '',
    album: '',
    minWidth: '',
    minDurationSec: '',
    sortBy: 'order',
    sortDir: 'asc',
  };
}

export interface UniversalMetadataAvailability {
  categories: { category: FileCategory; count: number }[];
  extensions: string[];
  mimes: string[];
  albums: string[];
  hasSize: boolean;
  hasDate: boolean;
  hasDuration: boolean;
  hasDimensions: boolean;
}

export function inspectUniversalMetadata(resources: DiscoveredResource[]): UniversalMetadataAvailability {
  const catMap = new Map<FileCategory, number>();
  const exts = new Set<string>();
  const mimes = new Set<string>();
  const albums = new Set<string>();
  let hasSize = false;
  let hasDate = false;
  let hasDuration = false;
  let hasDimensions = false;

  for (const r of resources) {
    catMap.set(r.category, (catMap.get(r.category) ?? 0) + 1);
    if (r.format_hint) exts.add(r.format_hint.toLowerCase());
    if (r.mime_hint) mimes.add(r.mime_hint.toLowerCase());
    if (r.album_or_folder) albums.add(r.album_or_folder);
    if (typeof r.size_bytes === 'number' && r.size_bytes > 0) hasSize = true;
    if (r.published_at) hasDate = true;
    if (typeof r.duration_seconds === 'number' && r.duration_seconds > 0) hasDuration = true;
    if (typeof r.width === 'number' && r.width > 0) hasDimensions = true;
  }

  return {
    categories: Array.from(catMap.entries()).map(([category, count]) => ({ category, count })),
    extensions: Array.from(exts).sort(),
    mimes: Array.from(mimes).sort(),
    albums: Array.from(albums).sort(),
    hasSize,
    hasDate,
    hasDuration,
    hasDimensions,
  };
}

export function filterAndSortUniversalResources(
  resources: DiscoveredResource[],
  state: UniversalFilterState,
): DiscoveredResource[] {
  const kw = state.keyword.trim().toLowerCase();
  const inc = state.includePattern.trim().toLowerCase();
  const exc = state.excludePattern.trim().toLowerCase();
  const minBytes = state.minSizeMb.trim() !== '' ? Number(state.minSizeMb) * 1024 * 1024 : null;
  const maxBytes = state.maxSizeMb.trim() !== '' ? Number(state.maxSizeMb) * 1024 * 1024 : null;
  const minW = state.minWidth.trim() !== '' ? Number(state.minWidth) : null;
  const minDur = state.minDurationSec.trim() !== '' ? Number(state.minDurationSec) : null;

  const indexed = resources.map((r, idx) => ({ r, idx }));
  const filtered = indexed.filter(({ r }) => {
    if (state.categories.size > 0 && !state.categories.has(r.category)) return false;
    if (state.extension && (r.format_hint || '').toLowerCase() !== state.extension.toLowerCase()) return false;
    if (state.mime && (r.mime_hint || '').toLowerCase() !== state.mime.toLowerCase()) return false;
    if (state.album && (r.album_or_folder || '') !== state.album) return false;

    const hay = `${r.filename} ${r.label} ${r.url}`.toLowerCase();
    if (kw && !hay.includes(kw)) return false;
    if (inc && !hay.includes(inc)) return false;
    if (exc && hay.includes(exc)) return false;

    if (minBytes !== null && Number.isFinite(minBytes) && (r.size_bytes ?? -1) < minBytes) return false;
    if (maxBytes !== null && Number.isFinite(maxBytes) && r.size_bytes != null && r.size_bytes > maxBytes) return false;
    if (minW !== null && Number.isFinite(minW) && (r.width ?? -1) < minW) return false;
    if (minDur !== null && Number.isFinite(minDur) && (r.duration_seconds ?? -1) < minDur) return false;
    return true;
  });

  const dir = state.sortDir === 'desc' ? -1 : 1;
  filtered.sort((a, b) => {
    switch (state.sortBy) {
      case 'name':
        return a.r.filename.localeCompare(b.r.filename) * dir;
      case 'size':
        return ((a.r.size_bytes ?? -1) - (b.r.size_bytes ?? -1)) * dir;
      case 'type':
        return (a.r.format_hint || '').localeCompare(b.r.format_hint || '') * dir;
      case 'date':
        return (a.r.published_at || '').localeCompare(b.r.published_at || '') * dir;
      case 'duration':
        return ((a.r.duration_seconds ?? -1) - (b.r.duration_seconds ?? -1)) * dir;
      case 'dimensions': {
        const pxA = (a.r.width ?? 0) * (a.r.height ?? 0);
        const pxB = (b.r.width ?? 0) * (b.r.height ?? 0);
        return (pxA - pxB) * dir;
      }
      case 'order':
      default:
        return (a.idx - b.idx) * dir;
    }
  });

  return filtered.map((x) => x.r);
}

export function summarizeUniversalResources(resources: DiscoveredResource[]): {
  total: number;
  selected: number;
  knownBytes: number;
  unknownSizeCount: number;
} {
  let selected = 0;
  let knownBytes = 0;
  let unknownSizeCount = 0;
  for (const r of resources) {
    if (r.selected) selected++;
    if (typeof r.size_bytes === 'number' && r.size_bytes > 0) knownBytes += r.size_bytes;
    else unknownSizeCount++;
  }
  return { total: resources.length, selected, knownBytes, unknownSizeCount };
}
