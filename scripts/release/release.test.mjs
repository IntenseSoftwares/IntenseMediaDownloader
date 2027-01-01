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
  MICROSOFT_STORE_UPGRADE_CODE,
  OLE_COMPOUND_MAGIC,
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
  findStoreMsiAsset,
  formatSha256Sums,
  hasCompleteReleaseAssets,
  isAutomatedBumpCommitMessage,
  isValidMsiFile,
  parseSemver,
  readRepoVersions,
  requiredAssetNames,
  sourceCommitMarker,
  storeMsiAssetName,
  syncVersionInRepo,
  validateLatestJson,
  validateMsiMetadata,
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

test('versioned Microsoft Store MSI naming differentiates signed vs unsigned and preserves historical releases', () => {
  const names = assetNamesForVersion('6.0.0');
  assert.equal(names.storeMsi, 'Intense-Media-Downloader-6.0.0-Windows-x64-Microsoft-Store.msi');
  assert.equal(names.storeMsiUnsigned, 'Intense-Media-Downloader-6.0.0-Windows-x64-Microsoft-Store-UNSIGNED.msi');
  assert.equal(storeMsiAssetName('6.0.0', { signed: true }), names.storeMsi);
  assert.equal(storeMsiAssetName('6.0.0', { signed: false }), names.storeMsiUnsigned);

  // Historical release (< 6.0.0) without MSI remains valid.
  const oldAssets = makeCompleteAssets('5.1.0');
  assert.equal(hasCompleteReleaseAssets({ assets: oldAssets }, '5.1.0').ok, true);

  // New release (>= 6.0.0) requires Store MSI (signed or unsigned).
  const newNoMsi = requiredAssetNames('6.0.0', { includeStoreMsi: false }).map((name, idx) => ({
    id: idx + 1,
    name,
    size: 2048 + idx,
  }));
  const checkMissing = hasCompleteReleaseAssets({ assets: newNoMsi }, '6.0.0');
  assert.equal(checkMissing.ok, false);
  assert.match(checkMissing.missing[0], /Microsoft-Store/);

  const newWithUnsigned = [...newNoMsi, { id: 99, name: names.storeMsiUnsigned, size: 123456 }];
  assert.equal(hasCompleteReleaseAssets({ assets: newWithUnsigned }, '6.0.0').ok, true);
  assert.equal(hasCompleteReleaseAssets({ assets: newWithUnsigned }, '6.0.0', { storeMsiSigned: true }).ok, false);
  assert.equal(findStoreMsiAsset(newWithUnsigned, '6.0.0')?.signed, false);

  const newWithSigned = [...newNoMsi, { id: 100, name: names.storeMsi, size: 123456 }];
  assert.equal(hasCompleteReleaseAssets({ assets: newWithSigned }, '6.0.0', { storeMsiSigned: true }).ok, true);
  assert.equal(findStoreMsiAsset(newWithSigned, '6.0.0')?.signed, true);
});

