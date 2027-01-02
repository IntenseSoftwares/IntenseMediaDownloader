# Automated Releases & One-Time Signing Setup

**Intense Media Downloader** uses **fully automated GitHub Releases** backed by GitHub Actions and **Tauri 2's signed updater** (`tauri-plugin-updater`).

Updater endpoint:

`https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/latest.json`

After the one-time signing setup below, every push or merged pull request to `main` (without `[skip ci]` / `[ci skip]` / `[no ci]`) automatically bumps the semantic version, compiles the Windows x64 application and **Android Uncensored +** (`Intense Media Downloader +`) APKs on GitHub-hosted runners, signs the Windows installer, attaches all release assets, and publishes a new GitHub Release immediately. All testing, linting, and quality assurance are performed locally prior to pushing.

Include `[skip ci]` in the commit message for documentation-only or branding-only updates that should **not** trigger a release build.

You do **not** need to create version tags, compile locally, package installers, upload files, or publish drafts manually.

> **Security:** Never commit private signing keys (`*.key`, `TAURI_SIGNING_PRIVATE_KEY`), certificates, `.exe` binaries, `.zip` bundles, `dist/`, or `src-tauri/target/` to the repository.

---

## One-Time Signing Configuration

Release builds intentionally **fail fast** until both the public key and GitHub Actions signing secrets are configured. No fake or placeholder releases will be published.

### 1. Generate Your Ed25519 Updater Keypair

From the project root in PowerShell:

```powershell
npx tauri signer generate -w "$env:USERPROFILE\.tauri\intense-media-downloader.key"
```

Choose a strong password (or leave empty if you prefer an unencrypted key) and back up the generated files offline:

- **Private key:** `%USERPROFILE%\.tauri\intense-media-downloader.key` (keep strictly secret)
- **Public key:** `%USERPROFILE%\.tauri\intense-media-downloader.key.pub` (and printed in the terminal)

> Losing the private key prevents existing installed copies from trusting future automatic updates.

### 2. Add the Public Key to `src-tauri/tauri.conf.json`

Replace `REPLACE_WITH_TAURI_UPDATER_PUBLIC_KEY` in `src-tauri/tauri.conf.json` with the exact public key string (contents of `.key.pub`):

```json
"plugins": {
  "updater": {
    "pubkey": "<YOUR_ED25519_PUBLIC_KEY>",
    "endpoints": [
      "https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/latest.json"
    ],
    "windows": {
      "installMode": "quiet"
    }
  }
}
```

### 3. Add GitHub Actions Repository Secrets

Open **GitHub → Repository → Settings → Secrets and variables → Actions → New repository secret** and create:

| Secret name | Value |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Full contents of `intense-media-downloader.key` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password chosen when generating the key (leave blank if generated without a password) |

Never paste private keys or passwords into source files, pull requests, issues, or workflow logs.

### 4. Commit and Push to `main`

Once the secrets are saved and `src-tauri/tauri.conf.json` contains your real public key, commit and push `src-tauri/tauri.conf.json` to `main`. GitHub Actions will build, sign, and publish the release automatically (skipping commits whose message contains `[skip ci]`, `[ci skip]`, or `[no ci]`).

---

## How Automated Releases Work

### Workflow Architecture

- **`.github/workflows/release.yml`** (`Release Windows`) — the sole GitHub Actions workflow (build and release only; no CI/testing workflows or PR checks run on GitHub).
  - Runs automatically on pushes to `main` (including merged PRs) unless the head commit message includes `[skip ci]`, `[ci skip]`, or `[no ci]`.
  - Serializes runs with `concurrency: release-main` (`cancel-in-progress: false`) so simultaneous pushes never race or cancel an active release.
  - Never triggers on pull requests, feature branches, or tag pushes (no duplicate builds or test runs).
  - Uses `GITHUB_TOKEN` with `contents: write` scoped to the `release` and `android_uncensored` jobs (top-level workflow permissions remain `contents: read`).
  - Supports safe manual reruns via **Actions → Release Windows → Run workflow** (only runs on `main` and skips already-completed commits).
  - Uses Tauri's standard production build (`tauri-apps/tauri-action` with `src-tauri/tauri.release.conf.json`) for Windows x64, then runs `android_uncensored` to build `Android/Uncensored/` **only** (`Android/PlayStore/` is never compiled in CI).

### Automatic Semantic Versioning

The latest published **stable** GitHub Release (non-draft, non-prerelease) is used as the baseline:

- **Initial release:** uses the repository version (currently `7.1.0` / Android `versionCode 70100`).
- **Normal `main` updates:** increments the patch version automatically (e.g., `7.1.0` → `7.1.1`).
- **Preflight secret scan:** `node scripts/release/cli.mjs scan-secrets` runs before signing/building to block hardcoded credentials, tokens, private keys, `.env` files, or legacy scraper archives.
- **Major / minor bumps:** if a developer intentionally raises the major or minor version (for example, `7.1.0` or `8.0.0`) or explicitly sets a higher patch version, the workflow respects it.
- **Collision prevention:** checks all existing GitHub Releases (including drafts and prereleases) and all Git tags so no tag or version is ever reused.
- **Synchronized metadata:** automatically updates and commits back to `main` (with `[skip ci]` and `Source-Commit: <sha>`):
  - `package.json`
  - `package-lock.json` (root and `packages[""]`)
  - `src-tauri/Cargo.toml`
  - `src-tauri/Cargo.lock` (`intense-media-downloader` package)
  - `src-tauri/tauri.conf.json`
  - `src-tauri/src/constants.rs` (`APP_VERSION` and `USER_AGENT`, leaving `MIN_DENO_VERSION` unchanged)
  - UI fallback strings in `src/App.svelte`, `src/components/UpdaterPanel.svelte`, and `src/views/SettingsView.svelte`
  - `Android/Uncensored/app/build.gradle.kts` (`versionName` & `versionCode`)
  - `Android/PlayStore/app/build.gradle.kts` (`versionName` & `versionCode`, metadata sync only — never compiled in CI)
