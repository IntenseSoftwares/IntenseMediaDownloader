import assert from 'node:assert/strict';
import test from 'node:test';
import {
  availableSocialCategories,
  classifySocialAssetCategory,
  computeGroupCounts,
  filterSocialAssets,
  flattenDownloadableSocialAssets,
  selectionTriState,
} from './socialFilter.ts';

test('classifies social media categories by MIME/metadata and hides poster-only thumbnails', () => {
  assert.equal(
    classifySocialAssetCategory({ media_type: 'image', original_format: 'jpg', content_type_header: 'image/gif' }),
    'gif',
  );
  assert.equal(
    classifySocialAssetCategory({ media_type: 'video', media_kind: 'gif', original_format: 'mp4' }),
    'gif',
  );
  assert.equal(
    classifySocialAssetCategory({ media_type: 'image', original_format: 'bin', content_type_header: 'audio/mpeg' }),
    'audio',
  );
  assert.equal(
    classifySocialAssetCategory({ media_type: 'image', original_format: 'pdf', content_type_header: 'application/pdf' }),
    'document',
  );

  const previews = [
    {
      platform: 'x',
      post_id: 'p1',
      assets: [
        { asset_id: 'a1', media_type: 'image', original_format: 'jpg', downloadable: true, is_poster_only: false },
        { asset_id: 'poster', media_type: 'image', original_format: 'jpg', downloadable: true, is_poster_only: true },
        { asset_id: 'a2', media_type: 'video', original_format: 'mp4', downloadable: true, is_poster_only: false },
      ],
    },
    {
      platform: 'instagram',
      post_id: 'p2',
      assets: [
        { asset_id: 'a3', media_type: 'video', media_kind: 'gif', original_format: 'mp4', downloadable: true, is_poster_only: false },
      ],
    },
  ];
  const flat = flattenDownloadableSocialAssets(previews);
  assert.equal(flat.length, 3);
  const cats = availableSocialCategories(flat);
  assert.deepEqual(cats.map((c) => [c.category, c.count]), [
    ['image', 1],
    ['video', 1],
    ['gif', 1],
  ]);

  // Empty categories omitted
  assert.equal(cats.some((c) => c.category === 'audio'), false);

  // Multi-select filter
  const onlyImgGif = filterSocialAssets(flat, new Set(['image', 'gif']));
  assert.equal(onlyImgGif.length, 2);

  // Tri-state selection
  const selected = new Set(['x:p1:a1']);
  assert.equal(selectionTriState(['x:p1:a1', 'x:p1:a2'], (k) => selected.has(k)), 'indeterminate');
  assert.equal(selectionTriState(['x:p1:a1'], (k) => selected.has(k)), 'checked');
  assert.equal(selectionTriState(['x:p1:a2'], (k) => selected.has(k)), 'unchecked');

  // Group counts
  assert.deepEqual(computeGroupCounts(previews[0], new Set(['image']), (k) => selected.has(k)), {
    total: 2,
    visible: 1,
    selected: 1,
  });
});
