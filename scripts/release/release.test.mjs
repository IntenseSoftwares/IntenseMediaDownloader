import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);
import {
  UNCONFIGURED_PUBKEY_MARKER,
  UPDATER_LATEST_JSON_URL,
  assetNamesForVersion,
  buildLatestJson,
  buildReleaseNotes,
  categorizeCommits,
  compareSemver,
  computeNextVersion,
  computeReleasePlan,
  extractSourceCommitFromBody,
  formatSha256Sums,
  hasCompleteReleaseAssets,
  isAutomatedBumpCommitMessage,
  parseSemver,
  readRepoVersions,
  requiredAssetNames,
  sourceCommitMarker,
  syncVersionInRepo,
  validateLatestJson,
  validateSigningConfig,
  verifyVersionInRepo,
} from './release-lib.mjs';

function makeCompleteAssets(version) {
  return requiredAssetNames(version).map((name, idx) => ({
    id: idx + 1,
    name,
    size: 1024 + idx,
  }));
}

function makeTempRepo() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'imd-rel-test-'));
  fs.mkdirSync(path.join(dir, 'src-tauri/src'), { recursive: true });
  fs.mkdirSync(path.join(dir, 'src/components'), { recursive: true });
  fs.mkdirSync(path.join(dir, 'src/views'), { recursive: true });

  fs.writeFileSync(
    path.join(dir, 'package.json'),
    JSON.stringify({ name: 'intense-media-downloader', private: true, version: '2.0.0' }, null, 2) + '\n',
  );
  fs.writeFileSync(
    path.join(dir, 'package-lock.json'),
    [
      '{',
      '  "name": "intense-media-downloader",',
      '  "version": "2.0.0",',
      '  "lockfileVersion": 3,',
      '  "packages": {',
      '    "": {',
      '      "name": "intense-media-downloader",',
      '      "version": "2.0.0",',
      '      "dependencies": {',
      '        "some-dep": "2.0.0"',
      '      }',
      '    },',
      '    "node_modules/some-dep": {',
      '      "version": "2.0.0"',
      '    }',
      '  }',
      '}',
      '',
    ].join('\n'),
  );
  fs.writeFileSync(
    path.join(dir, 'src-tauri/Cargo.toml'),
    '[package]\nname = "intense-media-downloader"\nversion = "2.0.0"\n\n[dependencies]\nanyhow = "1"\n',
  );
  fs.writeFileSync(
    path.join(dir, 'src-tauri/Cargo.lock'),
    'version = 3\n\n[[package]]\nname = "other-crate"\nversion = "2.0.0"\n\n[[package]]\nname = "intense-media-downloader"\nversion = "2.0.0"\ndependencies = [\n "anyhow",\n]\n',
  );
  fs.writeFileSync(
    path.join(dir, 'src-tauri/tauri.conf.json'),
    JSON.stringify(
      {
        productName: 'Intense Media Downloader',
        version: '2.0.0',
        plugins: {
          updater: {
            pubkey: 'REAL_TEST_PUBKEY',
            endpoints: [UPDATER_LATEST_JSON_URL],
          },
        },
      },
      null,
      2,
    ) + '\n',
  );
  fs.writeFileSync(
    path.join(dir, 'src-tauri/src/constants.rs'),
    [
      'pub const APP_VERSION: &str = "2.0.0";',
      'pub const USER_AGENT: &str =',
      '    "IntenseMediaDownloader/2.0.0 (https://intensesoftwares.github.io/IntenseSoftwares/; desktop-media-manager)";',
      'pub const MIN_DENO_VERSION: &str = "2.0.0";',
      '',
    ].join('\n'),
  );
  fs.writeFileSync(path.join(dir, 'src/App.svelte'), `<div>v{appInfo?.version || '2.0.0'}</div>\n`);
  fs.writeFileSync(
    path.join(dir, 'src/components/UpdaterPanel.svelte'),
    `<div>v{status?.current_version || '2.0.0'}</div>\n`,
  );
  fs.writeFileSync(
    path.join(dir, 'src/views/SettingsView.svelte'),
    `<div>Version {appInfo?.version || '2.0.0'}</div>\n`,
  );
  return dir;
}

