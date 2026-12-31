# Android/Uncensored - full-featured Android edition

One job: provide the complete Intense Media Downloader experience on Android (`com.intensesoftwares.intensemediadownloader`) with mobile-first Material 3 Compose UI, foreground downloads, notification channels/sounds, local conversions, bulk import, and `IMD-DC-v1` Device Connect.

## Inputs
- Reference (every run): `../../docs/device-connect-protocol.md`
- Reference (every run): `../CONTEXT.md`

## Build & Check
- Windows PowerShell (with JDK 21 & Android SDK): `.\gradlew.bat assembleDebug`
- Release APK (GitHub Actions): `./gradlew assembleRelease` (unsigned/debug fallback clearly documented if signing secrets are absent)
