# Contributing to Intense Media Downloader

Thank you for helping improve **Intense Media Downloader**.

## Development Setup

1. Install **Rust 1.80+** (`x86_64-pc-windows-msvc`), **Visual Studio Build Tools** (*Desktop development with C++*), and **Node.js 20+**.
2. Clone the repository and install frontend packages:

```powershell
git clone https://github.com/IntenseSoftwares/IntenseMediaDownloader.git
cd IntenseMediaDownloader
npm install
```

3. Run the app in development mode:

```powershell
npm run tauri dev
```

## Checks Before Opening a Pull Request

```powershell
npm run check
npm run build
cd src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
```

## Guidelines

- Keep changes focused and minimal; avoid rewriting unrelated modules.
- Preserve existing user data paths and database migration compatibility.
- Never commit API keys, cookies, signing private keys, downloaded media, or build directories (`target/`, `node_modules/`, `dist/`).
- Respect access controls: do not add DRM bypasses, paywall circumvention, or anti-bot/CAPTCHA evasion.
- When adding external crates or tools, update `THIRD_PARTY_NOTICES.md`.
