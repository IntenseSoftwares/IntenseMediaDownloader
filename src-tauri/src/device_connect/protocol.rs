//! Wire message types and framing constants for the `IMD-DC-v1` LAN protocol.
//! Shared byte-for-byte with `Android/Uncensored/` and `Android/PlayStore/`.
//! See `docs/device-connect-protocol.md` for the authoritative specification.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u8 = 1;
pub const MDNS_SERVICE_TYPE: &str = "_imd-connect._tcp.local.";
pub const DEFAULT_TCP_PORT: u16 = 47_831;
pub const DISCOVERY_UDP_PORT: u16 = 47_832;
pub const BEACON_MAGIC: &str = "IMD-DC-BEACON-v1";
pub const MAX_FRAME_BYTES: usize = 1_048_576; // 1 MiB
pub const MAX_QUEUE_ITEMS: usize = 500;
pub const MAX_URL_LEN: usize = 2048;
pub const MAX_DEVICE_NAME_LEN: usize = 48;
pub const MAX_TIMESTAMP_DRIFT_MS: i64 = 120_000;
pub const PAIR_CONFIRM_TIMEOUT_SECS: u64 = 90;
pub const HANDSHAKE_TIMEOUT_SECS: u64 = 15;
pub const TRANSFER_TIMEOUT_SECS: u64 = 30;

/// Public beacon broadcast over UDP fallback (strictly no PIN or secrets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryBeacon {
    pub magic: String,
    pub v: u8,
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub device_type: String,
    pub port: u16,
    pub fp: String,
}

/// Discovered IMD peer on the local network (safe to display in UI).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub device_id: String,
    pub device_name: String,
    pub device_type: String,
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
    pub source: String, // "mdns" | "udp_fallback"
    pub last_seen_at: String,
    pub paired: bool,
    pub online: bool,
}

/// Trusted paired device view exposed to the frontend (never includes secret keys).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedDeviceView {
    pub device_id: String,
    pub device_name: String,
    pub device_type: String,
    pub fingerprint: String,
    pub last_host: Option<String>,
    pub last_port: Option<u16>,
    pub paired_at: String,
    pub last_connected_at: Option<String>,
    pub online: bool,
    pub requires_repair: bool,
    #[serde(default)]
    pub auto_accept_downloads: bool,
}

/// Public summary of local Device Connect state (never exposes PIN, hash, or private keys).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConnectStatus {
    pub enabled: bool,
    pub running: bool,
    pub device_id: String,
    pub device_name: String,
    pub device_type: String,
    pub fingerprint: String,
    pub port: u16,
    pub pin_configured: bool,
    #[serde(default)]
    pub auto_accept_pairing: bool,
    pub last_error: Option<String>,
    pub discovered_devices: Vec<DiscoveredDevice>,
    pub paired_devices: Vec<PairedDeviceView>,
    pub pending_pairings: Vec<PendingPairingRequest>,
    pub incoming_transfers: Vec<TransferRecord>,
    pub outgoing_transfers: Vec<TransferRecord>,
}

/// Safe metadata shown to user when confirming an incoming or outgoing pairing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingPairingRequest {
    pub request_id: String,
    pub direction: String, // "incoming" | "outgoing"
    pub peer_device_id: String,
    pub peer_device_name: String,
    pub peer_device_type: String,
    pub peer_fingerprint: String,
    pub peer_host: String,
    pub sas_code: String,
    pub created_at: String,
    pub expires_at: String,
    pub status: String, // "awaiting_confirmation" | "waiting_peer" | "accepted" | "rejected" | "failed"
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferQueueItem {
    pub item_id: String,
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_mode")]
    pub mode: String, // "audio" | "video" | "auto"
    #[serde(default)]
    pub output_format: Option<String>,
    #[serde(default)]
    pub quality_hint: Option<String>,
    #[serde(default)]
    pub destination_hint: Option<String>,
    #[serde(default)]
    pub collection_name: Option<String>,
    /// Informational only — receiving device ALWAYS re-classifies `url` locally.
    #[serde(default)]
    pub client_category_hint: Option<String>,
}

fn default_mode() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransferStatus {
    Sending,
    Received,
    AwaitingApproval,
    Accepted,
    Rejected,
    Failed,
    DeviceDisconnected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRecord {
    pub transfer_id: String,
    pub direction: String, // "incoming" | "outgoing"
    pub peer_device_id: String,
    pub peer_device_name: String,
    pub status: TransferStatus,
    pub items: Vec<TransferQueueItem>,
    pub item_count: usize,
    pub created_at: String,
    pub updated_at: String,
    pub message: Option<String>,
    pub queued_count: Option<usize>,
    pub route_summary: Option<Vec<String>>,
}

/// Unencrypted handshake envelope messages.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireMessage {
    PairHello {
        proto: u8,
        device_id: String,
        device_name: String,
        device_type: String,
        ed25519_pub_b64: String,
        eph_x25519_pub_b64: String,
        nonce_i_b64: String,
        ts_unix_ms: i64,
    },
    PairChallenge {
        proto: u8,
        device_id: String,
        device_name: String,
        device_type: String,
        ed25519_pub_b64: String,
        eph_x25519_pub_b64: String,
        nonce_r_b64: String,
        pin_salt_b64: String,
        ts_unix_ms: i64,
        sig_r_b64: String,
    },
    PairProof {
        proof_i_b64: String,
        sig_i_b64: String,
    },
    PairPending {
        proof_r_b64: String,
        sas_code: String,
    },
    PairEncryptedResult {
        nonce_counter: u64,
        ciphertext_b64: String,
    },
    PairAck {
        accepted: bool,
    },
    SessionHello {
        proto: u8,
        device_id: String,
        eph_x25519_pub_b64: String,
        nonce_c_b64: String,
        ts_unix_ms: i64,
    },
    SessionChallenge {
        proto: u8,
        device_id: String,
        eph_x25519_pub_b64: String,
        nonce_s_b64: String,
        ts_unix_ms: i64,
        sig_s_b64: String,
    },
    Encrypted {
        counter: u64,
        ciphertext_b64: String,
    },
    Error {
        code: String,
        message: String,
    },
}

/// Decrypted result sent by Responder after user confirms/rejects pairing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairResultPayload {
    pub accepted: bool,
    pub shared_pairing_secret_b64: Option<String>,
    pub message: Option<String>,
}

/// Decrypted messages inside an authenticated encrypted session.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionMessage {
    SessionAuth {
        sig_c_b64: String,
    },
    SessionReady {
        device_id: String,
        device_name: String,
        device_type: String,
    },
    Ping {
        ts_unix_ms: i64,
    },
    Pong {
        ts_unix_ms: i64,
        device_name: String,
    },
    QueueTransfer {
        transfer_id: String,
        sender_device_id: String,
        sender_device_name: String,
        created_at: String,
        items: Vec<TransferQueueItem>,
    },
    TransferAck {
        transfer_id: String,
        status: TransferStatus,
        item_count: usize,
        duplicate: bool,
        message: Option<String>,
    },
    TransferStatusUpdate {
        transfer_id: String,
        status: TransferStatus,
        message: Option<String>,
        queued_count: Option<usize>,
    },
}

pub fn current_device_type() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn current_device_prefix() -> &'static str {
    if cfg!(target_os = "windows") {
        "IMD-DESKTOP"
    } else if cfg!(target_os = "android") {
        "IMD-ANDROID"
    } else if cfg!(target_os = "macos") {
        "IMD-MAC"
    } else {
        "IMD-LINUX"
    }
}
