# Android - independent Android editions for Intense Media Downloader

Two strictly separate, independently buildable Android Studio projects. Never mix source files, application IDs, signing configs, or storage directories between editions.

## Editions
- `Uncensored/` — Full-featured Android edition (`com.intensesoftwares.intensemediadownloader.uncensored`, display name `Intense Media Downloader +`). Compiled by GitHub Actions and published in GitHub Releases.
- `PlayStore/` — Google Play compliant universal link edition (`com.intensesoftwares.intensemediadownloader`, display name `Intense Media Downloader`). Source-only for manual Android Studio builds; **never** compiled by GitHub Actions.

## Shared protocol reference
- `../docs/device-connect-protocol.md` (`IMD-DC-v1` LAN pairing and encrypted queue transfers)
