//! Built-in subtle notification chimes synthesized as PCM WAV data URIs (zero binary bloat),
//! bounded custom sound file loading, and unified persistent-deduplicated notification dispatch.
//! Never blocks the download scheduler.

use crate::db::Database;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::f64::consts::PI;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

const SAMPLE_RATE: u32 = 44_100;
const MAX_CUSTOM_SOUND_BYTES: u64 = 5 * 1024 * 1024;
const MAX_DEDUP_KEYS: usize = 600;
const NOTIFIED_META_KEY: &str = "notified_events_v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotifyEvent {
    pub event_key: String,
    /// One of: "individual" | "playlist" | "batch" | "failure" | "social_batch" | "universal" | "conversion"
    pub kind: String,
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

#[derive(Default)]
struct DedupStore {
    loaded: bool,
    order: VecDeque<String>,
    set: HashSet<String>,
}

static DEDUP_STORE: Lazy<Mutex<DedupStore>> = Lazy::new(|| Mutex::new(DedupStore::default()));

impl DedupStore {
    fn ensure_loaded(&mut self, db: &Database) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if let Some(raw) = db.get_meta(NOTIFIED_META_KEY) {
            if let Ok(keys) = serde_json::from_str::<Vec<String>>(&raw) {
                for k in keys {
                    if !k.is_empty() && self.set.insert(k.clone()) {
                        self.order.push_back(k);
                    }
                }
                while self.order.len() > MAX_DEDUP_KEYS {
                    if let Some(old) = self.order.pop_front() {
                        self.set.remove(&old);
                    }
                }
            }
        }
    }

    fn record_if_new(&mut self, key: &str, db: Option<&Database>) -> Option<Vec<String>> {
        if let Some(d) = db {
            self.ensure_loaded(d);
        }
        if key.trim().is_empty() || self.set.contains(key) {
            return None;
        }
        self.set.insert(key.to_string());
        self.order.push_back(key.to_string());
        while self.order.len() > MAX_DEDUP_KEYS {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        Some(self.order.iter().cloned().collect())
    }
}

/// Atomically claim a notification event key across restarts (persisted in SQLite `app_meta`).
/// Returns `true` ONLY the first time `event_key` is seen; persistence happens asynchronously
/// so callers on scheduler worker threads are never blocked.
pub fn claim_notification_key(db: &Database, event_key: &str) -> bool {
    let snapshot = {
        let Ok(mut store) = DEDUP_STORE.lock() else {
            return false;
        };
        store.record_if_new(event_key, Some(db))
    };
    let Some(keys) = snapshot else {
        return false;
    };
    let db_clone = db.clone();
    std::thread::spawn(move || {
        if let Ok(serialized) = serde_json::to_string(&keys) {
            let _ = db_clone.set_meta(NOTIFIED_META_KEY, &serialized);
        }
    });
    true
}

/// Build and deduplicate a `NotifyEvent`, returning `Some(event)` only if it has not fired before.
pub fn prepare_unique_notification(
    db: &Database,
    event_key: impl Into<String>,
    kind: impl Into<String>,
    title: impl Into<String>,
    body: impl Into<String>,
    session_id: Option<String>,
    provider: Option<String>,
) -> Option<NotifyEvent> {
    let key = event_key.into();
    if !claim_notification_key(db, &key) {
        return None;
    }
    Some(NotifyEvent {
        event_key: key,
        kind: kind.into(),
        title: title.into(),
        body: body.into(),
        session_id,
        provider,
    })
}

/// Synthesize a subtle, pleasant desktop notification chime and return it as a `data:audio/wav;base64,...` URI.
/// Playback volume is applied by the player (`audio.volume = sound_volume_percent / 100`), never baked into gain.
pub fn builtin_sound_data_uri(choice: &str) -> String {
    let notes: &[(f64, f64, f64)] = match choice {
        // (start_sec, duration_sec, freq_hz)
        "crystal_bell" => &[
            (0.0, 0.42, 880.0),
            (0.09, 0.50, 1318.51),
            (0.18, 0.55, 1760.0),
        ],
        "warm_tone" => &[(0.0, 0.35, 392.00), (0.12, 0.45, 523.25)],
        _ => &[
            // "soft_chime" default
            (0.0, 0.30, 523.25),
            (0.10, 0.38, 659.25),
            (0.20, 0.48, 783.99),
        ],
    };
    let wav = render_chime_wav(notes, 0.16);
    format!("data:audio/wav;base64,{}", BASE64.encode(wav))
}