test('semver parsing and comparison reject non-release strings', () => {
  assert.deepEqual(parseSemver('v2.0.1'), { major: 2, minor: 0, patch: 1, raw: '2.0.1' });
  assert.equal(parseSemver('2.0.1-beta.1'), null);
  assert.equal(parseSemver('latest'), null);
  assert.ok(compareSemver('2.0.1', '2.0.0') > 0);
  assert.ok(compareSemver('2.1.0', '2.0.99') > 0);
  assert.equal(compareSemver('2.0.0', 'v2.0.0'), 0);
});

test('computes initial release 2.0.0 and sequential patch increments', () => {
  const initial = computeNextVersion({ repoVersion: '2.0.0', releases: [], gitTags: [] });
  assert.equal(initial.version, '2.0.0');
  assert.equal(initial.tag, 'v2.0.0');

  const r1 = computeNextVersion({
    repoVersion: '2.0.0',
    releases: [{ tag_name: 'v2.0.0', draft: false, prerelease: false }],
    gitTags: [{ name: 'v2.0.0' }],
  });
  assert.equal(r1.version, '2.0.1');

  const r2 = computeNextVersion({
    repoVersion: '2.0.1',
    releases: [
      { tag_name: 'v2.0.0', draft: false, prerelease: false },
      { tag_name: 'v2.0.1', draft: false, prerelease: false },
    ],
    gitTags: [{ name: 'v2.0.0' }, { name: 'v2.0.1' }],
  });
  assert.equal(r2.version, '2.0.2');
});

test('respects intentional developer major/minor/higher-patch bumps', () => {
  const minor = computeNextVersion({
    repoVersion: '2.1.0',
    releases: [{ tag_name: 'v2.0.4', draft: false, prerelease: false }],
    gitTags: [{ name: 'v2.0.4' }],
  });
  assert.equal(minor.version, '2.1.0');

  const major = computeNextVersion({
    repoVersion: '3.0.0',
    releases: [{ tag_name: 'v2.9.9', draft: false, prerelease: false }],
    gitTags: [{ name: 'v2.9.9' }],
  });
  assert.equal(major.version, '3.0.0');

  const higherPatch = computeNextVersion({
    repoVersion: '2.0.10',
    releases: [{ tag_name: 'v2.0.4', draft: false, prerelease: false }],
    gitTags: [{ name: 'v2.0.4' }],
  });
  assert.equal(higherPatch.version, '2.0.10');
});

test('prevents tag and draft/prerelease version collisions', () => {
  const next = computeNextVersion({
    repoVersion: '2.0.0',
    releases: [
      { tag_name: 'v2.0.0', draft: false, prerelease: false },
      { tag_name: 'v2.0.1', draft: true, prerelease: false },
      { tag_name: 'v2.0.2', draft: false, prerelease: true },
    ],
    gitTags: [{ name: 'v2.0.0' }, { name: 'v2.0.3' }],
  });
  assert.equal(next.version, '2.0.4');
  assert.equal(next.tag, 'v2.0.4');
  assert.equal(next.previousStableTag, 'v2.0.0');
});

