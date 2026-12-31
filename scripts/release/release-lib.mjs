import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

export const APP_NAME = 'Intense Media Downloader';
export const DEFAULT_OWNER = 'IntenseSoftwares';
export const DEFAULT_REPO = 'IntenseMediaDownloader';
export const UNCONFIGURED_PUBKEY_MARKER = 'REPLACE_WITH_TAURI_UPDATER_PUBLIC_KEY';
export const SOURCE_COMMIT_MARKER_PREFIX = 'imd-source-commit:';
export const RELEASE_BUMP_COMMIT_PREFIX = 'chore(release): bump version to ';
export const UPDATER_LATEST_JSON_URL =
  `https://github.com/${DEFAULT_OWNER}/${DEFAULT_REPO}/releases/latest/download/latest.json`;

export const VERSION_FILES = [
  'package.json',
  'package-lock.json',
  'src-tauri/Cargo.toml',
  'src-tauri/Cargo.lock',
  'src-tauri/tauri.conf.json',
  'src-tauri/src/constants.rs',
  'src/App.svelte',
  'src/components/UpdaterPanel.svelte',
  'src/views/SettingsView.svelte',
  'Android/Uncensored/app/build.gradle.kts',
  'Android/Uncensored/app/src/main/java/com/intensesoftwares/intensemediadownloader/engine/SpotifyResolver.kt',
  'Android/PlayStore/app/build.gradle.kts',
  'Android/PlayStore/app/src/main/java/com/intensesoftwares/intensemediadownloader/playstore/engine/SpotifyResolver.kt',
];

const CORE_VERSION_FILES = [
  'package.json',
  'src-tauri/Cargo.toml',
  'src-tauri/tauri.conf.json',
  'src-tauri/src/constants.rs',
];

export const STABLE_INSTALLER_ALIAS = 'Intense-Media-Downloader-Windows-x64-setup.exe';
export const STABLE_PORTABLE_ALIAS = 'Intense-Media-Downloader-Windows-x64-Portable.zip';
export const MICROSOFT_STORE_MSI_MIN_VERSION = '6.0.0';
export const MICROSOFT_STORE_PRODUCT_NAME = 'Intense Media Downloader';
export const MICROSOFT_STORE_PUBLISHER = 'Intense Softwares';
export const MICROSOFT_STORE_UPGRADE_CODE = '{B6A67BB2-93B8-5421-A3F4-99169FEDFBBA}';
export const OLE_COMPOUND_MAGIC = Buffer.from([0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]);

export function assetNamesForVersion(version) {
  const clean = normalizeVersion(version);
  return {
    installer: `Intense-Media-Downloader-${clean}-Windows-x64-setup.exe`,
    installerLatest: STABLE_INSTALLER_ALIAS,
    signature: `Intense-Media-Downloader-${clean}-Windows-x64-setup.exe.sig`,
    portableZip: `Intense-Media-Downloader-${clean}-Windows-x64-Portable.zip`,
    portableZipLatest: STABLE_PORTABLE_ALIAS,
    storeMsi: `Intense-Media-Downloader-${clean}-Windows-x64-Microsoft-Store.msi`,
    storeMsiUnsigned: `Intense-Media-Downloader-${clean}-Windows-x64-Microsoft-Store-UNSIGNED.msi`,
    updaterManifest: 'latest.json',
    releaseNotes: `Intense-Media-Downloader-${clean}-Release-Notes.md`,
    checksums: 'SHA256SUMS.txt',
  };
}

export function shouldRequireStoreMsi(version, includeStoreMsi) {
  if (typeof includeStoreMsi === 'boolean') return includeStoreMsi;
  return compareSemver(normalizeVersion(version), MICROSOFT_STORE_MSI_MIN_VERSION) >= 0;
}

export function storeMsiAssetName(version, { signed = false } = {}) {
  const names = assetNamesForVersion(version);
  return signed ? names.storeMsi : names.storeMsiUnsigned;
}

export function findStoreMsiAsset(assets, version) {
  const names = assetNamesForVersion(version);
  const list = Array.isArray(assets) ? assets : [];
  const signed = list.find((a) => a && a.name === names.storeMsi);
  const unsigned = list.find((a) => a && a.name === names.storeMsiUnsigned);
  if (signed && unsigned) return { asset: signed, signed: true, duplicate: true };
  if (signed) return { asset: signed, signed: true, duplicate: false };
  if (unsigned) return { asset: unsigned, signed: false, duplicate: false };
  return null;
}

export function requiredAssetNames(version, { includeStoreMsi, storeMsiSigned } = {}) {
  const names = assetNamesForVersion(version);
  const list = [
    names.installer,
    names.signature,
    names.portableZip,
    names.updaterManifest,
    names.releaseNotes,
    names.checksums,
  ];
  if (shouldRequireStoreMsi(version, includeStoreMsi)) {
    list.push(storeMsiAssetName(version, { signed: Boolean(storeMsiSigned) }));
  }
  return list;
}

export function isValidMsiFile(filePath) {
  if (!fs.existsSync(filePath)) {
    return { ok: false, reason: `MSI file does not exist: ${filePath}` };
  }
  const stat = fs.statSync(filePath);
  if (!stat.isFile() || stat.size < OLE_COMPOUND_MAGIC.length) {
    return { ok: false, reason: `MSI file is empty or too small: ${filePath} (${stat.size} bytes)` };
  }
  const fd = fs.openSync(filePath, 'r');
  try {
    const header = Buffer.alloc(OLE_COMPOUND_MAGIC.length);
    const bytesRead = fs.readSync(fd, header, 0, header.length, 0);
    if (bytesRead < OLE_COMPOUND_MAGIC.length || !header.equals(OLE_COMPOUND_MAGIC)) {
      return { ok: false, reason: `File is not a valid Windows Installer (OLE/MSI) package: ${filePath}` };
    }
  } finally {
    fs.closeSync(fd);
  }
  return { ok: true, size: stat.size };
}

