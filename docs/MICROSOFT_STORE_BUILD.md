# Microsoft Store Submission MSI Build Guide

Every normal **Intense Media Downloader** GitHub Release (`v6.0.0+`) attaches an additional Windows x64 MSI installer built from the same source commit and version as the normal NSIS release, intended for manual **Microsoft Partner Center** submission.

> **Not the recommended normal GitHub download:** Regular Windows GitHub users should download `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` (NSIS installer with signed in-app auto-updates) or `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip`. The repository is public, so any MSI attached to a GitHub Release is publicly downloadable.

## Build Profile & Configuration

- Overlay configuration: [`src-tauri/tauri.microsoftstore.conf.json`](../src-tauri/tauri.microsoftstore.conf.json)
- Cargo feature: `microsoft-store` (in `src-tauri/Cargo.toml`)
- `bundle.targets`: `["msi"]`
- `bundle.publisher`: `"Intense Softwares"` (explicitly declared in both `src-tauri/tauri.conf.json` and `src-tauri/tauri.microsoftstore.conf.json` so Windows Installer sets `Manufacturer = Intense Softwares`, which maps to Add/Remove Programs `Publisher = Intense Softwares`)
- `bundle.createUpdaterArtifacts`: `false` (Microsoft Store manages updates; GitHub self-update checks are disabled in binaries built with `--features microsoft-store` so Store copies never download or run an NSIS installer)
- `bundle.windows.webviewInstallMode.type`: `"offlineInstaller"` (required by Tauri's Microsoft Store EXE/MSI guidance; substantially increases MSI size)
- `bundle.windows.wix.upgradeCode`: `b6a67bb2-93b8-5421-a3f4-99169fedfbba` (locked from `npx tauri inspect wix-upgrade-code` so Windows Installer upgrades replace previous versions cleanly instead of installing side-by-side)
- Preserved identity: `productName = "Intense Media Downloader"`, `identifier = "com.intensesoftwares.mediadownloader"`, `publisher = "Intense Softwares"`, `version = "6.0.1"`

## Store Listing Screenshots

Genuine desktop captures of the running Windows application and Partner Center captions (<= 200 characters each) are stored in [`store-assets/microsoft-store/screenshots/`](../store-assets/microsoft-store/screenshots/README.md).

Evergreen promotional assets (kept strictly separate from genuine app screenshots):
- Microsoft Store 2:3 vertical poster art (`1440×2160`): [`store-assets/microsoft-store/`](../store-assets/microsoft-store/README.md)
- Multi-ratio promotional banners (`16:9`, `1:1`, `9:16` across 3 concepts): [`store-assets/promo/`](../store-assets/promo/README.md)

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

## Shared MSI Metadata Inspection

Both `.github/workflows/release.yml` and `scripts/release/cli.mjs prepare-assets` inspect generated MSIs through a single shared implementation:

- `scripts/release/read-msi-metadata.ps1` — PowerShell helper that opens the MSI read-only (`OpenDatabase($fullPath, [int]0)`) via standard late-bound `WindowsInstaller.Installer` COM calls (no `InvokeMember` reflection), reads `ProductName`, `ProductVersion`, `Manufacturer`, and `UpgradeCode` from the `Property` table, releases COM objects safely in `finally` blocks, and emits one JSON object on stdout (diagnostics go to stderr).
- `node scripts/release/cli.mjs inspect-msi --path <path-to-msi> --version <X.Y.Z>` — checks the OLE/MSI header and size (`isValidMsiFile()`), runs `read-msi-metadata.ps1` via `execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-File', ...])`, and validates all four fields against `validateMsiMetadata()` (including exact `ProductName`, `Manufacturer`, locked `UpgradeCode`, and expected release version with optional trailing `.0`).

Run it locally on Windows:

```powershell
node scripts/release/cli.mjs inspect-msi --path ".\Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi" --version "<version>"
```

## Silent Installation & Uninstall Verification

On a disposable Windows test machine or runner (matching Microsoft Partner Center's documented MSI switch `/qn`):

```powershell
# Install silently
msiexec /i ".\Intense-Media-Downloader-6.0.1-Windows-x64-Microsoft-Store.msi" /qn /norestart /L*V ".\msi-install.log"

# Uninstall silently
msiexec /x ".\Intense-Media-Downloader-6.0.1-Windows-x64-Microsoft-Store.msi" /qn /norestart /L*V ".\msi-uninstall.log"
```

The release workflow:
1. Checks the effective merged Tauri config (`productName = "Intense Media Downloader"`, `bundle.publisher = "Intense Softwares"`).
2. Validates the staged MSI header and `Property` table (`ProductName`, `Manufacturer`, `ProductVersion`, locked `UpgradeCode`, and reads optional `ProductCode`).
3. Runs `msiexec /i <same-staged-msi> /qn /norestart /L*V msi-install.log`, treats exit codes `0` and `3010` (`ERROR_SUCCESS_REBOOT_REQUIRED`) as valid completions, and verifies the log records Windows Installer completion status `0` or `3010`.
4. Verifies exactly one Windows Installer Add/Remove Programs entry exists across 64-bit HKLM, WOW6432Node HKLM, and HKCU with `WindowsInstaller = 1`, `DisplayName = "Intense Media Downloader"`, `Publisher = "Intense Softwares"`, `DisplayVersion = "6.0.1"` (or `6.0.1.0`), non-empty `UninstallString`, and a valid installed `intense-media-downloader.exe`.
5. Diffs new Add/Remove Programs entries to verify no unrelated third-party bundleware is installed (only the app and, if absent on the host, the Microsoft Edge WebView2 Runtime prerequisite).
6. Runs `msiexec /x <same-staged-msi> /qn /norestart /L*V msi-uninstall.log` and verifies both the executable and uninstall registry registration are removed.

## Updating Behavior & Manual Partner Center Submission

- Store-distributed builds are compiled with `--features microsoft-store`, disabling GitHub Releases self-updates so Microsoft Store manages updates cleanly.
- To submit manually:
  1. Ensure the MSI is Authenticode-signed with a trusted certificate (never self-signed) and passes `signtool verify /pa /v`.
  2. In **Microsoft Partner Center → Apps and games → Intense Media Downloader → Packages**, select package type **MSI** and architecture **x64**.
  3. **Leave the EXE-only installer-parameters input blank.** Microsoft automatically invokes MSI installers using `/qn`; do **not** change the package type to EXE just to type `/qn`.
  4. Point the package URL at the exact final, immutable, Authenticode-signed MSI binary intended for submission. Do not rebuild or replace bytes behind the same URL after validation; use a new URL/submission for a changed binary.
  5. Supply the privacy policy URL (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/`), upload the screenshots from `store-assets/microsoft-store/screenshots/`, verify accessibility requirements (keyboard navigation, Narrator/screen reader, WCAG contrast, Windows Contrast Themes, Accessibility Insights), and complete certification manually.
  6. Download the exact MSI from the package URL before validation and test `/qn` install, **Control Panel → Programs → Programs and Features** (or **Settings → Apps → Installed apps**) showing **Intense Media Downloader** — Publisher: **Intense Softwares** — Version: **6.0.1**, and `/qn` uninstall.

### Troubleshooting Partner Center Validation Failures

If Partner Center reports:
- **Silent install check:** *"We could not identify if your app is installing silently."*
- **Entry in add or remove programs / Bundleware check:** *"We could not identify the app name and the publisher name that your app has added in the add or remove programs."*

Check the following:
1. Confirm the package type in Partner Center is **MSI** (blank silent install parameters is expected and correct for MSI packages).
2. Run `node scripts/release/cli.mjs inspect-msi --path "<exact-msi>" --version "6.0.1"` and confirm `ProductName = "Intense Media Downloader"`, `Manufacturer = "Intense Softwares"`, `ProductVersion = "6.0.1"`, and `UpgradeCode = "{B6A67BB2-93B8-5421-A3F4-99169FEDFBBA}"`.
3. Inspect the verbose `/L*V` install and uninstall logs and the exact exit code from `msiexec /i ... /qn /norestart` and `msiexec /x ... /qn /norestart`.
4. Verify the URL served to Partner Center returns the exact same tested MSI bytes (compare SHA-256).
5. **Elevation / `Error 1925`:** Tauri's WiX MSI uses `InstallScope="perMachine"` (`ALLUSERS = 1`). When run in a **non-elevated** standard-user context without UAC elevation, Windows Installer fails with exit code `1603` (`Error 1925: You do not have sufficient privileges to complete this installation for all users of the machine`). Run the local verification from an elevated PowerShell prompt. Partner Center permits UAC elevation during MSI installation; confirm the MSI invokes cleanly with `/qn` when elevated.
6. On a clean machine without WebView2 preinstalled, note that the offline WebView2 prerequisite installs **Microsoft Edge WebView2 Runtime** (a Microsoft runtime dependency, not unrelated bundleware).
7. Re-run Partner Center validation only after uploading a changed package binary or updating the applicable package field, as required by Partner Center. Do not consider validation passed until Partner Center itself reports success.

## Future Releases

Every normal push to `main` (without `[skip ci]`) runs the single `.github/workflows/release.yml` workflow, which:

1. Builds, verifies, and stages the normal NSIS installer, `.sig`, and portable ZIP first.
2. Verifies the effective Store `productName` and `bundle.publisher` and builds the matching Microsoft Store MSI from the exact same commit and synchronized version in a separate step (validating PFX + SignTool when Authenticode secrets are configured, or clearly warning and labeling `-UNSIGNED.msi` when absent).
3. Runs `node scripts/release/cli.mjs inspect-msi` (backed by `scripts/release/read-msi-metadata.ps1` and `validateMsiMetadata()`) to verify the MSI header and `Property` table (`ProductName`, `Manufacturer`, `ProductVersion`, `UpgradeCode`), then runs silent `/qn` install, ARP `DisplayName`/`Publisher`/`DisplayVersion`/bundleware verification, and `/qn` uninstall smoke tests on the Windows runner.
4. Re-validates the MSI through `prepare-assets` (same shared helper), stages it into the same draft release, adds it to `SHA256SUMS.txt`, verifies size/digest, and publishes atomically alongside all normal release assets.
