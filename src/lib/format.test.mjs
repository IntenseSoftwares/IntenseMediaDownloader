import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const formatSrc = fs.readFileSync(path.join(__dirname, 'format.ts'), 'utf8');
const moduleMod = await import('node:module');
const strip = moduleMod.stripTypeScriptTypes;

const fmtCode = strip(formatSrc.replace(/export /g, '')).replace(/import .*;\r?\n/g, '');
const ctx = vm.createContext({ Number, Date, console });
vm.runInContext(
  `${fmtCode}\nthis.__exports = { isNewerStableSemver, formatDepSidebarLabel };`,
  ctx,
);
const { isNewerStableSemver, formatDepSidebarLabel } = ctx.__exports;

test('isNewerStableSemver only accepts strictly newer stable X.Y.Z', () => {
  assert.equal(isNewerStableSemver('2.2.0', '2.1.0'), true);
  assert.equal(isNewerStableSemver('v2.1.1', '2.1.0'), true);
  assert.equal(isNewerStableSemver('2.1.0', '2.1.0'), false);
  assert.equal(isNewerStableSemver('2.0.9', '2.1.0'), false);
  assert.equal(isNewerStableSemver('2.2.0-rc.1', '2.1.0'), false);
  assert.equal(isNewerStableSemver('latest', '2.1.0'), false);
  assert.equal(isNewerStableSemver(null, '2.1.0'), false);
});

test('formatDepSidebarLabel stays synchronized with authoritative report items', () => {
  assert.equal(formatDepSidebarLabel(null), 'Checking tools…');
  assert.equal(
    formatDepSidebarLabel({
      offline: false,
      summary: 'All media tools are installed and up to date.',
      dependencies: [
        { name: 'yt-dlp', installed: true, working: true, outdated: false, update_available: false, version: '2026.12.12', latest_version: '2026.12.12' },
      ],
    }),
    'Tools up to date',
  );
  assert.equal(
    formatDepSidebarLabel({
      offline: false,
      summary: 'Deno update available: 2.9.4 → 2.9.10.',
      dependencies: [
        { name: 'yt-dlp', installed: true, working: true, outdated: false, update_available: false, version: '2026.12.12', latest_version: '2026.12.12' },
        { name: 'Deno', installed: true, working: true, outdated: false, update_available: true, version: '2.9.4', latest_version: '2.9.10' },
      ],
    }),
    'Deno: 2.9.4 → 2.9.10',
  );
  assert.equal(
    formatDepSidebarLabel({
      offline: false,
      summary: 'Deno is below the minimum required version.',
      dependencies: [
        { name: 'Deno', installed: true, working: true, outdated: true, update_available: true, version: '1.46.0', latest_version: '2.9.10' },
      ],
    }),
    'Deno outdated',
  );
  assert.equal(
    formatDepSidebarLabel({
      offline: false,
      summary: 'FFmpeg is missing.',
      dependencies: [
        { name: 'FFmpeg', installed: false, working: false, outdated: false, update_available: false, version: null, latest_version: null },
      ],
    }),
    'FFmpeg missing',
  );
  assert.equal(
    formatDepSidebarLabel({
      offline: true,
      summary: 'Unable to check updates; using existing working tools.',
      dependencies: [
        { name: 'yt-dlp', installed: true, working: true, outdated: false, update_available: false, version: '2026.12.12', latest_version: null },
      ],
    }),
    'Update check failed',
  );
});
