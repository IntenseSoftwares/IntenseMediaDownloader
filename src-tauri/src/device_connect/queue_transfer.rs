//! Authenticated encrypted sessions (`IMD-DC-SESS-v1`) for liveness pings,
//! idempotent queue transfers, and transfer status updates between trusted paired devices.

use crate::device_connect::crypto::{
    b64_decode_exact, b64_encode, derive_session_keys, ed25519_sign, ed25519_verify,
    generate_ephemeral_x25519, random_bytes, session_transcript_hash, x25519_shared_secret,
};
use crate::device_connect::devices::DeviceStore;
use crate::device_connect::protocol::{
    current_device_type, SessionMessage, TransferQueueItem, TransferRecord, TransferStatus,
    WireMessage, HANDSHAKE_TIMEOUT_SECS, MAX_TIMESTAMP_DRIFT_MS, PROTOCOL_VERSION,
    TRANSFER_TIMEOUT_SECS,
};
use crate::device_connect::transport::{
    decode_sig_64, read_wire_message, write_wire_message, EncryptedSession,
};
use crate::device_connect::validation::{
    is_local_network_ip, validate_device_id, validate_device_name, validate_transfer_items,
};
use crate::models::utc_now_iso;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpStream;

pub async fn handle_incoming_session(
    stream: &mut TcpStream,
    peer_ip: String,
    local_device_name: String,
    store: Arc<Mutex<DeviceStore>>,
    on_incoming_transfer: Arc<dyn Fn(TransferRecord) + Send + Sync>,
    on_outgoing_status: Arc<dyn Fn(TransferRecord) + Send + Sync>,
    hello: WireMessage,
) -> Result<(), String> {
    let hs_timeout = Duration::from_secs(HANDSHAKE_TIMEOUT_SECS);
    let tr_timeout = Duration::from_secs(TRANSFER_TIMEOUT_SECS);

    let WireMessage::SessionHello {
        proto,
        device_id: raw_peer_id,
        eph_x25519_pub_b64: peer_eph_b64,
        nonce_c_b64,
        ts_unix_ms,
    } = hello
    else {
        return Err("Expected session_hello.".to_string());
    };
    if proto != PROTOCOL_VERSION {
        let _ = write_wire_message(
            stream,
            &WireMessage::Error {
                code: "unsupported_version".into(),
                message: "Incompatible protocol version.".into(),
            },
            hs_timeout,
        )
        .await;
        return Err("Unsupported session version.".to_string());
    }
    if (chrono::Utc::now().timestamp_millis() - ts_unix_ms).abs() > MAX_TIMESTAMP_DRIFT_MS {
        let _ = write_wire_message(
            stream,
            &WireMessage::Error {
                code: "clock_skew".into(),
                message: "Device clocks differ by more than 2 minutes.".into(),
            },
            hs_timeout,
        )
        .await;
        return Err("Session timestamp drift.".to_string());
    }

    let peer_id = validate_device_id(&raw_peer_id)?;
    let peer_eph_pub = b64_decode_exact::<32>(&peer_eph_b64, "peer x25519 pubkey")?;
    let nonce_c = b64_decode_exact::<32>(&nonce_c_b64, "nonce_c")?;

    let setup = {
        let mut st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        if !st.check_and_record_nonce(&nonce_c_b64) {
            Err(("replay", "Replayed session nonce rejected.".to_string()))
        } else {
            match st.unseal_peer_secret(&peer_id) {
                Ok((dev, secret)) => {
                    Ok((st.device_id().to_string(), st.signing_key()?, dev, secret))
                }
                Err(err) => Err(("untrusted_device", err)),
            }
        }
    };
    let (local_id, local_sk, trusted_dev, pairing_secret) = match setup {
        Ok(vals) => vals,
        Err((code, err)) => {
            if code != "replay" {
                let _ = write_wire_message(
                    stream,
                    &WireMessage::Error {
                        code: code.into(),
                        message: err.clone(),
                    },
                    hs_timeout,
                )
                .await;
            }
            return Err(err);
        }
    };

    let (my_eph_sk, my_eph_pk) = generate_ephemeral_x25519();
    let nonce_s = random_bytes::<32>();
    let transcript = session_transcript_hash(
        &peer_id,
        &local_id,
        &peer_eph_pub,
        &my_eph_pk,
        &nonce_c,
        &nonce_s,
    );
    let mut sig_s_input = Vec::with_capacity(6 + 32);
    sig_s_input.extend_from_slice(b"sess-s");
    sig_s_input.extend_from_slice(&transcript);
    let sig_s = ed25519_sign(&local_sk, &sig_s_input);

    write_wire_message(
        stream,
        &WireMessage::SessionChallenge {
            proto: PROTOCOL_VERSION,
            device_id: local_id.clone(),
            eph_x25519_pub_b64: b64_encode(&my_eph_pk),
            nonce_s_b64: b64_encode(&nonce_s),
            ts_unix_ms: chrono::Utc::now().timestamp_millis(),
            sig_s_b64: b64_encode(&sig_s),
        },
        hs_timeout,
    )
    .await?;

    let ecdh = x25519_shared_secret(my_eph_sk, &peer_eph_pub)?;
    let (c2s_key, s2c_key) = derive_session_keys(&ecdh, &pairing_secret, &transcript);
    let mut session = EncryptedSession::new(s2c_key, c2s_key);

    let auth_msg = session.recv(stream, hs_timeout).await?;
    let SessionMessage::SessionAuth { sig_c_b64 } = auth_msg else {
        return Err("Expected encrypted session_auth.".to_string());
    };
    let peer_ed_pub = b64_decode_exact::<32>(&trusted_dev.ed25519_pub_b64, "trusted ed25519 pub")?;
    let sig_c = decode_sig_64(&sig_c_b64, "sig_c")?;
    let mut sig_c_input = Vec::with_capacity(6 + 32);
    sig_c_input.extend_from_slice(b"sess-c");
    sig_c_input.extend_from_slice(&transcript);
    ed25519_verify(&peer_ed_pub, &sig_c_input, &sig_c)?;

    if let Ok(mut st) = store.lock() {
        st.touch_device_connection(&peer_id, Some(peer_ip), None);
    }

    session
        .send(
            stream,
            &SessionMessage::SessionReady {
                device_id: local_id,
                device_name: local_device_name.clone(),
                device_type: current_device_type().to_string(),
            },
            hs_timeout,
        )
        .await?;

    // Handle one authenticated command per short-lived session connection.
    let cmd = session.recv(stream, tr_timeout).await?;
    match cmd {
        SessionMessage::Ping { ts_unix_ms } => {
            session
                .send(
                    stream,
                    &SessionMessage::Pong {
                        ts_unix_ms,
                        device_name: local_device_name,
                    },
                    tr_timeout,
                )
                .await?;
        }
        SessionMessage::QueueTransfer {
            transfer_id,
            sender_device_id: _,
            sender_device_name,
            created_at,
            items,
        } => {
            let safe_tid = transfer_id
                .trim()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(64)
                .collect::<String>();
            if safe_tid.is_empty() {
                return Err("Invalid transfer_id.".to_string());
            }
            let validated_items = validate_transfer_items(&items)?;
            let sender_name = validate_device_name(&sender_device_name)
                .unwrap_or_else(|_| trusted_dev.device_name.clone());
            let count = validated_items.len();

            let auto_accept_downloads = trusted_dev.auto_accept_downloads;
            let initial_status = if auto_accept_downloads {
                TransferStatus::Received
            } else {
                TransferStatus::AwaitingApproval
            };
            let initial_message = if auto_accept_downloads {
                "Received and queued for automatic local validation.".to_string()
            } else {
                "Waiting for your review and approval.".to_string()
            };

            let (is_new, existing_status, rec) = {
                let mut st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
                if let Some(prev) = st.get_incoming_transfer(&safe_tid) {
                    (false, prev.status.clone(), prev)
                } else {
                    let rec = TransferRecord {
                        transfer_id: safe_tid.clone(),
                        direction: "incoming".to_string(),
                        peer_device_id: peer_id.clone(),
                        peer_device_name: sender_name,
                        status: initial_status.clone(),
                        items: validated_items,
                        item_count: count,
                        created_at: if created_at.trim().is_empty() {
                            utc_now_iso()
                        } else {
                            created_at.chars().take(40).collect()
                        },
                        updated_at: utc_now_iso(),
                        message: Some(initial_message),
                        queued_count: None,
                        route_summary: None,
                    };
                    let inserted = st.record_incoming_transfer(rec.clone())?;
                    (inserted, initial_status, rec)
                }
            };

            session
                .send(
                    stream,
                    &SessionMessage::TransferAck {
                        transfer_id: safe_tid,
                        status: existing_status,
                        item_count: count,
                        duplicate: !is_new,
                        message: if is_new {
                            Some(if auto_accept_downloads {
                                "Received; automatically accepting from trusted device.".to_string()
                            } else {
                                "Received and awaiting approval.".to_string()
                            })
                        } else {
                            Some("Duplicate transfer ignored (idempotent).".to_string())
                        },
                    },
                    tr_timeout,
                )
                .await?;

            if is_new {
                on_incoming_transfer(rec);
            }
        }
        SessionMessage::TransferStatusUpdate {
            transfer_id,
            status,
            message,
            queued_count,
        } => {
            let updated = {
                let mut st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
                st.update_outgoing_transfer(&transfer_id, status, message, queued_count)
            };
            if let Some(rec) = updated {
                on_outgoing_status(rec);
            }
        }
        _ => return Err("Unexpected session command.".to_string()),
    }
    Ok(())
}

