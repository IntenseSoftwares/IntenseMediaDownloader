//! Built-in notification chimes, validated custom sound import/storage, non-blocking native
//! Windows audio playback (`rodio` on a dedicated worker thread), persistent deduplication,
//! and whole-queue completion tracking. Never blocks the download scheduler or UI thread.

use crate::db::Database;
use crate::logging::ActivityBus;
use crate::models::NotificationChannel;
use crate::paths::get_sounds_dir;
use crate::settings::AppSettings;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::f64::consts::PI;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SAMPLE_RATE: u32 = 44_100;
const MAX_CUSTOM_SOUND_BYTES: u64 = 5 * 1024 * 1024;
const MAX_DEDUP_KEYS: usize = 800;
const NOTIFIED_META_KEY: &str = "notified_events_v1";
const MIN_SOUND_GAP: Duration = Duration::from_millis(350);

pub const SUPPORTED_SOUND_EXTENSIONS: &[&str] = &["wav", "mp3", "ogg", "m4a", "flac"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotifyEvent {
    pub event_key: String,
    /// One of: "individual" | "playlist" | "batch" | "queue_complete" | "failure"
    ///       | "attention" | "social_batch" | "universal" | "conversion"
    ///       | "app_update" | "tool_update" | "device_connect"
    pub kind: String,
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// True when the Rust backend already played the notification sound natively so the frontend
    /// does not double-play it in WebView2.
    #[serde(default)]
    pub sound_played_natively: bool,
}

#[derive(Default)]
struct DedupStore {
    loaded: bool,
    order: VecDeque<String>,
    set: HashSet<String>,
}

static DEDUP_STORE: Lazy<Mutex<DedupStore>> = Lazy::new(|| Mutex::new(DedupStore::default()));
static LAST_SOUND_PLAYED: Lazy<Mutex<Option<Instant>>> = Lazy::new(|| Mutex::new(None));

struct AudioJob {
    bytes: Vec<u8>,
    volume: f32,
}

#[cfg(target_os = "windows")]
static AUDIO_TX: Lazy<SyncSender<AudioJob>> = Lazy::new(|| {
    let (tx, rx) = sync_channel::<AudioJob>(8);
    std::thread::Builder::new()
        .name("imd-audio-notify".to_string())
        .spawn(move || {
            // Keep a single OutputStream alive on this dedicated thread; recreate on device change.
            let mut stream_opt = rodio::OutputStream::try_default().ok();
            while let Ok(job) = rx.recv() {
                if let Err(err) = play_bytes_on_stream(&mut stream_opt, &job.bytes, job.volume) {
                    tracing::warn!(target: "notify", "Native notification sound failed: {err}");
                }
            }
        })
        .expect("spawn imd-audio-notify thread");
    tx
});

#[cfg(target_os = "windows")]
fn play_bytes_on_stream(
    stream_opt: &mut Option<(rodio::OutputStream, rodio::OutputStreamHandle)>,
    bytes: &[u8],
    volume: f32,
) -> Result<(), String> {
    use std::io::Cursor;

    let vol = volume.clamp(0.0, 1.0);
    if vol <= 0.0 {
        return Ok(());
    }

    if stream_opt.is_none() {
        *stream_opt = Some(
            rodio::OutputStream::try_default()
                .map_err(|e| format!("No audio output device available: {e}"))?,
        );
    }

    let try_play = |handle: &rodio::OutputStreamHandle| -> Result<rodio::Sink, String> {
        let sink = rodio::Sink::try_new(handle)
            .map_err(|e| format!("Failed creating audio sink: {e}"))?;
        let cursor = Cursor::new(bytes.to_vec());
        let source = rodio::Decoder::new(cursor)
            .map_err(|e| format!("Unsupported or corrupted audio file: {e}"))?;
        sink.set_volume(vol);
        sink.append(source);
        Ok(sink)
    };

    let sink = match stream_opt.as_ref() {
        Some((_, handle)) => match try_play(handle) {
            Ok(s) => s,
            Err(first_err) => {
                // Retry once with a fresh default output stream (handles headset plug/unplug).
                if let Ok(fresh) = rodio::OutputStream::try_default() {
                    let s = try_play(&fresh.1)?;
                    *stream_opt = Some(fresh);
                    s
                } else {
                    return Err(first_err);
                }
            }
        },
        None => return Err("Audio output stream unavailable.".to_string()),
    };

    // Bounded wait so the thread never hangs on malformed metadata.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !sink.empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

/// Validates that audio bytes can be decoded by the native Windows playback engine.
#[cfg(target_os = "windows")]
pub fn validate_audio_bytes(bytes: &[u8]) -> Result<(), String> {
    use std::io::Cursor;
    rodio::Decoder::new(Cursor::new(bytes.to_vec()))
        .map(|_| ())
        .map_err(|e| format!("Audio file could not be decoded for playback: {e}"))
}

#[cfg(not(target_os = "windows"))]
pub fn validate_audio_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 12 {
        return Err("Audio file is too small or corrupted.".to_string());
    }
    Ok(())
}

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

/// Authoritative notification channel lookup for any event kind.
pub fn channel_for_event(settings: &AppSettings, kind: &str) -> NotificationChannel {
    match kind {
        "individual" => settings.notify_individual,
        "playlist" => settings.notify_playlist,
        "batch" => settings.notify_batch,
        "queue_complete" => settings.notify_queue_complete,
        "failure" => settings.notify_failure,
        "attention" => settings.notify_attention,
        "social_batch" => settings.notify_social_batch,
        "universal" => settings.notify_universal,
        "conversion" => settings.notify_conversion,
        "app_update" => settings.notify_app_update,
        "tool_update" => settings.notify_tool_update,
        "device_connect" => settings.notify_device_connect,
        _ => settings.notify_batch,
    }
}

pub fn should_show_notification(settings: &AppSettings, kind: &str) -> bool {
    matches!(
        channel_for_event(settings, kind),
        NotificationChannel::Notification | NotificationChannel::Both
    )
}

pub fn should_play_sound(settings: &AppSettings, kind: &str) -> bool {
    settings.sound_enabled
        && settings.sound_volume_percent > 0
        && matches!(
            channel_for_event(settings, kind),
            NotificationChannel::Sound | NotificationChannel::Both
        )
}

/// Restore only notification & sound settings to factory defaults.
pub fn restore_notification_defaults(settings: &mut AppSettings) {
    let d = AppSettings::default();
    settings.notify_individual = d.notify_individual;
    settings.notify_playlist = d.notify_playlist;
    settings.notify_batch = d.notify_batch;
    settings.notify_queue_complete = d.notify_queue_complete;
    settings.notify_failure = d.notify_failure;
    settings.notify_attention = d.notify_attention;
    settings.notify_social_batch = d.notify_social_batch;
    settings.notify_universal = d.notify_universal;
    settings.notify_conversion = d.notify_conversion;
    settings.notify_app_update = d.notify_app_update;
    settings.notify_tool_update = d.notify_tool_update;
    settings.notify_device_connect = d.notify_device_connect;
    settings.notification_defaults_v2_migrated = true;
    settings.sound_enabled = d.sound_enabled;
    settings.sound_choice = d.sound_choice;
    settings.sound_volume_percent = d.sound_volume_percent;
    settings.custom_sound_path = String::new();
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
        sound_played_natively: false,
    })
}

