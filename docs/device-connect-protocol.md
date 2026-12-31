# Device Connect Protocol Specification (`IMD-DC-v1`)

Single source of truth shared by:
- Windows / Desktop Rust implementation: `src-tauri/src/device_connect/`
- Android Uncensored Kotlin implementation: `Android/Uncensored/`
- Android Play Store Kotlin implementation: `Android/PlayStore/`

No cloud account or external server is required. All traffic stays on explicitly enabled local-network connections.

## 1. Service Discovery

- **Primary:** mDNS / DNS-SD service type `_imd-connect._tcp.local.`
  - Instance name: `<device_id>._imd-connect._tcp.local.`
  - TXT records (public metadata only — NEVER PINs or keys):
    - `v=1`
    - `id=<IMD-DESKTOP-XXXXXX | IMD-ANDROID-XXXXXX>`
    - `name=<friendly UTF-8 name, max 48 chars>`
    - `type=<windows | android | android-playstore | linux | macos>`
    - `port=<TCP port, default 47831>`
    - `fp=<first 16 lowercase hex chars of SHA-256(ed25519_pubkey)>`
- **Fallback:** UDP broadcast beacon on port `47832` (RFC1918 / link-local only):
  ```json
  {"magic":"IMD-DC-BEACON-v1","v":1,"id":"...","name":"...","type":"...","port":47831,"fp":"..."}
  ```
- Neither listener nor beacon starts when Device Connect is disabled (OFF by default).

## 2. Wire Framing

- TCP stream, length-prefixed frames: `[4-byte big-endian u32 length][payload]`
- Maximum frame size: `1_048_576` bytes (1 MiB)
- Handshake read/write timeout: `15s`; transfer timeout: `30s`
- Peer IP MUST satisfy local-network guard (loopback, RFC1918 IPv4, link-local IPv4 `169.254.0.0/16`, IPv6 loopback, ULA `fc00::/7`, link-local `fe80::/10`). Public internet IPs are rejected.

## 3. Cryptographic Primitives (Standard RFCs)

| Purpose | Algorithm |
|---|---|
| Long-term device identity | Ed25519 (RFC 8032) |
| Ephemeral key agreement | X25519 (RFC 7748) |
| Key derivation | HKDF-SHA256 (RFC 5869) |
| Challenge / proof MAC | HMAC-SHA256 (RFC 2104) |
| AEAD session encryption | ChaCha20-Poly1305 (RFC 8439) |
| PIN hash at rest | Argon2id (RFC 9106, `m=19456, t=2, p=1`) |
| PIN pairing secret derivation | `HKDF-SHA256(ikm=utf8(pin), salt=pin_salt, info="IMD-DC-v1-pin-secret")` |

Note: Nonce for ChaCha20-Poly1305 is 12 bytes: `[0, 0, 0, 0] || counter.to_be_bytes()` (8-byte monotonic u64 counter starting at `0` per direction). AAD is `"IMD-DC-v1-frame" || counter.to_be_bytes()`.

## 4. Pairing Handshake (`pair_hello` → `pair_challenge` → `pair_proof` → user confirm → `pair_result`)

1. Initiator connects to Responder TCP port and sends `pair_hello` JSON frame containing `device_id`, `device_name`, `device_type`, `ed25519_pub_b64`, `eph_x25519_pub_b64`, `nonce_i_b64` (32 bytes), `ts_unix_ms`.
2. Responder enforces rate limit (5 failures → exponential lockout 30s..900s) and timestamp window (`±120s`), generates ephemeral X25519 keypair + 32-byte `nonce_r`, computes:
   - `transcript = SHA256("IMD-DC-v1-pair" || i_id || r_id || i_ed_pub || r_ed_pub || i_eph_pub || r_eph_pub || nonce_i || nonce_r)`
   - Signs `"pair-r" || transcript` with Responder Ed25519 private key.
   - Sends `pair_challenge` containing `pin_salt_b64`, `nonce_r_b64`, `eph_x25519_pub_b64`, `ed25519_pub_b64`, `sig_r_b64`.
