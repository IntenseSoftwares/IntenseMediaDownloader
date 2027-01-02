import assert from 'node:assert/strict';
import test from 'node:test';
import { areSettingsEqual, isLosslessImageFormat, supportsLossyImageQuality } from './settingsDirty.ts';

test('ignores object identity and property key ordering for dirty state', () => {
  const a = { theme: 'dark', quality: 100, nested: { b: 2, a: 1 }, list: ['x', 'y'] };
  const b = { list: ['x', 'y'], nested: { a: 1, b: 2 }, quality: 100, theme: 'dark' };
  assert.equal(areSettingsEqual(a, b), true);
  assert.equal(areSettingsEqual({ ...a, quality: 99 }, b), false);
  assert.equal(areSettingsEqual({ ...a, extra: undefined }, b), true);
  assert.equal(areSettingsEqual({ ...a, opt: null }, { ...b }), false);
});

test('distinguishes lossless and lossy image formats honestly', () => {
  assert.equal(isLosslessImageFormat('png'), true);
  assert.equal(isLosslessImageFormat('BMP'), true);
  assert.equal(supportsLossyImageQuality('jpg'), true);
  assert.equal(supportsLossyImageQuality('webp'), true);
  assert.equal(supportsLossyImageQuality('png'), false);
});