/// Resolve sound bytes for a built-in chime or validated custom file.
pub fn resolve_sound_bytes(
    choice: &str,
    custom_path: Option<&str>,
    event_kind: Option<&str>,
) -> Result<(Vec<u8>, &'static str), String> {
    if choice == "custom" {
        let path_str = custom_path.unwrap_or("").trim();
        return load_custom_sound_bytes(path_str);
    }
    let wav = render_builtin_chime_wav(choice, event_kind);
    Ok((wav, "audio/wav"))
}

/// Enqueue non-blocking native sound playback on Windows. Returns `true` if played/enqueued natively.
pub fn play_sound_non_blocking(
    settings: &AppSettings,
    event_kind: &str,
    logs: Option<&ActivityBus>,
) -> bool {
    if !should_play_sound(settings, event_kind) {
        return false;
    }
    // Debounce burst completions so 20 tracks finishing together never produce audio clipping.
    {
        let Ok(mut last) = LAST_SOUND_PLAYED.lock() else {
            return false;
        };
        if let Some(prev) = *last {
            if prev.elapsed() < MIN_SOUND_GAP {
                return true; // Suppress duplicate burst without asking WebView2 to play it
            }
        }
        *last = Some(Instant::now());
    }
    let vol = (settings.sound_volume_percent.min(100) as f32) / 100.0;
    let custom = if settings.sound_choice == "custom" {
        Some(settings.custom_sound_path.as_str())
    } else {
        None
    };
    let bytes = match resolve_sound_bytes(&settings.sound_choice, custom, Some(event_kind)) {
        Ok((b, _)) => b,
        Err(err) => {
            if let Some(l) = logs {
                l.warn("notify", "Could not load configured notification sound", &err, None);
            }
            // Fall back cleanly to built-in soft chime so custom-file moves never silence alerts.
            render_builtin_chime_wav("soft_chime", Some(event_kind))
        }
    };
    enqueue_native_audio(bytes, vol)
}

