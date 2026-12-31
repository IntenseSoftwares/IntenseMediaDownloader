import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  APP_NAME,
  DEFAULT_OWNER,
  DEFAULT_REPO,
  RELEASE_BUMP_COMMIT_PREFIX,
  VERSION_FILES,
  assetNamesForVersion,
  buildLatestJson,
  buildReleaseNotes,
  compareSemver,
  computeReleasePlan,
  createGitHubClient,
  extractSourceCommitFromBody,
  findStoreMsiAsset,
  formatSha256Sums,
  formatTag,
  hasCompleteReleaseAssets,
  isValidMsiFile,
  normalizeVersion,
  readRepoVersions,
  sha256File,
  shouldRequireStoreMsi,
  storeMsiAssetName,
  syncVersionInRepo,
  validateLatestJson,
  validateMsiMetadata,
  validateSigningConfig,
  verifyVersionInRepo,
} from './release-lib.mjs';

function parseArgs(argv) {
  const [command, ...rest] = argv;
  const flags = {};
  for (let i = 0; i < rest.length; i += 1) {
    const token = rest[i];
    if (!token.startsWith('--')) continue;
    const key = token.slice(2);
    const next = rest[i + 1];
    if (next === undefined || next.startsWith('--')) {
      flags[key] = true;
    } else {
      flags[key] = next;
      i += 1;
    }
  }
  return { command, flags };
}

function writeOutput(key, value) {
  const outPath = process.env.GITHUB_OUTPUT;
  const str = String(value ?? '');
  if (!outPath) return;
  if (str.includes('\n')) {
    const delim = `EOF_${Date.now()}`;
    fs.appendFileSync(outPath, `${key}<<${delim}\n${str}\n${delim}\n`, 'utf8');
  } else {
    fs.appendFileSync(outPath, `${key}=${str}\n`, 'utf8');
  }
}

function runGit(args, { cwd = process.cwd(), allowFail = false } = {}) {
  try {
    return execFileSync('git', args, {
      cwd,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
    }).trim();
  } catch (err) {
    if (allowFail) return null;
    const stderr = err?.stderr ? String(err.stderr).trim() : '';
    throw new Error(`git ${args.join(' ')} failed: ${stderr || err.message}`);
  }
}

function repoCoords() {
  const full = process.env.GITHUB_REPOSITORY || `${DEFAULT_OWNER}/${DEFAULT_REPO}`;
  const [owner, repo] = full.split('/');
  return { owner: owner || DEFAULT_OWNER, repo: repo || DEFAULT_REPO };
}

function listLocalGitTags() {
  const raw = runGit(
    ['for-each-ref', 'refs/tags', '--format=%(refname:short)%x1f%(objectname)%x1f%(*objectname)%x1f%(contents)%x1e'],
    { allowFail: true },
  );
  if (!raw) return [];
  const tags = [];
  for (const record of raw.split('\x1e')) {
    const trimmed = record.trim();
    if (!trimmed) continue;
    const [name, objSha, peeledSha, ...msgParts] = trimmed.split('\x1f');
    const sha = (peeledSha || objSha || '').trim();
    let message = msgParts.join('\x1f').trim();
    if (!message && sha) {
      message = runGit(['log', '-1', '--format=%B', sha], { allowFail: true }) || '';
    }
    if (name) {
      tags.push({ name: name.trim(), sha, message });
    }
  }
  return tags;
}

function collectCommitsSince(previousTag, targetSha) {
  const range = previousTag ? `${previousTag}..${targetSha}` : targetSha;
  const args = ['log', range, '--no-merges', '--format=%s%x1f%b%x1e'];
  if (!previousTag) {
    args.push('-n', '30');
  }
  const raw = runGit(args, { allowFail: true });
  if (!raw) return [];
  const commits = [];
  for (const rec of raw.split('\x1e')) {
    const trimmed = rec.trim();
    if (!trimmed) continue;
    const [subject, ...bodyParts] = trimmed.split('\x1f');
    commits.push({ subject: (subject || '').trim(), body: bodyParts.join('\x1f').trim() });
  }
  return commits;
}