export function validateMsiMetadata(metadata, {
  expectedVersion,
  expectedProductName = MICROSOFT_STORE_PRODUCT_NAME,
  expectedPublisher = MICROSOFT_STORE_PUBLISHER,
  expectedUpgradeCode = MICROSOFT_STORE_UPGRADE_CODE,
}) {
  const errors = [];
  const clean = normalizeVersion(expectedVersion);
  const actualVer = String(metadata?.ProductVersion ?? '').trim();
  const normActualVer = actualVer.replace(/\.0$/, '') === clean && /^\d+\.\d+\.\d+\.0$/.test(actualVer)
    ? clean
    : actualVer;
  if (normActualVer !== clean) {
    errors.push(`MSI ProductVersion mismatch: expected "${clean}", got "${actualVer || '<missing>'}".`);
  }
  const actualName = String(metadata?.ProductName ?? '').trim();
  if (actualName !== expectedProductName) {
    errors.push(`MSI ProductName mismatch: expected "${expectedProductName}", got "${actualName || '<missing>'}".`);
  }
  const actualPublisher = String(metadata?.Manufacturer ?? '').trim();
  if (actualPublisher !== expectedPublisher) {
    errors.push(`MSI Manufacturer mismatch: expected "${expectedPublisher}", got "${actualPublisher || '<missing>'}".`);
  }
  const actualUpgrade = String(metadata?.UpgradeCode ?? '').trim().toUpperCase();
  if (actualUpgrade !== expectedUpgradeCode.toUpperCase()) {
    errors.push(`MSI UpgradeCode mismatch: expected "${expectedUpgradeCode}", got "${actualUpgrade || '<missing>'}".`);
  }
  return { ok: errors.length === 0, errors };
}

export function parseSemver(raw) {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim().replace(/^[vV]/, '');
  const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(trimmed);
  if (!match) return null;
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    raw: `${Number(match[1])}.${Number(match[2])}.${Number(match[3])}`,
  };
}

export function normalizeVersion(raw) {
  const parsed = parseSemver(raw);
  if (!parsed) {
    throw new Error(`Invalid semantic version "${raw}". Expected X.Y.Z (e.g. 2.0.1).`);
  }
  return parsed.raw;
}

export function compareSemver(a, b) {
  const pa = typeof a === 'string' ? parseSemver(a) : a;
  const pb = typeof b === 'string' ? parseSemver(b) : b;
  if (!pa || !pb) {
    throw new Error(`Cannot compare invalid semver values: ${String(a)} vs ${String(b)}`);
  }
  if (pa.major !== pb.major) return pa.major - pb.major;
  if (pa.minor !== pb.minor) return pa.minor - pb.minor;
  return pa.patch - pb.patch;
}

export function formatVersion(semver) {
  return `${semver.major}.${semver.minor}.${semver.patch}`;
}

export function formatTag(version) {
  return `v${normalizeVersion(version)}`;
}

export function sourceCommitMarker(sourceSha) {
  return `<!-- ${SOURCE_COMMIT_MARKER_PREFIX} ${sourceSha.toLowerCase()} -->`;
}

export function extractSourceCommitFromBody(body) {
  if (typeof body !== 'string') return null;
  const match = /<!--\s*imd-source-commit:\s*([0-9a-fA-F]{7,64})\s*-->/.exec(body);
  return match ? match[1].toLowerCase() : null;
}

export function extractSourceCommitFromMessage(message) {
  if (typeof message !== 'string') return null;
  const match = /^Source-Commit:\s*([0-9a-fA-F]{7,64})\s*$/m.exec(message);
  return match ? match[1].toLowerCase() : null;
}

export function isAutomatedBumpCommitMessage(message) {
  if (typeof message !== 'string') return false;
  const firstLine = message.split(/\r?\n/, 1)[0].trim();
  return (
    firstLine.startsWith(RELEASE_BUMP_COMMIT_PREFIX) ||
    firstLine.includes('[skip ci]') ||
    firstLine.includes('[ci skip]') ||
    firstLine.includes('[no ci]')
  );
}

export function validateSigningConfig({ privateKey, privateKeyPassword, tauriConfig }) {
  const errors = [];
  const warnings = [];

  if (typeof privateKey !== 'string' || privateKey.trim().length === 0) {
    errors.push(
      'GitHub Actions secret TAURI_SIGNING_PRIVATE_KEY is missing or empty. Configure it under Settings -> Secrets and variables -> Actions (see docs/RELEASING.md).',
    );
  }

  if (privateKeyPassword === undefined || privateKeyPassword === null || privateKeyPassword === '') {
    warnings.push(
      'TAURI_SIGNING_PRIVATE_KEY_PASSWORD is empty. This is only valid if your Ed25519 private key was generated without a password.',
    );
  }

  const pubkey = tauriConfig?.plugins?.updater?.pubkey;
  if (typeof pubkey !== 'string' || pubkey.trim().length === 0) {
    errors.push(
      'src-tauri/tauri.conf.json is missing plugins.updater.pubkey. Add your Ed25519 public key before publishing releases (see docs/RELEASING.md).',
    );
  } else if (pubkey.includes(UNCONFIGURED_PUBKEY_MARKER)) {
    errors.push(
      `src-tauri/tauri.conf.json still contains the placeholder public key "${UNCONFIGURED_PUBKEY_MARKER}". Replace it with the real public key matching TAURI_SIGNING_PRIVATE_KEY (see docs/RELEASING.md).`,
    );
  }

  const endpoints = tauriConfig?.plugins?.updater?.endpoints;
  if (!Array.isArray(endpoints) || !endpoints.includes(UPDATER_LATEST_JSON_URL)) {
    errors.push(
      `src-tauri/tauri.conf.json plugins.updater.endpoints must include "${UPDATER_LATEST_JSON_URL}".`,
    );
  }

  return { ok: errors.length === 0, errors, warnings };
}

function readPackageJsonVersion(text) {
  const parsed = JSON.parse(text);
  return parseSemver(parsed.version)?.raw ?? null;
}

