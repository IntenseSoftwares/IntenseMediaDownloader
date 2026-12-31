# Installation and First Launch

Intense Media Downloader targets **Windows 10 and Windows 11 (64-bit)** and **Android 8.0+ (API 26+)**. On Windows, no Python, Node.js, GitHub account, or command-line setup is required.

## Download Options

Download from the [official website downloads section](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/#downloads) or [GitHub Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest):

| Package | File Name | Notes |
| :--- | :--- | :--- |
| **Recommended Installer** | `Intense-Media-Downloader-Windows-x64-setup.exe` | Per-user NSIS installer, no admin prompt, creates Start Menu shortcut, supports signed in-app updates. |
| **Portable ZIP** | `Intense-Media-Downloader-Windows-x64-Portable.zip` | Extract to any writable folder and run `intense-media-downloader.exe`. Data still lives in `%APPDATA%\Intense Media Downloader`. |
| **Android Uncensored + APK** | `Intense-Media-Downloader-Plus-Android-Uncensored.apk` | Full-featured **Intense Media Downloader +** (`com.intensesoftwares.intensemediadownloader.uncensored`), CI-built on GitHub Releases. See [Android Uncensored](Android-Uncensored). |
| **Android Play Store** | Source-only (`Android/PlayStore/`) | **Intense Media Downloader** (`com.intensesoftwares.intensemediadownloader`), not yet published on Google Play and never built by CI. See [Android Play Store](Android-Play-Store). |
| **Checksums** | `SHA256SUMS.txt` · `SHA256SUMS-Android-Uncensored-Plus.txt` | SHA-256 verification hashes for Windows and Android Uncensored + release artifacts. |

You do **not** need to download `Source code (zip)` unless building from source (see [Development and Building](Development-and-Building)).

## App Data Location

All local state is stored under:

```text
%APPDATA%\Intense Media Downloader\
├── settings.json           # Validated atomic application settings
├── data\                   # SQLite database (WAL mode) and manifests
├── tools\                  # Managed yt-dlp, Deno, FFmpeg, FFprobe (+ staging/rollback)
├── artwork_cache\          # Verified square artwork cache (no .sha256 sidecars)
├── cookies\                # Optional DPAPI-encrypted cookie profiles
├── logs\                   # Rotating redacted logs (5 MB cap)
└── backups\                # Legacy SpotifYT migration backups
```

## First-Launch Tutorial

On first launch, a welcome modal offers:

- **Start Tutorial** — launches the 9-section top-to-bottom full application tour matching sidebar order (`Music & Video` → `Bulk Import` → `Social Media` → `Universal Downloader` → `M3U8 & Direct` → `Downloads` → `Failed` → `Music Library` → `Settings`).
- **Skip for Now** — dismisses the prompt and persists the choice in the SQLite `tutorial_state` table.

You can replay the tour or any individual page tutorial later via each page header's **Tutorial** button or **Settings → Tutorials & Help**. See [Tutorials and Help](Tutorials-and-Help).

## Initial Settings Check

1. Open **Settings → General** and verify your default download mode (`Audio` or `Video`) and output folder.
2. Open **Settings → Updates & Dependencies** to confirm `yt-dlp`, `Deno`, `FFmpeg`, and `FFprobe` are detected or install them with SHA-256 verification. See [Dependencies](Dependencies).
3. Automatic clipboard link monitoring is **OFF by default**. Use the **Paste** button on input views for one-off pastes, or opt in explicitly under **Settings → General**.

## Updating the Application

Application updates are separate from external media tool updates:

- Managed in **Settings → Updates & Dependencies** (also accessible from **About & Privacy**).
- Fetches `latest.json` from GitHub Releases over HTTPS.
- Verifies Tauri's Ed25519 signature against the embedded publisher public key before installing.
- See [Privacy and Security](Privacy-and-Security) for updater integrity details.

## Related Pages

- [Dependencies](Dependencies)
- [Settings](Settings)
- [Tutorials and Help](Tutorials-and-Help)
- [Troubleshooting](Troubleshooting)