function findNsisArtifacts(installerDir, version) {
  if (!fs.existsSync(installerDir)) {
    throw new Error(`NSIS installer directory does not exist: ${installerDir}`);
  }
  const files = fs.readdirSync(installerDir);
  const installers = files.filter((f) => f.endsWith('-setup.exe'));
  const matching = installers.filter((f) => f.includes(version));
  const candidates = matching.length > 0 ? matching : installers;
  if (candidates.length !== 1) {
    throw new Error(
      `Expected exactly 1 NSIS installer (*-setup.exe) for version ${version} in ${installerDir}, found: ${candidates.join(', ') || 'none'}`,
    );
  }
  const exePath = path.join(installerDir, candidates[0]);
  const sigPath = `${exePath}.sig`;
  if (!fs.existsSync(sigPath)) {
    throw new Error(`Missing updater signature file: ${sigPath}`);
  }
  if (fs.statSync(exePath).size <= 0) {
    throw new Error(`Generated installer is empty: ${exePath}`);
  }
  const signature = fs.readFileSync(sigPath, 'utf8').trim();
  if (!signature) {
    throw new Error(`Generated signature file is empty: ${sigPath}`);
  }
  return { exePath, sigPath, signature };
}

const MSI_METADATA_HELPER_PATH = path.join(
  path.dirname(fileURLToPath(import.meta.url)),
  'read-msi-metadata.ps1',
);

function formatMsiMetadataSummary(metadata) {
  return `ProductName="${metadata.ProductName}", Manufacturer="${metadata.Manufacturer}", ProductVersion="${metadata.ProductVersion}", UpgradeCode="${metadata.UpgradeCode}"`;
}

function readMsiPropertiesWindows(msiPath) {
  const resolvedMsiPath = path.resolve(msiPath);
  if (!fs.existsSync(MSI_METADATA_HELPER_PATH)) {
    throw new Error(`MSI metadata helper script is missing: ${MSI_METADATA_HELPER_PATH}`);
  }
  let out;
  try {
    out = execFileSync(
      'pwsh',
      ['-NoProfile', '-NonInteractive', '-File', MSI_METADATA_HELPER_PATH, '-Path', resolvedMsiPath],
      {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'pipe'],
      },
    ).trim();
  } catch (err) {
    const stderr = err?.stderr ? String(err.stderr).trim() : '';
    const stdout = err?.stdout ? String(err.stdout).trim() : '';
    const detail = stderr || stdout || err.message;
    throw new Error(`Failed to inspect MSI metadata for ${resolvedMsiPath}: ${detail}`);
  }
  let parsed;
  try {
    parsed = JSON.parse(out);
  } catch (err) {
    throw new Error(
      `MSI metadata helper returned invalid JSON for ${resolvedMsiPath}: ${err.message} (output: ${out.slice(0, 300)})`,
    );
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error(`MSI metadata helper must return a JSON object for ${resolvedMsiPath}.`);
  }
  return parsed;
}

function inspectMsiFile(
  msiPath,
  version,
  { skipMetadataCheck = false, requireMetadataOnNonWindows = false } = {},
) {
  const resolvedPath = path.resolve(msiPath);
  const valid = isValidMsiFile(resolvedPath);
  if (!valid.ok) {
    throw new Error(valid.reason);
  }
  let metadata = null;
  if (!skipMetadataCheck) {
    if (process.platform === 'win32') {
      metadata = readMsiPropertiesWindows(resolvedPath);
      const metaCheck = validateMsiMetadata(metadata, { expectedVersion: version });
      if (!metaCheck.ok) {
        throw new Error(`Microsoft Store MSI metadata validation failed:\n${metaCheck.errors.join('\n')}`);
      }
    } else if (requireMetadataOnNonWindows) {
      throw new Error(
        'MSI metadata inspection requires Windows (WindowsInstaller.Installer COM API).',
      );
    }
  }
  return { msiPath: resolvedPath, size: valid.size, metadata };
}

function findStoreMsiArtifacts(msiDir, version, { skipMetadataCheck = false } = {}) {
  if (!fs.existsSync(msiDir)) {
    throw new Error(`Microsoft Store MSI directory does not exist: ${msiDir}`);
  }
  const files = fs.readdirSync(msiDir).filter((f) => f.toLowerCase().endsWith('.msi'));
  const matching = files.filter((f) => f.includes(version));
  const candidates = matching.length > 0 ? matching : files;
  if (candidates.length !== 1) {
    throw new Error(
      `Expected exactly 1 Microsoft Store MSI (*.msi) for version ${version} in ${msiDir}, found: ${candidates.join(', ') || 'none'}`,
    );
  }
  const msiPath = path.join(msiDir, candidates[0]);
  return inspectMsiFile(msiPath, version, { skipMetadataCheck });
}

