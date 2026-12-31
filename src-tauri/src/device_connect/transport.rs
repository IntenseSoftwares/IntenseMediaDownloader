//! Bounded length-prefixed async TCP framing and directional AEAD encrypted channel
//! for `IMD-DC-v1`.

use crate::device_connect::crypto::{
    aead_decrypt, aead_encrypt, b64_decode_exact, b64_encode, AAD_FRAME_PREFIX,
};
use crate::device_connect::protocol::{SessionMessage, WireMessage, MAX_FRAME_BYTES};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use zeroize::Zeroizing;

pub async fn write_wire_message(
    stream: &mut TcpStream,
    msg: &WireMessage,
    timeout_dur: Duration,
) -> Result<(), String> {
    let payload =
        serde_json::to_vec(msg).map_err(|e| format!("Failed serializing wire message: {e}"))?;
    write_raw_frame(stream, &payload, timeout_dur).await
}

pub async fn read_wire_message(
    stream: &mut TcpStream,
    timeout_dur: Duration,
) -> Result<WireMessage, String> {
    let raw = read_raw_frame(stream, timeout_dur).await?;
    serde_json::from_slice(&raw).map_err(|e| format!("Malformed wire message: {e}"))
}

pub async fn write_raw_frame(
    stream: &mut TcpStream,
    payload: &[u8],
    timeout_dur: Duration,
) -> Result<(), String> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err("Frame exceeds maximum allowed size (1 MiB).".to_string());
    }
    let len = payload.len() as u32;
    let op = async {
        stream
            .write_all(&len.to_be_bytes())
            .await
            .map_err(|e| format!("Write length failed: {e}"))?;
        stream
            .write_all(payload)
            .await
            .map_err(|e| format!("Write payload failed: {e}"))?;
        stream
            .flush()
            .await
            .map_err(|e| format!("Flush failed: {e}"))?;
        Ok::<(), String>(())
    };
    tokio::time::timeout(timeout_dur, op)
        .await
        .map_err(|_| "Network write timed out.".to_string())?
}

pub async fn read_raw_frame(
    stream: &mut TcpStream,
    timeout_dur: Duration,
) -> Result<Vec<u8>, String> {
    let op = async {
        let mut len_buf = [0u8; 4];
        stream
            .read_exact(&mut len_buf)
            .await
            .map_err(|e| format!("Connection closed or read error: {e}"))?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 || len > MAX_FRAME_BYTES {
            return Err(format!("Rejected invalid frame length: {len} bytes."));
        }
        let mut buf = vec![0u8; len];
        stream
            .read_exact(&mut buf)
            .await
            .map_err(|e| format!("Incomplete frame payload: {e}"))?;
        Ok::<Vec<u8>, String>(buf)
    };
    tokio::time::timeout(timeout_dur, op)
        .await
        .map_err(|_| "Network read timed out.".to_string())?
}

/// Directional ChaCha20-Poly1305 session channel with strictly monotonic counters.
pub struct EncryptedSession {
    send_key: Zeroizing<[u8; 32]>,
    recv_key: Zeroizing<[u8; 32]>,
    send_counter: u64,
    recv_counter: u64,
}

impl EncryptedSession {
    pub fn new(send_key: Zeroizing<[u8; 32]>, recv_key: Zeroizing<[u8; 32]>) -> Self {
        Self {
            send_key,
            recv_key,
            send_counter: 0,
            recv_counter: 0,
        }
    }

    pub async fn send(
        &mut self,
        stream: &mut TcpStream,
        msg: &SessionMessage,
        timeout_dur: Duration,
    ) -> Result<(), String> {
        let plaintext =
            serde_json::to_vec(msg).map_err(|e| format!("Failed serializing session msg: {e}"))?;
        let counter = self.send_counter;
        self.send_counter = self
            .send_counter
            .checked_add(1)
            .ok_or_else(|| "Session counter exhausted.".to_string())?;
        let ct = aead_encrypt(&self.send_key, counter, AAD_FRAME_PREFIX, &plaintext)?;
        write_wire_message(
            stream,
            &WireMessage::Encrypted {
                counter,
                ciphertext_b64: b64_encode(&ct),
            },
            timeout_dur,
        )
        .await
    }

    pub async fn recv(
        &mut self,
        stream: &mut TcpStream,
        timeout_dur: Duration,
    ) -> Result<SessionMessage, String> {
        let wire = read_wire_message(stream, timeout_dur).await?;
        match wire {
            WireMessage::Encrypted {
                counter,
                ciphertext_b64,
            } => {
                if counter != self.recv_counter {
                    return Err("Out-of-order or replayed encrypted frame rejected.".to_string());
                }
                let ct = base64::Engine::decode(
                    &base64::engine::general_purpose::STANDARD,
                    ciphertext_b64.trim(),
                )
                .map_err(|_| "Invalid encrypted payload encoding.".to_string())?;
                let plaintext = aead_decrypt(&self.recv_key, counter, AAD_FRAME_PREFIX, &ct)?;
                self.recv_counter = self
                    .recv_counter
                    .checked_add(1)
                    .ok_or_else(|| "Session counter exhausted.".to_string())?;
                serde_json::from_slice(&plaintext)
                    .map_err(|e| format!("Malformed encrypted session message: {e}"))
            }
            WireMessage::Error { message, .. } => Err(message),
            _ => Err("Expected encrypted session frame.".to_string()),
        }
    }
}

pub fn decode_sig_64(b64: &str, label: &str) -> Result<[u8; 64], String> {
    b64_decode_exact::<64>(b64, label)
}
