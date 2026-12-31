//! Standard RFC cryptographic primitives for `IMD-DC-v1`.
//! Zero custom cryptography:
//! - Ed25519 identity signatures (`ed25519-dalek`)
//! - X25519 ephemeral key agreement (`x25519-dalek`)
//! - HKDF-SHA256 key derivation (`hkdf`)
//! - HMAC-SHA256 proof MACs (`hmac`)
//! - ChaCha20-Poly1305 AEAD encryption (`chacha20poly1305`)
//! - Argon2id salted PIN hashing at rest (`argon2`)
//! - Windows DPAPI sealing for local at-rest secrets

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Algorithm, Argon2, Params, Version,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Nonce,
};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use x25519_dalek::{EphemeralSecret, PublicKey as X25519PublicKey};
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;

pub const INFO_PIN_SECRET: &[u8] = b"IMD-DC-v1-pin-secret";
pub const INFO_PAIR_SESSION: &[u8] = b"IMD-DC-v1-pair-session";
pub const INFO_SESS_C2S: &[u8] = b"IMD-DC-v1-c2s";
pub const INFO_SESS_S2C: &[u8] = b"IMD-DC-v1-s2c";
pub const AAD_PAIR_RESULT: &[u8] = b"IMD-DC-v1-pair-result";
pub const AAD_FRAME_PREFIX: &[u8] = b"IMD-DC-v1-frame";

const DPAPI_SEAL_PREFIX: &str = "IMDDC_DPAPI1:";

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    OsRng.fill_bytes(&mut buf);
    buf
}

pub fn b64_encode(bytes: &[u8]) -> String {
    BASE64.encode(bytes)
}

pub fn b64_decode_exact<const N: usize>(encoded: &str, label: &str) -> Result<[u8; N], String> {
    let raw = BASE64
        .decode(encoded.trim())
        .map_err(|_| format!("Invalid base64 encoding for {label}."))?;
    raw.try_into()
        .map_err(|_| format!("Unexpected length for {label} (expected {N} bytes)."))
}

pub fn generate_ed25519_keypair() -> (SigningKey, VerifyingKey) {
    let signing = SigningKey::generate(&mut OsRng);
    let verifying = signing.verifying_key();
    (signing, verifying)
}

pub fn ed25519_from_secret(bytes: &[u8; 32]) -> SigningKey {
    SigningKey::from_bytes(bytes)
}

pub fn ed25519_sign(signing: &SigningKey, msg: &[u8]) -> [u8; 64] {
    signing.sign(msg).to_bytes()
}

pub fn ed25519_verify(pub_bytes: &[u8; 32], msg: &[u8], sig_bytes: &[u8; 64]) -> Result<(), String> {
    let vk = VerifyingKey::from_bytes(pub_bytes)
        .map_err(|_| "Invalid Ed25519 public key.".to_string())?;
    let sig = Signature::from_bytes(sig_bytes);
    vk.verify(msg, &sig)
        .map_err(|_| "Invalid identity signature.".to_string())
}

pub fn public_key_fingerprint(ed_pub: &[u8; 32]) -> String {
    let hash = Sha256::digest(ed_pub);
    hex::encode(&hash[..8]) // 16 lowercase hex chars
}

pub fn generate_ephemeral_x25519() -> (EphemeralSecret, [u8; 32]) {
    let secret = EphemeralSecret::random_from_rng(OsRng);
    let public = X25519PublicKey::from(&secret);
    (secret, public.to_bytes())
}

