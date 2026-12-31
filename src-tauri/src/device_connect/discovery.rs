//! Local-network discovery using mDNS/DNS-SD (`_imd-connect._tcp.local.`) with a lightweight
//! RFC1918/link-local UDP beacon fallback when mDNS multicast is unavailable.
//! Never broadcasts PINs, private keys, or sensitive information.

use crate::device_connect::protocol::{
    DiscoveredDevice, DiscoveryBeacon, BEACON_MAGIC, DISCOVERY_UDP_PORT, MDNS_SERVICE_TYPE,
    PROTOCOL_VERSION,
};
use crate::device_connect::validation::{is_local_network_ip, validate_device_id};
use crate::models::utc_now_iso;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::watch;

#[derive(Clone)]
pub struct DiscoveryConfig {
    pub device_id: String,
    pub device_name: String,
    pub device_type: String,
    pub fingerprint: String,
    pub tcp_port: u16,
}

pub struct DiscoveryHandle {
    stop_tx: watch::Sender<bool>,
    mdns: Option<ServiceDaemon>,
    service_fullname: Option<String>,
}

impl DiscoveryHandle {
    pub fn stop(self) {
        let _ = self.stop_tx.send(true);
        if let Some(daemon) = self.mdns {
            if let Some(full) = self.service_fullname {
                let _ = daemon.unregister(&full);
            }
            let _ = daemon.shutdown();
        }
    }
}

pub type PeerCallback = Arc<dyn Fn(DiscoveredDevice) + Send + Sync>;

