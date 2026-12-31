//! Authenticated pairing handshake (`IMD-DC-PAIR-v1`).
//! Uses ephemeral X25519 DH + PIN-derived HKDF + Ed25519 identity signatures + constant-time
//! HMAC-SHA256 proof + 6-digit SAS code + explicit mutual confirmation on both devices.
//! The PIN is never transmitted in plaintext or logged.

use crate::device_connect::crypto::{
    aead_decrypt, aead_encrypt, b64_decode_exact, b64_encode, compute_sas_code,
    derive_pair_session_key, derive_pin_secret, ed25519_sign, ed25519_verify,
    generate_ephemeral_x25519, hmac_sha256, pair_transcript_hash, public_key_fingerprint,
    random_bytes, verify_hmac_ct, x25519_shared_secret, AAD_PAIR_RESULT,
};
use crate::device_connect::devices::DeviceStore;
use crate::device_connect::protocol::{
    current_device_type, PairResultPayload, PairedDeviceView, PendingPairingRequest, WireMessage,
    HANDSHAKE_TIMEOUT_SECS, MAX_TIMESTAMP_DRIFT_MS, PAIR_CONFIRM_TIMEOUT_SECS, PROTOCOL_VERSION,
};
use crate::device_connect::transport::{decode_sig_64, read_wire_message, write_wire_message};
use crate::device_connect::validation::{
    validate_device_id, validate_device_name, validate_pin,
};
use crate::models::utc_now_iso;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::oneshot;

pub type PendingDecisionMap = Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>;
pub type PendingRequestMap = Arc<Mutex<HashMap<String, PendingPairingRequest>>>;

