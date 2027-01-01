import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(__dirname, 'cookieProfile.ts'), 'utf8');
const moduleMod = await import('node:module');
const code = moduleMod.stripTypeScriptTypes(src.replace(/export /g, '')).replace(/import .*;\r?\n/g, '');
const ctx = vm.createContext({});
vm.runInContext(
  `${code}\nthis.__exports = { applyYouTubeCookieProfileSelection, applySocialCookieProfileSelection, clearRemovedCookieProfile, isSocialCookieProfile, isXCookieProfile };`,
  ctx,
);
const {
  applyYouTubeCookieProfileSelection,
  applySocialCookieProfileSelection,
  clearRemovedCookieProfile,
  isSocialCookieProfile,
  isXCookieProfile,
} = ctx.__exports;

test('social cookie import never modifies active YouTube cookie profile', () => {
  const initial = {
    active_cookie_profile_id: 'ck_youtube_1',
    active_social_cookie_profile_id: null,
    social_auth_enabled: false,
  };
  const next = applySocialCookieProfileSelection(initial, 'ck_social_ig_2');
  assert.equal(next.active_social_cookie_profile_id, 'ck_social_ig_2');
  assert.equal(next.active_cookie_profile_id, 'ck_youtube_1');
  assert.equal(initial.active_social_cookie_profile_id, null);
});

test('youtube cookie import never modifies active social cookie profile', () => {
  const initial = {
    active_cookie_profile_id: 'ck_youtube_1',
    active_social_cookie_profile_id: 'ck_social_ig_2',
    social_auth_enabled: true,
  };
  const next = applyYouTubeCookieProfileSelection(initial, 'ck_youtube_3');
  assert.equal(next.active_cookie_profile_id, 'ck_youtube_3');
  assert.equal(next.active_social_cookie_profile_id, 'ck_social_ig_2');
  assert.equal(next.social_auth_enabled, true);
});

test('removing a cookie profile only clears matching slots', () => {
  const initial = {
    active_cookie_profile_id: 'ck_yt',
    active_social_cookie_profile_id: 'ck_ig',
  };
  const afterIgRemoved = clearRemovedCookieProfile(initial, 'ck_ig');
  assert.equal(afterIgRemoved.active_social_cookie_profile_id, null);
  assert.equal(afterIgRemoved.active_cookie_profile_id, 'ck_yt');

  const afterYtRemoved = clearRemovedCookieProfile(afterIgRemoved, 'ck_yt');
  assert.equal(afterYtRemoved.active_cookie_profile_id, null);
  assert.equal(afterYtRemoved.active_social_cookie_profile_id, null);
});

test('isSocialCookieProfile classifies social profiles accurately', () => {
  assert.equal(
    isSocialCookieProfile({ provider_scope: 'social_session', domains: ['instagram.com'] }),
    true,
  );
  assert.equal(
    isSocialCookieProfile({ provider_scope: 'compatible_authorized', domains: ['www.threads.com'] }),
    true,
  );
  assert.equal(
    isSocialCookieProfile({ provider_scope: 'compatible_authorized', domains: ['youtube.com'] }),
    false,
  );
  assert.equal(
    isSocialCookieProfile({ provider_scope: 'compatible_authorized', domains: ['.x.com'] }),
    true,
  );
  assert.equal(
    isXCookieProfile({ domains: ['.x.com'] }),
    true,
  );
  assert.equal(
    isXCookieProfile({ domains: ['.twitter.com'] }),
    true,
  );
  assert.equal(
    isXCookieProfile({ domains: ['pbs.twimg.com'] }),
    false,
  );
  assert.equal(
    isXCookieProfile({ domains: ['instagram.com'] }),
    false,
  );
});