pub fn start_discovery(
    cfg: DiscoveryConfig,
    peers: Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    on_peer: PeerCallback,
) -> DiscoveryHandle {
    let (stop_tx, stop_rx) = watch::channel(false);

    // 1. Primary: mDNS / DNS-SD registration & browsing
    let (mdns_daemon, fullname) = match ServiceDaemon::new() {
        Ok(daemon) => {
            let instance_name = cfg.device_id.clone();
            let host_name = format!("{}.local.", cfg.device_id.to_lowercase());
            let mut props = HashMap::new();
            props.insert("v".to_string(), PROTOCOL_VERSION.to_string());
            props.insert("id".to_string(), cfg.device_id.clone());
            props.insert("name".to_string(), cfg.device_name.clone());
            props.insert("type".to_string(), cfg.device_type.clone());
            props.insert("port".to_string(), cfg.tcp_port.to_string());
            props.insert("fp".to_string(), cfg.fingerprint.clone());

            let registered_name = match ServiceInfo::new(
                MDNS_SERVICE_TYPE,
                &instance_name,
                &host_name,
                "",
                cfg.tcp_port,
                props,
            ) {
                Ok(info) => {
                    let info = info.enable_addr_auto();
                    let full = info.get_fullname().to_string();
                    if daemon.register(info).is_ok() {
                        Some(full)
                    } else {
                        None
                    }
                }
                Err(_) => None,
            };

            if let Ok(receiver) = daemon.browse(MDNS_SERVICE_TYPE) {
                let own_id = cfg.device_id.clone();
                let peers_mdns = peers.clone();
                let cb_mdns = on_peer.clone();
                let mut rx_stop = stop_rx.clone();
                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            _ = rx_stop.changed() => {
                                if *rx_stop.borrow() {
                                    break;
                                }
                            }
                            ev = receiver.recv_async() => {
                                match ev {
                                    Ok(ServiceEvent::ServiceResolved(info)) => {
                                        let props = info.get_properties();
                                        let Some(id_raw) = props.get_property_val_str("id") else {
                                            continue;
                                        };
                                        let Ok(id) = validate_device_id(id_raw) else {
                                            continue;
                                        };
                                        if id == own_id {
                                            continue;
                                        }
                                        let Some(ip) = info
                                            .get_addresses()
                                            .iter()
                                            .find(|a| matches!(a, IpAddr::V4(_)) && is_local_network_ip(**a))
                                            .or_else(|| info.get_addresses().iter().find(|a| is_local_network_ip(**a)))
                                            .copied()
                                        else {
                                            continue;
                                        };
                                        let dev = DiscoveredDevice {
                                            device_id: id.clone(),
                                            device_name: props
                                                .get_property_val_str("name")
                                                .unwrap_or(&id)
                                                .chars()
                                                .take(48)
                                                .collect(),
                                            device_type: props
                                                .get_property_val_str("type")
                                                .unwrap_or("unknown")
                                                .to_string(),
                                            host: ip.to_string(),
                                            port: info.get_port(),
                                            fingerprint: props
                                                .get_property_val_str("fp")
                                                .unwrap_or("")
                                                .to_string(),
                                            source: "mdns".to_string(),
                                            last_seen_at: utc_now_iso(),
                                            paired: false,
                                            online: true,
                                        };
                                        if let Ok(mut map) = peers_mdns.lock() {
                                            map.insert(id, dev.clone());
                                        }
                                        cb_mdns(dev);
                                    }
                                    Ok(ServiceEvent::ServiceRemoved(_, full)) => {
                                        let prefix = full.split('.').next().unwrap_or("");
                                        if let Ok(id) = validate_device_id(prefix) {
                                            if let Ok(mut map) = peers_mdns.lock() {
                                                if let Some(d) = map.get_mut(&id) {
                                                    d.online = false;
                                                    let updated = d.clone();
                                                    drop(map);
                                                    cb_mdns(updated);
                                                }
                                            }
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(_) => break,
                                }
                            }
                        }
                    }
                });
            }

            (Some(daemon), registered_name)
        }
        Err(_) => (None, None),
    };

    // 2. Fallback: private-subnet UDP broadcast beacon on port 47832
    let beacon_cfg = cfg.clone();
    let mut stop_udp_rx = stop_rx.clone();
    tokio::spawn(async move {
        let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, DISCOVERY_UDP_PORT);
        let Ok(socket) = bind_udp_reusable(bind_addr) else {
            return;
        };
        let _ = socket.set_broadcast(true);
        let beacon = DiscoveryBeacon {
            magic: BEACON_MAGIC.to_string(),
            v: PROTOCOL_VERSION,
            id: beacon_cfg.device_id.clone(),
            name: beacon_cfg.device_name.clone(),
            device_type: beacon_cfg.device_type.clone(),
            port: beacon_cfg.tcp_port,
            fp: beacon_cfg.fingerprint.clone(),
        };
        let Ok(beacon_bytes) = serde_json::to_vec(&beacon) else {
            return;
        };
        let bcast = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, DISCOVERY_UDP_PORT));
        let mut interval = tokio::time::interval(Duration::from_secs(6));
        let mut recv_buf = [0u8; 2048];
        loop {
            tokio::select! {
                _ = stop_udp_rx.changed() => {
                    if *stop_udp_rx.borrow() {
                        break;
                    }
                }
                _ = interval.tick() => {
                    let _ = socket.send_to(&beacon_bytes, bcast).await;
                }
                res = socket.recv_from(&mut recv_buf) => {
                    let Ok((n, src)) = res else { continue; };
                    if !is_local_network_ip(src.ip()) {
                        continue;
                    }
                    let Ok(parsed) = serde_json::from_slice::<DiscoveryBeacon>(&recv_buf[..n]) else {
                        continue;
                    };
                    if parsed.magic != BEACON_MAGIC || parsed.v != PROTOCOL_VERSION {
                        continue;
                    }
                    let Ok(id) = validate_device_id(&parsed.id) else {
                        continue;
                    };
                    if id == beacon_cfg.device_id || parsed.port < 1024 {
                        continue;
                    }
                    let dev = DiscoveredDevice {
                        device_id: id.clone(),
                        device_name: parsed.name.chars().filter(|c| !c.is_control()).take(48).collect(),
                        device_type: parsed.device_type.chars().take(24).collect(),
                        host: src.ip().to_string(),
                        port: parsed.port,
                        fingerprint: parsed.fp.chars().take(16).collect(),
                        source: "udp_fallback".to_string(),
                        last_seen_at: utc_now_iso(),
                        paired: false,
                        online: true,
                    };
                    let mut should_emit = true;
                    if let Ok(mut map) = peers.lock() {
                        // Prefer mDNS entry metadata when recently seen
                        if let Some(existing) = map.get(&id) {
                            if existing.source == "mdns" && existing.online && existing.host == dev.host {
                                should_emit = false;
                            }
                        }
                        if should_emit {
                            map.insert(id, dev.clone());
                        }
                    }
                    if should_emit {
                        on_peer(dev);
                    }
                }
            }
        }
    });

    DiscoveryHandle {
        stop_tx,
        mdns: mdns_daemon,
        service_fullname: fullname,
    }
}

fn bind_udp_reusable(addr: SocketAddrV4) -> Result<UdpSocket, String> {
    let std_sock = std::net::UdpSocket::bind(addr).map_err(|e| e.to_string())?;
    std_sock.set_nonblocking(true).map_err(|e| e.to_string())?;
    UdpSocket::from_std(std_sock).map_err(|e| e.to_string())
}