async function cmdInspectMsi(flags) {
  const msiPathFlag = flags.path && flags.path !== true ? String(flags.path).trim() : '';
  if (!msiPathFlag) {
    throw new Error('--path is required for inspect-msi.');
  }
  const versionFlag = flags.version && flags.version !== true ? String(flags.version).trim() : '';
  if (!versionFlag) {
    throw new Error('--version is required for inspect-msi.');
  }
  const version = normalizeVersion(versionFlag);
  const skipMetadataCheck = String(flags['skip-msi-metadata-check'] ?? 'false').toLowerCase() === 'true';
  const { msiPath, size, metadata } = inspectMsiFile(msiPathFlag, version, {
    skipMetadataCheck,
    requireMetadataOnNonWindows: true,
  });
  console.log(`Verified MSI file: ${msiPath} (${size} bytes)`);
  if (metadata) {
    console.log(`Verified MSI metadata: ${formatMsiMetadataSummary(metadata)}`);
  }
}

function contentTypeForAsset(name) {
  if (name.endsWith('.json')) return 'application/json';
  if (name.endsWith('.md')) return 'text/markdown; charset=utf-8';
  if (name.endsWith('.txt') || name.endsWith('.sig')) return 'text/plain; charset=utf-8';
  if (name.endsWith('.zip')) return 'application/zip';
  if (name.endsWith('.msi')) return 'application/x-msi';
  if (name.endsWith('.exe')) return 'application/vnd.microsoft.portable-executable';
  return 'application/octet-stream';
}

async function cmdPreflight() {
  const tauriConfPath = path.resolve('src-tauri/tauri.conf.json');
  const tauriConfig = JSON.parse(fs.readFileSync(tauriConfPath, 'utf8'));
  const res = validateSigningConfig({
    privateKey: process.env.TAURI_SIGNING_PRIVATE_KEY,
    privateKeyPassword: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD,
    tauriConfig,
  });

  for (const w of res.warnings) {
    console.log(`::warning::${w}`);
  }
  if (!res.ok) {
    console.error('::error::Release signing preflight failed:');
    for (const e of res.errors) {
      console.error(`::error::${e}`);
    }
    process.exit(1);
  }
  console.log('Signing preflight passed (private key secret present and updater pubkey configured).');
}

async function cmdPlan(flags) {
  const sourceSha = String(flags['source-sha'] || process.env.GITHUB_SHA || '').trim();
  if (!sourceSha) throw new Error('--source-sha is required.');

  const { owner, repo } = repoCoords();
  const gh = createGitHubClient({ token: process.env.GITHUB_TOKEN, owner, repo });

  const { highest: repoVersion, warnings } = readRepoVersions(process.cwd());
  for (const w of warnings) console.log(`::warning::${w}`);

  runGit(['fetch', 'origin', '--tags', '--force'], { allowFail: true });
  const gitTags = listLocalGitTags();
  const releases = await gh.listReleases();

  // Strictly validate latest.json only for published stable releases matching this source SHA (O(1) API calls).
  const normalizedSha = sourceSha.toLowerCase();
  const releaseManifestChecks = {};
  for (const r of releases) {
    if (!r || r.draft || r.prerelease) continue;
    if (extractSourceCommitFromBody(r.body) !== normalizedSha) continue;
    const tagClean = String(r.tag_name || '').replace(/^[vV]/, '');
    if (!/^\d+\.\d+\.\d+$/.test(tagClean)) continue;
    const names = assetNamesForVersion(tagClean);
    const manifestAsset = (r.assets || []).find((a) => a.name === names.updaterManifest);
    const sigAsset = (r.assets || []).find((a) => a.name === names.signature);
    if (!manifestAsset || !sigAsset) {
      releaseManifestChecks[r.id] = { ok: false, errors: ['Missing latest.json or .sig asset'] };
      continue;
    }
    try {
      const [manifestText, sigText] = await Promise.all([
        gh.downloadAssetText(manifestAsset.id),
        gh.downloadAssetText(sigAsset.id),
      ]);
      const parsed = JSON.parse(manifestText);
      releaseManifestChecks[r.id] = validateLatestJson(parsed, {
        expectedVersion: tagClean,
        expectedSignature: sigText,
        expectedAssetName: names.installer,
        owner,
        repo,
      });
    } catch (err) {
      releaseManifestChecks[r.id] = { ok: false, errors: [err.message] };
    }
  }

  const plan = computeReleasePlan({
    sourceSha,
    repoVersion,
    releases,
    gitTags,
    releaseManifestChecks,
  });

  console.log(`Release plan: action=${plan.action}, version=${plan.version}, tag=${plan.tag}`);
  console.log(`Reason: ${plan.reason}`);
  if (plan.previousStableTag) console.log(`Previous stable tag: ${plan.previousStableTag}`);
  if (plan.checkoutRef) console.log(`Recovery checkout ref: ${plan.checkoutRef}`);

  writeOutput('action', plan.action);
  writeOutput('version', plan.version);
  writeOutput('tag', plan.tag);
  writeOutput('release_id', plan.releaseId ?? '');
  writeOutput('previous_tag', plan.previousStableTag ?? '');
  writeOutput('checkout_ref', plan.checkoutRef ?? '');
  writeOutput('is_latest_stable', plan.isLatestStable === false ? 'false' : 'true');
  writeOutput('reason', plan.reason);
}