pub fn x25519_shared_secret(
    my_secret: EphemeralSecret,
    peer_pub_bytes: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, String> {
    let peer_pub = X25519PublicKey::from(*peer_pub_bytes);
    let shared = Zeroizing::new(my_secret.diffie_hellman(&peer_pub).to_bytes());
    // Reject low-order all-zero public keys / shared secrets.
    if shared.as_slice().ct_eq(&[0u8; 32]).unwrap_u8() == 1 {
        return Err("Rejected weak ephemeral key exchange value.".to_string());
    }
    Ok(shared)
}

pub fn hkdf_sha256_32(ikm: &[u8], salt: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut okm = Zeroizing::new([0u8; 32]);
    hk.expand(info, okm.as_mut())
        .expect("32 bytes is valid HKDF-SHA256 output length");
    okm
}

pub fn derive_pin_secret(pin: &str, pin_salt: &[u8; 16]) -> Zeroizing<[u8; 32]> {
    hkdf_sha256_32(pin.trim().as_bytes(), pin_salt, INFO_PIN_SECRET)
}

pub fn derive_pair_session_key(
    ecdh_shared: &[u8; 32],
    pin_secret: &[u8; 32],
    transcript_hash: &[u8; 32],
) -> Zeroizing<[u8; 32]> {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(ecdh_shared);
    ikm[32..].copy_from_slice(pin_secret);
    hkdf_sha256_32(ikm.as_slice(), transcript_hash, INFO_PAIR_SESSION)
}

pub fn derive_session_keys(
    ecdh_shared: &[u8; 32],
    pairing_secret: &[u8; 32],
    transcript_hash: &[u8; 32],
) -> (Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>) {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(ecdh_shared);
    ikm[32..].copy_from_slice(pairing_secret);
    let c2s = hkdf_sha256_32(ikm.as_slice(), transcript_hash, INFO_SESS_C2S);
    let s2c = hkdf_sha256_32(ikm.as_slice(), transcript_hash, INFO_SESS_S2C);
    (c2s, s2c)
}

pub fn hmac_sha256(key: &[u8; 32], data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("valid HMAC key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

pub fn verify_hmac_ct(key: &[u8; 32], data: &[u8], expected: &[u8; 32]) -> bool {
    let computed = hmac_sha256(key, data);
    computed.ct_eq(expected).unwrap_u8() == 1
}

pub fn hash_pin_argon2id(pin: &str) -> Result<String, String> {
    let params = Params::new(19_456, 2, 1, None).map_err(|e| format!("Argon2 params error: {e}"))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let salt = SaltString::generate(&mut OsRng);
    argon
        .hash_password(pin.trim().as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("Failed hashing PIN: {e}"))
}

pub fn verify_pin_argon2id(pin: &str, phc_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(pin.trim().as_bytes(), &parsed)
        .is_ok()
}

pub fn pair_transcript_hash(
    i_device_id: &str,
    r_device_id: &str,
    i_ed_pub: &[u8; 32],
    r_ed_pub: &[u8; 32],
    i_eph_pub: &[u8; 32],
    r_eph_pub: &[u8; 32],
    nonce_i: &[u8; 32],
    nonce_r: &[u8; 32],
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"IMD-DC-v1-pair");
    h.update((i_device_id.len() as u32).to_be_bytes());
    h.update(i_device_id.as_bytes());
    h.update((r_device_id.len() as u32).to_be_bytes());
    h.update(r_device_id.as_bytes());
    h.update(i_ed_pub);
    h.update(r_ed_pub);
    h.update(i_eph_pub);
    h.update(r_eph_pub);
    h.update(nonce_i);
    h.update(nonce_r);
    h.finalize().into()
}

pub fn session_transcript_hash(
    c_device_id: &str,
    s_device_id: &str,
    c_eph_pub: &[u8; 32],
    s_eph_pub: &[u8; 32],
    nonce_c: &[u8; 32],
    nonce_s: &[u8; 32],
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"IMD-DC-v1-sess");
    h.update((c_device_id.len() as u32).to_be_bytes());
    h.update(c_device_id.as_bytes());
    h.update((s_device_id.len() as u32).to_be_bytes());
    h.update(s_device_id.as_bytes());
    h.update(c_eph_pub);
    h.update(s_eph_pub);
    h.update(nonce_c);
    h.update(nonce_s);
    h.finalize().into()
}

/// 6-digit Short Authentication String displayed on both devices during pairing.
pub fn compute_sas_code(transcript_hash: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"IMD-DC-v1-sas");
    h.update(transcript_hash);
    let digest = h.finalize();
    let num = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{num:06}")
}

fn counter_nonce(counter: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&counter.to_be_bytes());
    n
}

fn frame_aad(prefix: &[u8], counter: u64) -> Vec<u8> {
    let mut aad = Vec::with_capacity(prefix.len() + 8);
    aad.extend_from_slice(prefix);
    aad.extend_from_slice(&counter.to_be_bytes());
    aad
}

pub fn aead_encrypt(
    key: &[u8; 32],
    counter: u64,
    aad_prefix: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce_bytes = counter_nonce(counter);
    let aad = frame_aad(aad_prefix, counter);
    cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| "Encryption error.".to_string())
}

pub fn aead_decrypt(
    key: &[u8; 32],
    counter: u64,
    aad_prefix: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, String> {
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce_bytes = counter_nonce(counter);
    let aad = frame_aad(aad_prefix, counter);
    cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| "Message authentication failed.".to_string())
}