/// Play a sound synchronously on the caller thread (run inside `spawn_blocking` for Settings Preview)
/// so real audio device or decode errors surface directly to the user.
pub fn play_sound_blocking_preview(
    choice: &str,
    custom_path: Option<&str>,
    volume_percent: u8,
) -> Result<bool, String> {
    let clamped = volume_percent.min(100);
    if clamped == 0 {
        return Err("Volume is 0% (silent). Raise the slider to hear a preview.".to_string());
    }
    let (bytes, _) = resolve_sound_bytes(choice, custom_path, None)?;
    validate_audio_bytes(&bytes)?;
    #[cfg(target_os = "windows")]
    {
        let vol = (clamped as f32) / 100.0;
        let mut stream_opt = None;
        play_bytes_on_stream(&mut stream_opt, &bytes, vol)?;
        Ok(true)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = bytes;
        Ok(false)
    }
}

#[cfg(target_os = "windows")]
fn enqueue_native_audio(bytes: Vec<u8>, volume: f32) -> bool {
    AUDIO_TX.try_send(AudioJob { bytes, volume }).is_ok()
}

#[cfg(not(target_os = "windows"))]
fn enqueue_native_audio(_bytes: Vec<u8>, _volume: f32) -> bool {
    false
}

/// Import and copy a user-selected custom sound into `%APPDATA%/Intense Media Downloader/sounds/`
/// after checking extension, size, non-empty content, and decodability.
pub fn import_custom_sound(src_path_str: &str) -> Result<String, String> {
    let (bytes, _) = load_custom_sound_bytes(src_path_str)?;
    validate_audio_bytes(&bytes)?;
    let src = Path::new(src_path_str.trim());
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("wav")
        .to_lowercase();
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("custom_sound")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect::<String>();
    let sounds_dir = get_sounds_dir();
    let dst: PathBuf = sounds_dir.join(format!("{stem}_{}.{ext}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    std::fs::write(&dst, &bytes).map_err(|e| format!("Failed saving imported sound file: {e}"))?;
    Ok(dst.to_string_lossy().to_string())
}

/// Synthesize a subtle, pleasant desktop notification chime and return it as a `data:audio/wav;base64,...` URI.
/// Playback volume is applied by the player (`audio.volume = sound_volume_percent / 100`), never baked into gain.
pub fn builtin_sound_data_uri(choice: &str) -> String {
    let wav = render_builtin_chime_wav(choice, None);
    format!("data:audio/wav;base64,{}", BASE64.encode(wav))
}

fn render_builtin_chime_wav(choice: &str, event_kind: Option<&str>) -> Vec<u8> {
    let notes: &[(f64, f64, f64)] = match (event_kind, choice) {
        (Some("failure"), _) => &[
            // Subtle descending muted two-note alert
            (0.0, 0.24, 440.0),
            (0.14, 0.34, 329.63),
        ],
        (Some("attention"), _) => &[
            // Gentle double ping for review / pairing approval
            (0.0, 0.20, 587.33),
            (0.16, 0.28, 783.99),
        ],
        (_, "crystal_bell") => &[
            (0.0, 0.42, 880.0),
            (0.09, 0.50, 1318.51),
            (0.18, 0.55, 1760.0),
        ],
        (_, "warm_tone") => &[(0.0, 0.35, 392.00), (0.12, 0.45, 523.25)],
        (_, "subtle_drop") => &[(0.0, 0.26, 659.25), (0.09, 0.34, 880.0)],
        _ => &[
            // "soft_chime" default
            (0.0, 0.30, 523.25),
            (0.10, 0.38, 659.25),
            (0.20, 0.48, 783.99),
        ],
    };
    render_chime_wav(notes, 0.26)
}

/// Safely validate and load a user-chosen local audio file (`.wav`, `.mp3`, `.ogg`, `.m4a`, `.flac`)
/// into a data URI using bounded reading (never reads unbounded files into memory).
pub fn load_custom_sound_data_uri(path_str: &str) -> Result<String, String> {
    let (bytes, mime) = load_custom_sound_bytes(path_str)?;
    Ok(format!("data:{mime};base64,{}", BASE64.encode(bytes)))
}

fn load_custom_sound_bytes(path_str: &str) -> Result<(Vec<u8>, &'static str), String> {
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
        "flac" => "audio/flac",
        _ => {
            return Err(
                "Supported custom sound formats: .wav, .mp3, .ogg, .m4a, .flac".to_string(),
            )
        }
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
    Ok((bytes, mime))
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

/// Tracks active-to-idle transitions across all download subsystems to fire a single
/// `queue_complete` notification when the entire queue drains.
#[derive(Default)]
struct QueueTrackerState {
    cycle_id: u64,
    saw_active: bool,
    completed_in_cycle: usize,
    failed_in_cycle: usize,
    pending_idle_since: Option<Instant>,
}

#[derive(Clone, Default)]
pub struct QueueCompletionTracker {
    state: std::sync::Arc<Mutex<QueueTrackerState>>,
}

impl QueueCompletionTracker {
    /// Update active count and record any terminal outcome (`completed` or `failed`).
    /// Call `poll_idle_summary` after a brief settle window (~1.5s) to emit `queue_complete`.
    pub fn record_activity(&self, active_count: usize, completed_delta: usize, failed_delta: usize) {
        let Ok(mut st) = self.state.lock() else {
            return;
        };
        st.completed_in_cycle += completed_delta;
        st.failed_in_cycle += failed_delta;
        if active_count > 0 {
            if !st.saw_active {
                st.cycle_id += 1;
            }
            st.saw_active = true;
            st.pending_idle_since = None;
        } else if st.saw_active && st.pending_idle_since.is_none() {
            st.pending_idle_since = Some(Instant::now());
        }
    }

    /// Returns `Some((cycle_id, completed, failed))` once the queue has remained idle for
    /// `debounce` after active work occurred with at least one terminal result.
    pub fn poll_completed_cycle(
        &self,
        active_count: usize,
        debounce: Duration,
    ) -> Option<(u64, usize, usize)> {
        let Ok(mut st) = self.state.lock() else {
            return None;
        };
        if active_count > 0 {
            if !st.saw_active {
                st.cycle_id += 1;
            }
            st.saw_active = true;
            st.pending_idle_since = None;
            return None;
        }
        if !st.saw_active {
            return None;
        }
        let idle_since = *st.pending_idle_since.get_or_insert_with(Instant::now);
        if idle_since.elapsed() < debounce {
            return None;
        }
        let done = st.completed_in_cycle;
        let fail = st.failed_in_cycle;
        let cycle = st.cycle_id;
        st.saw_active = false;
        st.completed_in_cycle = 0;
        st.failed_in_cycle = 0;
        st.pending_idle_since = None;
        if done + fail == 0 {
            return None;
        }
        Some((cycle, done, fail))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_valid_wav_data_uris() {
        for name in ["soft_chime", "crystal_bell", "warm_tone", "subtle_drop"] {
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

    #[test]
    fn default_notification_settings_enable_sound_for_key_events() {
        let s = AppSettings::default();
        assert!(s.sound_enabled);
        assert!(should_play_sound(&s, "queue_complete"));
        assert!(should_play_sound(&s, "failure"));
        assert!(should_play_sound(&s, "attention"));
        assert!(should_show_notification(&s, "app_update"));
        assert!(should_show_notification(&s, "tool_update"));
        assert!(!should_play_sound(&s, "individual"));
    }

    #[test]
    fn queue_completion_tracker_fires_once_per_cycle() {
        let tracker = QueueCompletionTracker::default();
        tracker.record_activity(2, 0, 0);
        tracker.record_activity(1, 1, 0);
        tracker.record_activity(0, 0, 1);
        assert!(tracker
            .poll_completed_cycle(0, Duration::from_millis(200))
            .is_none());
        std::thread::sleep(Duration::from_millis(25));
        let res = tracker.poll_completed_cycle(0, Duration::from_millis(10));
        assert_eq!(res, Some((1, 1, 1)));
        assert!(tracker.poll_completed_cycle(0, Duration::ZERO).is_none());
    }

    #[test]
    fn restore_defaults_clears_custom_sound_and_resets_channels() {
        let mut s = AppSettings::default();
        s.sound_enabled = false;
        s.sound_volume_percent = 5;
        s.sound_choice = "custom".to_string();
        s.custom_sound_path = "C:/foo.wav".to_string();
        s.notify_queue_complete = NotificationChannel::None;
        restore_notification_defaults(&mut s);
        assert!(s.sound_enabled);
        assert_eq!(s.sound_volume_percent, 70);
        assert_eq!(s.sound_choice, "soft_chime");
        assert!(s.custom_sound_path.is_empty());
        assert_eq!(s.notify_queue_complete, NotificationChannel::Both);
    }
}
