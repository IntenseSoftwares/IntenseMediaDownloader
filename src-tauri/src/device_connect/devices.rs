//! Persistent storage for local Device Connect identity, Argon2id PIN hash,
//! trusted paired devices, transfer records, replay nonce cache, and pairing rate limiter.
//! All private keys, PIN secrets, and shared pairing secrets are DPAPI-sealed at rest on Windows.

use crate::device_connect::crypto::{
    b64_decode_exact, b64_encode, derive_pin_secret, ed25519_from_secret,
    generate_ed25519_keypair, hash_pin_argon2id, public_key_fingerprint, random_bytes,
    seal_secret_at_rest, unseal_secret_at_rest, verify_pin_argon2id,
};
use crate::device_connect::protocol::{
    current_device_prefix, PairedDeviceView, TransferRecord, TransferStatus,
};
use crate::device_connect::validation::validate_pin;
use crate::models::utc_now_iso;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const STORE_FILE: &str = "state.json";
const MAX_TRANSFER_HISTORY: usize = 200;
const MAX_NONCE_CACHE: usize = 1024;
const MAX_FAIL_ATTEMPTS: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalIdentity {
    pub device_id: String,
    pub ed25519_pub_b64: String,
    pub ed25519_priv_sealed: String,
    pub pin_hash: Option<String>,
    pub pin_salt_b64: Option<String>,
    pub pin_secret_sealed: Option<String>,
    pub pin_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedDevice {
    pub device_id: String,
    pub device_name: String,
    pub device_type: String,
    pub ed25519_pub_b64: String,
    pub fingerprint: String,
    pub shared_secret_sealed: String,
    pub last_host: Option<String>,
    pub last_port: Option<u16>,
    pub paired_at: String,
    pub last_connected_at: Option<String>,
    #[serde(default)]
    pub requires_repair: bool,
    #[serde(default)]
    pub auto_accept_downloads: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedState {
    identity: LocalIdentity,
    #[serde(default)]
    paired_devices: Vec<TrustedDevice>,
    #[serde(default)]
    incoming_transfers: Vec<TransferRecord>,
    #[serde(default)]
    outgoing_transfers: Vec<TransferRecord>,
}

pub struct DeviceStore {
    path: PathBuf,
    state: PersistedState,
    seen_nonces_order: VecDeque<(String, Instant)>,
    seen_nonces_set: HashSet<String>,
    fail_counts: HashMap<String, (u32, Option<Instant>)>,
}

impl DeviceStore {
    pub fn load_or_create(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Failed creating Device Connect storage dir: {e}"))?;
        let path = dir.join(STORE_FILE);
        let state = if path.is_file() {
            let raw = std::fs::read_to_string(&path)
                .map_err(|e| format!("Failed reading Device Connect state: {e}"))?;
            match serde_json::from_str::<PersistedState>(&raw) {
                Ok(s) => s,
                Err(_) => Self::fresh_state()?,
            }
        } else {
            let fresh = Self::fresh_state()?;
            let _ = Self::write_state(&path, &fresh);
            fresh
        };
        Ok(Self {
            path,
            state,
            seen_nonces_order: VecDeque::new(),
            seen_nonces_set: HashSet::new(),
            fail_counts: HashMap::new(),
        })
    }

    fn fresh_state() -> Result<PersistedState, String> {
        let suffix = hex::encode(random_bytes::<3>()).to_uppercase();
        let device_id = format!("{}-{suffix}", current_device_prefix());
        let (sk, vk) = generate_ed25519_keypair();
        let ed_priv_sealed = seal_secret_at_rest(&sk.to_bytes())?;
        Ok(PersistedState {
            identity: LocalIdentity {
                device_id,
                ed25519_pub_b64: b64_encode(&vk.to_bytes()),
                ed25519_priv_sealed: ed_priv_sealed,
                pin_hash: None,
                pin_salt_b64: None,
                pin_secret_sealed: None,
                pin_version: 0,
            },
            paired_devices: Vec::new(),
            incoming_transfers: Vec::new(),
            outgoing_transfers: Vec::new(),
        })
    }

    fn write_state(path: &Path, state: &PersistedState) -> Result<(), String> {
        let tmp = path.with_extension("json.tmp");
        let serialized = serde_json::to_string_pretty(state)
            .map_err(|e| format!("Failed serializing Device Connect state: {e}"))?;
        std::fs::write(&tmp, serialized)
            .map_err(|e| format!("Failed writing Device Connect state: {e}"))?;
        std::fs::rename(&tmp, path)
            .or_else(|_| {
                std::fs::copy(&tmp, path)?;
                let _ = std::fs::remove_file(&tmp);
                Ok::<(), std::io::Error>(())
            })
            .map_err(|e| format!("Failed committing Device Connect state: {e}"))
    }

    fn persist(&self) -> Result<(), String> {
        Self::write_state(&self.path, &self.state)
    }

    pub fn device_id(&self) -> &str {
        &self.state.identity.device_id
    }

    pub fn ed25519_pub_b64(&self) -> &str {
        &self.state.identity.ed25519_pub_b64
    }

    pub fn ed25519_pub_bytes(&self) -> Result<[u8; 32], String> {
        b64_decode_exact::<32>(&self.state.identity.ed25519_pub_b64, "local ed25519 pubkey")
    }

    pub fn fingerprint(&self) -> String {
        self.ed25519_pub_bytes()
            .map(|b| public_key_fingerprint(&b))
            .unwrap_or_else(|_| "unknown".to_string())
    }

    pub fn signing_key(&self) -> Result<SigningKey, String> {
        let raw = unseal_secret_at_rest(&self.state.identity.ed25519_priv_sealed)?;
        let arr: [u8; 32] = raw
            .as_slice()
            .try_into()
            .map_err(|_| "Stored Ed25519 private key has invalid length.".to_string())?;
        Ok(ed25519_from_secret(&arr))
    }

    pub fn pin_configured(&self) -> bool {
        self.state.identity.pin_hash.is_some()
            && self.state.identity.pin_salt_b64.is_some()
            && self.state.identity.pin_secret_sealed.is_some()
    }

    /// Sets or updates the PIN. If a PIN was previously configured, marks all existing
    /// paired devices with `requires_repair = true` so re-pairing is enforced.
    pub fn set_pin(&mut self, pin: &str) -> Result<(), String> {
        let valid = validate_pin(pin)?;
        let had_pin = self.pin_configured();
        let hash = hash_pin_argon2id(&valid)?;
        let salt = random_bytes::<16>();
        let secret = derive_pin_secret(&valid, &salt);
        let sealed = seal_secret_at_rest(secret.as_slice())?;

        self.state.identity.pin_hash = Some(hash);
        self.state.identity.pin_salt_b64 = Some(b64_encode(&salt));
        self.state.identity.pin_secret_sealed = Some(sealed);
        self.state.identity.pin_version = self.state.identity.pin_version.saturating_add(1);
        if had_pin {
            for d in &mut self.state.paired_devices {
                d.requires_repair = true;
                d.auto_accept_downloads = false;
                d.shared_secret_sealed.clear();
            }
        }
        self.persist()
    }

    #[allow(dead_code)]
    pub fn verify_local_pin(&self, pin: &str) -> bool {
        self.state
            .identity
            .pin_hash
            .as_deref()
            .is_some_and(|h| verify_pin_argon2id(pin, h))
    }

    pub fn pin_salt_and_secret(&self) -> Result<([u8; 16], Zeroizing<[u8; 32]>), String> {
        let salt_b64 = self
            .state
            .identity
            .pin_salt_b64
            .as_deref()
            .ok_or_else(|| "Device PIN has not been configured yet.".to_string())?;
        let sealed = self
            .state
            .identity
            .pin_secret_sealed
            .as_deref()
            .ok_or_else(|| "Device PIN secret is unavailable.".to_string())?;
        let salt = b64_decode_exact::<16>(salt_b64, "pin_salt")?;
        let raw = unseal_secret_at_rest(sealed)?;
        let arr: [u8; 32] = raw
            .as_slice()
            .try_into()
            .map_err(|_| "Unsealed PIN secret has invalid length.".to_string())?;
        Ok((salt, Zeroizing::new(arr)))
    }

    pub fn upsert_paired_device(
        &mut self,
        device_id: String,
        device_name: String,
        device_type: String,
        ed25519_pub_b64: String,
        shared_secret: &[u8; 32],
        host: Option<String>,
        port: Option<u16>,
    ) -> Result<PairedDeviceView, String> {
        let ed_pub = b64_decode_exact::<32>(&ed25519_pub_b64, "peer ed25519 pubkey")?;
        let fingerprint = public_key_fingerprint(&ed_pub);
        let sealed = seal_secret_at_rest(shared_secret)?;
        let now = utc_now_iso();
        let existing_auto = self
            .state
            .paired_devices
            .iter()
            .find(|d| d.device_id == device_id && !d.requires_repair)
            .is_some_and(|d| d.auto_accept_downloads);
        let entry = TrustedDevice {
            device_id: device_id.clone(),
            device_name: device_name.clone(),
            device_type: device_type.clone(),
            ed25519_pub_b64,
            fingerprint: fingerprint.clone(),
            shared_secret_sealed: sealed,
            last_host: host.clone(),
            last_port: port,
            paired_at: now.clone(),
            last_connected_at: Some(now.clone()),
            requires_repair: false,
            auto_accept_downloads: existing_auto,
        };
        if let Some(existing) = self
            .state
            .paired_devices
            .iter_mut()
            .find(|d| d.device_id == device_id)
        {
            *existing = entry;
        } else {
            self.state.paired_devices.push(entry);
        }
        self.persist()?;
        Ok(PairedDeviceView {
            device_id,
            device_name,
            device_type,
            fingerprint,
            last_host: host,
            last_port: port,
            paired_at: now.clone(),
            last_connected_at: Some(now),
            online: true,
            requires_repair: false,
            auto_accept_downloads: existing_auto,
        })
    }

    pub fn set_device_auto_accept_downloads(
        &mut self,
        device_id: &str,
        enabled: bool,
    ) -> Result<PairedDeviceView, String> {
        let view = {
            let dev = self
                .state
                .paired_devices
                .iter_mut()
                .find(|d| d.device_id == device_id)
                .ok_or_else(|| "Device is not paired.".to_string())?;
            if enabled && dev.requires_repair {
                return Err("Re-pair this device before enabling automatic downloads.".to_string());
            }
            dev.auto_accept_downloads = enabled;
            PairedDeviceView {
                device_id: dev.device_id.clone(),
                device_name: dev.device_name.clone(),
                device_type: dev.device_type.clone(),
                fingerprint: dev.fingerprint.clone(),
                last_host: dev.last_host.clone(),
                last_port: dev.last_port,
                paired_at: dev.paired_at.clone(),
                last_connected_at: dev.last_connected_at.clone(),
                online: false,
                requires_repair: dev.requires_repair,
                auto_accept_downloads: dev.auto_accept_downloads,
            }
        };
        self.persist()?;
        Ok(view)
    }

    pub fn remove_paired_device(&mut self, device_id: &str) -> Result<bool, String> {
        let before = self.state.paired_devices.len();
        self.state
            .paired_devices
            .retain(|d| d.device_id != device_id);
        let removed = self.state.paired_devices.len() < before;
        if removed {
            self.persist()?;
        }
        Ok(removed)
    }

    pub fn get_trusted_device(&self, device_id: &str) -> Option<&TrustedDevice> {
        self.state
            .paired_devices
            .iter()
            .find(|d| d.device_id == device_id)
    }

    pub fn unseal_peer_secret(&self, device_id: &str) -> Result<(TrustedDevice, Zeroizing<[u8; 32]>), String> {
        let dev = self
            .get_trusted_device(device_id)
            .cloned()
            .ok_or_else(|| "Device is not paired.".to_string())?;
        if dev.requires_repair || dev.shared_secret_sealed.is_empty() {
            return Err("This device requires re-pairing after a PIN change.".to_string());
        }
        let raw = unseal_secret_at_rest(&dev.shared_secret_sealed)?;
        let arr: [u8; 32] = raw
            .as_slice()
            .try_into()
            .map_err(|_| "Stored pairing secret is corrupted.".to_string())?;
        Ok((dev, Zeroizing::new(arr)))
    }

    pub fn touch_device_connection(
        &mut self,
        device_id: &str,
        host: Option<String>,
        port: Option<u16>,
    ) {
        if let Some(d) = self
            .state
            .paired_devices
            .iter_mut()
            .find(|d| d.device_id == device_id)
        {
            d.last_connected_at = Some(utc_now_iso());
            if host.is_some() {
                d.last_host = host;
            }
            if port.is_some() {
                d.last_port = port;
            }
            let _ = self.persist();
        }
    }

    pub fn list_paired_views(&self) -> Vec<PairedDeviceView> {
        self.state
            .paired_devices
            .iter()
            .map(|d| PairedDeviceView {
                device_id: d.device_id.clone(),
                device_name: d.device_name.clone(),
                device_type: d.device_type.clone(),
                fingerprint: d.fingerprint.clone(),
                last_host: d.last_host.clone(),
                last_port: d.last_port,
                paired_at: d.paired_at.clone(),
                last_connected_at: d.last_connected_at.clone(),
                online: false,
                requires_repair: d.requires_repair,
                auto_accept_downloads: d.auto_accept_downloads,
            })
            .collect()
    }

    pub fn record_incoming_transfer(&mut self, rec: TransferRecord) -> Result<bool, String> {
        if let Some(existing) = self
            .state
            .incoming_transfers
            .iter()
            .find(|t| t.transfer_id == rec.transfer_id)
        {
            let _ = existing;
            return Ok(false); // Idempotent duplicate
        }
        self.state.incoming_transfers.insert(0, rec);
        self.state.incoming_transfers.truncate(MAX_TRANSFER_HISTORY);
        self.persist()?;
        Ok(true)
    }

    pub fn get_incoming_transfer(&self, transfer_id: &str) -> Option<TransferRecord> {
        self.state
            .incoming_transfers
            .iter()
            .find(|t| t.transfer_id == transfer_id)
            .cloned()
    }

    pub fn update_incoming_transfer(
        &mut self,
        transfer_id: &str,
        status: TransferStatus,
        message: Option<String>,
        queued_count: Option<usize>,
        route_summary: Option<Vec<String>>,
    ) -> Option<TransferRecord> {
        let mut updated = None;
        if let Some(rec) = self
            .state
            .incoming_transfers
            .iter_mut()
            .find(|t| t.transfer_id == transfer_id)
        {
            rec.status = status;
            rec.updated_at = utc_now_iso();
            rec.message = message;
            if queued_count.is_some() {
                rec.queued_count = queued_count;
            }
            if route_summary.is_some() {
                rec.route_summary = route_summary;
            }
            updated = Some(rec.clone());
        }
        if updated.is_some() {
            let _ = self.persist();
        }
        updated
    }

    pub fn record_outgoing_transfer(&mut self, rec: TransferRecord) -> Result<(), String> {
        if let Some(existing) = self
            .state
            .outgoing_transfers
            .iter_mut()
            .find(|t| t.transfer_id == rec.transfer_id)
        {
            *existing = rec;
        } else {
            self.state.outgoing_transfers.insert(0, rec);
            self.state.outgoing_transfers.truncate(MAX_TRANSFER_HISTORY);
        }
        self.persist()
    }

    pub fn update_outgoing_transfer(
        &mut self,
        transfer_id: &str,
        status: TransferStatus,
        message: Option<String>,
        queued_count: Option<usize>,
    ) -> Option<TransferRecord> {
        let mut updated = None;
        if let Some(rec) = self
            .state
            .outgoing_transfers
            .iter_mut()
            .find(|t| t.transfer_id == transfer_id)
        {
            rec.status = status;
            rec.updated_at = utc_now_iso();
            rec.message = message;
            if queued_count.is_some() {
                rec.queued_count = queued_count;
            }
            updated = Some(rec.clone());
        }
        if updated.is_some() {
            let _ = self.persist();
        }
        updated
    }

    pub fn list_incoming_transfers(&self) -> Vec<TransferRecord> {
        self.state.incoming_transfers.clone()
    }

    pub fn list_outgoing_transfers(&self) -> Vec<TransferRecord> {
        self.state.outgoing_transfers.clone()
    }

    pub fn clear_transfer_history(&mut self) -> Result<(), String> {
        self.state
            .incoming_transfers
            .retain(|t| t.status == TransferStatus::AwaitingApproval);
        self.state.outgoing_transfers.clear();
        self.persist()
    }

    /// Anti-replay nonce check (TTL 5 minutes, bounded cache).
    pub fn check_and_record_nonce(&mut self, nonce_b64: &str) -> bool {
        let now = Instant::now();
        while let Some((old, ts)) = self.seen_nonces_order.front() {
            if now.duration_since(*ts) > Duration::from_secs(300)
                || self.seen_nonces_order.len() > MAX_NONCE_CACHE
            {
                let removed = old.clone();
                self.seen_nonces_order.pop_front();
                self.seen_nonces_set.remove(&removed);
            } else {
                break;
            }
        }
        if self.seen_nonces_set.contains(nonce_b64) {
            return false;
        }
        self.seen_nonces_set.insert(nonce_b64.to_string());
        self.seen_nonces_order
            .push_back((nonce_b64.to_string(), now));
        true
    }

    /// Check if peer IP or global pairing attempts are currently locked out.
    pub fn check_rate_limit(&self, peer_key: &str) -> Result<(), String> {
        if let Some((_, Some(until))) = self.fail_counts.get(peer_key) {
            if Instant::now() < *until {
                let rem = until.saturating_duration_since(Instant::now()).as_secs().max(1);
                return Err(format!("Too many failed pairing attempts. Try again in {rem}s."));
            }
        }
        Ok(())
    }

    pub fn record_pairing_failure(&mut self, peer_key: &str) {
        let entry = self
            .fail_counts
            .entry(peer_key.to_string())
            .or_insert((0, None));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= MAX_FAIL_ATTEMPTS {
            let over = entry.0 - MAX_FAIL_ATTEMPTS;
            let secs = (30u64.saturating_mul(1u64 << over.min(5))).min(900);
            entry.1 = Some(Instant::now() + Duration::from_secs(secs));
        }
    }

    pub fn record_pairing_success(&mut self, peer_key: &str) {
        self.fail_counts.remove(peer_key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_change_marks_paired_devices_requiring_repair() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = DeviceStore::load_or_create(dir.path()).unwrap();
        store.set_pin("482916").unwrap();
        assert!(store.verify_local_pin("482916"));

        let (_, vk) = generate_ed25519_keypair();
        let sec = random_bytes::<32>();
        store
            .upsert_paired_device(
                "IMD-ANDROID-ABCDEF".into(),
                "Phone".into(),
                "android".into(),
                b64_encode(&vk.to_bytes()),
                &sec,
                Some("192.168.1.20".into()),
                Some(47831),
            )
            .unwrap();
        assert!(store.unseal_peer_secret("IMD-ANDROID-ABCDEF").is_ok());

        store.set_pin("739154").unwrap();
        assert!(!store.verify_local_pin("482916"));
        assert!(store.verify_local_pin("739154"));
        assert!(store.unseal_peer_secret("IMD-ANDROID-ABCDEF").is_err());
        assert!(store.list_paired_views()[0].requires_repair);
    }

    #[test]
    fn rate_limiter_locks_out_after_five_failures() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = DeviceStore::load_or_create(dir.path()).unwrap();
        for _ in 0..4 {
            store.record_pairing_failure("192.168.1.99");
            assert!(store.check_rate_limit("192.168.1.99").is_ok());
        }
        store.record_pairing_failure("192.168.1.99");
        assert!(store.check_rate_limit("192.168.1.99").is_err());
        store.record_pairing_success("192.168.1.99");
        assert!(store.check_rate_limit("192.168.1.99").is_ok());
    }
}
