import type { SocialMediaAsset, SocialPostPreview } from './types';

export type SocialMediaCategory = 'image' | 'video' | 'gif' | 'audio' | 'document' | 'other';

export interface SocialCategoryOption {
  category: SocialMediaCategory;
  label: string;
  count: number;
}

export interface FlattenedSocialAsset {
  post: SocialPostPreview;
  asset: SocialMediaAsset;
  key: string;
  category: SocialMediaCategory;
}

const CATEGORY_LABELS: Record<SocialMediaCategory, string> = {
  image: 'Images',
  video: 'Videos',
  gif: 'Animated GIFs',
  audio: 'Audio',
  document: 'Documents',
  other: 'Other',
};

const CATEGORY_ORDER: SocialMediaCategory[] = ['image', 'video', 'gif', 'audio', 'document', 'other'];

export function classifySocialAssetCategory(asset: SocialMediaAsset): SocialMediaCategory {
  const kind = (asset.media_kind || '').trim().toLowerCase();
  const mime = (asset.content_type_header || '').trim().toLowerCase();
  const fmt = (asset.original_format || '').trim().toLowerCase();
  const mtype = (asset.media_type || '').trim().toLowerCase();

  if (kind === 'gif' || mime === 'image/gif' || fmt === 'gif') return 'gif';
  if (kind === 'audio' || mime.startsWith('audio/') || ['mp3', 'm4a', 'aac', 'opus', 'ogg', 'flac', 'wav'].includes(fmt)) {
    return 'audio';
  }
  if (
    kind === 'document' ||
    mime.startsWith('application/pdf') ||
    mime.startsWith('text/') ||
    ['pdf', 'doc', 'docx', 'txt', 'md', 'csv', 'zip'].includes(fmt)
  ) {
    return 'document';
  }
  if (kind === 'video' || mime.startsWith('video/') || mtype === 'video' || ['mp4', 'webm', 'mov', 'mkv', 'm4v'].includes(fmt)) {
    return 'video';
  }
  if (kind === 'image' || mime.startsWith('image/') || mtype === 'image' || ['jpg', 'jpeg', 'png', 'webp', 'avif', 'bmp', 'tiff'].includes(fmt)) {
    return 'image';
  }
  return 'other';
}

export function flattenDownloadableSocialAssets(previews: SocialPostPreview[]): FlattenedSocialAsset[] {
  const out: FlattenedSocialAsset[] = [];
  for (const post of previews) {
    for (const asset of post.assets) {
      if (!asset.downloadable || asset.is_poster_only) continue;
      out.push({
        post,
        asset,
        key: `${post.platform}:${post.post_id}:${asset.asset_id}`,
        category: classifySocialAssetCategory(asset),
      });
    }
  }
  return out;
}

export function availableSocialCategories(items: FlattenedSocialAsset[]): SocialCategoryOption[] {
  const counts = new Map<SocialMediaCategory, number>();
  for (const item of items) {
    counts.set(item.category, (counts.get(item.category) ?? 0) + 1);
  }
  return CATEGORY_ORDER
    .filter((cat) => (counts.get(cat) ?? 0) > 0)
    .map((cat) => ({
      category: cat,
      label: CATEGORY_LABELS[cat],
      count: counts.get(cat) ?? 0,
    }));
}

export function filterSocialAssets(
  items: FlattenedSocialAsset[],
  activeFilters: Set<SocialMediaCategory>,
): FlattenedSocialAsset[] {
  if (activeFilters.size === 0) return items;
  return items.filter((it) => activeFilters.has(it.category));
}

export function selectionTriState(
  visibleKeys: string[],
  isSelected: (key: string) => boolean,
): 'checked' | 'unchecked' | 'indeterminate' {
  if (visibleKeys.length === 0) return 'unchecked';
  let sel = 0;
  for (const k of visibleKeys) {
    if (isSelected(k)) sel++;
  }
  if (sel === 0) return 'unchecked';
  if (sel === visibleKeys.length) return 'checked';
  return 'indeterminate';
}

export function computeGroupCounts(
  post: SocialPostPreview,
  activeFilters: Set<SocialMediaCategory>,
  isSelected: (key: string) => boolean,
): { total: number; visible: number; selected: number } {
  let total = 0;
  let visible = 0;
  let selected = 0;
  for (const a of post.assets) {
    if (!a.downloadable || a.is_poster_only) continue;
    total++;
    const cat = classifySocialAssetCategory(a);
    const key = `${post.platform}:${post.post_id}:${a.asset_id}`;
    if (activeFilters.size === 0 || activeFilters.has(cat)) {
      visible++;
    }
    if (isSelected(key)) {
      selected++;
    }
  }
  return { total, visible, selected };
}
