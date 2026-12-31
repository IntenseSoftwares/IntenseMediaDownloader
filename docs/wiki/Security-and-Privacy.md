# Security and Privacy

See also [[Privacy-and-Security]] for full desktop cookie and Telegram export details.

## Core Privacy Commitments

- Zero telemetry, zero analytics, zero ads, and zero cloud accounts.
- All settings, history, caches, logs, and optional encrypted cookie profiles remain strictly local.
- DRM, paywalls, private accounts, and anti-bot challenges are never bypassed.

## Device Connect Security (`IMD-DC-v1`)

- Disabled by default (`device_connect_enabled = false`); zero listening ports or discovery packets exist when off.
- Strict local-network peer IP verification (loopback, RFC1918, link-local, ULA). Public internet IPs are rejected.
- Argon2id salted PIN hashing at rest; PINs are never transmitted in plaintext, logged, or broadcast.
- Pairing requires ephemeral X25519 key agreement, PIN-derived HKDF-SHA256, Ed25519 identity verification, constant-time HMAC-SHA256 proof, a matching 6-digit SAS code, and explicit confirmation on both devices.
- Per-IP exponential rate limiting locks out after 5 failed pairing attempts (30s to 900s).
- Ongoing sessions use ChaCha20-Poly1305 AEAD encryption with monotonic counter nonces and a bounded anti-replay nonce cache.
- Incoming queue items enforce strict `http://`/`https://` URL checks, 500-item cap, relative path checks (no `..` or drive letters), idempotent `transfer_id` deduplication, and explicit user **Accept / Reject** confirmation by default. Both optional auto-accept controls (incoming pairing auto-accept and per-device incoming download queue auto-accept) default to **OFF**, require explicit opt-in, and preserve all cryptographic, replay, rate-limit, local-network, and local URL re-classification safeguards. Client-provided category hints are ignored; every URL is re-classified locally.
