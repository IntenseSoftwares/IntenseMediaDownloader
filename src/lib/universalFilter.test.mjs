import assert from 'node:assert/strict';
import test from 'node:test';
import {
  defaultUniversalFilter,
  filterAndSortUniversalResources,
  inspectUniversalMetadata,
  summarizeUniversalResources,
} from './universalFilter.ts';

test('filters, sorts, inspects metadata availability, and summarizes universal resources', () => {
  const resources = [
    {
      url: 'https://example.org/a.mp4',
      label: 'Clip Alpha',
      filename: 'clip_alpha.mp4',
      category: 'video',
      format_hint: 'mp4',
      mime_hint: 'video/mp4',
      source_tag: 'video',
      is_direct_download: true,
      selected: true,
      size_bytes: 5 * 1024 * 1024,
      width: 1920,
      height: 1080,
      duration_seconds: 90,
      published_at: '2026-05-01',
      album_or_folder: 'Set 1',
    },
    {
      url: 'https://example.org/b.jpg',
      label: 'Poster Beta',
      filename: 'poster_beta.jpg',
      category: 'image',
      format_hint: 'jpg',
      mime_hint: 'image/jpeg',
      source_tag: 'pixiv_original',
      is_direct_download: true,
      selected: false,
      size_bytes: null,
      width: 800,
      height: 600,
      duration_seconds: null,
      published_at: '2026-06-01',
      album_or_folder: 'Set 2',
    },
  ];

  const meta = inspectUniversalMetadata(resources);
  assert.equal(meta.hasSize, true);
  assert.equal(meta.hasDate, true);
  assert.equal(meta.hasDuration, true);
  assert.equal(meta.hasDimensions, true);
  assert.deepEqual(meta.extensions, ['jpg', 'mp4']);
  assert.deepEqual(meta.albums, ['Set 1', 'Set 2']);

  const st = defaultUniversalFilter();
  st.excludePattern = 'beta';
  const res = filterAndSortUniversalResources(resources, st);
  assert.equal(res.length, 1);
  assert.equal(res[0].filename, 'clip_alpha.mp4');

  const sortedByDate = filterAndSortUniversalResources(resources, {
    ...defaultUniversalFilter(),
    sortBy: 'date',
    sortDir: 'desc',
  });
  assert.equal(sortedByDate[0].filename, 'poster_beta.jpg');

  const sum = summarizeUniversalResources(resources);
  assert.deepEqual(sum, {
    total: 2,
    selected: 1,
    knownBytes: 5 * 1024 * 1024,
    unknownSizeCount: 1,
  });
});