/// Seal sensitive bytes at rest using Windows DPAPI (on non-Windows, base64 encoding;
/// Android uses Android Keystore / EncryptedSharedPreferences instead).
#[cfg(target_os = "windows")]
pub fn seal_secret_at_rest(plain: &[u8]) -> Result<String, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let mut input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).map_err(|_| "Secret too large.".to_string())?,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let desc: Vec<u16> = "IMD Device Connect Secret\0".encode_utf16().collect();
    let ok = unsafe {
        CryptProtectData(
            &mut input,
            desc.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err("Windows DPAPI failed to protect Device Connect key.".to_string());
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let encoded = format!("{DPAPI_SEAL_PREFIX}{}", BASE64.encode(slice));
    unsafe {
        LocalFree(output.pbData as *mut core::ffi::c_void);
    }
    Ok(encoded)
}

#[cfg(target_os = "windows")]
pub fn unseal_secret_at_rest(stored: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    let Some(b64) = stored.strip_prefix(DPAPI_SEAL_PREFIX) else {
        return Err("Stored Device Connect secret is not DPAPI-sealed.".to_string());
    };
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let raw = BASE64
        .decode(b64.trim())
        .map_err(|_| "Corrupted DPAPI secret blob.".to_string())?;
    let mut input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(raw.len()).map_err(|_| "Secret blob too large.".to_string())?,
        pbData: raw.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err("Windows DPAPI could not unprotect Device Connect secret.".to_string());
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let plain = Zeroizing::new(slice.to_vec());
    unsafe {
        LocalFree(output.pbData as *mut core::ffi::c_void);
    }
    Ok(plain)
}

#[cfg(not(target_os = "windows"))]
pub fn seal_secret_at_rest(plain: &[u8]) -> Result<String, String> {
    Ok(format!("PLAIN_B64:{}", BASE64.encode(plain)))
}

#[cfg(not(target_os = "windows"))]
pub fn unseal_secret_at_rest(stored: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    let b64 = stored.strip_prefix("PLAIN_B64:").unwrap_or(stored);
    let raw = BASE64
        .decode(b64.trim())
        .map_err(|_| "Corrupted stored secret.".to_string())?;
    Ok(Zeroizing::new(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_and_session_crypto_roundtrip_and_tamper_fails() {
        let (i_sk, i_pk) = generate_ed25519_keypair();
        let (_r_sk, r_pk) = generate_ed25519_keypair();
        let (i_eph_sk, i_eph_pk) = generate_ephemeral_x25519();
        let (r_eph_sk, r_eph_pk) = generate_ephemeral_x25519();
        let nonce_i = random_bytes::<32>();
        let nonce_r = random_bytes::<32>();
        let pin_salt = random_bytes::<16>();

        let i_shared = x25519_shared_secret(i_eph_sk, &r_eph_pk).unwrap();
        let r_shared = x25519_shared_secret(r_eph_sk, &i_eph_pk).unwrap();
        assert_eq!(i_shared.as_slice(), r_shared.as_slice());

        let t = pair_transcript_hash(
            "IMD-ANDROID-111111",
            "IMD-DESKTOP-222222",
            &i_pk.to_bytes(),
            &r_pk.to_bytes(),
            &i_eph_pk,
            &r_eph_pk,
            &nonce_i,
            &nonce_r,
        );
        let pin_ok = derive_pin_secret("482916", &pin_salt);
        let pin_bad = derive_pin_secret("999999", &pin_salt);
        let sk_i = derive_pair_session_key(&i_shared, &pin_ok, &t);
        let sk_r = derive_pair_session_key(&r_shared, &pin_ok, &t);
        let sk_bad = derive_pair_session_key(&i_shared, &pin_bad, &t);

        let proof_i = hmac_sha256(&sk_i, &t);
        assert!(verify_hmac_ct(&sk_r, &t, &proof_i));
        assert!(!verify_hmac_ct(&sk_bad, &t, &proof_i));

        let sig = ed25519_sign(&i_sk, &proof_i);
        assert!(ed25519_verify(&i_pk.to_bytes(), &proof_i, &sig).is_ok());
        assert!(ed25519_verify(&r_pk.to_bytes(), &proof_i, &sig).is_err());

        let ct = aead_encrypt(&sk_r, 0, AAD_PAIR_RESULT, b"hello-imd").unwrap();
        assert_eq!(
            aead_decrypt(&sk_i, 0, AAD_PAIR_RESULT, &ct).unwrap(),
            b"hello-imd"
        );
        assert!(aead_decrypt(&sk_i, 1, AAD_PAIR_RESULT, &ct).is_err());
        assert!(aead_decrypt(&sk_bad, 0, AAD_PAIR_RESULT, &ct).is_err());
        assert_eq!(compute_sas_code(&t).len(), 6);
    }

    #[test]
    fn argon2id_pin_hash_and_dpapi_seal_work() {
        let hash = hash_pin_argon2id("482916").unwrap();
        assert!(!hash.contains("482916"));
        assert!(verify_pin_argon2id("482916", &hash));
        assert!(!verify_pin_argon2id("482917", &hash));

        let sealed = seal_secret_at_rest(b"secret-32-byte-material-test-key").unwrap();
        assert!(!sealed.contains("secret-32-byte"));
        let opened = unseal_secret_at_rest(&sealed).unwrap();
        assert_eq!(opened.as_slice(), b"secret-32-byte-material-test-key");
    }
}
