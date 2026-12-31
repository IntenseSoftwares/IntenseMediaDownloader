# Device Connect

**Device Connect** lets Windows and Android installations of Intense Media Downloader exchange download queues directly over the same local Wi-Fi network — **no cloud server, account, or internet relay is required**.

> **Default state:** **OFF.** No TCP listener, mDNS registration, or UDP beacon starts until you explicitly enable Device Connect.

## Requirements

- Both devices must be connected to the same local Wi-Fi / LAN subnet.
- **Both devices must have Intense Media Downloader open with Device Connect enabled.** Closed apps cannot receive download queues.

## Architecture & Protocol

Both Windows (`src-tauri/src/device_connect/`) and Android (`Android/Uncensored/`, `Android/PlayStore/`) implement the shared **`IMD-DC-v1`** specification documented in [`docs/device-connect-protocol.md`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/blob/main/docs/device-connect-protocol.md):

- **Discovery:** mDNS/DNS-SD (`_imd-connect._tcp.local.`) broadcasting only public non-sensitive metadata (`id`, `name`, `type`, `port`, `fp`), with a private-subnet UDP fallback beacon on port `47832`.
- **Identity:** Randomly generated device ID (`IMD-DESKTOP-XXXXXX` / `IMD-ANDROID-XXXXXX`) paired with an Ed25519 keypair. The editable device name is never used as a security identity.
- **PIN Storage:** 6–12 digit PIN hashed with **Argon2id** (never plaintext, never logged, never broadcast).
- **Pairing:** Ephemeral X25519 DH + PIN-derived HKDF-SHA256 + Ed25519 signatures + constant-time HMAC-SHA256 proof + 6-digit SAS verification code + explicit mutual confirmation on both devices.
- **Transport:** ChaCha20-Poly1305 AEAD encrypted frames with monotonic 64-bit counters and strict RFC1918/loopback/link-local IP boundaries.
- **Opt-In Auto-Accept (both OFF by default):** Users can independently enable automatic acceptance for authenticated incoming pairing requests (after acknowledging a trust warning) and per-device automatic acceptance for incoming download queues. All cryptographic, replay, rate-limit, local-network, payload validation, and local URL re-classification checks remain enforced.

See also: [[Device Pairing]], [[Queue Transfers]], [[Security and Privacy]].
