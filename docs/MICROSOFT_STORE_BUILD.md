# Microsoft Store Submission MSI Build Guide

Every normal **Intense Media Downloader** GitHub Release (`v6.0.0+`) attaches an additional Windows x64 MSI installer built from the same source commit and version as the normal NSIS release, intended for manual **Microsoft Partner Center** submission.

> **Not the recommended normal GitHub download:** Regular Windows GitHub users should download `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` (NSIS installer with signed in-app auto-updates) or `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip`. The repository is public, so any MSI attached to a GitHub Release is publicly downloadable.

## Build Profile & Configuration

- Overlay configuration: [`src-tauri/tauri.microsoftstore.conf.json`](../src-tauri/tauri.microsoftstore.conf.json)
- Cargo feature: `microsoft-store` (in `src-tauri/Cargo.toml`)
- `bundle.targets`: `["msi"]`
- `bundle.createUpdaterArtifacts`: `false` (Microsoft Store manages updates; GitHub self-update checks are disabled in binaries built with `--features microsoft-store` so Store copies never download or run an NSIS installer)
- `bundle.windows.webviewInstallMode.type`: `"offlineInstaller"` (required by Tauri's Microsoft Store EXE/MSI guidance; substantially increases MSI size)
- `bundle.windows.wix.upgradeCode`: `b6a67bb2-93b8-5421-a3f4-99169fedfbba` (locked from `npx tauri inspect wix-upgrade-code` so Windows Installer upgrades replace previous versions cleanly instead of installing side-by-side)
- Preserved identity: `productName = "Intense Media Downloader"`, `identifier = "com.intensesoftwares.mediadownloader"`, `publisher = "Intense Softwares"`

## Exact Two-Stage Build Command

On Windows with WiX tools and VBScript (`cscript.exe`) available:

```powershell
# Stage 1: compile the Store-configured binary without bundling
npx tauri build --no-bundle --features microsoft-store --config src-tauri/tauri.microsoftstore.conf.json

# Stage 2: bundle the MSI with the offline WebView2 installer
npx tauri bundle --bundles msi --features microsoft-store --config src-tauri/tauri.microsoftstore.conf.json
```

If `intense-media-downloader.exe` was Authenticode-signed between Stage 1 and Stage 2, add `--no-binary-patching` to Stage 2 so Tauri does not rewrite the executable and invalidate the signature.

### Output Location & Release Naming

- Local Tauri output: `src-tauri/target/release/bundle/msi/`
- Versioned GitHub Release asset:
  - Authenticode-signed: `Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store.msi`
  - Not Authenticode-signed: `Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi`
- Included in `SHA256SUMS.txt` on the same GitHub Release.
- Never referenced by `latest.json` (which remains strictly for the normal NSIS installer).

## Authenticode Signing Status

Tauri's updater/minisign key (`TAURI_SIGNING_PRIVATE_KEY`) is **not** a Windows Authenticode code-signing certificate.

- **If `WINDOWS_SIGN_CERT_BASE64` and `WINDOWS_SIGN_CERT_PASSWORD` secrets are not configured in GitHub Actions:** the workflow produces an **unsigned** MSI labeled `-UNSIGNED.msi`. It is **not** ready for Microsoft Store submission until signed locally with a trusted EV/OV code-signing certificate. Never use a self-signed certificate for Store submission.
- **If those secrets are configured:** the workflow signs both `intense-media-downloader.exe` and the `.msi` using `signtool.exe` (`/fd SHA256 /tr http://timestamp.digicert.com /td SHA256`) and verifies both with `signtool verify /pa /v`.

### Local Signing After Downloading an `-UNSIGNED.msi`

1. Download `Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi` from the matching [GitHub Release](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. Verify its SHA-256 against `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash ".\Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi" -Algorithm SHA256
   ```
3. Sign it with your trusted Windows code-signing certificate (from your HSM, hardware token, Azure Trusted Signing, or `.pfx`):
   ```powershell
   signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /a ".\Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi"
   ```
   *(If you need the inner `.exe` signed too, build locally with the two-stage command above, sign `src-tauri/target/release/intense-media-downloader.exe`, run Stage 2 with `--no-binary-patching`, and then sign the generated `.msi`.)*
4. Verify the Authenticode signature:
   ```powershell
   signtool verify /pa /v ".\Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi"
   ```
5. Rename to `Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store.msi` if desired for Partner Center upload. *(Note: if an MSI is ever used with a Tauri updater channel in the future, regenerate its `.sig` minisign signature **after** Authenticode signing because signing changes the MSI bytes.)*

## Silent Installation & Uninstall Verification

On a disposable Windows test machine or runner:

```powershell
# Install silently
msiexec /i ".\Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi" /quiet /norestart /L*V msi-install.log

# Uninstall silently
msiexec /x ".\Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi" /quiet /norestart /L*V msi-uninstall.log
```

## Updating Behavior & Manual Partner Center Submission

- Store-distributed builds are compiled with `--features microsoft-store`, disabling GitHub Releases self-updates so Microsoft Store manages updates cleanly.
- To submit manually:
  1. Ensure the MSI is Authenticode-signed with a trusted certificate (never self-signed) and passes `signtool verify /pa /v`.
  2. Upload the signed MSI (or point Partner Center at the signed installer URL) in **Microsoft Partner Center → Apps and games → Intense Media Downloader → Packages**.
  3. Supply the required silent install switches (`/quiet /norestart`) and privacy policy URL (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/`).
  4. Verify accessibility requirements (keyboard navigation, Narrator/screen reader, WCAG contrast, Windows Contrast Themes, and Accessibility Insights checks).
  5. Complete certification and publish manually. Automation never submits or publishes to Partner Center.

## Future Releases

Every normal push to `main` (without `[skip ci]`) runs the single `.github/workflows/release.yml` workflow, which:

1. Builds, verifies, and stages the normal NSIS installer, `.sig`, and portable ZIP first.
2. Builds the matching Microsoft Store MSI from the exact same commit and synchronized version in a separate step.
3. Checks MSI header/metadata (`ProductName`, `Manufacturer`, `ProductVersion`, `UpgradeCode`) and tests silent install + uninstall on the Windows runner.
4. Stages the MSI into the same draft release, adds it to `SHA256SUMS.txt`, verifies size/digest, and publishes atomically alongside all normal release assets.