async function cmdSyncVersion(flags) {
  const version = normalizeVersion(flags.version);
  const res = syncVersionInRepo(process.cwd(), version);
  console.log(`Synchronized version to ${res.version}. Updated: ${res.updatedFiles.join(', ') || '(already in sync)'}`);
}

async function cmdVerifyVersion(flags) {
  const version = normalizeVersion(flags.version);
  const res = verifyVersionInRepo(process.cwd(), version);
  if (!res.ok) {
    throw new Error(`Version mismatch:\n${res.mismatches.join('\n')}`);
  }
  console.log(`All version files verified at ${version}.`);
}

function configureGitBot(cwd) {
  runGit(['config', 'user.name', 'github-actions[bot]'], { cwd });
  runGit(['config', 'user.email', '41898282+github-actions[bot]@users.noreply.github.com'], { cwd });
}

function stageVersionFiles(cwd) {
  const existing = VERSION_FILES.filter((rel) => fs.existsSync(path.join(cwd, rel)));
  if (existing.length === 0) return;
  runGit(['add', '--', ...existing], { cwd });
}

function pushMainVersionSync({ version, sourceSha }) {
  const maxAttempts = 5;
  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    runGit(['fetch', 'origin', 'main']);
    const remoteSha = runGit(['rev-parse', 'origin/main']);
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'imd-sync-main-'));
    try {
      runGit(['worktree', 'add', '--detach', tmpDir, remoteSha]);
      configureGitBot(tmpDir);
      const { highest } = readRepoVersions(tmpDir);
      if (compareSemver(highest, version) >= 0) {
        console.log(`origin/main is already at version ${highest} (>= ${version}); skipping version sync push.`);
        return;
      }
      syncVersionInRepo(tmpDir, version);
      stageVersionFiles(tmpDir);
      const diff = runGit(['diff', '--cached', '--name-only'], { cwd: tmpDir });
      if (!diff) {
        console.log(`origin/main already has synchronized version files for ${version}.`);
        return;
      }
      runGit(
        [
          'commit',
          '-m',
          `${RELEASE_BUMP_COMMIT_PREFIX}${version} [skip ci]`,
          '-m',
          `Source-Commit: ${sourceSha.toLowerCase()}`,
        ],
        { cwd: tmpDir },
      );
      const pushed = runGit(['push', 'origin', 'HEAD:refs/heads/main'], { cwd: tmpDir, allowFail: true });
      if (pushed !== null) {
        console.log(`Synced version ${version} onto origin/main (attempt ${attempt}).`);
        return;
      }
      console.log(`::warning::Push to origin/main raced on attempt ${attempt}; retrying...`);
    } finally {
      runGit(['worktree', 'remove', '--force', tmpDir], { allowFail: true });
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  }
  console.log(
    `::warning::Could not advance origin/main version metadata to ${version} after ${maxAttempts} retries. Tag ${formatTag(version)} still points to the exact versioned commit.`,
  );
}