pub async fn open_authenticated_session(
    host: &str,
    port: u16,
    peer_device_id: &str,
    store: Arc<Mutex<DeviceStore>>,
) -> Result<(TcpStream, EncryptedSession, String), String> {
    let hs_timeout = Duration::from_secs(HANDSHAKE_TIMEOUT_SECS);
    let addr = format!("{host}:{port}");
    let mut stream = tokio::time::timeout(hs_timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| "Device offline or unreachable.".to_string())?
        .map_err(|_| "Device offline. The IMD application must be open to receive downloads.".to_string())?;
    let peer_addr = stream
        .peer_addr()
        .map_err(|e| format!("Cannot inspect peer address: {e}"))?;
    if !is_local_network_ip(peer_addr.ip()) {
        return Err("Refusing connection to non-local IP address.".to_string());
    }

    let (local_id, local_sk, trusted_dev, pairing_secret) = {
        let st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        let (dev, secret) = st.unseal_peer_secret(peer_device_id)?;
        (st.device_id().to_string(), st.signing_key()?, dev, secret)
    };
    let (my_eph_sk, my_eph_pk) = generate_ephemeral_x25519();
    let nonce_c = random_bytes::<32>();

    write_wire_message(
        &mut stream,
        &WireMessage::SessionHello {
            proto: PROTOCOL_VERSION,
            device_id: local_id.clone(),
            eph_x25519_pub_b64: b64_encode(&my_eph_pk),
            nonce_c_b64: b64_encode(&nonce_c),
            ts_unix_ms: chrono::Utc::now().timestamp_millis(),
        },
        hs_timeout,
    )
    .await?;

    let challenge = read_wire_message(&mut stream, hs_timeout).await?;
    let (resp_id, peer_eph_b64, nonce_s_b64, sig_s_b64) = match challenge {
        WireMessage::SessionChallenge {
            proto,
            device_id,
            eph_x25519_pub_b64,
            nonce_s_b64,
            ts_unix_ms,
            sig_s_b64,
        } => {
            if proto != PROTOCOL_VERSION {
                return Err("Peer uses an incompatible protocol version.".to_string());
            }
            if (chrono::Utc::now().timestamp_millis() - ts_unix_ms).abs() > MAX_TIMESTAMP_DRIFT_MS {
                return Err("Device clocks differ by more than 2 minutes.".to_string());
            }
            (device_id, eph_x25519_pub_b64, nonce_s_b64, sig_s_b64)
        }
        WireMessage::Error { message, .. } => return Err(message),
        _ => return Err("Unexpected session response.".to_string()),
    };

    if resp_id != trusted_dev.device_id {
        return Err("Peer identity does not match the paired device.".to_string());
    }
    let peer_eph_pub = b64_decode_exact::<32>(&peer_eph_b64, "peer x25519 pubkey")?;
    let nonce_s = b64_decode_exact::<32>(&nonce_s_b64, "nonce_s")?;
    let sig_s = decode_sig_64(&sig_s_b64, "sig_s")?;
    let peer_ed_pub = b64_decode_exact::<32>(&trusted_dev.ed25519_pub_b64, "trusted ed25519 pub")?;

    let transcript = session_transcript_hash(
        &local_id,
        &resp_id,
        &my_eph_pk,
        &peer_eph_pub,
        &nonce_c,
        &nonce_s,
    );
    let mut sig_s_input = Vec::with_capacity(6 + 32);
    sig_s_input.extend_from_slice(b"sess-s");
    sig_s_input.extend_from_slice(&transcript);
    ed25519_verify(&peer_ed_pub, &sig_s_input, &sig_s)?;

    let ecdh = x25519_shared_secret(my_eph_sk, &peer_eph_pub)?;
    let (c2s_key, s2c_key) = derive_session_keys(&ecdh, &pairing_secret, &transcript);
    let mut session = EncryptedSession::new(c2s_key, s2c_key);

    let mut sig_c_input = Vec::with_capacity(6 + 32);
    sig_c_input.extend_from_slice(b"sess-c");
    sig_c_input.extend_from_slice(&transcript);
    let sig_c = ed25519_sign(&local_sk, &sig_c_input);
    session
        .send(
            &mut stream,
            &SessionMessage::SessionAuth {
                sig_c_b64: b64_encode(&sig_c),
            },
            hs_timeout,
        )
        .await?;

    let ready = session.recv(&mut stream, hs_timeout).await?;
    let SessionMessage::SessionReady { device_name, .. } = ready else {
        return Err("Session was not confirmed by peer.".to_string());
    };

    if let Ok(mut st) = store.lock() {
        st.touch_device_connection(&resp_id, Some(host.to_string()), Some(port));
    }

    Ok((stream, session, device_name))
}