- **Loop prevention:** automated version-bump commits are ignored by GitHub's `GITHUB_TOKEN` push rules, carry `[skip ci]`, and are also excluded by an explicit workflow `if:` guard.
- **Idempotency & recovery:** every release body embeds `<!-- imd-source-commit: <sha> -->` and every version-bump commit records `Source-Commit: <sha>`. Rerunning a completed commit skips duplicate publishing; rerunning after an incomplete draft/release/upload failure resumes and repairs that release safely.

### Published Release Assets

Every published release (`draft: false`, `prerelease: false`) is staged privately during upload, verified for asset completeness and `latest.json` correctness, and then published immediately with:

- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` and versionless alias `Intense-Media-Downloader-Windows-x64-setup.exe` — Windows x64 per-user NSIS installer (also used as the Tauri v2 updater installation bundle)
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe.sig` — Ed25519 signature for the installer
- `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip` and versionless alias `Intense-Media-Downloader-Windows-x64-Portable.zip` — portable Windows x64 bundle (`intense-media-downloader.exe`, any companion runtime DLLs if emitted, `README.md`, `INSTALLATION.md`, `LICENSE`, `THIRD_PARTY_NOTICES.md`)
- `Intense-Media-Downloader-<version>-Windows-x64-MSIX-Capture-setup.exe` — separate Windows x64 Store-mode NSIS capture installer compiled with `--features microsoft-store` (GitHub self-updates disabled) as an input to Microsoft's MSIX Packaging Tool (see [MICROSOFT_STORE_BUILD.md](MICROSOFT_STORE_BUILD.md); **not** the normal GitHub installer and **not** a final signed MSIX; MSI packages are no longer generated starting with v7.0.0)
- `latest.json` — Tauri updater manifest pointing to the public `releases/download/v<version>/...` URL with version, notes, UTC timestamp, and cryptographic signature for `windows-x86_64` and `windows-x86_64-nsis` (never points to the Store capture EXE)
- `Intense-Media-Downloader-<version>-Release-Notes.md` — release notes matching the GitHub Release page
- `SHA256SUMS.txt` — SHA-256 checksums for Windows distributed files
- **Android Uncensored + (`Intense Media Downloader +`):** attached by the `android_uncensored` job after the Windows release publishes:
  - `Intense-Media-Downloader-Plus-Android-Uncensored.apk` (stable universal alias)
  - `Intense-Media-Downloader-Plus-<version>-Android-Uncensored*.apk` (universal + `arm64-v8a` split; CI fails closed unless `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, and `ANDROID_KEY_PASSWORD` secrets are configured and verified with `zipalign`, `apksigner`, exact cert SHA-256 fingerprint match, and post-upload re-download check — no silent debug-signing fallback)
  - `Intense-Media-Downloader-Plus-<version>-Android-Uncensored.aab` (only when production Android signing secrets are configured)
  - `SHA256SUMS-Android-Uncensored-Plus.txt`
- **Android Play Store (`Intense Media Downloader`):** never built or uploaded by GitHub Actions; open `Android/PlayStore/` in Android Studio for manual signed builds.

Application updates remain completely separate from `yt-dlp`, `FFmpeg`, and `Deno` dependency updates in **Settings**.

---

## Inspecting Builds and Releases

1. **Build & release logs:** Open **GitHub → Actions**, select **Release Windows**, and click any run to inspect logs and the job summary.
2. **Published releases:** Open **GitHub → Releases** to view the latest release title, generated release notes (configured via `.github/release.yml`), and downloadable assets.
3. **If a release fails:**
   - **Signing preflight error:** verify `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
   - **Build error:** reproduce and fix the issue locally, run local checks/tests, and push to `main`.
   - **Transient network or upload error:** click **Re-run failed jobs** on the failed run; incomplete releases are recovered automatically without duplicating versions.

## Release Automation Scripts

The release logic lives in pure Node.js scripts under `scripts/release/` and runs with zero extra npm dependencies:

- `scripts/release/release-lib.mjs` — semver calculation, rerun/recovery planning, version synchronization, signing preflight, Store MSIX-Capture PE header validation, release notes, `latest.json`, and checksum helpers.
- `scripts/release/cli.mjs` — CLI entrypoint called by `.github/workflows/release.yml` (`preflight`, `plan`, `sync-version`, `verify-version`, `commit-and-tag`, `prepare-assets`, `publish`).
- `scripts/release/release.test.mjs` — automated unit tests (including a local mock GitHub API test for atomic staged publishing and v7.0.0 MSIX-Capture asset verification).
