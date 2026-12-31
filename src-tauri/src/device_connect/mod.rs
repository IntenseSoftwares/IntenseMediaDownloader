//! Device Connect service coordinator (`IMD-DC-v1`).
//! Disabled by default. No listening sockets or mDNS broadcasts exist while disabled.

pub mod crypto;
pub mod devices;
pub mod discovery;
pub mod pairing;
pub mod protocol;
pub mod queue_transfer;
pub mod transport;
pub mod validation;

use crate::device_connect::devices::DeviceStore;
use crate::device_connect::discovery::{start_discovery, DiscoveryConfig, DiscoveryHandle};
use crate::device_connect::pairing::{
    handle_incoming_pair_hello, initiate_pairing, PendingDecisionMap, PendingRequestMap,
};
use crate::device_connect::protocol::{
    current_device_type, DeviceConnectStatus, DiscoveredDevice, PairedDeviceView,
    TransferQueueItem, TransferRecord, TransferStatus, WireMessage, HANDSHAKE_TIMEOUT_SECS,
};
use crate::device_connect::queue_transfer::{
    handle_incoming_session, notify_transfer_status_best_effort, send_ping, send_queue_transfer,
};
use crate::device_connect::transport::read_wire_message;
use crate::device_connect::validation::{
    is_local_network_ip, validate_device_id, validate_device_name,
};
use crate::logging::ActivityBus;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;

pub type EventEmitter = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

struct RunningRuntime {
    stop_tx: watch::Sender<bool>,
    discovery: Option<DiscoveryHandle>,
    bound_port: u16,
}

#[derive(Clone)]
pub struct DeviceConnectService {
    store: Arc<Mutex<DeviceStore>>,
    discovered: Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    pending_decisions: PendingDecisionMap,
    pending_requests: PendingRequestMap,
    runtime: Arc<Mutex<Option<RunningRuntime>>>,
    device_name: Arc<Mutex<String>>,
    enabled: Arc<Mutex<bool>>,
    auto_accept_pairing: Arc<AtomicBool>,
    processing_transfers: Arc<Mutex<HashSet<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
    emitter: Arc<std::sync::RwLock<Option<EventEmitter>>>,
    logs: ActivityBus,
}

impl DeviceConnectService {
    pub fn new(storage_dir: PathBuf, initial_name: String, logs: ActivityBus) -> Result<Self, String> {
        let store = DeviceStore::load_or_create(&storage_dir)?;
        let clean_name = validate_device_name(&initial_name).unwrap_or_else(|_| "IMD Device".into());
        Ok(Self {
            store: Arc::new(Mutex::new(store)),
            discovered: Arc::new(Mutex::new(HashMap::new())),
            pending_decisions: Arc::new(Mutex::new(HashMap::new())),
            pending_requests: Arc::new(Mutex::new(HashMap::new())),
            runtime: Arc::new(Mutex::new(None)),
            device_name: Arc::new(Mutex::new(clean_name)),
            enabled: Arc::new(Mutex::new(false)),
            auto_accept_pairing: Arc::new(AtomicBool::new(false)),
            processing_transfers: Arc::new(Mutex::new(HashSet::new())),
            last_error: Arc::new(Mutex::new(None)),
            emitter: Arc::new(std::sync::RwLock::new(None)),
            logs,
        })
    }

    pub fn set_emitter(&self, emitter: EventEmitter) {
        if let Ok(mut g) = self.emitter.write() {
            *g = Some(emitter);
        }
    }

    fn emit(&self, event: &str, payload: serde_json::Value) {
        if let Ok(g) = self.emitter.read() {
            if let Some(ref f) = *g {
                f(event, payload);
            }
        }
    }

    fn emit_status(&self) {
        let status = self.status();
        if let Ok(v) = serde_json::to_value(&status) {
            self.emit("dc-status-updated", v);
        }
    }

    pub fn is_running(&self) -> bool {
        self.runtime.lock().ok().is_some_and(|g| g.is_some())
    }

    pub fn set_device_name(&self, raw_name: &str) -> Result<String, String> {
        let clean = validate_device_name(raw_name)?;
        if let Ok(mut n) = self.device_name.lock() {
            *n = clean.clone();
        }
        self.emit_status();
        Ok(clean)
    }