pub async fn send_ping(
    host: &str,
    port: u16,
    peer_device_id: &str,
    store: Arc<Mutex<DeviceStore>>,
) -> Result<String, String> {
    let (mut stream, mut session, peer_name) =
        open_authenticated_session(host, port, peer_device_id, store).await?;
    let tr_timeout = Duration::from_secs(TRANSFER_TIMEOUT_SECS);
    session
        .send(
            &mut stream,
            &SessionMessage::Ping {
                ts_unix_ms: chrono::Utc::now().timestamp_millis(),
            },
            tr_timeout,
        )
        .await?;
    match session.recv(&mut stream, tr_timeout).await? {
        SessionMessage::Pong { device_name, .. } => Ok(device_name),
        _ => Ok(peer_name),
    }
}

pub async fn send_queue_transfer(
    host: &str,
    port: u16,
    peer_device_id: &str,
    local_device_id: &str,
    local_device_name: &str,
    transfer_id: &str,
    items: Vec<TransferQueueItem>,
    store: Arc<Mutex<DeviceStore>>,
) -> Result<TransferRecord, String> {
    let validated_items = validate_transfer_items(&items)?;
    let count = validated_items.len();
    let now = utc_now_iso();
    let initial = TransferRecord {
        transfer_id: transfer_id.to_string(),
        direction: "outgoing".to_string(),
        peer_device_id: peer_device_id.to_string(),
        peer_device_name: peer_device_id.to_string(),
        status: TransferStatus::Sending,
        items: validated_items.clone(),
        item_count: count,
        created_at: now.clone(),
        updated_at: now,
        message: Some("Connecting to paired device…".to_string()),
        queued_count: None,
        route_summary: None,
    };
    if let Ok(mut st) = store.lock() {
        let mut rec = initial.clone();
        if let Some(d) = st.get_trusted_device(peer_device_id) {
            rec.peer_device_name = d.device_name.clone();
        }
        let _ = st.record_outgoing_transfer(rec);
    }

    let (mut stream, mut session, peer_name) =
        match open_authenticated_session(host, port, peer_device_id, store.clone()).await {
            Ok(s) => s,
            Err(err) => {
                let st_code = if err.to_lowercase().contains("offline")
                    || err.to_lowercase().contains("unreachable")
                    || err.to_lowercase().contains("timed out")
                {
                    TransferStatus::DeviceDisconnected
                } else {
                    TransferStatus::Failed
                };
                if let Ok(mut st) = store.lock() {
                    if let Some(updated) =
                        st.update_outgoing_transfer(transfer_id, st_code, Some(err.clone()), None)
                    {
                        let _ = updated;
                    }
                }
                return Err(err);
            }
        };

    let tr_timeout = Duration::from_secs(TRANSFER_TIMEOUT_SECS);
    session
        .send(
            &mut stream,
            &SessionMessage::QueueTransfer {
                transfer_id: transfer_id.to_string(),
                sender_device_id: local_device_id.to_string(),
                sender_device_name: local_device_name.to_string(),
                created_at: utc_now_iso(),
                items: validated_items,
            },
            tr_timeout,
        )
        .await?;

    let ack = session.recv(&mut stream, tr_timeout).await?;
    let SessionMessage::TransferAck {
        transfer_id: _,
        status,
        item_count: _,
        duplicate,
        message,
    } = ack
    else {
        return Err("Unexpected response after queue transfer.".to_string());
    };

    let final_msg = message.or_else(|| {
        if duplicate {
            Some("Already received by peer (duplicate prevented).".to_string())
        } else {
            Some(format!("Delivered to {peer_name}; awaiting approval."))
        }
    });
    let updated = {
        let mut st = store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        st.update_outgoing_transfer(transfer_id, status, final_msg, None)
            .unwrap_or(initial)
    };
    Ok(updated)
}

pub async fn notify_transfer_status_best_effort(
    host: &str,
    port: u16,
    peer_device_id: &str,
    transfer_id: String,
    status: TransferStatus,
    message: Option<String>,
    queued_count: Option<usize>,
    store: Arc<Mutex<DeviceStore>>,
) {
    let Ok((mut stream, mut session, _)) =
        open_authenticated_session(host, port, peer_device_id, store).await
    else {
        return;
    };
    let _ = session
        .send(
            &mut stream,
            &SessionMessage::TransferStatusUpdate {
                transfer_id,
                status,
                message,
                queued_count,
            },
            Duration::from_secs(10),
        )
        .await;
}