async function cmdCommitAndTag(flags) {
  const version = normalizeVersion(flags.version);
  const tag = formatTag(version);
  const sourceSha = String(flags['source-sha'] || process.env.GITHUB_SHA || '').trim().toLowerCase();
  const action = String(flags.action || 'new');
  if (!sourceSha) throw new Error('--source-sha is required.');

  configureGitBot(process.cwd());
  runGit(['fetch', 'origin', 'main', '--tags', '--force']);

  // If recovering an existing tag/release whose tag already exists on origin, keep that exact tag commit.
  const existingTagSha = runGit(['rev-list', '-n', '1', `refs/tags/${tag}`], { allowFail: true });
  if (existingTagSha && ['recover-published', 'recover-draft', 'recover-tag'].includes(action)) {
    console.log(`Reusing existing tag ${tag} pointing to ${existingTagSha}.`);
    writeOutput('versioned_sha', existingTagSha);
    return;
  }
  if (existingTagSha) {
    throw new Error(`Refusing to reuse existing tag ${tag} (points to ${existingTagSha}).`);
  }

  // Commit version metadata directly on top of the validated source commit so tag v<ver> matches the binary 1:1.
  const headSha = runGit(['rev-parse', 'HEAD']).toLowerCase();
  stageVersionFiles(process.cwd());
  const staged = runGit(['diff', '--cached', '--name-only']);
  let versionedSha = headSha;
  if (staged) {
    runGit([
      'commit',
      '-m',
      `${RELEASE_BUMP_COMMIT_PREFIX}${version} [skip ci]`,
      '-m',
      `Source-Commit: ${sourceSha}`,
    ]);
    versionedSha = runGit(['rev-parse', 'HEAD']).toLowerCase();
    console.log(`Created versioned commit ${versionedSha} on top of ${headSha}.`);
  } else {
    console.log(`Version files already at ${version} in commit ${headSha}; tagging it directly.`);
  }

  // Fast-forward main when no newer commits arrived during the build; otherwise push tag and sync main safely.
  const remoteMainSha = runGit(['rev-parse', 'origin/main']).toLowerCase();
  if (remoteMainSha === headSha && versionedSha !== headSha) {
    const ffPush = runGit(['push', 'origin', `${versionedSha}:refs/heads/main`], { allowFail: true });
    if (ffPush !== null) {
      console.log(`Fast-forwarded origin/main to ${versionedSha}.`);
    } else {
      console.log('origin/main moved concurrently; will sync version metadata cleanly after tagging.');
      pushMainVersionSync({ version, sourceSha });
    }
  } else if (remoteMainSha !== headSha) {
    console.log(`origin/main moved from ${headSha} to ${remoteMainSha} during build; syncing version metadata separately.`);
    pushMainVersionSync({ version, sourceSha });
  }

  runGit(['tag', '-a', tag, versionedSha, '-m', `${APP_NAME} ${tag}\n\nSource-Commit: ${sourceSha}`]);
  runGit(['push', 'origin', `refs/tags/${tag}`]);
  console.log(`Pushed tag ${tag} -> ${versionedSha}.`);
  writeOutput('versioned_sha', versionedSha);
}