#[allow(clippy::too_many_arguments)]
pub async fn handle_incoming_pair_hello(
    stream: &mut TcpStream,
    peer_ip: String,
    local_device_name: String,
    auto_accept_pairing: bool,
    store: Arc<Mutex<DeviceStore>>,
    pending_decisions: PendingDecisionMap,
    pending_requests: PendingRequestMap,
    on_update: Arc<dyn Fn() + Send + Sync>,
    hello: WireMessage,
) -> Result<(Option<PairedDeviceView>, bool), String> {
    let hs_timeout = Duration::from_secs(HANDSHAKE_TIMEOUT_SECS);
    let WireMessage::PairHello {
        proto,
        device_id: raw_peer_id,
        device_name: raw_peer_name,
        device_type: raw_peer_type,
        ed25519_pub_b64: peer_ed_b64,
        eph_x25519_pub_b64: peer_eph_b64,
        nonce_i_b64,
        ts_unix_ms,
    } = hello
    else {
        return Err("Expected pair_hello.".to_string());
    };

    if proto != PROTOCOL_VERSION {
        let _ = write_wire_message(
            stream,
            &WireMessage::Error {
                code: "unsupported_version".into(),
                message: "Unsupported Device Connect protocol version.".into(),
            },
            hs_timeout,
        )
        .await;
        return Err("Unsupported protocol version.".to_string());
    }

    let now_ms = chrono::Utc::now().timestamp_millis();
    if (now_ms - ts_unix_ms).abs() > MAX_TIMESTAMP_DRIFT_MS {
        let _ = write_wire_message(
            stream,
            &WireMessage::Error {
                code: "clock_skew".into(),
                message: "Device clocks differ by more than 2 minutes.".into(),
            },
            hs_timeout,
        )
        .await;
        return Err("Rejected pairing due to timestamp drift.".to_string());
    }

    let peer_id = validate_device_id(&raw_peer_id)?;
    let peer_name = validate_device_name(&raw_peer_name)?;
    let peer_type: String = raw_peer_type
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    let peer_ed_pub = b64_decode_exact::<32>(&peer_ed_b64, "peer ed25519 pubkey")?;
    let peer_eph_pub = b64_decode_exact::<32>(&peer_eph_b64, "peer x25519 pubkey")?;
    let nonce_i = b64_decode_exact::<32>(&nonce_i_b64, "nonce_i")?;

    let setup = {
        let mut st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        if let Err(limit_msg) = st.check_rate_limit(&peer_ip) {
            Err(("rate_limited", limit_msg))
        } else if !st.check_and_record_nonce(&nonce_i_b64) {
            Err(("replay", "Replayed pairing nonce rejected.".to_string()))
        } else if !st.pin_configured() {
            Err((
                "pin_not_configured",
                "Configure a Device PIN on the receiving device before pairing.".to_string(),
            ))
        } else {
            let (salt, secret) = st.pin_salt_and_secret()?;
            Ok((
                st.device_id().to_string(),
                st.ed25519_pub_bytes()?,
                st.ed25519_pub_b64().to_string(),
                st.signing_key()?,
                salt,
                secret,
            ))
        }
    };
    let (local_id, local_ed_pub, local_ed_b64, local_sk, pin_salt, pin_secret) = match setup {
        Ok(vals) => vals,
        Err((code, msg)) => {
            if code != "replay" {
                let _ = write_wire_message(
                    stream,
                    &WireMessage::Error {
                        code: code.into(),
                        message: msg.clone(),
                    },
                    hs_timeout,
                )
                .await;
            }
            return Err(msg);
        }
    };

    let (my_eph_sk, my_eph_pk) = generate_ephemeral_x25519();
    let nonce_r = random_bytes::<32>();
    let transcript = pair_transcript_hash(
        &peer_id,
        &local_id,
        &peer_ed_pub,
        &local_ed_pub,
        &peer_eph_pub,
        &my_eph_pk,
        &nonce_i,
        &nonce_r,
    );

    let mut sig_r_msg = Vec::with_capacity(6 + 32);
    sig_r_msg.extend_from_slice(b"pair-r");
    sig_r_msg.extend_from_slice(&transcript);
    let sig_r = ed25519_sign(&local_sk, &sig_r_msg);

    write_wire_message(
        stream,
        &WireMessage::PairChallenge {
            proto: PROTOCOL_VERSION,
            device_id: local_id.clone(),
            device_name: local_device_name,
            device_type: current_device_type().to_string(),
            ed25519_pub_b64: local_ed_b64,
            eph_x25519_pub_b64: b64_encode(&my_eph_pk),
            nonce_r_b64: b64_encode(&nonce_r),
            pin_salt_b64: b64_encode(&pin_salt),
            ts_unix_ms: chrono::Utc::now().timestamp_millis(),
            sig_r_b64: b64_encode(&sig_r),
        },
        hs_timeout,
    )
    .await?;

    let proof_msg = read_wire_message(stream, hs_timeout).await?;
    let WireMessage::PairProof {
        proof_i_b64,
        sig_i_b64,
    } = proof_msg
    else {
        return Err("Expected pair_proof.".to_string());
    };
    let proof_i = b64_decode_exact::<32>(&proof_i_b64, "proof_i")?;
    let sig_i = decode_sig_64(&sig_i_b64, "sig_i")?;

    let ecdh = x25519_shared_secret(my_eph_sk, &peer_eph_pub)?;
    let session_key = derive_pair_session_key(&ecdh, &pin_secret, &transcript);

    let mut client_proof_input = Vec::with_capacity(12 + 32);
    client_proof_input.extend_from_slice(b"client-proof");
    client_proof_input.extend_from_slice(&transcript);

    let mut sig_i_input = Vec::with_capacity(6 + 32 + 32);
    sig_i_input.extend_from_slice(b"pair-i");
    sig_i_input.extend_from_slice(&transcript);
    sig_i_input.extend_from_slice(&proof_i);

    let proof_ok = verify_hmac_ct(&session_key, &client_proof_input, &proof_i)
        && ed25519_verify(&peer_ed_pub, &sig_i_input, &sig_i).is_ok();

    if !proof_ok {
        if let Ok(mut st) = store.lock() {
            st.record_pairing_failure(&peer_ip);
        }
        let _ = write_wire_message(
            stream,
            &WireMessage::Error {
                code: "auth_failed".into(),
                message: "Authentication failed.".into(),
            },
            hs_timeout,
        )
        .await;
        return Err("Authentication failed.".to_string());
    }

    if let Ok(mut st) = store.lock() {
        st.record_pairing_success(&peer_ip);
    }

    let mut server_proof_input = Vec::with_capacity(12 + 32);
    server_proof_input.extend_from_slice(b"server-proof");
    server_proof_input.extend_from_slice(&transcript);
    let proof_r = hmac_sha256(&session_key, &server_proof_input);
    let sas_code = compute_sas_code(&transcript);

    write_wire_message(
        stream,
        &WireMessage::PairPending {
            proof_r_b64: b64_encode(&proof_r),
            sas_code: sas_code.clone(),
        },
        hs_timeout,
    )
    .await?;

    let request_id = format!("pair_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    let peer_fp = public_key_fingerprint(&peer_ed_pub);
    let accepted = if auto_accept_pairing {
        // All cryptographic checks (protocol version, local-network guard, timestamp window,
        // replay nonce, rate limit, PIN-derived HMAC proof, and Ed25519 identity signature)
        // have already passed above. Skip manual SAS prompt only when explicitly opted in.
        true
    } else {
        // Wait for explicit user confirmation on the receiving device.
        let now_dt = chrono::Utc::now();
        let expires_dt = now_dt + chrono::Duration::seconds(PAIR_CONFIRM_TIMEOUT_SECS as i64);
        let req = PendingPairingRequest {
            request_id: request_id.clone(),
            direction: "incoming".to_string(),
            peer_device_id: peer_id.clone(),
            peer_device_name: peer_name.clone(),
            peer_device_type: if peer_type.is_empty() {
                "unknown".to_string()
            } else {
                peer_type.clone()
            },
            peer_fingerprint: peer_fp,
            peer_host: peer_ip.clone(),
            sas_code,
            created_at: now_dt.to_rfc3339(),
            expires_at: expires_dt.to_rfc3339(),
            status: "awaiting_confirmation".to_string(),
            message: Some("Verify the 6-digit code matches the other device, then accept.".to_string()),
        };

        let (tx, rx) = oneshot::channel::<bool>();
        if let Ok(mut d) = pending_decisions.lock() {
            d.insert(request_id.clone(), tx);
        }
        if let Ok(mut m) = pending_requests.lock() {
            m.insert(request_id.clone(), req);
        }
        on_update();

        let val = match tokio::time::timeout(Duration::from_secs(PAIR_CONFIRM_TIMEOUT_SECS), rx).await
        {
            Ok(Ok(v)) => v,
            _ => false,
        };

        if let Ok(mut d) = pending_decisions.lock() {
            d.remove(&request_id);
        }
        val
    };

    if !accepted {
        let payload = PairResultPayload {
            accepted: false,
            shared_pairing_secret_b64: None,
            message: Some("Pairing request was rejected or timed out.".to_string()),
        };
        let ct = aead_encrypt(
            &session_key,
            0,
            AAD_PAIR_RESULT,
            &serde_json::to_vec(&payload).unwrap_or_default(),
        )?;
        let _ = write_wire_message(
            stream,
            &WireMessage::PairEncryptedResult {
                nonce_counter: 0,
                ciphertext_b64: b64_encode(&ct),
            },
            hs_timeout,
        )
        .await;
        if let Ok(mut m) = pending_requests.lock() {
            m.remove(&request_id);
        }
        on_update();
        return Ok((None, false));
    }

    let shared_secret = random_bytes::<32>();
    let payload = PairResultPayload {
        accepted: true,
        shared_pairing_secret_b64: Some(b64_encode(&shared_secret)),
        message: None,
    };
    let ct = aead_encrypt(
        &session_key,
        0,
        AAD_PAIR_RESULT,
        &serde_json::to_vec(&payload).map_err(|e| e.to_string())?,
    )?;
    write_wire_message(
        stream,
        &WireMessage::PairEncryptedResult {
            nonce_counter: 0,
            ciphertext_b64: b64_encode(&ct),
        },
        hs_timeout,
    )
    .await?;

    // Wait briefly for initiator ack before committing trusted device.
    let ack = read_wire_message(stream, hs_timeout).await?;
    let WireMessage::PairAck { accepted: peer_ok } = ack else {
        if let Ok(mut m) = pending_requests.lock() {
            m.remove(&request_id);
        }
        on_update();
        return Err("Expected pair_ack.".to_string());
    };
    if let Ok(mut m) = pending_requests.lock() {
        m.remove(&request_id);
    }
    if !peer_ok {
        on_update();
        return Ok((None, auto_accept_pairing));
    }

    let view = {
        let mut st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        st.upsert_paired_device(
            peer_id,
            peer_name,
            if peer_type.is_empty() {
                "unknown".to_string()
            } else {
                peer_type
            },
            peer_ed_b64,
            &shared_secret,
            Some(peer_ip),
            None,
        )?
    };
    on_update();
    Ok((Some(view), auto_accept_pairing))
}

#[allow(clippy::too_many_arguments)]
pub async fn initiate_pairing(
    host: &str,
    port: u16,
    expected_device_id: &str,
    pin: &str,
    local_device_name: &str,
    store: Arc<Mutex<DeviceStore>>,
    pending_requests: PendingRequestMap,
    on_update: Arc<dyn Fn() + Send + Sync>,
) -> Result<PairedDeviceView, String> {
    let valid_id = validate_device_id(expected_device_id)?;
    let valid_pin = validate_pin(pin)?;
    let hs_timeout = Duration::from_secs(HANDSHAKE_TIMEOUT_SECS);
    let addr = format!("{host}:{port}");
    let mut stream = tokio::time::timeout(hs_timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| "Connection timed out. Ensure the other device is open and on the same Wi-Fi.".to_string())?
        .map_err(|e| format!("Could not reach device at {addr}: {e}"))?;
    let peer_addr = stream
        .peer_addr()
        .map_err(|e| format!("Cannot inspect peer address: {e}"))?;
    if !crate::device_connect::validation::is_local_network_ip(peer_addr.ip()) {
        return Err("Refusing pairing with non-local IP address.".to_string());
    }

    let (local_id, local_ed_pub, local_ed_b64, local_sk) = {
        let st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        (
            st.device_id().to_string(),
            st.ed25519_pub_bytes()?,
            st.ed25519_pub_b64().to_string(),
            st.signing_key()?,
        )
    };
    let (my_eph_sk, my_eph_pk) = generate_ephemeral_x25519();
    let nonce_i = random_bytes::<32>();

    write_wire_message(
        &mut stream,
        &WireMessage::PairHello {
            proto: PROTOCOL_VERSION,
            device_id: local_id.clone(),
            device_name: local_device_name.to_string(),
            device_type: current_device_type().to_string(),
            ed25519_pub_b64: local_ed_b64,
            eph_x25519_pub_b64: b64_encode(&my_eph_pk),
            nonce_i_b64: b64_encode(&nonce_i),
            ts_unix_ms: chrono::Utc::now().timestamp_millis(),
        },
        hs_timeout,
    )
    .await?;

    let challenge = read_wire_message(&mut stream, hs_timeout).await?;
    let (
        peer_id,
        peer_name,
        peer_type,
        peer_ed_b64,
        peer_eph_b64,
        nonce_r_b64,
        pin_salt_b64,
        sig_r_b64,
    ) = match challenge {
        WireMessage::PairChallenge {
            proto,
            device_id,
            device_name,
            device_type,
            ed25519_pub_b64,
            eph_x25519_pub_b64,
            nonce_r_b64,
            pin_salt_b64,
            ts_unix_ms,
            sig_r_b64,
        } => {
            if proto != PROTOCOL_VERSION {
                return Err("Device uses an incompatible protocol version.".to_string());
            }
            if (chrono::Utc::now().timestamp_millis() - ts_unix_ms).abs() > MAX_TIMESTAMP_DRIFT_MS {
                return Err("Device clocks differ by more than 2 minutes.".to_string());
            }
            (
                validate_device_id(&device_id)?,
                validate_device_name(&device_name)?,
                device_type,
                ed25519_pub_b64,
                eph_x25519_pub_b64,
                nonce_r_b64,
                pin_salt_b64,
                sig_r_b64,
            )
        }
        WireMessage::Error { message, .. } => return Err(message),
        _ => return Err("Unexpected pairing response from peer.".to_string()),
    };

    if peer_id != valid_id {
        return Err("Connected device ID does not match the ID you entered.".to_string());
    }

    let peer_ed_pub = b64_decode_exact::<32>(&peer_ed_b64, "peer ed25519 pubkey")?;
    let peer_eph_pub = b64_decode_exact::<32>(&peer_eph_b64, "peer x25519 pubkey")?;
    let nonce_r = b64_decode_exact::<32>(&nonce_r_b64, "nonce_r")?;
    let pin_salt = b64_decode_exact::<16>(&pin_salt_b64, "pin_salt")?;
    let sig_r = decode_sig_64(&sig_r_b64, "sig_r")?;

    let transcript = pair_transcript_hash(
        &local_id,
        &peer_id,
        &local_ed_pub,
        &peer_ed_pub,
        &my_eph_pk,
        &peer_eph_pub,
        &nonce_i,
        &nonce_r,
    );

    let mut sig_r_msg = Vec::with_capacity(6 + 32);
    sig_r_msg.extend_from_slice(b"pair-r");
    sig_r_msg.extend_from_slice(&transcript);
    ed25519_verify(&peer_ed_pub, &sig_r_msg, &sig_r)?;

    let ecdh = x25519_shared_secret(my_eph_sk, &peer_eph_pub)?;
    let pin_secret = derive_pin_secret(&valid_pin, &pin_salt);
    let session_key = derive_pair_session_key(&ecdh, &pin_secret, &transcript);

    let mut client_proof_input = Vec::with_capacity(12 + 32);
    client_proof_input.extend_from_slice(b"client-proof");
    client_proof_input.extend_from_slice(&transcript);
    let proof_i = hmac_sha256(&session_key, &client_proof_input);

    let mut sig_i_input = Vec::with_capacity(6 + 32 + 32);
    sig_i_input.extend_from_slice(b"pair-i");
    sig_i_input.extend_from_slice(&transcript);
    sig_i_input.extend_from_slice(&proof_i);
    let sig_i = ed25519_sign(&local_sk, &sig_i_input);

    write_wire_message(
        &mut stream,
        &WireMessage::PairProof {
            proof_i_b64: b64_encode(&proof_i),
            sig_i_b64: b64_encode(&sig_i),
        },
        hs_timeout,
    )
    .await?;

    let pending_wire = read_wire_message(&mut stream, hs_timeout).await?;
    let (proof_r_b64, sas_code) = match pending_wire {
        WireMessage::PairPending {
            proof_r_b64,
            sas_code,
        } => (proof_r_b64, sas_code),
        WireMessage::Error { message, .. } => return Err(message),
        _ => return Err("Unexpected response during PIN verification.".to_string()),
    };

    let proof_r = b64_decode_exact::<32>(&proof_r_b64, "proof_r")?;
    let mut server_proof_input = Vec::with_capacity(12 + 32);
    server_proof_input.extend_from_slice(b"server-proof");
    server_proof_input.extend_from_slice(&transcript);
    if !verify_hmac_ct(&session_key, &server_proof_input, &proof_r) {
        return Err("Authentication failed.".to_string());
    }
    let expected_sas = compute_sas_code(&transcript);
    if sas_code != expected_sas {
        return Err("Verification code mismatch.".to_string());
    }

    let request_id = format!("pair_out_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    let now_dt = chrono::Utc::now();
    let expires_dt = now_dt + chrono::Duration::seconds(PAIR_CONFIRM_TIMEOUT_SECS as i64);
    let req = PendingPairingRequest {
        request_id: request_id.clone(),
        direction: "outgoing".to_string(),
        peer_device_id: peer_id.clone(),
        peer_device_name: peer_name.clone(),
        peer_device_type: peer_type.clone(),
        peer_fingerprint: public_key_fingerprint(&peer_ed_pub),
        peer_host: host.to_string(),
        sas_code: expected_sas,
        created_at: utc_now_iso(),
        expires_at: expires_dt.to_rfc3339(),
        status: "waiting_peer".to_string(),
        message: Some(format!("Confirm the verification code on {peer_name}.")),
    };
    if let Ok(mut m) = pending_requests.lock() {
        m.insert(request_id.clone(), req);
    }
    on_update();

    let result_wire = read_wire_message(
        &mut stream,
        Duration::from_secs(PAIR_CONFIRM_TIMEOUT_SECS + 5),
    )
    .await;
    if let Ok(mut m) = pending_requests.lock() {
        m.remove(&request_id);
    }
    on_update();

    let WireMessage::PairEncryptedResult {
        nonce_counter,
        ciphertext_b64,
    } = result_wire?
    else {
        return Err("Peer did not return encrypted pairing result.".to_string());
    };
    let ct = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        ciphertext_b64.trim(),
    )
    .map_err(|_| "Corrupted encrypted pairing result.".to_string())?;
    let pt = aead_decrypt(&session_key, nonce_counter, AAD_PAIR_RESULT, &ct)?;
    let payload: PairResultPayload =
        serde_json::from_slice(&pt).map_err(|_| "Invalid pairing result payload.".to_string())?;

    if !payload.accepted {
        let _ = write_wire_message(&mut stream, &WireMessage::PairAck { accepted: false }, hs_timeout).await;
        return Err(
            payload
                .message
                .unwrap_or_else(|| "Pairing was rejected on the other device.".to_string()),
        );
    }

    let secret_b64 = payload
        .shared_pairing_secret_b64
        .ok_or_else(|| "Peer omitted shared pairing key.".to_string())?;
    let shared_secret = b64_decode_exact::<32>(&secret_b64, "shared_pairing_secret")?;

    write_wire_message(&mut stream, &WireMessage::PairAck { accepted: true }, hs_timeout).await?;

    let view = {
        let mut st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        st.upsert_paired_device(
            peer_id,
            peer_name,
            peer_type,
            peer_ed_b64,
            &shared_secret,
            Some(host.to_string()),
            Some(port),
        )?
    };
    on_update();
    Ok(view)
}