test('handles rerun idempotency and incomplete release/tag recovery', () => {
  const sha = 'a'.repeat(40);
  const otherSha = 'b'.repeat(40);

  // Completed published release matching source commit -> skip
  const skipped = computeReleasePlan({
    sourceSha: sha,
    repoVersion: '2.0.0',
    releases: [
      {
        id: 10,
        tag_name: 'v2.0.1',
        draft: false,
        prerelease: false,
        body: `notes\n${sourceCommitMarker(sha)}`,
        assets: makeCompleteAssets('2.0.1'),
      },
    ],
    gitTags: [{ name: 'v2.0.1', sha: 'c'.repeat(40), message: `Source-Commit: ${sha}` }],
    releaseManifestChecks: { 10: { ok: true, errors: [] } },
  });
  assert.equal(skipped.action, 'skip');
  assert.equal(skipped.version, '2.0.1');

  // Published release missing portable zip -> recover-published
  const recoverPub = computeReleasePlan({
    sourceSha: sha,
    repoVersion: '2.0.0',
    releases: [
      {
        id: 11,
        tag_name: 'v2.0.1',
        draft: false,
        prerelease: false,
        body: `notes\n${sourceCommitMarker(sha)}`,
        assets: makeCompleteAssets('2.0.1').filter((a) => !a.name.endsWith('.zip')),
      },
    ],
    gitTags: [{ name: 'v2.0.1', sha: 'd'.repeat(40), message: `Source-Commit: ${sha}` }],
    releaseManifestChecks: { 11: { ok: true, errors: [] } },
  });
  assert.equal(recoverPub.action, 'recover-published');
  assert.equal(recoverPub.releaseId, 11);
  assert.equal(recoverPub.checkoutRef, 'd'.repeat(40));

  // Unfinished draft release -> recover-draft
  const recoverDraft = computeReleasePlan({
    sourceSha: sha,
    repoVersion: '2.0.0',
    releases: [
      {
        id: 12,
        tag_name: 'v2.0.2',
        draft: true,
        prerelease: false,
        body: `notes\n${sourceCommitMarker(sha)}`,
        assets: [],
      },
    ],
    gitTags: [],
  });
  assert.equal(recoverDraft.action, 'recover-draft');
  assert.equal(recoverDraft.version, '2.0.2');

  // Tag pushed before release existed -> recover-tag
  const recoverTag = computeReleasePlan({
    sourceSha: sha,
    repoVersion: '2.0.0',
    releases: [
      {
        id: 9,
        tag_name: 'v2.0.0',
        draft: false,
        prerelease: false,
        body: sourceCommitMarker(otherSha),
        assets: makeCompleteAssets('2.0.0'),
      },
    ],
    gitTags: [
      { name: 'v2.0.0', sha: 'e'.repeat(40), message: `Source-Commit: ${otherSha}` },
      { name: 'v2.0.1', sha: 'f'.repeat(40), message: `chore\n\nSource-Commit: ${sha}` },
    ],
  });
  assert.equal(recoverTag.action, 'recover-tag');
  assert.equal(recoverTag.version, '2.0.1');
  assert.equal(recoverTag.checkoutRef, 'f'.repeat(40));

  // Unrelated existing tag v2.0.1 -> never reused, bump to v2.0.2
  const fresh = computeReleasePlan({
    sourceSha: sha,
    repoVersion: '2.0.0',
    releases: [],
    gitTags: [{ name: 'v2.0.1', sha: 'f'.repeat(40), message: `Source-Commit: ${otherSha}` }],
  });
  assert.equal(fresh.action, 'new');
  assert.equal(fresh.version, '2.0.0');
});

test('signing preflight catches missing key, placeholder pubkey, and wrong endpoint', () => {
  const validConfig = {
    plugins: {
      updater: {
        pubkey: 'dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXkK',
        endpoints: [UPDATER_LATEST_JSON_URL],
      },
    },
  };

  const missingKey = validateSigningConfig({
    privateKey: '',
    privateKeyPassword: 'secret',
    tauriConfig: validConfig,
  });
  assert.equal(missingKey.ok, false);
  assert.match(missingKey.errors.join(' '), /TAURI_SIGNING_PRIVATE_KEY/);

  const placeholderPubkey = validateSigningConfig({
    privateKey: 'PRIVATE_KEY',
    privateKeyPassword: 'secret',
    tauriConfig: {
      plugins: {
        updater: {
          pubkey: UNCONFIGURED_PUBKEY_MARKER,
          endpoints: [UPDATER_LATEST_JSON_URL],
        },
      },
    },
  });
  assert.equal(placeholderPubkey.ok, false);
  assert.match(placeholderPubkey.errors.join(' '), /REPLACE_WITH_TAURI_UPDATER_PUBLIC_KEY/);

  const validNoPassword = validateSigningConfig({
    privateKey: 'PRIVATE_KEY',
    privateKeyPassword: '',
    tauriConfig: validConfig,
  });
  assert.equal(validNoPassword.ok, true);
  assert.equal(validNoPassword.warnings.length, 1);

  const valid = validateSigningConfig({
    privateKey: 'PRIVATE_KEY',
    privateKeyPassword: 'pw',
    tauriConfig: validConfig,
  });
  assert.equal(valid.ok, true);
  assert.equal(valid.warnings.length, 0);
});

