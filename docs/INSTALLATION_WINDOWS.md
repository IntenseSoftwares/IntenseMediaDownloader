# Windows Installation — Intense Media Downloader

**Supported OS:** Windows 10 and Windows 11 (64-bit)

## Installer (Recommended)

1. Download `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` from the [GitHub Releases page](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. Run the installer. It installs per-user under `%LOCALAPPDATA%\Intense Media Downloader` without requiring administrator privileges.
3. Launch **Intense Media Downloader** from the Start Menu or Desktop shortcut.

## Portable Bundle

1. Download `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip`.
2. Extract it to any writable folder and run `intense-media-downloader.exe`.

## Microsoft Store Submission MSI

Each release (`v6.0.0+`) also attaches an offline-WebView2 `.msi` (`Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi` when Authenticode signing secrets are absent) intended for manual Microsoft Partner Center submission. Normal GitHub users should use the NSIS installer or Portable ZIP above. See [MICROSOFT_STORE_BUILD.md](MICROSOFT_STORE_BUILD.md).

## Data Directory

All local data is stored in `%APPDATA%\Intense Media Downloader`:

- `intense_media.db` — SQLite queue, history, library index, and cache
- `settings.json` — application preferences
- `tools/` — managed `yt-dlp.exe`, `deno.exe`, `ffmpeg.exe`, `ffprobe.exe`
- `cookies/` — optional sanitized non-Spotify cookie files
- `cache/artwork/` — validated square artwork cache
- `logs/intense_media_downloader.log` — rotating diagnostic log (secrets redacted)

Set the `IMD_DATA_DIR` environment variable to override this location.
