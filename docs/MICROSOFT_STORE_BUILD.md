# Microsoft Store MSIX Capture Guide

Starting with **v7.0.0**, **Intense Media Downloader** no longer generates or publishes an unsigned/signed MSI package for Microsoft Store submissions. Prior MSI submissions failed certification because the uploaded MSI was unsigned.

Instead, every GitHub Release builds a separate **Store-mode Windows x64 NSIS capture installer** from the same synchronized `7.0.0` source commit using the `microsoft-store` Cargo feature. That installer is strictly an **input to Microsoft's MSIX Packaging Tool** — it is **not** the normal GitHub installer and is **not** itself a final Store-signed MSIX package.

> **Signing model:** Production MSIX signing is handled automatically by **Microsoft Store** after certification. Do **not** purchase a commercial Authenticode certificate for this workflow, and do **not** claim a locally self-signed test MSIX is production Store-signed.

---

## Build Profile & Configuration

- Overlay configuration: [`src-tauri/tauri.microsoftstore.conf.json`](../src-tauri/tauri.microsoftstore.conf.json)
- Cargo feature: `microsoft-store` (in `src-tauri/Cargo.toml`)
- `bundle.targets`: `["nsis"]` (WiX/MSI removed in v7.0.0)
- `bundle.publisher`: `"Intense Softwares"` (matches `src-tauri/tauri.conf.json`)
- `bundle.createUpdaterArtifacts`: `false` — binaries built with `--features microsoft-store` completely disable GitHub updater checks, banners, downloads, and NSIS self-updater launches. Microsoft Store manages Store-distributed updates.
- `bundle.windows.webviewInstallMode.type`: `"offlineInstaller"` (ensures WebView2 is available during clean-VM MSIX capture)
- `bundle.windows.nsis.installMode`: `"currentUser"`
- Preserved identity: `productName = "Intense Media Downloader"`, `identifier = "com.intensesoftwares.mediadownloader"`, `publisher = "Intense Softwares"`, `version = "7.0.0"`

### Release Artifact & Isolation

- **Asset name:** `Intense-Media-Downloader-7.0.0-Windows-x64-MSIX-Capture-setup.exe`
- **Included in:** `SHA256SUMS.txt` on the v7.0.0 GitHub Release, plus the `msix-capture-installer` GitHub Actions workflow artifact (30-day retention).
- **Never** overwrites `Intense-Media-Downloader-7.0.0-Windows-x64-setup.exe` and is **never** referenced by `latest.json` (which remains strictly for the GitHub edition).
- **No MSI published:** No `*-Microsoft-Store-*.msi` or `*-UNSIGNED.msi` asset is built or uploaded for v7.0.0+.
- **No signing secrets required:** `WINDOWS_SIGN_CERT_BASE64` and `WINDOWS_SIGN_CERT_PASSWORD` are no longer required for the Store capture artifact.
- **Isolated target directory:** CI builds the Store capture EXE with `CARGO_TARGET_DIR=$env:RUNNER_TEMP\imd-store-target` so it cannot cross-contaminate the normal GitHub NSIS/portable build outputs.

---

## Local Build Command

On Windows:

```powershell
$env:CARGO_TARGET_DIR = "$env:TEMP\imd-store-target"
npx tauri build --bundles nsis --features microsoft-store --config src-tauri/tauri.microsoftstore.conf.json
```

The installer is written to `$env:TEMP\imd-store-target\release\bundle\nsis\`. Copy and rename it to `Intense-Media-Downloader-7.0.0-Windows-x64-MSIX-Capture-setup.exe` if distributing it manually.

---

## MSIX Packaging Tool Capture Procedure (Clean Windows VM)

1. Prepare a **clean Windows 10/11 x64 VM** (no prior Intense Media Downloader installation, Windows updates applied, Microsoft's **MSIX Packaging Tool** installed).
2. Download `Intense-Media-Downloader-7.0.0-Windows-x64-MSIX-Capture-setup.exe` from the matching GitHub Release (or Actions artifact) and verify its SHA-256 hash against `SHA256SUMS.txt`.
3. Launch **MSIX Packaging Tool → Application package** and select **Create package on this computer** (or remote VM).
4. Choose `Intense-Media-Downloader-7.0.0-Windows-x64-MSIX-Capture-setup.exe` as the installer.
5. Set the **Package information** to match your reserved **Microsoft Partner Center** MSIX identity **exactly**:
   - **Package name / Identity Name:** copy verbatim from **Partner Center → Product identity**.
   - **Publisher / CN:** copy verbatim from **Partner Center → Product identity**.
   - **Publisher display name:** `Intense Softwares`.
   - **Version:** `7.0.0.0` (MSIX requires 4-part version `Major.Minor.Patch.0`).
   - **Package display name:** `Intense Media Downloader`.
6. For local testing before Store upload, leave signing set to **Sign with a certificate** using a temporary local development certificate (never claim it is production Store-signed), **or** choose **Do not sign** if uploading directly to Partner Center for Microsoft signing.
7. Run the capture, let the installer finish installing **Intense Media Downloader**, launch the app briefly to confirm it opens and displays **Microsoft Store edition** (no GitHub updater active) in **Settings → Updates & Dependencies**, then close it cleanly.
8. Exclude temporary user/cache paths captured during the launch if flagged by the tool, then generate the `.msix` package.

---

## Local Testing & WACK

1. On a clean test machine/VM, trust your temporary local test certificate (`LocalMachine\TrustedPeople`), install the locally signed `.msix`, and verify:
   - App launches cleanly and reports version `7.0.0` (`Microsoft Store edition`).
   - GitHub updater does **not** check, prompt, download, or launch any NSIS self-updater.
   - Core downloads, dependency one-click updates, tray/single-instance behavior, taskbar progress, Settings Search, high contrast, footer metrics, and Social Media flows operate properly.
2. Run **Windows App Certification Kit (WACK)** against the `.msix` package and resolve any reported blockers. *(Self-signed local certs may produce an expected signature/trust notice in local tests; Microsoft applies the production Store signature during submission.)*
3. Uninstall the test `.msix` cleanly and verify files/shortcuts are removed.

---

## Partner Center Submission & Existing Listing Caution

> [!IMPORTANT]
> **Do NOT delete or recreate the existing Partner Center listing without confirming migration options with Microsoft Partner Center Support.** This repository change cannot modify existing Partner Center product-type reservations or app-name reservations. If your existing listing is bound to an EXE/MSI product type, confirm with Partner Center support whether it can be migrated to an MSIX submission before deleting or recreating a listing.

Manual submission checklist:
1. Upload the `.msix` package (with exact Partner Center Identity Name, Publisher, PublisherDisplayName, and version `7.0.0.0`).
2. Confirm the Store listing copy highlights **Instagram, Facebook, Threads, and X**, plus generic **additional compatible public media pages** (do not enumerate third-party niche domains).
3. Supply the privacy policy URL (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/`), genuine desktop screenshots from `store-assets/microsoft-store/screenshots/`, and accessibility declarations (keyboard navigation, Narrator support, WCAG AA contrast, Windows Contrast Themes).
4. Submit for certification. Microsoft handles production MSIX signing after certification succeeds.