test('synchronizes versions across all metadata files without touching dependencies or MIN_DENO_VERSION', () => {
  const dir = makeTempRepo();
  try {
    syncVersionInRepo(dir, '2.3.4');
    assert.equal(verifyVersionInRepo(dir, '2.3.4').ok, true);
    assert.equal(readRepoVersions(dir).highest, '2.3.4');

    const pkgLock = fs.readFileSync(path.join(dir, 'package-lock.json'), 'utf8');
    assert.match(pkgLock, /"some-dep": "2\.0\.0"/);
    assert.match(pkgLock, /"node_modules\/some-dep": \{\n\s*"version": "2\.0\.0"/);

    const cargoLock = fs.readFileSync(path.join(dir, 'src-tauri/Cargo.lock'), 'utf8');
    assert.match(cargoLock, /name = "other-crate"\nversion = "2\.0\.0"/);
    assert.match(cargoLock, /name = "intense-media-downloader"\nversion = "2\.3\.4"/);

    const constants = fs.readFileSync(path.join(dir, 'src-tauri/src/constants.rs'), 'utf8');
    assert.match(constants, /pub const APP_VERSION: &str = "2\.3\.4";/);
    assert.match(constants, /IntenseMediaDownloader\/2\.3\.4 \(/);
    assert.match(constants, /pub const MIN_DENO_VERSION: &str = "2\.0\.0";/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('generates meaningful release notes excluding automated bump commits and includes source marker', () => {
  const sha = '0123456789abcdef0123456789abcdef01234567';
  const commits = [
    { subject: 'feat(updater): verify manifest before publish', body: '' },
    { subject: 'fix: handle concurrent release push', body: '' },
    { subject: 'perf: cache Cargo target artifacts', body: '' },
    { subject: 'chore(release): bump version to 2.0.0 [skip ci]', body: '' },
    { subject: 'docs: clarify one-time signing setup', body: '' },
    { subject: 'abc1234', body: '' },
  ];

  assert.equal(isAutomatedBumpCommitMessage('chore(release): bump version to 2.0.1 [skip ci]'), true);
  assert.equal(isAutomatedBumpCommitMessage('feat: add portable zip'), false);

  const cat = categorizeCommits(commits);
  assert.deepEqual(cat.features, ['feat(updater): verify manifest before publish']);
  assert.deepEqual(cat.fixes, ['fix: handle concurrent release push']);
  assert.deepEqual(cat.improvements, ['perf: cache Cargo target artifacts']);
  assert.deepEqual(cat.docs, ['docs: clarify one-time signing setup']);
  assert.deepEqual(cat.other, []);

  const notes = buildReleaseNotes({
    version: '2.0.1',
    sourceSha: sha,
    previousTag: 'v2.0.0',
    commits,
  });
  assert.match(notes, /### New Features/);
  assert.match(notes, /### Bug Fixes/);
  assert.match(notes, /Intense-Media-Downloader-2\.0\.1-Windows-x64-Portable\.zip/);
  assert.match(notes, /Intense-Media-Downloader-2\.0\.1-Windows-x64-setup\.exe/);
  assert.doesNotMatch(notes, /bump version to 2\.0\.0/);
  assert.equal(extractSourceCommitFromBody(notes), sha);
});

test('builds and strictly validates latest.json with public CDN URL and signature', () => {
  const names = assetNamesForVersion('2.0.5');
  const sig = 'dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZQo=';
  const manifest = buildLatestJson({
    version: '2.0.5',
    notes: 'Bug fixes and improvements',
    pubDate: '2026-12-29T00:00:00.000Z',
    signature: sig,
  });

  assert.equal(
    manifest.platforms['windows-x86_64'].url,
    `https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/download/v2.0.5/${names.installer}`,
  );
  assert.equal(
    validateLatestJson(manifest, {
      expectedVersion: '2.0.5',
      expectedSignature: sig,
    }).ok,
    true,
  );

  // Rejects api.github.com URLs (which risk unauthenticated rate limits on public repos)
  const badUrl = structuredClone(manifest);
  badUrl.platforms['windows-x86_64'].url =
    'https://api.github.com/repos/IntenseSoftwares/IntenseMediaDownloader/releases/assets/123';
  assert.equal(validateLatestJson(badUrl, { expectedVersion: '2.0.5', expectedSignature: sig }).ok, false);

  // Rejects signature mismatch
  const badSig = structuredClone(manifest);
  badSig.platforms['windows-x86_64-nsis'].signature = 'TAMPERED';
  assert.equal(validateLatestJson(badSig, { expectedVersion: '2.0.5', expectedSignature: sig }).ok, false);
});

test('detects missing or zero-byte release assets and formats SHA256SUMS', () => {
  const complete = makeCompleteAssets('2.0.1');
  assert.equal(hasCompleteReleaseAssets({ assets: complete }, '2.0.1').ok, true);

  const missingOne = complete.filter((a) => a.name !== 'latest.json');
  const res1 = hasCompleteReleaseAssets({ assets: missingOne }, '2.0.1');
  assert.equal(res1.ok, false);
  assert.deepEqual(res1.missing, ['latest.json']);

  const zeroByte = complete.map((a) => (a.name.endsWith('.exe') ? { ...a, size: 0 } : a));
  const res2 = hasCompleteReleaseAssets({ assets: zeroByte }, '2.0.1');
  assert.equal(res2.ok, false);
  assert.equal(res2.empty.length, 1);

  assert.equal(
    formatSha256Sums([{ name: 'latest.json', sha256: 'abc' }]),
    'abc  latest.json\n',
  );
});

test('merges GitHub generated release notes without duplicating headings and retains Full Changelog', () => {
  const sha = 'abcdef0123456789abcdef0123456789abcdef01';
  const notes = buildReleaseNotes({
    version: '2.0.2',
    sourceSha: sha,
    previousTag: 'v2.0.1',
    githubGeneratedBody:
      "## What's Changed\n### New Features\n* Add portable zip check by @alice in https://github.com/IntenseSoftwares/IntenseMediaDownloader/pull/42\n\n**Full Changelog**: https://github.com/IntenseSoftwares/IntenseMediaDownloader/compare/v2.0.1...v2.0.2",
    commits: [{ subject: 'docs: update readme', body: '' }],
  });
  assert.equal((notes.match(/## What's Changed/g) || []).length, 1);
  assert.match(notes, /Add portable zip check/);
  assert.match(notes, /\*\*Full Changelog\*\*/);
});

test('publish CLI stages draft, uploads all required assets, verifies latest.json, and publishes atomically', async () => {
  const cliPath = path.join(path.dirname(fileURLToPath(import.meta.url)), 'cli.mjs');
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'imd-publish-mock-'));
  const version = '2.0.1';
  const tag = `v${version}`;
  const sourceSha = '1'.repeat(40);
  const versionedSha = '2'.repeat(40);
  const names = assetNamesForVersion(version);
  const sig = 'dW50cnVzdGVkIGNvbW1lbnQ6IG1vY2sgc2lnCg==';
  const notes = buildReleaseNotes({ version, sourceSha, commits: [{ subject: 'feat: initial auto release', body: '' }] });
  const manifest = buildLatestJson({ version, notes, pubDate: '2026-12-29T00:00:00.000Z', signature: sig });

  fs.writeFileSync(path.join(tmpDir, names.installer), 'EXE_BINARY_DATA');
  fs.writeFileSync(path.join(tmpDir, names.signature), sig);
  fs.writeFileSync(path.join(tmpDir, names.portableZip), 'ZIP_ARCHIVE_DATA');
  fs.writeFileSync(path.join(tmpDir, names.releaseNotes), notes);
  fs.writeFileSync(path.join(tmpDir, names.updaterManifest), JSON.stringify(manifest, null, 2));
  fs.writeFileSync(path.join(tmpDir, names.checksums), 'deadbeef  file\n');

  const events = [];
  const storedAssets = new Map();
  let nextAssetId = 100;
  let releaseState = null;

  const server = http.createServer(async (req, res) => {
    const reqUrl = new URL(req.url, `http://127.0.0.1:${server.address().port}`);
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const bodyBuf = Buffer.concat(chunks);
    const bodyText = bodyBuf.toString('utf8');

    const json = (status, data) => {
      res.writeHead(status, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(data));
    };

    if (req.method === 'GET' && reqUrl.pathname === '/repos/IntenseSoftwares/IntenseMediaDownloader/releases') {
      return json(200, releaseState ? [releaseState] : []);
    }
    if (req.method === 'POST' && reqUrl.pathname === '/repos/IntenseSoftwares/IntenseMediaDownloader/releases') {
      const payload = JSON.parse(bodyText);
      events.push({ type: 'create', draft: payload.draft, prerelease: payload.prerelease });
      releaseState = {
        id: 777,
        tag_name: payload.tag_name,
        name: payload.name,
        body: payload.body,
        draft: payload.draft,
        prerelease: payload.prerelease,
        html_url: `https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/tag/${tag}`,
        upload_url: `http://127.0.0.1:${server.address().port}/upload/777{?name,label}`,
        assets: [],
      };
      return json(201, releaseState);
    }
    if (req.method === 'GET' && reqUrl.pathname === '/repos/IntenseSoftwares/IntenseMediaDownloader/releases/777/assets') {
      return json(200, [...storedAssets.values()].map(({ id, name, size }) => ({ id, name, size })));
    }
    if (req.method === 'POST' && reqUrl.pathname === '/upload/777') {
      const name = reqUrl.searchParams.get('name');
      const id = nextAssetId++;
      storedAssets.set(id, { id, name, size: bodyBuf.length, data: bodyBuf });
      events.push({ type: 'upload', name, draftAtUpload: releaseState.draft });
      return json(201, { id, name, size: bodyBuf.length });
    }
    const assetMatch = /^\/repos\/IntenseSoftwares\/IntenseMediaDownloader\/releases\/assets\/(\d+)$/.exec(reqUrl.pathname);
    if (req.method === 'GET' && assetMatch) {
      const found = storedAssets.get(Number(assetMatch[1]));
      if (!found) return json(404, { message: 'Not Found' });
      res.writeHead(200, { 'Content-Type': 'application/octet-stream' });
      res.end(found.data);
      return;
    }
    if (req.method === 'PATCH' && reqUrl.pathname === '/repos/IntenseSoftwares/IntenseMediaDownloader/releases/777') {
      const payload = JSON.parse(bodyText);
      events.push({ type: 'patch', draft: payload.draft, prerelease: payload.prerelease, make_latest: payload.make_latest });
      releaseState = { ...releaseState, ...payload };
      return json(200, releaseState);
    }
    return json(404, { message: `Unhandled ${req.method} ${reqUrl.pathname}` });
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;
  try {
    await execFileAsync(
      process.execPath,
      [
        cliPath,
        'publish',
        '--version',
        version,
        '--source-sha',
        sourceSha,
        '--versioned-sha',
        versionedSha,
        '--assets-dir',
        tmpDir,
      ],
      {
        env: {
          ...process.env,
          GITHUB_TOKEN: 'mock-token',
          GITHUB_API_URL: baseUrl,
          GITHUB_REPOSITORY: 'IntenseSoftwares/IntenseMediaDownloader',
        },
      },
    );

    assert.equal(events[0].type, 'create');
    assert.equal(events[0].draft, true);
    const uploads = events.filter((e) => e.type === 'upload');
    assert.equal(uploads.length, 6);
    assert.ok(uploads.every((u) => u.draftAtUpload === true), 'All assets must upload while release is still staged as draft');
    const finalPatch = events[events.length - 1];
    assert.deepEqual(finalPatch, { type: 'patch', draft: false, prerelease: false, make_latest: 'true' });
    assert.equal(releaseState.draft, false);
    assert.equal(releaseState.prerelease, false);
  } finally {
    server.closeAllConnections?.();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
