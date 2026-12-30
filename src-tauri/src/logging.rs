//! Structured logging via `tracing`, ActivityBus persistence, and automatic secret redaction.

use crate::db::Database;
use crate::models::{utc_now_iso, LogEvent};
use crate::paths::get_logs_dir;
use once_cell::sync::Lazy;
use regex::Regex;
use std::io::Write;
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;

static SECRET_PATTERNS: Lazy<Vec<Regex>> = Lazy::new(|| {
    vec![
        Regex::new(
            r"(?i)(cookie|set-cookie|authorization|bearer|api[_-]?key|token|access_token)\s*[:=]\s*[^\s;&\r\n]+",
        )
        .unwrap(),
        Regex::new(r"(?i)(SAPISID|__Secure-1PSID|__Secure-3PSID|SSID|HSID|APISID|sp_dc|sessionid|csrftoken|ds_user_id|ig_did|rur|c_user|xs|datr|fr|sb|wd)=[^\s;&\r\n]+")
            .unwrap(),
        Regex::new(r"(?i)([?&](?:oh|oe|sig|signature|_nc_ht|token|access_token)=)[^&\s\r\n]+")
            .unwrap(),
    ]
});

pub fn redact_secrets(text: &str) -> String {
    let mut out = text.to_string();
    for (idx, re) in SECRET_PATTERNS.iter().enumerate() {
        if idx == 2 {
            out = re.replace_all(&out, "$1[REDACTED]").to_string();
        } else {
            out = re.replace_all(&out, "$1=[REDACTED]").to_string();
        }
    }
    out
}

#[derive(Clone)]
pub struct ActivityBus {
    tx: broadcast::Sender<LogEvent>,
    db: Arc<RwLock<Option<Database>>>,
    min_level: Arc<RwLock<LogLevel>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Debug = 1,
    Info = 2,
    Warning = 3,
    Error = 4,
}

impl LogLevel {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_uppercase().as_str() {
            "DEBUG" | "TRACE" => Self::Debug,
            "WARN" | "WARNING" => Self::Warning,
            "ERR" | "ERROR" => Self::Error,
            _ => Self::Info,
        }
    }
}

impl ActivityBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            tx,
            db: Arc::new(RwLock::new(None)),
            min_level: Arc::new(RwLock::new(LogLevel::Info)),
        }
    }

    pub fn attach_db(&self, db: Database) {
        if let Ok(mut slot) = self.db.write() {
            *slot = Some(db);
        }
    }

    pub fn set_level(&self, level: &str) {
        if let Ok(mut slot) = self.min_level.write() {
            *slot = LogLevel::from_str_lossy(level);
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LogEvent> {
        self.tx.subscribe()
    }

    pub fn emit(
        &self,
        level: &str,
        category: &str,
        message: impl Into<String>,
        details: impl Into<String>,
        job_id: Option<String>,
    ) {
        let lvl = LogLevel::from_str_lossy(level);
        let min = self.min_level.read().map(|g| *g).unwrap_or(LogLevel::Info);
        if lvl < min {
            return;
        }
        let msg = redact_secrets(&message.into());
        let det = redact_secrets(&details.into());
        let event = LogEvent {
            timestamp: utc_now_iso(),
            level: level.to_uppercase(),
            category: category.to_lowercase(),
            message: msg.clone(),
            details: det.clone(),
            job_id,
        };

        // Structured tracing line
        match lvl {
            LogLevel::Debug => {
                tracing::debug!(target: "imd", category = %event.category, "{msg} {det}")
            }
            LogLevel::Info => tracing::info!(target: "imd", category = %event.category, "{msg}"),
            LogLevel::Warning => {
                tracing::warn!(target: "imd", category = %event.category, "{msg} {det}")
            }
            LogLevel::Error => {
                tracing::error!(target: "imd", category = %event.category, "{msg} {det}")
            }
        }

        // Persist to rotating log file (capped at ~5 MB)
        let log_file = get_logs_dir().join("intense_media_downloader.log");
        if let Ok(meta) = std::fs::metadata(&log_file) {
            if meta.len() > 5 * 1024 * 1024 {
                let rotated = get_logs_dir().join("intense_media_downloader.old.log");
                let _ = std::fs::rename(&log_file, rotated);
            }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_file)
        {
            let _ = writeln!(
                f,
                "{} | {:<7} | [{}] {} | {}",
                event.timestamp, event.level, event.category, event.message, event.details
            );
        }

        // Persist to SQLite
        if let Ok(guard) = self.db.read() {
            if let Some(db) = guard.as_ref() {
                let _ = db.add_log(&event);
            }
        }

        let _ = self.tx.send(event);
    }

    pub fn debug(
        &self,
        category: &str,
        msg: impl Into<String>,
        details: impl Into<String>,
        job_id: Option<String>,
    ) {
        self.emit("DEBUG", category, msg, details, job_id);
    }
    pub fn info(
        &self,
        category: &str,
        msg: impl Into<String>,
        details: impl Into<String>,
        job_id: Option<String>,
    ) {
        self.emit("INFO", category, msg, details, job_id);
    }
    pub fn warn(
        &self,
        category: &str,
        msg: impl Into<String>,
        details: impl Into<String>,
        job_id: Option<String>,
    ) {
        self.emit("WARNING", category, msg, details, job_id);
    }
    pub fn error(
        &self,
        category: &str,
        msg: impl Into<String>,
        details: impl Into<String>,
        job_id: Option<String>,
    ) {
        self.emit("ERROR", category, msg, details, job_id);
    }
}

impl Default for ActivityBus {
    fn default() -> Self {
        Self::new()
    }
}

pub fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .try_init();
}