/// Safely validate and load a user-chosen local audio file (`.wav`, `.mp3`, `.ogg`, `.m4a`)
/// into a data URI using bounded reading (never reads unbounded files into memory).
pub fn load_custom_sound_data_uri(path_str: &str) -> Result<String, String> {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return Err("No custom sound file selected.".to_string());
    }
    let p = Path::new(trimmed);
    if !p.is_file() {
        return Err("Custom sound file does not exist.".to_string());
    }
    let meta = std::fs::metadata(p).map_err(|e| format!("Cannot inspect sound file: {e}"))?;
    if meta.len() == 0 {
        return Err("Custom sound file is empty.".to_string());
    }
    if meta.len() > MAX_CUSTOM_SOUND_BYTES {
        return Err("Custom sound file must be smaller than 5 MB.".to_string());
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mime = match ext.as_str() {
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        _ => return Err("Supported custom sound formats: .wav, .mp3, .ogg, .m4a".to_string()),
    };
    let file =
        std::fs::File::open(p).map_err(|e| format!("Custom sound file is not readable: {e}"))?;
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_CUSTOM_SOUND_BYTES) as usize);
    file.take(MAX_CUSTOM_SOUND_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading custom sound file: {e}"))?;
    if bytes.is_empty() {
        return Err("Custom sound file is empty.".to_string());
    }
    if bytes.len() as u64 > MAX_CUSTOM_SOUND_BYTES {
        return Err("Custom sound file must be smaller than 5 MB.".to_string());
    }
    Ok(format!("data:{mime};base64,{}", BASE64.encode(bytes)))
}

fn render_chime_wav(notes: &[(f64, f64, f64)], gain: f64) -> Vec<u8> {
    let total_secs = notes
        .iter()
        .map(|(s, d, _)| s + d)
        .fold(0.5_f64, f64::max)
        + 0.05;
    let total_samples = (total_secs * SAMPLE_RATE as f64).ceil() as usize;
    let mut mix = vec![0.0_f64; total_samples];

    for &(start, dur, freq) in notes {
        let start_i = (start * SAMPLE_RATE as f64) as usize;
        let len_i = (dur * SAMPLE_RATE as f64) as usize;
        for i in 0..len_i {
            let idx = start_i + i;
            if idx >= total_samples {
                break;
            }
            let t = i as f64 / SAMPLE_RATE as f64;
            let attack = (t / 0.012).min(1.0);
            let decay = (-t * 5.2 / dur).exp();
            let env = attack * decay;
            let fundamental = (2.0 * PI * freq * t).sin();
            let overtone = 0.22 * (2.0 * PI * freq * 2.0 * t).sin();
            mix[idx] += (fundamental + overtone) * env * gain;
        }
    }

    let mut out = Vec::with_capacity(44 + total_samples * 2);
    let data_len = (total_samples * 2) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in mix {
        let clamped = (s.clamp(-0.98, 0.98) * i16::MAX as f64) as i16;
        out.extend_from_slice(&clamped.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_valid_wav_data_uris() {
        for name in ["soft_chime", "crystal_bell", "warm_tone"] {
            let uri = builtin_sound_data_uri(name);
            assert!(uri.starts_with("data:audio/wav;base64,"));
            let raw = BASE64.decode(uri.split(',').nth(1).unwrap()).unwrap();
            assert_eq!(&raw[0..4], b"RIFF");
            assert_eq!(&raw[8..12], b"WAVE");
            assert!(raw.len() > 10000);
        }
    }

    #[test]
    fn validates_custom_sound_files_safely() {
        let dir = tempfile::tempdir().unwrap();
        let bad_ext = dir.path().join("sound.txt");
        std::fs::write(&bad_ext, b"nope").unwrap();
        assert!(load_custom_sound_data_uri(bad_ext.to_str().unwrap()).is_err());

        let empty = dir.path().join("empty.wav");
        std::fs::write(&empty, b"").unwrap();
        assert!(load_custom_sound_data_uri(empty.to_str().unwrap()).is_err());

        let ok = dir.path().join("ok.wav");
        std::fs::write(&ok, b"RIFF1234WAVE").unwrap();
        let uri = load_custom_sound_data_uri(ok.to_str().unwrap()).unwrap();
        assert!(uri.starts_with("data:audio/wav;base64,"));
    }

    #[test]
    fn deduplicates_notification_keys_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(Some(dir.path().join("notif.db"))).unwrap();
        let key = format!("test_evt_{}", uuid::Uuid::new_v4().simple());
        assert!(prepare_unique_notification(&db, &key, "universal", "T", "B", None, None).is_some());
        assert!(prepare_unique_notification(&db, &key, "universal", "T", "B", None, None).is_none());
    }
}
