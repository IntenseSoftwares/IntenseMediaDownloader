//! Explicit 9-state GitHub Releases application updater built on `tauri-plugin-updater`.
//! States: idle -> checking -> (no_update | update_available | failed)
//!         update_available -> downloading -> verifying -> installing -> restart_required
//! Prevents duplicate checks, supports pre-install cancellation, and keeps dependency updates separate.

use crate::constants::APP_VERSION;
use crate::models::{AppUpdateState, AppUpdateStatus};
use crate::text::is_newer_stable_version;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Sentinel stored in tauri.conf.json before the publisher generates their real Ed25519 keypair.
pub const UNCONFIGURED_PUBKEY_MARKER: &str = "REPLACE_WITH_TAURI_UPDATER_PUBLIC_KEY";

pub fn is_pubkey_configured(pubkey: &str) -> bool {
    let trimmed = pubkey.trim();
    !trimmed.is_empty() && !trimmed.contains(UNCONFIGURED_PUBKEY_MARKER)
}

/// Returns `true` only when `available_version` is a valid stable SemVer strictly newer than `current_version`.
pub fn is_valid_app_update(available_version: &str, current_version: &str) -> bool {
    is_newer_stable_version(available_version, current_version)
}

#[derive(Clone)]
pub struct AppUpdaterState {
    status: Arc<Mutex<AppUpdateStatus>>,
    cancel_flag: Arc<AtomicBool>,
    in_flight: Arc<Mutex<bool>>,
    transfer_meter: Arc<std::sync::RwLock<Option<crate::telemetry::AppTransferMeter>>>,
    last_reported_bytes: Arc<std::sync::atomic::AtomicU64>,
}

impl AppUpdaterState {
    pub fn new(configured: bool) -> Self {
        Self {
            status: Arc::new(Mutex::new(AppUpdateStatus {
                state: AppUpdateState::Idle,
                current_version: APP_VERSION.to_string(),
                available_version: None,
                release_notes: None,
                release_date: None,
                downloaded_bytes: 0,
                total_bytes: None,
                progress_percent: 0.0,
                error_message: None,
                last_checked_at: None,
                updater_configured: configured,
            })),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            in_flight: Arc::new(Mutex::new(false)),
            transfer_meter: Arc::new(std::sync::RwLock::new(None)),
            last_reported_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    pub fn attach_transfer_meter(&self, meter: crate::telemetry::AppTransferMeter) {
        if let Ok(mut g) = self.transfer_meter.write() {
            *g = Some(meter);
        }
    }

    pub async fn get_status(&self) -> AppUpdateStatus {
        self.status.lock().await.clone()
    }

    pub async fn try_begin(&self) -> bool {
        let mut flag = self.in_flight.lock().await;
        if *flag {
            return false;
        }
        *flag = true;
        self.cancel_flag.store(false, Ordering::SeqCst);
        true
    }

    pub async fn finish(&self) {
        *self.in_flight.lock().await = false;
    }

    pub fn request_cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
    }

    pub fn try_update_progress(
        &self,
        downloaded: u64,
        total: Option<u64>,
    ) -> Option<AppUpdateStatus> {
        if self.is_cancelled() {
            return None;
        }
        let mut g = self.status.try_lock().ok()?;
        if g.state != AppUpdateState::Downloading {
            return None;
        }
        let prev = self.last_reported_bytes.swap(downloaded, Ordering::Relaxed);
        if downloaded > prev {
            if let Ok(mg) = self.transfer_meter.read() {
                if let Some(ref m) = *mg {
                    m.add_download_bytes(downloaded - prev);
                }
            }
        }
        g.downloaded_bytes = downloaded;
        g.total_bytes = total;
        g.progress_percent = total
            .filter(|&t| t > 0)
            .map(|t| (downloaded as f64 / t as f64 * 100.0).clamp(0.0, 100.0))
            .unwrap_or(0.0);
        Some(g.clone())
    }

    pub async fn set_state<F: FnOnce(&mut AppUpdateStatus)>(&self, f: F) -> AppUpdateStatus {
        let mut g = self.status.lock().await;
        f(&mut g);
        g.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::utc_now_iso;

    #[test]
    fn validates_updater_pubkey_configuration() {
        assert!(!is_pubkey_configured(""));
        assert!(!is_pubkey_configured(UNCONFIGURED_PUBKEY_MARKER));
        assert!(is_pubkey_configured(
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXkK"
        ));
    }

    #[test]
    fn validates_app_update_version_strictly() {
        assert!(is_valid_app_update("2.1.1", "2.1.0"));
        assert!(is_valid_app_update("v2.2.0", "2.1.0"));
        assert!(!is_valid_app_update("2.1.0", "2.1.0"));
        assert!(!is_valid_app_update("2.0.9", "2.1.0"));
        assert!(!is_valid_app_update("2.2.0-beta.1", "2.1.0"));
        assert!(!is_valid_app_update("latest", "2.1.0"));
        assert!(!is_valid_app_update("", "2.1.0"));
    }

    #[tokio::test]
    async fn prevents_duplicate_concurrent_checks_and_transitions_cleanly() {
        let st = AppUpdaterState::new(true);
        assert!(st.try_begin().await);
        assert!(
            !st.try_begin().await,
            "Duplicate update request must be blocked"
        );
        let s = st
            .set_state(|u| {
                u.state = AppUpdateState::Checking;
            })
            .await;
        assert_eq!(s.state, AppUpdateState::Checking);
        st.request_cancel();
        assert!(st.is_cancelled());
        let s2 = st
            .set_state(|u| {
                u.state = AppUpdateState::NoUpdate;
                u.last_checked_at = Some(utc_now_iso());
            })
            .await;
        assert_eq!(s2.state, AppUpdateState::NoUpdate);
        st.finish().await;
        assert!(st.try_begin().await);
    }
}