function readPackageLockVersions(text) {
  const parsed = JSON.parse(text);
  return {
    root: parseSemver(parsed.version)?.raw ?? null,
    selfPackage: parseSemver(parsed?.packages?.['']?.version)?.raw ?? null,
  };
}

function getPackageSection(text) {
  const match = /^\[package\][ \t]*\r?\n([\s\S]*?)(?=^\[|(?![\s\S]))/m.exec(text);
  return match ? match[0] : null;
}

function readCargoTomlVersion(text) {
  const section = getPackageSection(text);
  if (!section) return null;
  const match = /^version\s*=\s*"([^"]+)"/m.exec(section);
  return match ? parseSemver(match[1])?.raw ?? null : null;
}

function readCargoLockVersion(text) {
  const pattern = /\[\[package\]\]\r?\nname\s*=\s*"intense-media-downloader"\r?\nversion\s*=\s*"([^"]+)"/;
  const match = pattern.exec(text);
  return match ? parseSemver(match[1])?.raw ?? null : null;
}

function readTauriConfVersion(text) {
  const parsed = JSON.parse(text);
  return parseSemver(parsed.version)?.raw ?? null;
}

function readConstantsVersions(text) {
  const appVer = /^pub const APP_VERSION: &str = "([^"]+)";/m.exec(text)?.[1] ?? null;
  const uaVer = /IntenseMediaDownloader\/(\d+\.\d+\.\d+)\s+\(/.exec(text)?.[1] ?? null;
  return {
    appVersion: appVer ? parseSemver(appVer)?.raw ?? null : null,
    userAgentVersion: uaVer ? parseSemver(uaVer)?.raw ?? null : null,
  };
}

function readSvelteFallbackVersion(text, kind) {
  if (kind === 'updater') {
    const m = /status\?\.current_version \|\| '([^']+)'/.exec(text);
    return m ? parseSemver(m[1])?.raw ?? null : null;
  }
  const m = /appInfo\?\.version \|\| '([^']+)'/.exec(text);
  return m ? parseSemver(m[1])?.raw ?? null : null;
}

export function readRepoVersions(rootDir) {
  const versions = {};
  const warnings = [];
  const tryRead = (rel, fn) => {
    const full = path.join(rootDir, rel);
    if (!fs.existsSync(full)) return null;
    return fn(fs.readFileSync(full, 'utf8'));
  };

  versions['package.json'] = tryRead('package.json', readPackageJsonVersion);
  const lock = tryRead('package-lock.json', readPackageLockVersions);
  if (lock) {
    versions['package-lock.json'] = lock.root;
    versions['package-lock.json (packages[""])'] = lock.selfPackage;
  }
  versions['src-tauri/Cargo.toml'] = tryRead('src-tauri/Cargo.toml', readCargoTomlVersion);
  versions['src-tauri/Cargo.lock'] = tryRead('src-tauri/Cargo.lock', readCargoLockVersion);
  versions['src-tauri/tauri.conf.json'] = tryRead('src-tauri/tauri.conf.json', readTauriConfVersion);
  const c = tryRead('src-tauri/src/constants.rs', readConstantsVersions);
  if (c) {
    versions['src-tauri/src/constants.rs (APP_VERSION)'] = c.appVersion;
    versions['src-tauri/src/constants.rs (USER_AGENT)'] = c.userAgentVersion;
  }
  versions['src/App.svelte'] = tryRead('src/App.svelte', (t) => readSvelteFallbackVersion(t, 'app'));
  versions['src/components/UpdaterPanel.svelte'] = tryRead(
    'src/components/UpdaterPanel.svelte',
    (t) => readSvelteFallbackVersion(t, 'updater'),
  );
  versions['src/views/SettingsView.svelte'] = tryRead(
    'src/views/SettingsView.svelte',
    (t) => readSvelteFallbackVersion(t, 'app'),
  );
  for (const gradleRel of [
    'Android/Uncensored/app/build.gradle.kts',
    'Android/PlayStore/app/build.gradle.kts',
  ]) {
    versions[gradleRel] = tryRead(gradleRel, (t) => {
      const m = /versionName\s*=\s*"([^"]+)"/.exec(t);
      return m ? parseSemver(m[1])?.raw ?? null : null;
    });
  }
  for (const ktRel of [
    'Android/Uncensored/app/src/main/java/com/intensesoftwares/intensemediadownloader/engine/SpotifyResolver.kt',
    'Android/PlayStore/app/src/main/java/com/intensesoftwares/intensemediadownloader/playstore/engine/SpotifyResolver.kt',
  ]) {
    const val = tryRead(ktRel, (t) => {
      const m = /IntenseMediaDownloader\/(\d+\.\d+\.\d+)\s+\(Android\)/.exec(t);
      return m ? parseSemver(m[1])?.raw ?? null : null;
    });
    if (val !== null) versions[ktRel] = val;
  }

  const coreParsed = CORE_VERSION_FILES
    .map((k) => versions[k])
    .filter(Boolean)
    .map((v) => parseSemver(v))
    .filter(Boolean);

  if (coreParsed.length === 0) {
    throw new Error('Could not read any valid semver version from repository metadata files.');
  }

  const distinctCore = new Set(coreParsed.map((v) => v.raw));
  if (distinctCore.size > 1) {
    warnings.push(
      `Core version files disagree (${[...distinctCore].join(', ')}); using the highest version as the declared repository version.`,
    );
  }

  let highest = coreParsed[0];
  for (const v of coreParsed.slice(1)) {
    if (compareSemver(v, highest) > 0) highest = v;
  }

  return { highest: highest.raw, versions, warnings };
}

function replaceOrThrow(content, regex, replacer, label) {
  let replaced = false;
  const next = content.replace(regex, (...args) => {
    replaced = true;
    return typeof replacer === 'function' ? replacer(...args) : replacer;
  });
  if (!replaced) {
    throw new Error(`Failed to update version in ${label}: expected pattern not found.`);
  }
  return next;
}