3. Both sides compute:
   - `ecdh = X25519(eph_priv, peer_eph_pub)` (all-zero rejected)
   - `pin_secret = HKDF-SHA256(utf8(pin), pin_salt, "IMD-DC-v1-pin-secret")` (Responder loads protected copy; Initiator derives from user input)
   - `session_key = HKDF-SHA256(ecdh || pin_secret, transcript, "IMD-DC-v1-pair-session")`
   - `sas_code = format!("{:06}", u32::from_be_bytes(SHA256("IMD-DC-v1-sas" || transcript)[0..4]) % 1_000_000)`
4. Initiator computes `proof_i = HMAC-SHA256(session_key, "client-proof" || transcript)` and `sig_i = Ed25519_sign(i_ed_priv, "pair-i" || transcript || proof_i)`, sends `pair_proof`.
5. Responder verifies `proof_i` in constant time and `sig_i`. On mismatch, increments failure counter and returns generic `{"type":"error","code":"auth_failed","message":"Authentication failed."}`.
6. On valid proof, Responder computes `proof_r = HMAC-SHA256(session_key, "server-proof" || transcript)`, sends `pair_pending { proof_r_b64, sas_code }`, and prompts the user to Accept or Reject.
7. Upon mutual confirmation (within 90s), Responder generates 32-byte `shared_pairing_secret`, sends `pair_result` encrypted with `ChaCha20-Poly1305(session_key, nonce=counter(0), aad="IMD-DC-v1-pair-result")`, and both devices save the peer's trusted Ed25519 public key and encrypted `shared_pairing_secret`.

## 5. Authenticated Encrypted Session (`session_hello` → `session_challenge` → encrypted frames)

Used for `ping`, `queue_transfer`, and `transfer_status` between already-paired devices.

1. Client sends `session_hello { proto: 1, device_id, eph_x25519_pub_b64, nonce_c_b64, ts_unix_ms }`.
2. Server verifies `device_id` is paired and NOT `requires_repair`, timestamp drift `±120s`, and `nonce_c` unseen in replay cache.
3. Server responds with `session_challenge { proto: 1, device_id, eph_x25519_pub_b64, nonce_s_b64, ts_unix_ms, sig_s_b64 }` where `sig_s` signs `"sess-s" || transcript`.
4. `transcript = SHA256("IMD-DC-v1-sess" || c_id || s_id || c_eph_pub || s_eph_pub || nonce_c || nonce_s)`.
5. `ikm = ecdh || shared_pairing_secret`:
   - `c2s_key = HKDF-SHA256(ikm, transcript, "IMD-DC-v1-c2s")`
   - `s2c_key = HKDF-SHA256(ikm, transcript, "IMD-DC-v1-s2c")`
6. Client sends encrypted frame `0`: `{"type":"session_auth","sig_c_b64":"..."}` signing `"sess-c" || transcript`.
7. Server decrypts and verifies `sig_c`. Every subsequent message in either direction is AEAD-encrypted with sequential counter nonces.

## 6. Security & Validation Rules

- Only `http://` and `https://` URLs allowed (max 2048 chars, no control chars, no credentials abuse).
- Max 500 items per queue transfer.
- `destination_hint` must be a relative subpath without `..`, drive letters, or leading slashes.
- `client_category_hint` is strictly informational; the receiver ALWAYS re-classifies URLs using its own provider router.
- `transfer_id` is idempotent: retransmissions return the existing transfer status without duplicating queue jobs.
- Incoming transfers default to explicit user approval (`Review Queue`, `Accept`, `Reject`) before enqueueing into the centralized scheduler. Optionally, users may enable independent opt-in settings (both default **OFF**):
  - **Automatically accept incoming pairing requests** (shows a trust warning before enabling; still enforces PIN-derived HMAC proof, Ed25519 identity verification, replay protection, rate limiting, protocol validation, and local-network IP checks).
  - **Per-device automatic download queue acceptance** (persisted independently per paired device; reset on PIN change; still validates payloads, rejects unsupported URLs, re-classifies every URL locally, queues into the centralized scheduler, and sends status updates back to the sender).
- Changing the local PIN marks paired devices as `requires_repair = true`, resets per-device auto-accept flags to `false`, and rotates `pin_salt` and `pin_secret`.
- Revoking a device deletes its stored public key and `shared_pairing_secret`.
