# Intense Media Downloader - Agent Entry Router

Multi-platform media downloader and local converter by Intense Softwares (`v5.1.0`).

## Where Everything Lives

| Area | Path | Contract / Reference |
|---|---|---|
| Windows app (Svelte 5 UI) | `src/` | `ARCHITECTURE.md` |
| Windows backend (Tauri 2 / Rust) | `src-tauri/src/` | `ARCHITECTURE.md` |
| Device Connect protocol (`IMD-DC-v1`) | `src-tauri/src/device_connect/` | `src-tauri/src/device_connect/CONTEXT.md`, `docs/device-connect-protocol.md` |
| Android editions root | `Android/` | `Android/CONTEXT.md` |
| Android Uncensored (CI-built) | `Android/Uncensored/` | `Android/Uncensored/CONTEXT.md` |
| Android Play Store (manual only) | `Android/PlayStore/` | `Android/PlayStore/CONTEXT.md` |
| Release workflow & scripts | `.github/workflows/release.yml`, `scripts/release/` | `docs/RELEASING.md` |
| Documentation & Wiki source | `docs/wiki/`, `README.md`, `CHANGELOG.md` | `docs/wiki/Home.md` |

## Rules

- Keep `Android/Uncensored/` and `Android/PlayStore/` completely separate (IDs, signing, storage, builds).
- **Never** compile `Android/PlayStore/` in GitHub Actions.
- **Never** fabricate release URLs, test results, or bypass DRM/CAPTCHA/anti-bot checks.
- **Never** store Device Connect PINs in plaintext or broadcast them during discovery.
- Load only the contract and files relevant to your current step.
