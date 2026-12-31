# device_connect - shared local-network pairing and queue transfer

One job: implement the platform-independent `IMD-DC-v1` protocol for LAN discovery, PIN-authenticated pairing, encrypted sessions, and idempotent download-queue transfers.

## Inputs
- Reference (every run): `../../../docs/device-connect-protocol.md`
- Reference (every run): `../paths.rs`

Do NOT load: unrelated downloader providers, UI Svelte views, or Android Gradle files.

## Files
- `protocol.rs` — Wire message enums, constants, length-prefixed framing (`IMD-DC-v1`)
- `crypto.rs` — Ed25519 identity, X25519 DH, HKDF-SHA256, HMAC-SHA256, ChaCha20-Poly1305, Argon2id PIN hashing, DPAPI at-rest sealing
- `validation.rs` — Local-network IP guards, URL sanitization, relative path checks, PIN validation
- `devices.rs` — Persistent device identity, trusted paired devices, transfer history, replay/idempotency store, rate limiter
- `discovery.rs` — mDNS (`_imd-connect._tcp.local.`) and private-subnet UDP fallback beacon
- `pairing.rs` — Handshake state machine, SAS verification code, mutual confirmation
- `transport.rs` — Bounded async TCP framing and encrypted channel wrapper
- `queue_transfer.rs` — Transfer payload creation, validation, send/receive lifecycle, callback status
- `mod.rs` — `DeviceConnectService` coordinator wired cleanly to Tauri / callers

## Check
Run `cargo test --lib device_connect` from `src-tauri/` and verify zero warnings/failures.