test('validates MSI magic header and Windows Installer metadata strictly', () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'imd-msi-test-'));
  try {
    const missing = path.join(tmpDir, 'missing.msi');
    assert.equal(isValidMsiFile(missing).ok, false);

    const empty = path.join(tmpDir, 'empty.msi');
    fs.writeFileSync(empty, Buffer.alloc(0));
    assert.equal(isValidMsiFile(empty).ok, false);

    const truncated = path.join(tmpDir, 'truncated.msi');
    fs.writeFileSync(truncated, OLE_COMPOUND_MAGIC.subarray(0, 4));
    assert.equal(isValidMsiFile(truncated).ok, false);

    const corrupt = path.join(tmpDir, 'corrupt.msi');
    fs.writeFileSync(corrupt, Buffer.from('not an msi file'));
    assert.equal(isValidMsiFile(corrupt).ok, false);

    const valid = path.join(tmpDir, 'valid.msi');
    fs.writeFileSync(valid, Buffer.concat([OLE_COMPOUND_MAGIC, Buffer.alloc(64)]));
    assert.equal(isValidMsiFile(valid).ok, true);

    const baseMeta = {
      ProductName: 'Intense Media Downloader',
      Manufacturer: 'Intense Softwares',
      ProductVersion: '6.0.0',
      UpgradeCode: MICROSOFT_STORE_UPGRADE_CODE,
    };

    assert.equal(validateMsiMetadata(baseMeta, { expectedVersion: '6.0.0' }).ok, true);
    assert.equal(
      validateMsiMetadata({ ...baseMeta, ProductVersion: '6.0.0.0' }, { expectedVersion: '6.0.0' }).ok,
      true,
    );
    assert.equal(
      validateMsiMetadata(
        { ...baseMeta, UpgradeCode: MICROSOFT_STORE_UPGRADE_CODE.toLowerCase() },
        { expectedVersion: '6.0.0' },
      ).ok,
      true,
    );

    const wrongName = validateMsiMetadata(
      { ...baseMeta, ProductName: 'Other Downloader' },
      { expectedVersion: '6.0.0' },
    );
    assert.equal(wrongName.ok, false);
    assert.match(wrongName.errors.join(' '), /ProductName/);

    const wrongPublisher = validateMsiMetadata(
      { ...baseMeta, Manufacturer: 'Other Publisher' },
      { expectedVersion: '6.0.0' },
    );
    assert.equal(wrongPublisher.ok, false);
    assert.match(wrongPublisher.errors.join(' '), /Manufacturer/);

    for (const badPub of ['', '   ', 'intense softwares', 'INTENSE SOFTWARES', 'com.intensesoftwares.mediadownloader']) {
      const pubRes = validateMsiMetadata(
        { ...baseMeta, Manufacturer: badPub },
        { expectedVersion: '6.0.0' },
      );
      assert.equal(pubRes.ok, false, `Expected Manufacturer "${badPub}" to be rejected`);
      assert.match(pubRes.errors.join(' '), /Manufacturer/);
    }

    const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
    const baseCfg = JSON.parse(fs.readFileSync(path.join(repoRoot, 'src-tauri/tauri.conf.json'), 'utf8'));
    const storeCfg = JSON.parse(fs.readFileSync(path.join(repoRoot, 'src-tauri/tauri.microsoftstore.conf.json'), 'utf8'));
    const releaseYml = fs.readFileSync(path.join(repoRoot, '.github/workflows/release.yml'), 'utf8');
    assert.equal(baseCfg.productName, 'Intense Media Downloader');
    assert.equal(baseCfg.bundle.publisher, 'Intense Softwares');
    assert.equal(storeCfg.bundle.publisher, 'Intense Softwares');
    assert.match(releaseYml, /"\/qn"/);
    assert.doesNotMatch(releaseYml, /"\/quiet"/);
    assert.match(releaseYml, /Publisher -cne "Intense Softwares"/);
    assert.match(releaseYml, /DisplayName -cne "Intense Media Downloader"/);
    assert.match(releaseYml, /UninstallString/);

    for (const badVer of ['5.1.0', '6.0.0.1', '6.0', '6.0.0.0.0', '']) {
      const res = validateMsiMetadata({ ...baseMeta, ProductVersion: badVer }, { expectedVersion: '6.0.0' });
      assert.equal(res.ok, false, `Expected ProductVersion "${badVer}" to be rejected`);
      assert.match(res.errors.join(' '), /ProductVersion/);
    }

    const wrongUpgrade = validateMsiMetadata(
      { ...baseMeta, UpgradeCode: '{00000000-0000-0000-0000-000000000000}' },
      { expectedVersion: '6.0.0' },
    );
    assert.equal(wrongUpgrade.ok, false);
    assert.match(wrongUpgrade.errors.join(' '), /UpgradeCode/);

    const missingAll = validateMsiMetadata(null, { expectedVersion: '6.0.0' });
    assert.equal(missingAll.ok, false);
    assert.equal(missingAll.errors.length, 4);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('release notes include Microsoft Store submission MSI section and never claim Store publication', () => {
  const sha = '9'.repeat(40);
  const unsignedNotes = buildReleaseNotes({
    version: '6.0.0',
    sourceSha: sha,
    storeMsiSigned: false,
  });
  assert.match(unsignedNotes, /### Microsoft Store submission MSI/);
  assert.match(unsignedNotes, /Intense-Media-Downloader-6\.0\.0-Windows-x64-Microsoft-Store-UNSIGNED\.msi/);
  assert.match(unsignedNotes, /Unsigned/);
  assert.match(unsignedNotes, /Not yet published on Microsoft Store/);
  assert.match(unsignedNotes, /groups\.google\.com\/g\/intensemediadownloader/);

  const signedNotes = buildReleaseNotes({
    version: '6.0.0',
    sourceSha: sha,
    storeMsiSigned: true,
  });
  assert.match(signedNotes, /Intense-Media-Downloader-6\.0\.0-Windows-x64-Microsoft-Store\.msi/);
  assert.match(signedNotes, /Authenticode signed/);
  assert.match(signedNotes, /Not yet published on Microsoft Store/);
});

test('prepare-assets and publish handle 6.0.0 Store MSI atomically and keep latest.json pointing to NSIS', async () => {
  const cliPath = path.join(path.dirname(fileURLToPath(import.meta.url)), 'cli.mjs');
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'imd-msi-pub-'));
  const nsisDir = path.join(tmpDir, 'nsis');
  const msiDir = path.join(tmpDir, 'msi');
  const outDir = path.join(tmpDir, 'out');
  fs.mkdirSync(nsisDir, { recursive: true });
  fs.mkdirSync(msiDir, { recursive: true });

  const version = '6.0.0';
  const sourceSha = '3'.repeat(40);
  const names = assetNamesForVersion(version);
  const sig = 'dW50cnVzdGVkIGNvbW1lbnQ6IG1vY2sgc2lnIDYK';
  fs.writeFileSync(path.join(nsisDir, `Intense Media Downloader_${version}_x64-setup.exe`), 'NSIS_EXE');
  fs.writeFileSync(path.join(nsisDir, `Intense Media Downloader_${version}_x64-setup.exe.sig`), sig);
  const portableZip = path.join(tmpDir, names.portableZip);
  fs.writeFileSync(portableZip, 'PORTABLE_ZIP');
  const msiBytes = Buffer.concat([OLE_COMPOUND_MAGIC, Buffer.from('FAKE_MSI_PAYLOAD_FOR_UNIT_TEST')]);
  fs.writeFileSync(path.join(msiDir, `Intense Media Downloader_${version}_x64_en-US.msi`), msiBytes);

  try {
    await execFileAsync(
      process.execPath,
      [
        cliPath,
        'prepare-assets',
        '--version',
        version,
        '--source-sha',
        sourceSha,
        '--installer-dir',
        nsisDir,
        '--portable-zip',
        portableZip,
        '--msi-dir',
        msiDir,
        '--msi-signed',
        'false',
        '--skip-msi-metadata-check',
        'true',
        '--out-dir',
        outDir,
      ],
      { env: { ...process.env, GITHUB_TOKEN: '' } },
    );

    assert.ok(fs.existsSync(path.join(outDir, names.storeMsiUnsigned)));
    const sums = fs.readFileSync(path.join(outDir, names.checksums), 'utf8');
    assert.match(sums, new RegExp(names.storeMsiUnsigned.replaceAll('.', '\\.')));

    const latest = JSON.parse(fs.readFileSync(path.join(outDir, names.updaterManifest), 'utf8'));
    assert.match(latest.platforms['windows-x86_64'].url, /-Windows-x64-setup\.exe$/);
    assert.doesNotMatch(latest.platforms['windows-x86_64'].url, /\.msi$/);

    // Missing MSI must fail prepare-assets for 6.0.0
    const emptyMsiDir = path.join(tmpDir, 'msi-empty');
    fs.mkdirSync(emptyMsiDir);
    await assert.rejects(() =>
      execFileAsync(process.execPath, [
        cliPath,
        'prepare-assets',
        '--version',
        version,
        '--source-sha',
        sourceSha,
        '--installer-dir',
        nsisDir,
        '--portable-zip',
        portableZip,
        '--msi-dir',
        emptyMsiDir,
        '--out-dir',
        path.join(tmpDir, 'out-fail'),
      ]),
    );

    // Corrupt MSI must fail prepare-assets
    const badMsiDir = path.join(tmpDir, 'msi-bad');
    fs.mkdirSync(badMsiDir);
    fs.writeFileSync(path.join(badMsiDir, `Intense Media Downloader_${version}_x64_en-US.msi`), 'CORRUPT');
    await assert.rejects(() =>
      execFileAsync(process.execPath, [
        cliPath,
        'prepare-assets',
        '--version',
        version,
        '--source-sha',
        sourceSha,
        '--installer-dir',
        nsisDir,
        '--portable-zip',
        portableZip,
        '--msi-dir',
        badMsiDir,
        '--skip-msi-metadata-check',
        'true',
        '--out-dir',
        path.join(tmpDir, 'out-bad'),
      ]),
    );

    // Publish uploads MSI while draft=true and verifies it before switching draft=false.
    const events = [];
    const storedAssets = new Map();
    let nextId = 200;
    let releaseState = null;
    const server = http.createServer(async (req, res) => {
      const reqUrl = new URL(req.url, `http://127.0.0.1:${server.address().port}`);
      const chunks = [];
      for await (const c of req) chunks.push(c);
      const bodyBuf = Buffer.concat(chunks);
      const json = (status, data) => {
        res.writeHead(status, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify(data));
      };
      if (req.method === 'GET' && reqUrl.pathname.endsWith('/releases')) return json(200, []);
      if (req.method === 'POST' && reqUrl.pathname.endsWith('/releases')) {
        const p = JSON.parse(bodyBuf.toString('utf8'));
        releaseState = {
          id: 888,
          ...p,
          html_url: 'https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/tag/v6.0.0',
          upload_url: `http://127.0.0.1:${server.address().port}/upload/888{?name,label}`,
        };
        events.push({ type: 'create', draft: p.draft });
        return json(201, releaseState);
      }
      if (req.method === 'GET' && reqUrl.pathname.endsWith('/releases/888/assets')) {
        return json(200, [...storedAssets.values()].map(({ id, name, size }) => ({ id, name, size })));
      }
      if (req.method === 'POST' && reqUrl.pathname === '/upload/888') {
        const name = reqUrl.searchParams.get('name');
        const id = nextId++;
        storedAssets.set(id, { id, name, size: bodyBuf.length, data: bodyBuf });
        events.push({ type: 'upload', name, draftAtUpload: releaseState.draft, contentType: req.headers['content-type'] });
        return json(201, { id, name, size: bodyBuf.length });
      }
      const m = /\/releases\/assets\/(\d+)$/.exec(reqUrl.pathname);
      if (req.method === 'GET' && m) {
        const f = storedAssets.get(Number(m[1]));
        res.writeHead(200, { 'Content-Type': 'application/octet-stream' });
        res.end(f.data);
        return;
      }
      if (req.method === 'PATCH' && reqUrl.pathname.endsWith('/releases/888')) {
        const p = JSON.parse(bodyBuf.toString('utf8'));
        releaseState = { ...releaseState, ...p };
        events.push({ type: 'patch', draft: p.draft });
        return json(200, releaseState);
      }
      return json(404, { message: reqUrl.pathname });
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    try {
      await execFileAsync(
        process.execPath,
        [cliPath, 'publish', '--version', version, '--source-sha', sourceSha, '--assets-dir', outDir],
        {
          env: {
            ...process.env,
            GITHUB_TOKEN: 'mock-token',
            GITHUB_API_URL: `http://127.0.0.1:${server.address().port}`,
            GITHUB_REPOSITORY: 'IntenseSoftwares/IntenseMediaDownloader',
          },
        },
      );
      const msiUpload = events.find((e) => e.type === 'upload' && e.name === names.storeMsiUnsigned);
      assert.ok(msiUpload, 'Expected Store MSI to be uploaded in the same release');
      assert.equal(msiUpload.draftAtUpload, true);
      assert.equal(msiUpload.contentType, 'application/x-msi');
      assert.equal(events[events.length - 1].draft, false);
    } finally {
      server.closeAllConnections?.();
      await new Promise((resolve) => server.close(resolve));
    }
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('inspect-msi validates CLI arguments, rejects bad MSI headers, and removes COM reflection calls', async () => {
  const releaseDir = path.dirname(fileURLToPath(import.meta.url));
  const cliPath = path.join(releaseDir, 'cli.mjs');
  const helperPath = path.join(releaseDir, 'read-msi-metadata.ps1');
  const workflowPath = path.resolve(releaseDir, '../../.github/workflows/release.yml');

  assert.ok(fs.existsSync(helperPath), 'Shared read-msi-metadata.ps1 helper must exist');
  for (const filePath of [cliPath, helperPath, workflowPath]) {
    const content = fs.readFileSync(filePath, 'utf8');
    assert.doesNotMatch(
      content,
      /InvokeMember\s*\(/,
      `Found fragile reflection InvokeMember call in ${filePath}`,
    );
  }

  await assert.rejects(
    () => execFileAsync(process.execPath, [cliPath, 'unknown-cmd']),
    /inspect-msi/,
  );
  await assert.rejects(
    () => execFileAsync(process.execPath, [cliPath, 'inspect-msi', '--version', '6.0.0']),
    /--path is required/,
  );
  await assert.rejects(
    () => execFileAsync(process.execPath, [cliPath, 'inspect-msi', '--path', 'dummy.msi']),
    /--version is required/,
  );
  await assert.rejects(
    () => execFileAsync(process.execPath, [cliPath, 'inspect-msi', '--path', 'dummy.msi', '--version', 'bad']),
    /Invalid semantic version/,
  );

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'imd-inspect-cli-'));
  try {
    const truncated = path.join(tmpDir, 'truncated.msi');
    fs.writeFileSync(truncated, OLE_COMPOUND_MAGIC.subarray(0, 4));
    await assert.rejects(
      () =>
        execFileAsync(process.execPath, [
          cliPath,
          'inspect-msi',
          '--path',
          truncated,
          '--version',
          '6.0.0',
          '--skip-msi-metadata-check',
          'true',
        ]),
      /too small/,
    );

    const valid = path.join(tmpDir, "Intense's Test 6.0.0.msi");
    fs.writeFileSync(valid, Buffer.concat([OLE_COMPOUND_MAGIC, Buffer.alloc(64)]));
    const { stdout } = await execFileAsync(process.execPath, [
      cliPath,
      'inspect-msi',
      '--path',
      valid,
      '--version',
      '6.0.0',
      '--skip-msi-metadata-check',
      'true',
    ]);
    assert.match(stdout, /Verified MSI file:/);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test(
  'Windows COM helper reads real MSI Property table via inspect-msi and prepare-assets',
  { skip: process.platform !== 'win32' },
  async () => {
    const releaseDir = path.dirname(fileURLToPath(import.meta.url));
    const cliPath = path.join(releaseDir, 'cli.mjs');
    const helperPath = path.join(releaseDir, 'read-msi-metadata.ps1');
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "imd-win-com's "));
    const creatorScript = path.join(tmpDir, 'create-msi.ps1');
    fs.writeFileSync(
      creatorScript,
      [
        'param([string]$Path, [string]$JsonProps)',
        "$ErrorActionPreference = 'Stop'",
        '$props = $JsonProps | ConvertFrom-Json',
        '$inst = New-Object -ComObject WindowsInstaller.Installer',
        '$db = $null',
        '$view = $null',
        'try {',
        '  $db = $inst.OpenDatabase($Path, [int]3)',
        '  $view = $db.OpenView("CREATE TABLE `Property` (`Property` CHAR(72) NOT NULL, `Value` LONGCHAR NOT NULL LOCALIZABLE PRIMARY KEY `Property`)")',
        '  $view.Execute()',
        '  $view.Close()',
        '  [void][System.Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)',
        '  $view = $null',
        '  foreach ($p in $props.PSObject.Properties) {',
        '    $v = $db.OpenView("INSERT INTO `Property` (`Property`, `Value`) VALUES (\'$($p.Name)\', \'$($p.Value)\')")',
        '    $v.Execute()',
        '    $v.Close()',
        '    [void][System.Runtime.InteropServices.Marshal]::FinalReleaseComObject($v)',
        '  }',
        '  $db.Commit()',
        '} finally {',
        '  if ($null -ne $view) { [void][System.Runtime.InteropServices.Marshal]::FinalReleaseComObject($view) }',
        '  if ($null -ne $db) { [void][System.Runtime.InteropServices.Marshal]::FinalReleaseComObject($db) }',
        '  if ($null -ne $inst) { [void][System.Runtime.InteropServices.Marshal]::FinalReleaseComObject($inst) }',
        '}',
      ].join('\n'),
      'utf8',
    );

    const createMsi = async (fileName, props) => {
      const msiPath = path.join(tmpDir, fileName);
      await execFileAsync('pwsh', [
        '-NoProfile',
        '-NonInteractive',
        '-File',
        creatorScript,
        '-Path',
        msiPath,
        '-JsonProps',
        JSON.stringify(props),
      ]);
      return msiPath;
    };

    try {
      const validMsi = await createMsi("Intense's Media Downloader_6.0.0_x64.msi", {
        ProductName: 'Intense Media Downloader',
        Manufacturer: 'Intense Softwares',
        ProductVersion: '6.0.0',
        UpgradeCode: MICROSOFT_STORE_UPGRADE_CODE,
      });

      const okRes = await execFileAsync(process.execPath, [
        cliPath,
        'inspect-msi',
        '--path',
        validMsi,
        '--version',
        '6.0.0',
      ]);
      assert.match(okRes.stdout, /Verified MSI file:/);
      assert.match(okRes.stdout, /Verified MSI metadata:/);
      assert.match(okRes.stdout, /ProductName="Intense Media Downloader"/);
      assert.match(okRes.stdout, /ProductVersion="6\.0\.0"/);

      await assert.rejects(
        () =>
          execFileAsync(process.execPath, [
            cliPath,
            'inspect-msi',
            '--path',
            validMsi,
            '--version',
            '6.0.1',
          ]),
        /ProductVersion mismatch/,
      );

      const fourPartMsi = await createMsi('FourPart_6.0.0.0.msi', {
        ProductName: 'Intense Media Downloader',
        Manufacturer: 'Intense Softwares',
        ProductVersion: '6.0.0.0',
        UpgradeCode: MICROSOFT_STORE_UPGRADE_CODE,
      });
      const fourPartRes = await execFileAsync(process.execPath, [
        cliPath,
        'inspect-msi',
        '--path',
        fourPartMsi,
        '--version',
        '6.0.0',
      ]);
      assert.match(fourPartRes.stdout, /ProductVersion="6\.0\.0\.0"/);

      const missingPropMsi = await createMsi('MissingUpgradeCode_6.0.0.msi', {
        ProductName: 'Intense Media Downloader',
        Manufacturer: 'Intense Softwares',
        ProductVersion: '6.0.0',
      });
      await assert.rejects(
        () =>
          execFileAsync(process.execPath, [
            cliPath,
            'inspect-msi',
            '--path',
            missingPropMsi,
            '--version',
            '6.0.0',
          ]),
        /missing required property 'UpgradeCode'/,
      );

      // Direct helper check on missing path writes diagnostics to stderr and nothing to stdout.
      await assert.rejects(
        () =>
          execFileAsync('pwsh', [
            '-NoProfile',
            '-NonInteractive',
            '-File',
            helperPath,
            '-Path',
            path.join(tmpDir, 'does-not-exist.msi'),
          ]),
        (err) => err.stdout.trim() === '' && /not found/i.test(err.stderr),
      );

      // prepare-assets end-to-end on Windows WITHOUT --skip-msi-metadata-check.
      const nsisDir = path.join(tmpDir, 'nsis');
      const msiDir = path.join(tmpDir, 'msi');
      const outDir = path.join(tmpDir, 'out');
      fs.mkdirSync(nsisDir, { recursive: true });
      fs.mkdirSync(msiDir, { recursive: true });
      fs.writeFileSync(path.join(nsisDir, 'Intense Media Downloader_6.0.0_x64-setup.exe'), 'NSIS_EXE');
      fs.writeFileSync(path.join(nsisDir, 'Intense Media Downloader_6.0.0_x64-setup.exe.sig'), 'mock-sig');
      const portableZip = path.join(tmpDir, 'portable.zip');
      fs.writeFileSync(portableZip, 'PORTABLE_ZIP');
      fs.copyFileSync(validMsi, path.join(msiDir, 'Intense Media Downloader_6.0.0_x64_en-US.msi'));

      const prepRes = await execFileAsync(
        process.execPath,
        [
          cliPath,
          'prepare-assets',
          '--version',
          '6.0.0',
          '--source-sha',
          '4'.repeat(40),
          '--installer-dir',
          nsisDir,
          '--portable-zip',
          portableZip,
          '--msi-dir',
          msiDir,
          '--msi-signed',
          'false',
          '--out-dir',
          outDir,
        ],
        { env: { ...process.env, GITHUB_TOKEN: '' } },
      );
      assert.match(prepRes.stdout, /Verified MSI metadata:/);
      assert.ok(fs.existsSync(path.join(outDir, assetNamesForVersion('6.0.0').storeMsiUnsigned)));
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  },
);
