# Android/Uncensored - full-featured Android edition

One job: provide the complete Intense Media Downloader + experience on Android (`com.intensesoftwares.intensemediadownloader.uncensored`, Kotlin namespace `com.intensesoftwares.intensemediadownloader`, v7.1.0 / `70100`) with mobile-first Material 3 Compose UI (System, Light, Dark, and Liquid Glass themes), multi-select social preview media-type filter chips with live counts & `48dp` touch targets, per-device Resource Profiles, default lossy image quality `100`, foreground downloads, notification channels/sounds, local conversions, bulk import, and `IMD-DC-v1` Device Connect.

## Inputs
- Reference (every run): `../../docs/device-connect-protocol.md`
- Reference (every run): `../CONTEXT.md`

## Build & Check
- Windows PowerShell (with JDK 21 & Android SDK): `.\gradlew.bat assembleDebug`
- Release APK (GitHub Actions): `./gradlew assembleRelease` with `IMD_REQUIRE_RELEASE_SIGNING=true` and `ANDROID_KEYSTORE_*` secrets configured (fails closed; never falls back silently to an ephemeral debug keystore in CI)