export function syncVersionInRepo(rootDir, version) {
  const clean = normalizeVersion(version);
  const updatedFiles = [];

  const updateFile = (rel, updater) => {
    const full = path.join(rootDir, rel);
    if (!fs.existsSync(full)) return;
    const orig = fs.readFileSync(full, 'utf8');
    const next = updater(orig, rel);
    if (next !== orig) {
      fs.writeFileSync(full, next, 'utf8');
      updatedFiles.push(rel);
    }
  };

  const keepWrap = (_match, prefix, _old, suffix) => `${prefix}${clean}${suffix}`;

  updateFile('package.json', (text, rel) =>
    replaceOrThrow(
      text,
      /("name"\s*:\s*"intense-media-downloader"[\s\S]*?"version"\s*:\s*")([^"]+)(")/,
      keepWrap,
      rel,
    ),
  );

  updateFile('package-lock.json', (text, rel) => {
    let next = replaceOrThrow(
      text,
      /(\{\r?\n\s*"name"\s*:\s*"intense-media-downloader",\r?\n\s*"version"\s*:\s*")([^"]+)(")/,
      keepWrap,
      `${rel} (root)`,
    );
    next = replaceOrThrow(
      next,
      /("packages"\s*:\s*\{\r?\n\s*""\s*:\s*\{\r?\n\s*"name"\s*:\s*"intense-media-downloader",\r?\n\s*"version"\s*:\s*")([^"]+)(")/,
      keepWrap,
      `${rel} (packages[""])`,
    );
    return next;
  });

  updateFile('src-tauri/Cargo.toml', (text, rel) => {
    const sectionMatch = /^\[package\][ \t]*\r?\n[\s\S]*?(?=^\[|(?![\s\S]))/m.exec(text);
    if (!sectionMatch) {
      throw new Error(`Failed to update version in ${rel}: [package] section not found.`);
    }
    const section = sectionMatch[0];
    const updatedSection = replaceOrThrow(
      section,
      /(^version\s*=\s*")([^"]+)(")/m,
      keepWrap,
      `${rel} ([package].version)`,
    );
    return (
      text.slice(0, sectionMatch.index) +
      updatedSection +
      text.slice(sectionMatch.index + section.length)
    );
  });

  updateFile('src-tauri/Cargo.lock', (text, rel) =>
    replaceOrThrow(
      text,
      /(\[\[package\]\]\r?\nname\s*=\s*"intense-media-downloader"\r?\nversion\s*=\s*")([^"]+)(")/,
      keepWrap,
      rel,
    ),
  );

  updateFile('src-tauri/tauri.conf.json', (text, rel) =>
    replaceOrThrow(
      text,
      /("productName"\s*:\s*"Intense Media Downloader",\r?\n\s*"version"\s*:\s*")([^"]+)(")/,
      keepWrap,
      rel,
    ),
  );

  updateFile('src-tauri/src/constants.rs', (text, rel) => {
    let next = replaceOrThrow(
      text,
      /(^pub const APP_VERSION: &str = ")([^"]+)(";)/m,
      keepWrap,
      `${rel} (APP_VERSION)`,
    );
    next = replaceOrThrow(
      next,
      /(IntenseMediaDownloader\/)(\d+\.\d+\.\d+)(\s+\()/,
      keepWrap,
      `${rel} (USER_AGENT)`,
    );
    return next;
  });

  updateFile('src/App.svelte', (text, rel) => {
    let next = replaceOrThrow(text, /(appInfo\?\.version \|\| ')([^']+)(')/g, keepWrap, rel);
    if (/appInfo\?\.version \?\? '[^']+'/.test(next)) {
      next = next.replace(/(appInfo\?\.version \?\? ')([^']+)(')/g, keepWrap);
    }
    return next;
  });

  updateFile('src/components/UpdaterPanel.svelte', (text, rel) =>
    replaceOrThrow(text, /(status\?\.current_version \|\| ')([^']+)(')/g, keepWrap, rel),
  );

  updateFile('src/views/SettingsView.svelte', (text, rel) =>
    replaceOrThrow(text, /(appInfo\?\.version \|\| ')([^']+)(')/g, keepWrap, rel),
  );

  const parsedClean = parseSemver(clean);
  const versionCode = parsedClean.major * 10000 + parsedClean.minor * 100 + parsedClean.patch;
  for (const gradleRel of [
    'Android/Uncensored/app/build.gradle.kts',
    'Android/PlayStore/app/build.gradle.kts',
  ]) {
    updateFile(gradleRel, (text, rel) => {
      let next = replaceOrThrow(
        text,
        /(versionCode\s*=\s*)(\d+)/,
        (_m, prefix) => `${prefix}${versionCode}`,
        `${rel} (versionCode)`,
      );
      next = replaceOrThrow(
        next,
        /(versionName\s*=\s*")([^"]+)(")/,
        keepWrap,
        `${rel} (versionName)`,
      );
      return next;
    });
  }
  for (const ktRel of [
    'Android/Uncensored/app/src/main/java/com/intensesoftwares/intensemediadownloader/engine/SpotifyResolver.kt',
    'Android/PlayStore/app/src/main/java/com/intensesoftwares/intensemediadownloader/playstore/engine/SpotifyResolver.kt',
  ]) {
    updateFile(ktRel, (text, rel) =>
      replaceOrThrow(
        text,
        /(IntenseMediaDownloader\/)(\d+\.\d+\.\d+)(\s+\(Android\))/,
        keepWrap,
        `${rel} (User-Agent)`,
      ),
    );
  }

  const verification = verifyVersionInRepo(rootDir, clean);
  if (!verification.ok) {
    throw new Error(`Version sync verification failed:\n${verification.mismatches.join('\n')}`);
  }

  return { version: clean, updatedFiles };
}

export function verifyVersionInRepo(rootDir, expectedVersion) {
  const clean = normalizeVersion(expectedVersion);
  const { versions } = readRepoVersions(rootDir);
  const mismatches = [];

  for (const [label, actual] of Object.entries(versions)) {
    const rel = label.split(' ')[0];
    if (!fs.existsSync(path.join(rootDir, rel))) continue;
    if (actual !== clean) {
      mismatches.push(`${label}: expected ${clean}, found ${actual ?? '<missing>'}`);
    }
  }

  return { ok: mismatches.length === 0, mismatches, versions };
}

export function hasCompleteReleaseAssets(release, version, { includeStoreMsi, storeMsiSigned } = {}) {
  const requireMsi = shouldRequireStoreMsi(version, includeStoreMsi);
  const baseRequired = requiredAssetNames(version, { includeStoreMsi: false });
  const assets = Array.isArray(release?.assets) ? release.assets : [];
  const missing = [];
  const empty = [];

  for (const name of baseRequired) {
    const found = assets.find((a) => a.name === name);
    if (!found) {
      missing.push(name);
    } else if (!Number.isFinite(found.size) || found.size <= 0) {
      empty.push(name);
    }
  }

  if (requireMsi) {
    const names = assetNamesForVersion(version);
    if (typeof storeMsiSigned === 'boolean') {
      const expectedMsi = storeMsiAssetName(version, { signed: storeMsiSigned });
      const found = assets.find((a) => a.name === expectedMsi);
      if (!found) {
        missing.push(expectedMsi);
      } else if (!Number.isFinite(found.size) || found.size <= 0) {
        empty.push(expectedMsi);
      }
    } else {
      const msiMatch = findStoreMsiAsset(assets, version);
      if (!msiMatch) {
        missing.push(`${names.storeMsi} (or ${names.storeMsiUnsigned})`);
      } else if (!Number.isFinite(msiMatch.asset.size) || msiMatch.asset.size <= 0) {
        empty.push(msiMatch.asset.name);
      }
    }
  }

  return {
    ok: missing.length === 0 && empty.length === 0,
    missing,
    empty,
  };
}

export function computeNextVersion({ repoVersion, releases, gitTags }) {
  const repoSemver = parseSemver(repoVersion);
  if (!repoSemver) {
    throw new Error(`Invalid repository version: "${repoVersion}".`);
  }

  const stableReleases = (releases ?? [])
    .filter((r) => r && !r.draft && !r.prerelease)
    .map((r) => parseSemver(r.tag_name))
    .filter(Boolean)
    .sort(compareSemver);

  const latestStable = stableReleases.length > 0 ? stableReleases[stableReleases.length - 1] : null;

  const usedVersions = new Set();
  for (const r of releases ?? []) {
    const parsed = parseSemver(r?.tag_name);
    if (parsed) usedVersions.add(parsed.raw);
  }
  for (const tag of gitTags ?? []) {
    const name = typeof tag === 'string' ? tag : tag?.name;
    const parsed = parseSemver(name);
    if (parsed) usedVersions.add(parsed.raw);
  }

  let candidate;
  let reason;
  if (!latestStable) {
    candidate = { ...repoSemver };
    reason = `initial stable release from repository version ${repoSemver.raw}`;
  } else if (
    repoSemver.major > latestStable.major ||
    (repoSemver.major === latestStable.major && repoSemver.minor > latestStable.minor)
  ) {
    candidate = { ...repoSemver };
    reason = `respecting intentional major/minor bump ${repoSemver.raw} over latest release ${latestStable.raw}`;
  } else {
    const nextPatch = {
      major: latestStable.major,
      minor: latestStable.minor,
      patch: latestStable.patch + 1,
    };
    if (compareSemver(repoSemver, nextPatch) > 0) {
      candidate = { ...repoSemver };
      reason = `respecting explicit higher patch version ${repoSemver.raw} over latest release ${latestStable.raw}`;
    } else {
      candidate = nextPatch;
      reason = `auto-incrementing patch from latest stable release ${latestStable.raw}`;
    }
  }

  while (usedVersions.has(formatVersion(candidate))) {
    candidate = { ...candidate, patch: candidate.patch + 1 };
    reason = `${reason}; skipped colliding existing tag/release`;
  }

  return {
    version: formatVersion(candidate),
    tag: formatTag(formatVersion(candidate)),
    previousStableTag: latestStable ? formatTag(latestStable.raw) : null,
    previousStableVersion: latestStable ? latestStable.raw : null,
    reason,
  };
}

export function computeReleasePlan({
  sourceSha,
  repoVersion,
  releases = [],
  gitTags = [],
  releaseManifestChecks = {},
}) {
  const sha = sourceSha.toLowerCase();

  const stableReleases = releases
    .filter((r) => r && !r.draft && !r.prerelease && parseSemver(r.tag_name))
    .sort((a, b) => compareSemver(a.tag_name, b.tag_name));
  const latestStableTag =
    stableReleases.length > 0 ? formatTag(parseSemver(stableReleases[stableReleases.length - 1].tag_name).raw) : null;

  // 1. Check existing published stable releases linked to this exact triggering source commit.
  const matchingPublished = releases.find(
    (r) => r && !r.draft && !r.prerelease && extractSourceCommitFromBody(r.body) === sha,
  );
  if (matchingPublished) {
    const ver = parseSemver(matchingPublished.tag_name)?.raw;
    if (ver) {
      const assetsOk = hasCompleteReleaseAssets(matchingPublished, ver).ok;
      const manifestCheck = releaseManifestChecks[matchingPublished.id];
      const manifestOk = manifestCheck ? manifestCheck.ok === true : true;
      if (assetsOk && manifestOk) {
        return {
          action: 'skip',
          version: ver,
          tag: formatTag(ver),
          releaseId: matchingPublished.id,
          previousStableTag: findPreviousStableTag(stableReleases, ver),
          checkoutRef: null,
          reason: `Release ${matchingPublished.tag_name} is already published and verified complete for commit ${sha.slice(0, 12)}.`,
        };
      }
      const tagObj = gitTags.find((t) => t.name === formatTag(ver));
      return {
        action: 'recover-published',
        version: ver,
        tag: formatTag(ver),
        releaseId: matchingPublished.id,
        previousStableTag: findPreviousStableTag(stableReleases, ver),
        checkoutRef: tagObj ? tagObj.sha : null,
        isLatestStable: !latestStableTag || compareSemver(ver, latestStableTag) >= 0,
        reason: `Published release ${matchingPublished.tag_name} for commit ${sha.slice(0, 12)} is incomplete; repairing assets and manifest.`,
      };
    }
  }

  // 2. Check existing draft releases linked to this exact triggering source commit.
  const matchingDraft = releases.find(
    (r) => r && r.draft && extractSourceCommitFromBody(r.body) === sha,
  );
  if (matchingDraft) {
    const ver = parseSemver(matchingDraft.tag_name)?.raw;
    if (ver) {
      const tagObj = gitTags.find((t) => t.name === formatTag(ver));
      return {
        action: 'recover-draft',
        version: ver,
        tag: formatTag(ver),
        releaseId: matchingDraft.id,
        previousStableTag: findPreviousStableTag(stableReleases, ver),
        checkoutRef: tagObj && extractSourceCommitFromMessage(tagObj.message) === sha ? tagObj.sha : null,
        isLatestStable: !latestStableTag || compareSemver(ver, latestStableTag) >= 0,
        reason: `Found unfinished draft release ${matchingDraft.tag_name} for commit ${sha.slice(0, 12)}; resuming upload and publishing.`,
      };
    }
  }

  // 3. Check existing git tags created for this exact source commit (before a release existed).
  const matchingTag = gitTags.find((t) => {
    if (!parseSemver(t.name)) return false;
    if (extractSourceCommitFromMessage(t.message) !== sha) return false;
    const ownerRelease = releases.find((r) => r && r.tag_name === t.name);
    if (ownerRelease) {
      const ownerSha = extractSourceCommitFromBody(ownerRelease.body);
      if (ownerSha && ownerSha !== sha) return false;
    }
    return true;
  });
  if (matchingTag) {
    const ver = parseSemver(matchingTag.name).raw;
    return {
      action: 'recover-tag',
      version: ver,
      tag: formatTag(ver),
      releaseId: null,
      previousStableTag: findPreviousStableTag(stableReleases, ver),
      checkoutRef: matchingTag.sha,
      isLatestStable: !latestStableTag || compareSemver(ver, latestStableTag) >= 0,
      reason: `Found existing tag ${matchingTag.name} pointing to versioned commit for ${sha.slice(0, 12)} with no release yet; building and publishing.`,
    };
  }

  // 4. Compute brand-new release version.
  const next = computeNextVersion({ repoVersion, releases, gitTags });
  return {
    action: 'new',
    version: next.version,
    tag: next.tag,
    releaseId: null,
    previousStableTag: next.previousStableTag,
    checkoutRef: null,
    isLatestStable: true,
    reason: next.reason,
  };
}

function findPreviousStableTag(sortedStableReleases, currentVersion) {
  const earlier = sortedStableReleases.filter((r) => compareSemver(r.tag_name, currentVersion) < 0);
  if (earlier.length === 0) return null;
  return formatTag(parseSemver(earlier[earlier.length - 1].tag_name).raw);
}

export function buildDownloadUrl({ owner = DEFAULT_OWNER, repo = DEFAULT_REPO, tag, assetName }) {
  return `https://github.com/${owner}/${repo}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(assetName)}`;
}

export function buildLatestJson({
  version,
  notes,
  pubDate = new Date().toISOString(),
  signature,
  owner = DEFAULT_OWNER,
  repo = DEFAULT_REPO,
  installerAssetName,
}) {
  const clean = normalizeVersion(version);
  const tag = formatTag(clean);
  const assetName = installerAssetName ?? assetNamesForVersion(clean).installer;
  const trimmedSig = String(signature ?? '').trim();
  const url = buildDownloadUrl({ owner, repo, tag, assetName });

  return {
    version: clean,
    notes: String(notes ?? '').trim(),
    pub_date: pubDate,
    platforms: {
      'windows-x86_64': {
        signature: trimmedSig,
        url,
      },
      'windows-x86_64-nsis': {
        signature: trimmedSig,
        url,
      },
    },
  };
}

export function validateLatestJson(manifest, {
  expectedVersion,
  expectedSignature,
  expectedAssetName,
  owner = DEFAULT_OWNER,
  repo = DEFAULT_REPO,
}) {
  const errors = [];
  const clean = normalizeVersion(expectedVersion);
  const tag = formatTag(clean);
  const assetName = expectedAssetName ?? assetNamesForVersion(clean).installer;
  const expectedUrl = buildDownloadUrl({ owner, repo, tag, assetName });

  if (!manifest || typeof manifest !== 'object' || Array.isArray(manifest)) {
    return { ok: false, errors: ['latest.json must be a JSON object.'] };
  }
  if (manifest.version !== clean) {
    errors.push(`latest.json version mismatch: expected "${clean}", got "${manifest.version}".`);
  }
  if (typeof manifest.notes !== 'string' || manifest.notes.trim().length === 0) {
    errors.push('latest.json notes must be a non-empty string.');
  }
  if (
    typeof manifest.pub_date !== 'string' ||
    !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$/.test(manifest.pub_date)
  ) {
    errors.push(`latest.json pub_date must be a valid RFC 3339 UTC timestamp, got "${manifest.pub_date}".`);
  }
  if (!manifest.platforms || typeof manifest.platforms !== 'object') {
    errors.push('latest.json platforms object is missing.');
    return { ok: false, errors };
  }

  for (const key of ['windows-x86_64', 'windows-x86_64-nsis']) {
    const entry = manifest.platforms[key];
    if (!entry || typeof entry !== 'object') {
      errors.push(`latest.json missing platform entry "${key}".`);
      continue;
    }
    if (entry.url !== expectedUrl) {
      errors.push(`latest.json ${key}.url mismatch: expected "${expectedUrl}", got "${entry.url}".`);
    }
    if (entry.url.includes('api.github.com')) {
      errors.push(`latest.json ${key}.url must use public browser download URL, not api.github.com.`);
    }
    if (typeof entry.signature !== 'string' || entry.signature.trim().length === 0) {
      errors.push(`latest.json ${key}.signature must be non-empty.`);
    } else if (expectedSignature !== undefined && entry.signature.trim() !== expectedSignature.trim()) {
      errors.push(`latest.json ${key}.signature does not match the uploaded .sig file.`);
    }
  }

  return { ok: errors.length === 0, errors };
}

export function categorizeCommits(commits = []) {
  const categories = {
    features: [],
    improvements: [],
    fixes: [],
    docs: [],
    other: [],
  };
  const seen = new Set();

  for (const commit of commits) {
    const subject = String(commit?.subject ?? '').trim();
    const body = String(commit?.body ?? '');
    if (!subject) continue;
    if (isAutomatedBumpCommitMessage(subject) || isAutomatedBumpCommitMessage(body)) {
      continue;
    }
    if (/^[0-9a-f]{7,64}$/i.test(subject)) {
      continue;
    }
    // Strip redundant PR trailing double spaces; deduplicate exact subjects.
    const cleanSubject = subject.replace(/\s+/g, ' ');
    if (seen.has(cleanSubject.toLowerCase())) continue;
    seen.add(cleanSubject.toLowerCase());

    if (/^feat(\([^)]+\))?!?:/i.test(cleanSubject) || /^add(ed|ing)?\b/i.test(cleanSubject)) {
      categories.features.push(cleanSubject);
    } else if (/^fix(\([^)]+\))?!?:/i.test(cleanSubject) || /\b(fix|fixed|bug|repair|crash|deadlock|resolve[sd]?)\b/i.test(cleanSubject)) {
      categories.fixes.push(cleanSubject);
    } else if (/^(perf|refactor|style|ux|ui|improve)(\([^)]+\))?!?:/i.test(cleanSubject) || /\b(improv|optimi[sz]|refactor|enhanc|polish|upgrade|update)\b/i.test(cleanSubject)) {
      categories.improvements.push(cleanSubject);
    } else if (/^(docs?|chore|ci|build|test)(\([^)]+\))?!?:/i.test(cleanSubject) || /\b(readme|changelog|documentation|workflow)\b/i.test(cleanSubject)) {
      categories.docs.push(cleanSubject);
    } else {
      categories.other.push(cleanSubject);
    }
  }

  return categories;
}

export function buildReleaseNotes({
  version,
  sourceSha,
  previousTag = null,
  commits = [],
  githubGeneratedBody = '',
  includeStoreMsi,
  storeMsiSigned = false,
  owner = DEFAULT_OWNER,
  repo = DEFAULT_REPO,
}) {
  const clean = normalizeVersion(version);
  const names = assetNamesForVersion(clean);
  const categorized = categorizeCommits(commits);
  const sections = [];

  sections.push(`# ${APP_NAME} v${clean}`);

  const trimmedGhBody = String(githubGeneratedBody ?? '').trim();
  const normalizedGhBody = trimmedGhBody
    .replace(/^##\s+What's Changed\s*\r?\n+/i, '')
    .trim();
  const hasGhBullets = /^(?:[-*]|\d+\.)\s+/m.test(normalizedGhBody);

  const commitSections = [];
  if (categorized.features.length > 0) {
    commitSections.push(`### New Features\n${categorized.features.map((c) => `- ${c}`).join('\n')}`);
  }
  if (categorized.improvements.length > 0) {
    commitSections.push(`### Improvements\n${categorized.improvements.map((c) => `- ${c}`).join('\n')}`);
  }
  if (categorized.fixes.length > 0) {
    commitSections.push(`### Bug Fixes\n${categorized.fixes.map((c) => `- ${c}`).join('\n')}`);
  }
  if (categorized.docs.length > 0) {
    commitSections.push(`### Documentation & Maintenance\n${categorized.docs.map((c) => `- ${c}`).join('\n')}`);
  }
  if (categorized.other.length > 0) {
    commitSections.push(`### Important Changes\n${categorized.other.map((c) => `- ${c}`).join('\n')}`);
  }

  if (hasGhBullets) {
    sections.push(`## What's Changed\n\n${normalizedGhBody}`);
    if (commitSections.length > 0 && !/^###?\s+/m.test(normalizedGhBody)) {
      sections.push(`## Commit Summary\n\n${commitSections.join('\n\n')}`);
    }
  } else if (commitSections.length > 0) {
    sections.push(`## What's Changed\n\n${commitSections.join('\n\n')}`);
    if (previousTag) {
      sections.push(
        `**Full Changelog**: https://github.com/${owner}/${repo}/compare/${previousTag}...${formatTag(clean)}`,
      );
    }
  } else if (normalizedGhBody.length > 0) {
    sections.push(`## What's Changed\n\n${normalizedGhBody}`);
  } else {
    sections.push(
      `## What's Changed\n\n- Automated Windows x64 build and signed release for ${APP_NAME} v${clean}.`,
    );
  }

  const showStoreMsi = shouldRequireStoreMsi(clean, includeStoreMsi);
  const msiName = storeMsiAssetName(clean, { signed: storeMsiSigned });
  const msiStatusLine = storeMsiSigned
    ? `**Authenticode signed** and ready for the next manual Microsoft Partner Center submission step. (Not yet published on Microsoft Store.)`
    : `**Unsigned (` + '`UNSIGNED`' + `)** — requires local Authenticode code signing with a trusted certificate before Microsoft Partner Center submission. (Not yet published on Microsoft Store.)`;

  const downloadLines = [
    '## Downloads (Windows 10 / 11 x64)',
    '',
    `- **Installer (Recommended):** \`${names.installer}\` — per-user NSIS installer with automatic signed updates enabled.`,
    `- **Portable ZIP:** \`${names.portableZip}\` — extract to any writable folder and run \`intense-media-downloader.exe\`.`,
    `- **Updater Manifest & Signature:** \`${names.updaterManifest}\` and \`${names.signature}\` — used automatically by installed NSIS copies of ${APP_NAME}.`,
    `- **Release Notes & Checksums:** \`${names.releaseNotes}\` and \`${names.checksums}\`.`,
  ];

  if (showStoreMsi) {
    downloadLines.push(
      '',
      '### Microsoft Store submission MSI',
      '',
      `- **Asset:** \`${msiName}\` (publicly downloadable from this public repository release; **not** the recommended normal GitHub download — normal Windows users should use the NSIS installer or Portable ZIP above).`,
      `- **Status:** ${msiStatusLine}`,
      '- **WebView2 & updates:** Bundles the offline WebView2 installer as required by Tauri\'s Microsoft Store EXE/MSI guidance. In-app GitHub self-updates are disabled in this build because Microsoft Store manages updates for Store-distributed copies.',
    );
  }

  downloadLines.push(
    '',
    '## Downloads (Android)',
    '',
    `- **Android Uncensored + (\`Intense Media Downloader +\`):** \`Intense-Media-Downloader-Plus-Android-Uncensored.apk\` (or versioned \`Intense-Media-Downloader-Plus-${clean}-Android-Uncensored*.apk\`) — attached automatically by GitHub Actions after the Windows release publishes.`,
    '- **Android Play Store (\`Intense Media Downloader\`):** Published as a separate Google Play edition (never compiled by CI). To access it right now:',
    '  1. Join the Google Group: https://groups.google.com/g/intensemediadownloader',
    '  2. Opt in as a tester: https://play.google.com/apps/testing/com.intensesoftwares.intensemediadownloader',
    '  3. Wait about a minute, then open Google Play: https://play.google.com/store/apps/details?id=com.intensesoftwares.intensemediadownloader',
    '',
    'Verify downloaded files against `SHA256SUMS.txt` / `SHA256SUMS-Android-Uncensored-Plus.txt` if desired. Application updates are completely separate from `yt-dlp`, `FFmpeg`, and `Deno` dependency updates inside Settings.',
  );

  sections.push(downloadLines.join('\n'));

  sections.push(sourceCommitMarker(sourceSha));
  return `${sections.join('\n\n')}\n`;
}

export function sha256File(filePath) {
  const hash = crypto.createHash('sha256');
  hash.update(fs.readFileSync(filePath));
  return hash.digest('hex');
}

export function formatSha256Sums(entries) {
  return `${entries.map((e) => `${e.sha256}  ${e.name}`).join('\n')}\n`;
}

export function createGitHubClient({ token, owner = DEFAULT_OWNER, repo = DEFAULT_REPO, baseUrl = process.env.GITHUB_API_URL || 'https://api.github.com' }) {
  if (!token) {
    throw new Error('GITHUB_TOKEN is required for GitHub API operations.');
  }

  const normalizedBase = baseUrl.replace(/\/+$/, '');

  async function request(method, apiPath, { body, headers = {}, accept = 'application/vnd.github+json', raw = false, absoluteUrl = null } = {}) {
    const url = absoluteUrl ?? `${normalizedBase}${apiPath}`;
    const res = await fetch(url, {
      method,
      headers: {
        Authorization: `Bearer ${token}`,
        Accept: accept,
        'User-Agent': 'intense-media-downloader-release-automation',
        'X-GitHub-Api-Version': '2022-11-28',
        ...(body && !raw ? { 'Content-Type': 'application/json' } : {}),
        ...headers,
      },
      body: body ? (raw ? body : JSON.stringify(body)) : undefined,
    });

    if (res.status === 204) return null;
    if (!res.ok) {
      const errText = await res.text().catch(() => '');
      const error = new Error(`GitHub API ${method} ${url} failed (${res.status}): ${errText.slice(0, 500)}`);
      error.status = res.status;
      throw error;
    }

    if (accept === 'application/octet-stream') {
      return res.text();
    }
    const contentType = res.headers.get('content-type') || '';
    if (contentType.includes('application/json')) {
      return res.json();
    }
    return res.text();
  }

  return {
    owner,
    repo,
    async listReleases() {
      const all = [];
      for (let page = 1; page <= 20; page += 1) {
        const batch = await request('GET', `/repos/${owner}/${repo}/releases?per_page=100&page=${page}`);
        if (!Array.isArray(batch) || batch.length === 0) break;
        all.push(...batch);
        if (batch.length < 100) break;
      }
      return all;
    },
    async getRelease(releaseId) {
      return request('GET', `/repos/${owner}/${repo}/releases/${releaseId}`);
    },
    async listReleaseAssets(releaseId) {
      return request('GET', `/repos/${owner}/${repo}/releases/${releaseId}/assets?per_page=100`);
    },
    async downloadAssetText(assetId) {
      return request('GET', `/repos/${owner}/${repo}/releases/assets/${assetId}`, {
        accept: 'application/octet-stream',
      });
    },
    async createRelease(payload) {
      return request('POST', `/repos/${owner}/${repo}/releases`, { body: payload });
    },
    async updateRelease(releaseId, payload) {
      return request('PATCH', `/repos/${owner}/${repo}/releases/${releaseId}`, { body: payload });
    },
    async deleteAsset(assetId) {
      return request('DELETE', `/repos/${owner}/${repo}/releases/assets/${assetId}`);
    },
    async uploadAsset(release, filePath, assetName, contentType = 'application/octet-stream') {
      const data = fs.readFileSync(filePath);
      const uploadBase = String(release.upload_url).replace(/\{.*$/, '');
      const url = `${uploadBase}?name=${encodeURIComponent(assetName)}&label=${encodeURIComponent(assetName)}`;
      return request('POST', '', {
        absoluteUrl: url,
        raw: true,
        body: data,
        headers: {
          'Content-Type': contentType,
          'Content-Length': String(data.length),
        },
      });
    },
    async generateReleaseNotes({ tagName, targetCommitish, previousTagName }) {
      const payload = {
        tag_name: tagName,
        ...(targetCommitish ? { target_commitish: targetCommitish } : {}),
        ...(previousTagName ? { previous_tag_name: previousTagName } : {}),
      };
      return request('POST', `/repos/${owner}/${repo}/releases/generate-notes`, { body: payload });
    },
  };
}