async function cmdPrepareAssets(flags) {
  const version = normalizeVersion(flags.version);
  const tag = formatTag(version);
  const sourceSha = String(flags['source-sha'] || process.env.GITHUB_SHA || '').trim().toLowerCase();
  const previousTag = flags['prev-tag'] && flags['prev-tag'] !== true ? String(flags['prev-tag']).trim() : null;
  const installerDir = path.resolve(String(flags['installer-dir'] || 'src-tauri/target/release/bundle/nsis'));
  const portableZipSrc = path.resolve(String(flags['portable-zip']));
  const msiDirFlag = flags['msi-dir'] && flags['msi-dir'] !== true ? String(flags['msi-dir']).trim() : '';
  const requireStoreMsi = shouldRequireStoreMsi(version, msiDirFlag ? true : undefined);
  const storeMsiSigned = String(flags['msi-signed'] ?? 'false').toLowerCase() === 'true';
  const skipMsiMeta = String(flags['skip-msi-metadata-check'] ?? 'false').toLowerCase() === 'true';
  const outDir = path.resolve(String(flags['out-dir']));
  const { owner, repo } = repoCoords();
  const names = assetNamesForVersion(version);

  fs.rmSync(outDir, { recursive: true, force: true });
  fs.mkdirSync(outDir, { recursive: true });

  const { exePath, sigPath, signature } = findNsisArtifacts(installerDir, version);
  if (!fs.existsSync(portableZipSrc) || fs.statSync(portableZipSrc).size <= 0) {
    throw new Error(`Portable ZIP is missing or empty: ${portableZipSrc}`);
  }

  let msiAssetName = null;
  if (requireStoreMsi) {
    const msiDir = path.resolve(msiDirFlag || 'src-tauri/target/release/bundle/msi');
    const { msiPath, metadata } = findStoreMsiArtifacts(msiDir, version, { skipMetadataCheck: skipMsiMeta });
    msiAssetName = storeMsiAssetName(version, { signed: storeMsiSigned });
    fs.copyFileSync(msiPath, path.join(outDir, msiAssetName));
    if (metadata) {
      console.log(`Verified MSI metadata: ${formatMsiMetadataSummary(metadata)}`);
    }
  }

  const destInstaller = path.join(outDir, names.installer);
  const destInstallerLatest = path.join(outDir, names.installerLatest);
  const destSig = path.join(outDir, names.signature);
  const destPortable = path.join(outDir, names.portableZip);
  const destPortableLatest = path.join(outDir, names.portableZipLatest);
  const destNotes = path.join(outDir, names.releaseNotes);
  const destManifest = path.join(outDir, names.updaterManifest);
  const destSums = path.join(outDir, names.checksums);

  fs.copyFileSync(exePath, destInstaller);
  fs.copyFileSync(exePath, destInstallerLatest);
  fs.copyFileSync(sigPath, destSig);
  fs.copyFileSync(portableZipSrc, destPortable);
  fs.copyFileSync(portableZipSrc, destPortableLatest);

  // Build release notes combining GitHub Release Notes API (PRs/contributors) + filtered commits.
  let githubGeneratedBody = '';
  if (process.env.GITHUB_TOKEN) {
    try {
      const gh = createGitHubClient({ token: process.env.GITHUB_TOKEN, owner, repo });
      const generated = await gh.generateReleaseNotes({
        tagName: tag,
        targetCommitish: sourceSha,
        previousTagName: previousTag || undefined,
      });
      githubGeneratedBody = generated?.body || '';
    } catch (err) {
      console.log(`::warning::GitHub generateReleaseNotes API unavailable (${err.message}); falling back to commit-based notes.`);
    }
  }

  const commits = collectCommitsSince(previousTag, sourceSha);
  const notes = buildReleaseNotes({
    version,
    sourceSha,
    previousTag,
    commits,
    githubGeneratedBody,
    includeStoreMsi: requireStoreMsi,
    storeMsiSigned,
    owner,
    repo,
  });
  fs.writeFileSync(destNotes, notes, 'utf8');

  const manifest = buildLatestJson({
    version,
    notes,
    signature,
    owner,
    repo,
    installerAssetName: names.installer,
  });
  const manifestValidation = validateLatestJson(manifest, {
    expectedVersion: version,
    expectedSignature: signature,
    expectedAssetName: names.installer,
    owner,
    repo,
  });
  if (!manifestValidation.ok) {
    throw new Error(`Generated latest.json failed validation:\n${manifestValidation.errors.join('\n')}`);
  }
  fs.writeFileSync(destManifest, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');

  const checksumTargets = [
    names.installer,
    names.installerLatest,
    names.signature,
    names.portableZip,
    names.portableZipLatest,
    ...(msiAssetName ? [msiAssetName] : []),
    names.updaterManifest,
    names.releaseNotes,
  ];
  const sums = checksumTargets.map((name) => ({
    name,
    sha256: sha256File(path.join(outDir, name)),
  }));
  fs.writeFileSync(destSums, formatSha256Sums(sums), 'utf8');

  console.log(`Prepared release assets in ${outDir}:`);
  for (const f of fs.readdirSync(outDir).sort()) {
    const size = fs.statSync(path.join(outDir, f)).size;
    console.log(`  - ${f} (${size} bytes)`);
  }
}

async function cmdPublish(flags) {
  const version = normalizeVersion(flags.version);
  const tag = formatTag(version);
  const sourceSha = String(flags['source-sha'] || process.env.GITHUB_SHA || '').trim().toLowerCase();
  const versionedSha = String(flags['versioned-sha'] || sourceSha).trim().toLowerCase();
  const assetsDir = path.resolve(String(flags['assets-dir']));
  const existingReleaseId =
    flags['release-id'] && flags['release-id'] !== true && String(flags['release-id']).trim()
      ? Number(flags['release-id'])
      : null;
  const isLatestStable = String(flags['is-latest-stable'] ?? 'true') !== 'false';
  const names = assetNamesForVersion(version);
  const { owner, repo } = repoCoords();
  const gh = createGitHubClient({ token: process.env.GITHUB_TOKEN, owner, repo });

  const notes = fs.readFileSync(path.join(assetsDir, names.releaseNotes), 'utf8');
  const expectedSig = fs.readFileSync(path.join(assetsDir, names.signature), 'utf8').trim();
  const localManifest = JSON.parse(fs.readFileSync(path.join(assetsDir, names.updaterManifest), 'utf8'));
  const localCheck = validateLatestJson(localManifest, {
    expectedVersion: version,
    expectedSignature: expectedSig,
    expectedAssetName: names.installer,
    owner,
    repo,
  });
  if (!localCheck.ok) {
    throw new Error(`Refusing to publish invalid latest.json:\n${localCheck.errors.join('\n')}`);
  }

  // Stage into a draft release first (or update existing incomplete release) so public users never see partial assets.
  let release;
  if (existingReleaseId) {
    release = await gh.getRelease(existingReleaseId);
    console.log(`Reusing existing release id=${release.id} (${release.tag_name}, draft=${release.draft}).`);
    await gh.updateRelease(release.id, {
      name: `${APP_NAME} ${tag}`,
      body: notes,
      prerelease: false,
    });
  } else {
    // Double-check no release for this tag already exists (race guard).
    const all = await gh.listReleases();
    const byTag = all.find((r) => r.tag_name === tag);
    if (byTag) {
      release = byTag;
      console.log(`Found existing release for ${tag} (id=${release.id}, draft=${release.draft}).`);
      await gh.updateRelease(release.id, {
        name: `${APP_NAME} ${tag}`,
        body: notes,
        prerelease: false,
      });
    } else {
      release = await gh.createRelease({
        tag_name: tag,
        target_commitish: versionedSha,
        name: `${APP_NAME} ${tag}`,
        body: notes,
        draft: true,
        prerelease: false,
        generate_release_notes: false,
      });
      console.log(`Created staging draft release id=${release.id} for ${tag}.`);
    }
  }

  // Upload all required assets cleanly, replacing any stale asset with the same name.
  // Stable versionless aliases are uploaded alongside versioned files when present so README direct links never break.
  const localFiles = fs.readdirSync(assetsDir);
  const localMsiMatch = findStoreMsiAsset(
    localFiles.map((name) => ({ name, size: fs.statSync(path.join(assetsDir, name)).size })),
    version,
  );
  const requireStoreMsi = shouldRequireStoreMsi(version, localMsiMatch ? true : undefined);
  if (requireStoreMsi && !localMsiMatch) {
    throw new Error(
      `Required Microsoft Store MSI asset is missing from ${assetsDir} (expected ${names.storeMsi} or ${names.storeMsiUnsigned}).`,
    );
  }
  if (localMsiMatch?.duplicate) {
    throw new Error(`Found both signed and unsigned Microsoft Store MSI files in ${assetsDir}; refuse to upload ambiguous assets.`);
  }
  const stagedMsiName = localMsiMatch?.asset.name ?? null;
  if (stagedMsiName) {
    const validMsi = isValidMsiFile(path.join(assetsDir, stagedMsiName));
    if (!validMsi.ok) {
      throw new Error(validMsi.reason);
    }
  }

  const uploadOrder = [
    names.installer,
    names.installerLatest,
    names.signature,
    names.portableZip,
    names.portableZipLatest,
    ...(stagedMsiName ? [stagedMsiName] : []),
    names.releaseNotes,
    names.updaterManifest,
    names.checksums,
  ].filter((name) => {
    if (name === names.installerLatest || name === names.portableZipLatest) {
      return fs.existsSync(path.join(assetsDir, name));
    }
    return true;
  });
  const existingAssets = await gh.listReleaseAssets(release.id);
  for (const name of uploadOrder) {
    const filePath = path.join(assetsDir, name);
    if (!fs.existsSync(filePath) || fs.statSync(filePath).size <= 0) {
      throw new Error(`Required release asset missing or empty: ${filePath}`);
    }
    const stale = existingAssets.find((a) => a.name === name);
    if (stale) {
      console.log(`Replacing existing asset ${name} (id=${stale.id})...`);
      await gh.deleteAsset(stale.id);
    }
    console.log(`Uploading ${name}...`);
    await gh.uploadAsset(release, filePath, name, contentTypeForAsset(name));
  }

  // Verify uploaded assets and re-read latest.json from GitHub before publishing.
  const uploadedAssets = await gh.listReleaseAssets(release.id);
  const assetCheck = hasCompleteReleaseAssets(
    { assets: uploadedAssets },
    version,
    stagedMsiName ? { includeStoreMsi: true, storeMsiSigned: localMsiMatch.signed } : undefined,
  );
  if (!assetCheck.ok) {
    throw new Error(
      `Release verification failed before publish! Missing: [${assetCheck.missing.join(', ')}], Empty: [${assetCheck.empty.join(', ')}]`,
    );
  }
  if (stagedMsiName) {
    const localMsiPath = path.join(assetsDir, stagedMsiName);
    const localMsiSize = fs.statSync(localMsiPath).size;
    const localMsiSha = sha256File(localMsiPath);
    const remoteMsi = uploadedAssets.find((a) => a.name === stagedMsiName);
    if (!remoteMsi || remoteMsi.size !== localMsiSize) {
      throw new Error(
        `Uploaded MSI size mismatch for ${stagedMsiName}: local=${localMsiSize}, remote=${remoteMsi?.size ?? 'missing'}.`,
      );
    }
    if (typeof remoteMsi.digest === 'string' && remoteMsi.digest.startsWith('sha256:')) {
      const remoteSha = remoteMsi.digest.slice('sha256:'.length).trim().toLowerCase();
      if (remoteSha !== localMsiSha) {
        throw new Error(
          `Uploaded MSI SHA-256 mismatch for ${stagedMsiName}: local=${localMsiSha}, remote=${remoteSha}.`,
        );
      }
      console.log(`Verified uploaded MSI SHA-256 digest: ${localMsiSha}`);
    } else {
      console.log(`Verified uploaded MSI size: ${remoteMsi.size} bytes (local SHA-256: ${localMsiSha}).`);
    }
  }
  const uploadedManifestAsset = uploadedAssets.find((a) => a.name === names.updaterManifest);
  const uploadedSigAsset = uploadedAssets.find((a) => a.name === names.signature);
  const [remoteManifestText, remoteSigText] = await Promise.all([
    gh.downloadAssetText(uploadedManifestAsset.id),
    gh.downloadAssetText(uploadedSigAsset.id),
  ]);
  const remoteCheck = validateLatestJson(JSON.parse(remoteManifestText), {
    expectedVersion: version,
    expectedSignature: remoteSigText,
    expectedAssetName: names.installer,
    owner,
    repo,
  });
  if (!remoteCheck.ok) {
    throw new Error(`Uploaded latest.json failed post-upload validation:\n${remoteCheck.errors.join('\n')}`);
  }

  // Publish immediately (never leave release in draft status).
  const published = await gh.updateRelease(release.id, {
    name: `${APP_NAME} ${tag}`,
    body: notes,
    draft: false,
    prerelease: false,
    make_latest: isLatestStable ? 'true' : 'false',
  });
  console.log(`Published GitHub Release ${published.tag_name}: ${published.html_url}`);
  writeOutput('release_url', published.html_url);
  writeOutput('release_id', published.id);
}

async function main() {
  const { command, flags } = parseArgs(process.argv.slice(2));
  switch (command) {
    case 'preflight':
      await cmdPreflight();
      break;
    case 'plan':
      await cmdPlan(flags);
      break;
    case 'sync-version':
      await cmdSyncVersion(flags);
      break;
    case 'verify-version':
      await cmdVerifyVersion(flags);
      break;
    case 'commit-and-tag':
      await cmdCommitAndTag(flags);
      break;
    case 'inspect-msi':
      await cmdInspectMsi(flags);
      break;
    case 'prepare-assets':
      await cmdPrepareAssets(flags);
      break;
    case 'publish':
      await cmdPublish(flags);
      break;
    default:
      throw new Error(
        `Unknown command "${command}". Expected one of: preflight, plan, sync-version, verify-version, commit-and-tag, inspect-msi, prepare-assets, publish.`,
      );
  }
}

main().catch((err) => {
  console.error(`::error::${err.message}`);
  process.exit(1);
});
