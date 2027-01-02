/**
 * Deterministic deep comparison helpers for Settings dirty-state tracking.
 * Prevents false dirty state caused by object recreation or property order differences.
 */

export function canonicalizeForCompare(value: unknown): unknown {
  if (value === undefined || value === null) return null;
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) return String(value);
    return Object.is(value, -0) ? 0 : value;
  }
  if (typeof value === 'string' || typeof value === 'boolean') return value;
  if (Array.isArray(value)) {
    return value.map((item) => canonicalizeForCompare(item));
  }
  if (typeof value === 'object') {
    const obj = value as Record<string, unknown>;
    const sorted: Record<string, unknown> = {};
    for (const key of Object.keys(obj).sort()) {
      const v = obj[key];
      if (v === undefined) continue;
      sorted[key] = canonicalizeForCompare(v);
    }
    return sorted;
  }
  return String(value);
}

export function serializeNormalizedSettings(settings: unknown): string {
  return JSON.stringify(canonicalizeForCompare(settings));
}

export function areSettingsEqual(draft: unknown, persisted: unknown): boolean {
  return serializeNormalizedSettings(draft) === serializeNormalizedSettings(persisted);
}

export function isLosslessImageFormat(format: string | null | undefined): boolean {
  const f = (format || '').trim().toLowerCase();
  return ['png', 'bmp', 'tiff', 'tif', 'gif', 'ico'].includes(f);
}

export function supportsLossyImageQuality(format: string | null | undefined): boolean {
  const f = (format || '').trim().toLowerCase();
  return ['jpg', 'jpeg', 'webp', 'avif', 'heic', 'jxl'].includes(f);
}
