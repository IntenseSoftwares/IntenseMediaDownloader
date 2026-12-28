# Release & Updater Signing Guide

Intense Media Downloader uses **Tauri 2's official signed updater** (`tauri-plugin-updater`) backed by GitHub Releases at:

`https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/latest.json`

> **Never commit private signing keys (`*.key`, `TAURI_SIGNING_PRIVATE_KEY`) to the repository.**

## 1. Generate Your Ed25519 Updater Keypair (One-Time)

From the project root in PowerShell:

```powershell
npx tauri signer generate -w "$env:USERPROFILE\.tauri\intense-media-downloader.key"
```

This creates:
- **Private key:** `%USERPROFILE%\.tauri\intense-media-downloader.key` (keep secret & backed up offline!)
- **Public key:** printed in the terminal (and written to `.key.pub`)

## 2. Put the Public Key in `tauri.conf.json`

Copy the **public key string** (not the private key!) into `src-tauri/tauri.conf.json`:

```json
"plugins": {
  "updater": {
    "pubkey": "<YOUR_PUBLIC_KEY_HERE>",
    "endpoints": [
      "https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/latest.json"
    ]
  }
}
```

## 3. Add GitHub Actions Repository Secrets

In GitHub → **Settings → Secrets and variables → Actions → New repository secret**:

- `TAURI_SIGNING_PRIVATE_KEY` — full contents of `intense-media-downloader.key`
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — password you chose when generating the key (leave empty if none)

## 4. Publish a Release

Releases are **never** published automatically on normal pushes to `main`.

Bump the version in:
1. `package.json`
2. `src-tauri/Cargo.toml`
3. `src-tauri/tauri.conf.json`
4. `src-tauri/src/constants.rs` (`APP_VERSION`)

Then tag and push:

```powershell
git tag v2.0.1
git push origin v2.0.1
```

Or run the **Release Windows** workflow manually via **Actions → Release Windows → Run workflow**.

The workflow builds and attaches:
- `Intense Media Downloader_<ver>_x64-setup.exe` (Windows installer)
- `Intense Media Downloader_<ver>_x64-setup.exe.sig` (Ed25519 signature)
- `Intense-Media-Downloader-<ver>-win-x64-portable.zip` (portable bundle)
- `latest.json` (updater manifest read by installed apps)

The release is created as a **draft** so you can review notes and artifacts before publishing.
