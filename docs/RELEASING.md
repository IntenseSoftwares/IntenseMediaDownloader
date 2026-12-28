# Automated Releases & One-Time Signing Setup

**Intense Media Downloader** uses **fully automated GitHub Releases** backed by GitHub Actions and **Tauri 2's signed updater** (`tauri-plugin-updater`).

Updater endpoint:

`https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/latest.json`

After the one-time signing setup below, every push or merged pull request to `main` automatically validates, bumps the semantic version, compiles the Windows x64 application on GitHub-hosted runners, signs the installer, attaches all release assets, and publishes a new GitHub Release immediately.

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
      "installMode": "passive"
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

Once the secrets are saved and `src-tauri/tauri.conf.json` contains your real public key, commit and push `src-tauri/tauri.conf.json` to `main`. GitHub Actions will immediately validate, build, sign, and publish your first automated release (`v2.0.0`).

---

## How Automated Releases Work

### Workflow Architecture

- **`.github/workflows/ci.yml`** (`CI`)
  - Runs on pull requests targeting `main` and pushes to non-`main` feature branches.
  - Has **read-only** permissions (`contents: read`) and never publishes releases.
  - Reused directly by the release workflow via `workflow_call` so validation logic lives in one place.
  - Checks: frontend unit tests, release script unit tests, `svelte-check`, `vite build`, `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`, `cargo test --test scheduler_lifecycle`, and CI-safe `cargo test --test integration_media`.
- **`.github/workflows/release.yml`** (`Release Windows`)
  - Runs automatically on every push to `main` (including merged PRs and documentation-only changes).
  - Serializes runs with `concurrency: release-main` (`cancel-in-progress: false`) so simultaneous pushes never race or cancel an active release.
  - Never triggers on tag pushes (no duplicate tag-triggered rebuilds).
  - Uses `GITHUB_TOKEN` with `contents: write` only in the `release` job after validation succeeds.
  - Supports safe manual reruns via **Actions → Release Windows → Run workflow** (only runs on `main` and skips already-completed commits).

### Automatic Semantic Versioning

The latest published **stable** GitHub Release (non-draft, non-prerelease) is used as the baseline:

- **Initial release:** uses the repository version (currently `2.0.0`).
- **Normal `main` updates:** increments the patch version automatically (`2.0.1`, `2.0.2`, `2.0.3`, …).
- **Major / minor bumps:** if a developer intentionally raises the major or minor version (for example, `2.1.0` or `3.0.0`) or explicitly sets a higher patch version, the workflow respects it.
- **Collision prevention:** checks all existing GitHub Releases (including drafts and prereleases) and all Git tags so no tag or version is ever reused.
- **Synchronized metadata:** automatically updates and commits back to `main` (with `[skip ci]` and `Source-Commit: <sha>`):
  - `package.json`
  - `package-lock.json` (root and `packages[""]`)
  - `src-tauri/Cargo.toml`
  - `src-tauri/Cargo.lock` (`intense-media-downloader` package)
  - `src-tauri/tauri.conf.json`
  - `src-tauri/src/constants.rs` (`APP_VERSION` and `USER_AGENT`, leaving `MIN_DENO_VERSION` unchanged)
  - UI fallback strings in `src/App.svelte`, `src/components/UpdaterPanel.svelte`, and `src/views/SettingsView.svelte`
- **Loop prevention:** automated version-bump commits are ignored by GitHub's `GITHUB_TOKEN` push rules, carry `[skip ci]`, and are also excluded by an explicit workflow `if:` guard.
- **Idempotency & recovery:** every release body embeds `<!-- imd-source-commit: <sha> -->` and every version-bump commit records `Source-Commit: <sha>`. Rerunning a completed commit skips duplicate publishing; rerunning after an incomplete draft/release/upload failure resumes and repairs that release safely.

### Published Release Assets

Every published release (`draft: false`, `prerelease: false`) is staged privately during upload, verified for asset completeness and `latest.json` correctness, and then published immediately with:

- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` — Windows x64 per-user NSIS installer (also used as the Tauri v2 updater installation bundle)
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe.sig` — Ed25519 signature for the installer
- `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip` — portable Windows x64 bundle (`intense-media-downloader.exe`, any companion runtime DLLs if emitted, `README.md`, `INSTALLATION.md`, `LICENSE`, `THIRD_PARTY_NOTICES.md`)
- `latest.json` — Tauri updater manifest pointing to the public `releases/download/v<version>/...` URL with version, notes, UTC timestamp, and cryptographic signature for `windows-x86_64` and `windows-x86_64-nsis`
- `Intense-Media-Downloader-<version>-Release-Notes.md` — release notes matching the GitHub Release page
- `SHA256SUMS.txt` — SHA-256 checksums for all distributed files

Application updates remain completely separate from `yt-dlp`, `FFmpeg`, and `Deno` dependency updates in **Settings**.

---

## Inspecting Builds and Releases

1. **Build & validation logs:** Open **GitHub → Actions**, select **Release Windows** (for `main` updates) or **CI** (for pull requests and feature branches), and click any run to inspect logs and the job summary.
2. **Published releases:** Open **GitHub → Releases** to view the latest release title, generated release notes (configured via `.github/release.yml`), and downloadable assets.
3. **If a release fails:**
   - **Signing preflight error:** verify `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
   - **Validation error:** fix the failing check reported in the `Validate` job and push to `main`.
   - **Transient network or upload error:** click **Re-run failed jobs** on the failed run; incomplete releases are recovered automatically without duplicating versions.

## Release Automation Scripts

The release logic lives in pure Node.js scripts under `scripts/release/` and runs with zero extra npm dependencies:

- `scripts/release/release-lib.mjs` — semver calculation, rerun/recovery planning, version synchronization, signing preflight, release notes, `latest.json`, and checksum helpers.
- `scripts/release/cli.mjs` — CLI entrypoint called by `.github/workflows/release.yml`.
- `scripts/release/release.test.mjs` — automated unit tests (including a local mock GitHub API test for atomic staged publishing).