    pub fn device_name(&self) -> String {
        self.device_name
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "IMD Device".to_string())
    }

    pub fn auto_accept_pairing(&self) -> bool {
        self.auto_accept_pairing.load(Ordering::SeqCst)
    }

    pub fn set_auto_accept_pairing(&self, enabled: bool) {
        self.auto_accept_pairing.store(enabled, Ordering::SeqCst);
        self.logs.info(
            "device_connect",
            if enabled {
                "Auto-accept incoming pairing requests enabled."
            } else {
                "Auto-accept incoming pairing requests disabled."
            },
            "",
            None,
        );
        self.emit_status();
    }

    pub fn set_device_auto_accept_downloads(
        &self,
        device_id: &str,
        enabled: bool,
    ) -> Result<PairedDeviceView, String> {
        let valid_id = validate_device_id(device_id)?;
        let view = self
            .store
            .lock()
            .map_err(|_| "Store lock poisoned.".to_string())?
            .set_device_auto_accept_downloads(&valid_id, enabled)?;
        self.logs.info(
            "device_connect",
            format!(
                "Auto-accept incoming download queues {} for {} ({valid_id}).",
                if enabled { "enabled" } else { "disabled" },
                view.device_name
            ),
            "",
            None,
        );
        self.emit_status();
        Ok(view)
    }

    pub fn should_auto_accept_downloads(&self, device_id: &str) -> bool {
        self.store
            .lock()
            .ok()
            .and_then(|st| {
                st.get_trusted_device(device_id)
                    .map(|d| !d.requires_repair && d.auto_accept_downloads)
            })
            .unwrap_or(false)
    }

    pub fn claim_incoming_transfer(&self, transfer_id: &str) -> bool {
        self.processing_transfers
            .lock()
            .map(|mut set| set.insert(transfer_id.to_string()))
            .unwrap_or(false)
    }

    pub fn release_incoming_transfer(&self, transfer_id: &str) {
        if let Ok(mut set) = self.processing_transfers.lock() {
            set.remove(transfer_id);
        }
    }

    pub fn set_pin(&self, pin: &str) -> Result<(), String> {
        let mut st = self.store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
        st.set_pin(pin)?;
        drop(st);
        self.logs.info(
            "device_connect",
            "Device Connect PIN updated. Existing paired devices require re-pairing.",
            "",
            None,
        );
        self.emit_status();
        Ok(())
    }

    /// Start listening on local network and advertising via mDNS + UDP fallback.
    /// Does nothing if already running. Fails safely with clear error if PIN isn't set.
    pub async fn start(&self, requested_port: u16, enable_discovery: bool) -> Result<u16, String> {
        self.stop();
        let (device_id, fingerprint, pin_ok) = {
            let st = self.store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
            (st.device_id().to_string(), st.fingerprint(), st.pin_configured())
        };
        if !pin_ok {
            let msg = "Set a 6–12 digit Device PIN before enabling Device Connect.".to_string();
            if let Ok(mut e) = self.last_error.lock() {
                *e = Some(msg.clone());
            }
            return Err(msg);
        }

        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), requested_port);
        let listener = match TcpListener::bind(bind_addr).await {
            Ok(l) => l,
            Err(_) if requested_port != 0 => {
                // Retry with ephemeral port if preferred port is occupied.
                TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
                    .await
                    .map_err(|e| format!("Failed binding Device Connect listener: {e}"))?
            }
            Err(e) => {
                let msg = format!("Failed binding Device Connect listener: {e}");
                if let Ok(mut er) = self.last_error.lock() {
                    *er = Some(msg.clone());
                }
                return Err(msg);
            }
        };
        let bound_port = listener
            .local_addr()
            .map_err(|e| format!("Failed reading bound port: {e}"))?
            .port();

        let (stop_tx, mut stop_rx) = watch::channel(false);
        let discovery = if enable_discovery {
            let disc_cfg = DiscoveryConfig {
                device_id: device_id.clone(),
                device_name: self.device_name(),
                device_type: current_device_type().to_string(),
                fingerprint,
                tcp_port: bound_port,
            };
            let self_cb = self.clone();
            Some(start_discovery(
                disc_cfg,
                self.discovered.clone(),
                Arc::new(move |_dev| {
                    self_cb.emit_status();
                }),
            ))
        } else {
            None
        };

        if let Ok(mut r) = self.runtime.lock() {
            *r = Some(RunningRuntime {
                stop_tx,
                discovery,
                bound_port,
            });
        }
        if let Ok(mut en) = self.enabled.lock() {
            *en = true;
        }
        if let Ok(mut er) = self.last_error.lock() {
            *er = None;
        }

        let svc = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => {
                        if *stop_rx.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        let Ok((mut stream, peer_addr)) = accepted else {
                            continue;
                        };
                        if !is_local_network_ip(peer_addr.ip()) {
                            svc.logs.warn(
                                "device_connect",
                                format!("Rejected non-LAN connection from {}", peer_addr.ip()),
                                "",
                                None,
                            );
                            continue;
                        }
                        let peer_ip = peer_addr.ip().to_string();
                        let conn_svc = svc.clone();
                        tokio::spawn(async move {
                            let hs_timeout = Duration::from_secs(HANDSHAKE_TIMEOUT_SECS);
                            let Ok(first) = read_wire_message(&mut stream, hs_timeout).await else {
                                return;
                            };
                            let local_name = conn_svc.device_name();
                            match first {
                                WireMessage::PairHello { .. } => {
                                    let on_upd_svc = conn_svc.clone();
                                    let auto_pair = conn_svc.auto_accept_pairing();
                                    let res = handle_incoming_pair_hello(
                                        &mut stream,
                                        peer_ip,
                                        local_name,
                                        auto_pair,
                                        conn_svc.store.clone(),
                                        conn_svc.pending_decisions.clone(),
                                        conn_svc.pending_requests.clone(),
                                        Arc::new(move || on_upd_svc.emit_status()),
                                        first,
                                    )
                                    .await;
                                    match res {
                                        Ok((Some(view), true)) => {
                                            conn_svc.logs.info(
                                                "device_connect",
                                                format!(
                                                    "Auto-accepted authenticated pairing from {} ({}).",
                                                    view.device_name, view.device_id
                                                ),
                                                "",
                                                None,
                                            );
                                            if let Ok(v) = serde_json::to_value(&view) {
                                                conn_svc.emit("dc-auto-paired", v);
                                            }
                                        }
                                        Ok(_) => {}
                                        Err(err) => {
                                            conn_svc.logs.warn(
                                                "device_connect",
                                                "Pairing handshake rejected",
                                                &err,
                                                None,
                                            );
                                        }
                                    }
                                    conn_svc.emit_status();
                                }
                                WireMessage::SessionHello { .. } => {
                                    let inc_svc = conn_svc.clone();
                                    let out_svc = conn_svc.clone();
                                    let res = handle_incoming_session(
                                        &mut stream,
                                        peer_ip,
                                        local_name,
                                        conn_svc.store.clone(),
                                        Arc::new(move |rec| {
                                            if let Ok(v) = serde_json::to_value(&rec) {
                                                inc_svc.emit("dc-incoming-transfer", v);
                                            }
                                            inc_svc.emit_status();
                                        }),
                                        Arc::new(move |_rec| {
                                            out_svc.emit_status();
                                        }),
                                        first,
                                    )
                                    .await;
                                    if let Err(err) = res {
                                        conn_svc.logs.warn(
                                            "device_connect",
                                            "Device Connect session ended with error",
                                            &err,
                                            None,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        });
                    }
                }
            }
        });

        self.logs.info(
            "device_connect",
            format!("Device Connect active as {device_id} on local port {bound_port}."),
            "",
            None,
        );
        self.emit_status();
        Ok(bound_port)
    }

    pub fn stop(&self) {
        if let Ok(mut rt) = self.runtime.lock() {
            if let Some(running) = rt.take() {
                let _ = running.stop_tx.send(true);
                if let Some(disc) = running.discovery {
                    disc.stop();
                }
            }
        }
        if let Ok(mut en) = self.enabled.lock() {
            *en = false;
        }
        if let Ok(mut map) = self.discovered.lock() {
            map.clear();
        }
        if let Ok(mut dec) = self.pending_decisions.lock() {
            for (_, tx) in dec.drain() {
                let _ = tx.send(false);
            }
        }
        if let Ok(mut req) = self.pending_requests.lock() {
            req.clear();
        }
        self.emit_status();
    }

    pub fn status(&self) -> DeviceConnectStatus {
        let running_port = self.runtime.lock().ok().and_then(|g| g.as_ref().map(|r| r.bound_port));
        let discovered_map = self
            .discovered
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        let (device_id, fingerprint, pin_configured, mut paired, incoming, outgoing) = {
            if let Ok(st) = self.store.lock() {
                (
                    st.device_id().to_string(),
                    st.fingerprint(),
                    st.pin_configured(),
                    st.list_paired_views(),
                    st.list_incoming_transfers(),
                    st.list_outgoing_transfers(),
                )
            } else {
                (
                    "IMD-UNKNOWN".to_string(),
                    "unknown".to_string(),
                    false,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )
            }
        };

        let paired_ids: std::collections::HashSet<String> =
            paired.iter().map(|p| p.device_id.clone()).collect();
        for p in &mut paired {
            if let Some(disc) = discovered_map.get(&p.device_id) {
                p.online = disc.online && !p.requires_repair;
                p.last_host = Some(disc.host.clone());
                p.last_port = Some(disc.port);
            }
        }
        let mut discovered_list: Vec<DiscoveredDevice> = discovered_map
            .into_values()
            .map(|mut d| {
                d.paired = paired_ids.contains(&d.device_id);
                d
            })
            .collect();
        discovered_list.sort_by(|a, b| a.device_name.cmp(&b.device_name));

        let pending_pairings = self
            .pending_requests
            .lock()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();

        DeviceConnectStatus {
            enabled: self.enabled.lock().map(|g| *g).unwrap_or(false),
            running: running_port.is_some(),
            device_id,
            device_name: self.device_name(),
            device_type: current_device_type().to_string(),
            fingerprint,
            port: running_port.unwrap_or(0),
            pin_configured,
            auto_accept_pairing: self.auto_accept_pairing(),
            last_error: self.last_error.lock().ok().and_then(|g| g.clone()),
            discovered_devices: discovered_list,
            paired_devices: paired,
            pending_pairings,
            incoming_transfers: incoming,
            outgoing_transfers: outgoing,
        }
    }

    pub fn respond_to_pairing(&self, request_id: &str, accept: bool) -> Result<(), String> {
        let tx = self
            .pending_decisions
            .lock()
            .map_err(|_| "Pending lock poisoned.".to_string())?
            .remove(request_id)
            .ok_or_else(|| "Pairing request is no longer active.".to_string())?;
        let _ = tx.send(accept);
        Ok(())
    }

    /// Resolve a peer's target `(host, port)` from live discovery or last saved address.
    pub fn resolve_peer_endpoint(
        &self,
        device_id: &str,
        override_host: Option<&str>,
        override_port: Option<u16>,
    ) -> Result<(String, u16), String> {
        let valid_id = validate_device_id(device_id)?;
        if let (Some(h), Some(p)) = (override_host.filter(|s| !s.trim().is_empty()), override_port) {
            return Ok((h.trim().to_string(), p));
        }
        if let Ok(map) = self.discovered.lock() {
            if let Some(d) = map.get(&valid_id) {
                return Ok((d.host.clone(), d.port));
            }
        }
        if let Ok(st) = self.store.lock() {
            if let Some(p) = st.get_trusted_device(&valid_id) {
                if let (Some(h), Some(port)) = (&p.last_host, p.last_port) {
                    return Ok((h.clone(), port));
                }
            }
        }
        Err("Device was not found on the local network. Ensure IMD is open with Device Connect enabled.".to_string())
    }

    pub async fn pair_with_device(
        &self,
        device_id: &str,
        pin: &str,
        override_host: Option<String>,
        override_port: Option<u16>,
    ) -> Result<PairedDeviceView, String> {
        let (host, port) = self.resolve_peer_endpoint(
            device_id,
            override_host.as_deref(),
            override_port,
        )?;
        let local_name = self.device_name();
        let on_upd_svc = self.clone();
        let view = initiate_pairing(
            &host,
            port,
            device_id,
            pin,
            &local_name,
            self.store.clone(),
            self.pending_requests.clone(),
            Arc::new(move || on_upd_svc.emit_status()),
        )
        .await?;
        self.logs.info(
            "device_connect",
            format!("Paired with {} ({}).", view.device_name, view.device_id),
            "",
            None,
        );
        self.emit_status();
        Ok(view)
    }

    pub fn remove_paired_device(&self, device_id: &str) -> Result<bool, String> {
        let valid_id = validate_device_id(device_id)?;
        let removed = self
            .store
            .lock()
            .map_err(|_| "Store lock poisoned.".to_string())?
            .remove_paired_device(&valid_id)?;
        if removed {
            self.logs.info(
                "device_connect",
                format!("Revoked paired device {valid_id}."),
                "",
                None,
            );
            self.emit_status();
        }
        Ok(removed)
    }

    pub async fn ping_paired_device(&self, device_id: &str) -> Result<bool, String> {
        let (host, port) = self.resolve_peer_endpoint(device_id, None, None)?;
        match send_ping(&host, port, device_id, self.store.clone()).await {
            Ok(_) => {
                self.emit_status();
                Ok(true)
            }
            Err(_) => Ok(false),
        }
    }

    pub async fn send_queue(
        &self,
        device_id: &str,
        items: Vec<TransferQueueItem>,
        transfer_id_opt: Option<String>,
    ) -> Result<TransferRecord, String> {
        if !self.is_running() {
            return Err("Enable Device Connect in Settings before sending queues.".to_string());
        }
        let valid_id = validate_device_id(device_id)?;
        let (host, port) = self.resolve_peer_endpoint(&valid_id, None, None)?;
        let local_id = self
            .store
            .lock()
            .map_err(|_| "Store lock poisoned.".to_string())?
            .device_id()
            .to_string();
        let local_name = self.device_name();
        let transfer_id = transfer_id_opt
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("tx_{}", uuid::Uuid::new_v4().simple()));

        let res = send_queue_transfer(
            &host,
            port,
            &valid_id,
            &local_id,
            &local_name,
            &transfer_id,
            items,
            self.store.clone(),
        )
        .await;
        self.emit_status();
        res
    }

    pub fn get_incoming_transfer(&self, transfer_id: &str) -> Option<TransferRecord> {
        self.store
            .lock()
            .ok()
            .and_then(|st| st.get_incoming_transfer(transfer_id))
    }

    pub async fn mark_incoming_decision(
        &self,
        transfer_id: &str,
        status: TransferStatus,
        message: Option<String>,
        queued_count: Option<usize>,
        route_summary: Option<Vec<String>>,
    ) -> Result<TransferRecord, String> {
        let updated = {
            let mut st = self.store.lock().map_err(|_| "Store lock poisoned.".to_string())?;
            st.update_incoming_transfer(
                transfer_id,
                status.clone(),
                message.clone(),
                queued_count,
                route_summary,
            )
            .ok_or_else(|| "Incoming transfer not found.".to_string())?
        };
        self.emit_status();

        // Best-effort status callback to sender device.
        if let Ok((host, port)) = self.resolve_peer_endpoint(&updated.peer_device_id, None, None) {
            let store_cb = self.store.clone();
            let peer_id = updated.peer_device_id.clone();
            let tid = transfer_id.to_string();
            tokio::spawn(async move {
                notify_transfer_status_best_effort(
                    &host,
                    port,
                    &peer_id,
                    tid,
                    status,
                    message,
                    queued_count,
                    store_cb,
                )
                .await;
            });
        }
        Ok(updated)
    }

    pub fn clear_transfer_history(&self) -> Result<(), String> {
        self.store
            .lock()
            .map_err(|_| "Store lock poisoned.".to_string())?
            .clear_transfer_history()?;
        self.emit_status();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn end_to_end_pairing_wrong_pin_transfer_idempotency_and_revoke() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let logs = ActivityBus::new();

        let desktop = DeviceConnectService::new(dir_a.path().into(), "Desktop".into(), logs.clone()).unwrap();
        let phone = DeviceConnectService::new(dir_b.path().into(), "Phone".into(), logs).unwrap();

        // Cannot start without PIN
        assert!(desktop.start(0, false).await.is_err());

        desktop.set_pin("482916").unwrap();
        phone.set_pin("739154").unwrap();

        let port_desktop = desktop.start(0, false).await.unwrap();
        let _port_phone = phone.start(0, false).await.unwrap();

        let desktop_id = desktop.status().device_id;

        // 1. Wrong PIN must fail
        let bad = phone
            .pair_with_device(&desktop_id, "999999", Some("127.0.0.1".into()), Some(port_desktop))
            .await;
        assert!(bad.is_err());

        // 2. Correct PIN + mutual confirmation succeeds
        let desktop_accept = desktop.clone();
        let accept_task = tokio::spawn(async move {
            for _ in 0..80 {
                let pending = desktop_accept.status().pending_pairings;
                if let Some(req) = pending.first() {
                    desktop_accept.respond_to_pairing(&req.request_id, true).unwrap();
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("Desktop never received pairing confirmation request");
        });

        let paired = phone
            .pair_with_device(&desktop_id, "482916", Some("127.0.0.1".into()), Some(port_desktop))
            .await
            .unwrap();
        accept_task.await.unwrap();
        assert_eq!(paired.device_id, desktop_id);

        // Manually refresh endpoint for phone -> desktop since discovery is disabled in test
        let items = vec![TransferQueueItem {
            item_id: "i1".into(),
            url: "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC".into(),
            title: Some("Sample".into()),
            mode: "audio".into(),
            output_format: Some("mp3".into()),
            quality_hint: Some("320".into()),
            destination_hint: None,
            collection_name: None,
            client_category_hint: Some("untrusted_spoofed_category".into()),
        }];

        // 3. Encrypted queue transfer succeeds and arrives awaiting approval
        let tx = phone
            .send_queue(&desktop_id, items.clone(), Some("tx_idem_001".into()))
            .await
            .unwrap();
        assert_eq!(tx.status, TransferStatus::AwaitingApproval);
        assert_eq!(desktop.status().incoming_transfers.len(), 1);

        // 4. Retransmitting identical transfer_id is idempotent (no duplicate!)
        let tx_dup = phone
            .send_queue(&desktop_id, items, Some("tx_idem_001".into()))
            .await
            .unwrap();
        assert_eq!(tx_dup.status, TransferStatus::AwaitingApproval);
        assert_eq!(desktop.status().incoming_transfers.len(), 1);

        // 5. Revoking trust immediately blocks future transfers
        desktop.remove_paired_device(&phone.status().device_id).unwrap();
        let blocked = phone
            .send_queue(
                &desktop_id,
                vec![TransferQueueItem {
                    item_id: "i2".into(),
                    url: "https://example.com/file.mp4".into(),
                    title: None,
                    mode: "video".into(),
                    output_format: None,
                    quality_hint: None,
                    destination_hint: None,
                    collection_name: None,
                    client_category_hint: None,
                }],
                Some("tx_after_revoke".into()),
            )
            .await;
        assert!(blocked.is_err());

        desktop.stop();
        phone.stop();
    }

    #[tokio::test]
    async fn auto_accept_pairing_still_rejects_wrong_pin_and_supports_per_device_queue_auto_accept() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let logs = ActivityBus::new();

        let desktop = DeviceConnectService::new(dir_a.path().into(), "Desktop".into(), logs.clone()).unwrap();
        let phone = DeviceConnectService::new(dir_b.path().into(), "Phone".into(), logs).unwrap();

        desktop.set_pin("482916").unwrap();
        phone.set_pin("739154").unwrap();
        assert!(!desktop.auto_accept_pairing());
        desktop.set_auto_accept_pairing(true);

        let port_desktop = desktop.start(0, false).await.unwrap();
        let _port_phone = phone.start(0, false).await.unwrap();
        let desktop_id = desktop.status().device_id;

        // Wrong PIN MUST still be rejected even when auto-accept pairing is enabled.
        let bad = phone
            .pair_with_device(&desktop_id, "111222", Some("127.0.0.1".into()), Some(port_desktop))
            .await;
        assert!(bad.is_err());

        // Valid PIN pairs automatically without calling respond_to_pairing.
        let paired = phone
            .pair_with_device(&desktop_id, "482916", Some("127.0.0.1".into()), Some(port_desktop))
            .await
            .unwrap();
        assert_eq!(paired.device_id, desktop_id);
        let phone_id = phone.status().device_id;
        // Responder commits trusted device on its background task immediately after reading pair_ack.
        for _ in 0..80 {
            if desktop.status().paired_devices.iter().any(|d| d.device_id == phone_id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(!desktop.should_auto_accept_downloads(&phone_id));

        // Enable auto-accept downloads for this device only.
        desktop.set_device_auto_accept_downloads(&phone_id, true).unwrap();
        assert!(desktop.should_auto_accept_downloads(&phone_id));

        let tx = phone
            .send_queue(
                &desktop_id,
                vec![TransferQueueItem {
                    item_id: "auto1".into(),
                    url: "https://example.com/file.mp4".into(),
                    title: Some("Auto".into()),
                    mode: "video".into(),
                    output_format: Some("mp4".into()),
                    quality_hint: None,
                    destination_hint: None,
                    collection_name: None,
                    client_category_hint: None,
                }],
                Some("tx_auto_001".into()),
            )
            .await
            .unwrap();
        assert_eq!(tx.status, TransferStatus::Received);

        // Changing PIN invalidates trust and resets auto-accept downloads.
        desktop.set_pin("845291").unwrap();
        assert!(!desktop.should_auto_accept_downloads(&phone_id));

        desktop.stop();
        phone.stop();
    }
}
