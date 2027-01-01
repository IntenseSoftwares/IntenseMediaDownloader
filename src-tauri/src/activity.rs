//! Unified application-wide activity projection and routing service.
//!
//! Projects existing specialized backend jobs (`TrackJob`, `SocialDownloadJob`,
//! `UniversalJob`, `DirectDownloadJob`) into a single normalized `ActivityJob`
//! model WITHOUT creating a second database queue or duplicating records.
//! All lifecycle actions (pause, resume, cancel, retry, remove, delete file)
//! delegate strictly back to the owning specialized subsystem.

use crate::db::Database;
use crate::direct_dl::DirectDownloadService;
use crate::models::{
    ActivityJob, ActivitySummary, DirectDownloadJob, DirectDownloadStatus, TrackJob, UniversalJob,
    UniversalJobKind, UniversalJobStatus,
};
use crate::pipeline::PipelineService;
use crate::settings::AppSettings;
use crate::social::service::SocialService;
use crate::social::{SocialDownloadJob, SocialJobStatus};
use crate::universal_service::UniversalService;
use std::path::Path;

pub const SOURCE_MUSIC_VIDEO: &str = "music_video";
pub const SOURCE_SOCIAL: &str = "social";
pub const SOURCE_UNIVERSAL: &str = "universal";
pub const SOURCE_DIRECT: &str = "direct";
pub const SOURCE_M3U8: &str = "m3u8";
pub const SOURCE_CONVERSION: &str = "conversion";

/// Parse a namespaced composite activity ID `"<source>:<source_job_id>"`.
pub fn parse_activity_id(id: &str) -> Option<(&str, &str)> {
    let (source, raw_id) = id.split_once(':')?;
    if source.is_empty() || raw_id.is_empty() {
        return None;
    }
    Some((source, raw_id))
}

fn provider_display_name(provider: &str) -> String {
    match provider.to_lowercase().as_str() {
        "spotify" => "Spotify".to_string(),
        "youtube_music" => "YouTube Music".to_string(),
        "youtube" => "YouTube".to_string(),
        "instagram" => "Instagram".to_string(),
        "threads" => "Threads".to_string(),
        "facebook" => "Facebook".to_string(),
        "x" => "X".to_string(),
        "generic_web" => "Public Media Page".to_string(),
        "hls" | "m3u8" => "HLS / M3U8".to_string(),
        "direct" => "Direct HTTP".to_string(),
        "local" => "Local File".to_string(),
        "universal" => "Universal".to_string(),
        "soundcloud" => "SoundCloud".to_string(),
        "bandcamp" => "Bandcamp".to_string(),
        "internet_archive" => "Internet Archive".to_string(),
        "jamendo" => "Jamendo".to_string(),
        "search" => "Search".to_string(),
        "local_file" | "local_csv" | "local_m3u" | "legacy_spotdl" => "Local Import".to_string(),
        other if !other.is_empty() => other.to_string(),
        _ => "Unknown".to_string(),
    }
}

fn category_from_format(fmt: Option<&str>, fallback: &str) -> String {
    let Some(raw) = fmt.map(|s| s.trim().trim_start_matches('.').to_lowercase()) else {
        return fallback.to_string();
    };
    if raw.is_empty() {
        return fallback.to_string();
    }
    match raw.as_str() {
        "mp3" | "m4a" | "aac" | "opus" | "ogg" | "flac" | "wav" | "wma" | "aiff" | "alac" => {
            "music".to_string()
        }
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "mpg" | "ts" | "flv" | "3gp" | "wmv"
        | "ogv" => "video".to_string(),
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tiff" | "tif" | "ico" | "svg"
        | "avif" | "heic" | "heif" | "jxl" => "image".to_string(),
        "pdf" | "docx" | "doc" | "odt" | "rtf" | "txt" | "md" | "html" | "htm" | "epub"
        | "latex" | "pptx" | "ppt" | "xlsx" | "xls" | "ods" | "odp" | "csv" => {
            "document".to_string()
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "tar.gz" | "bz2" | "tar.bz2" | "xz" | "tar.xz" => {
            "archive".to_string()
        }
        _ => fallback.to_string(),
    }
}

fn ext_from_path(path: Option<&str>) -> Option<String> {
    let p = path?;
    let name = p.rsplit(['/', '\\']).next()?;
    let lower = name.to_lowercase();
    for compound in [".tar.gz", ".tar.bz2", ".tar.xz"] {
        if lower.ends_with(compound) {
            return Some(compound.trim_start_matches('.').to_string());
        }
    }
    let ext = Path::new(name).extension()?.to_str()?.to_lowercase();
    (!ext.is_empty() && ext.len() <= 10).then_some(ext)
}

fn mime_category(mime: Option<&str>) -> Option<&'static str> {
    let m = mime?.to_lowercase();
    if m.starts_with("audio/") {
        Some("music")
    } else if m.starts_with("video/") || m.contains("mpegurl") {
        Some("video")
    } else if m.starts_with("image/") {
        Some("image")
    } else if m.contains("pdf")
        || m.contains("word")
        || m.contains("officedocument")
        || m.contains("opendocument")
        || m.contains("epub")
        || m.starts_with("text/")
    {
        Some("document")
    } else if m.contains("zip")
        || m.contains("tar")
        || m.contains("gzip")
        || m.contains("bzip")
        || m.contains("xz")
        || m.contains("7z")
        || m.contains("rar")
        || m.contains("archive")
    {
        Some("archive")
    } else {
        None
    }
}

fn normalize_universal_category(raw: Option<&str>, fmt: Option<&str>, mime: Option<&str>) -> String {
    if let Some(c) = raw.map(|s| s.to_lowercase()) {
        return match c.as_str() {
            "audio" | "music" => "music".to_string(),
            "video" => "video".to_string(),
            "image" => "image".to_string(),
            "document" => "document".to_string(),
            "archive" => "archive".to_string(),
            _ => mime_category(mime)
                .map(str::to_string)
                .unwrap_or_else(|| category_from_format(fmt, "other")),
        };
    }
    if let Some(mc) = mime_category(mime) {
        return mc.to_string();
    }
    category_from_format(fmt, "other")
}

/// Normalize a `TrackJob` (Spotify, YouTube, YouTube Music) into an `ActivityJob`.
pub fn from_track_job(job: &TrackJob) -> ActivityJob {
    let raw_status = job.overall_status();
    let status = match raw_status {
        "running" => {
            if job.stages.conversion == crate::models::StageStatus::Running {
                "converting"
            } else {
                "downloading"
            }
        }
        "needs_review" => "awaiting_review",
        "needs_authorization" => "awaiting_authorization",
        other => other,
    };
    let is_active = matches!(
        status,
        "downloading" | "converting" | "resolving" | "verifying" | "ready"
    );
    let is_terminal = matches!(status, "completed" | "skipped" | "failed" | "cancelled");
    let has_file = job
        .output_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());
    let has_folder = has_file
        || job
            .target_dir
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty());

    let mode_str = match job.media_mode {
        crate::models::DownloadMode::Audio => "audio",
        crate::models::DownloadMode::Video => "video",
    };
    let media_category = if mode_str == "video" { "video" } else { "music" }.to_string();
    let output_fmt = ext_from_path(job.output_path.as_deref()).or_else(|| {
        job.quality
            .as_ref()
            .map(|q| q.output_format.to_lowercase())
            .filter(|s| !s.is_empty())
    });
    let input_fmt = job
        .quality
        .as_ref()
        .map(|q| q.source_codec.to_lowercase())
        .filter(|s| !s.is_empty());
    let conversion_state = match job.stages.conversion {
        crate::models::StageStatus::Pending => None,
        other => serde_json::to_value(other)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string)),
    };
    let operation = if matches!(
        job.stages.conversion,
        crate::models::StageStatus::Running | crate::models::StageStatus::Done
    ) {
        "download_convert"
    } else {
        "download"
    };
    let artists = job.track.display_artists();
    let subtitle = if !artists.is_empty() {
        artists
    } else if let Some(ref ch) = job.track.channel_name {
        ch.clone()
    } else {
        job.collection_name.clone().unwrap_or_default()
    };
    let original_url = job
        .selected_candidate
        .as_ref()
        .map(|c| c.url.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| job.track.source_url.clone())
        .unwrap_or_default();

    let completed_at = matches!(status, "completed" | "skipped").then(|| job.updated_at.clone());
    let provider_key = if job.provider.trim().is_empty() {
        "youtube".to_string()
    } else {
        job.provider.clone()
    };

    ActivityJob {
        id: format!("{SOURCE_MUSIC_VIDEO}:{}", job.job_id),
        source_job_id: job.job_id.clone(),
        source: SOURCE_MUSIC_VIDEO.to_string(),
        provider_label: provider_display_name(&provider_key),
        provider: provider_key,
        original_url,
        title: if job.track.title.trim().is_empty() {
            "Untitled".to_string()
        } else {
            job.track.title.clone()
        },
        subtitle,
        description: job.collection_name.clone().unwrap_or_default(),
        thumbnail_url: job.track.artwork_url.clone(),
        media_category,
        input_format: input_fmt,
        output_format: output_fmt,
        operation: operation.to_string(),
        download_mode: mode_str.to_string(),
        status: status.to_string(),
        stage: job.current_stage.clone(),
        progress_percent: job.progress_percent.clamp(0.0, 100.0),
        speed_text: job.speed_text.clone(),
        eta_text: job.eta_text.clone(),
        total_bytes: None,
        downloaded_bytes: 0,
        output_path: job.output_path.clone(),
        destination_dir: job.target_dir.clone(),
        created_at: job.updated_at.clone(),
        updated_at: job.updated_at.clone(),
        completed_at,
        error_message: job.error_message.clone(),
        error_kind: matches!(status, "awaiting_review" | "awaiting_authorization")
            .then(|| status.to_string()),
        conversion_state,
        retries_used: job.retries_used,
        can_retry: matches!(status, "failed" | "cancelled"),
        can_pause: matches!(
            status,
            "downloading" | "converting" | "resolving" | "verifying" | "ready" | "pending"
        ),
        can_resume: status == "paused",
        can_cancel: matches!(
            status,
            "downloading" | "converting" | "resolving" | "verifying" | "ready" | "pending"
        ),
        can_review: matches!(
            status,
            "awaiting_review" | "awaiting_authorization" | "failed"
        ),
        can_remove: !is_active || status == "ready",
        can_open_file: has_file && is_terminal,
        can_open_folder: has_folder,
        can_delete_file: has_file
            && !matches!(
                status,
                "downloading" | "converting" | "resolving" | "verifying"
            ),
        collection_name: job.collection_name.clone(),
        source_kind: job.source_kind.clone(),
        is_fallback_source: job.is_fallback_source,
        selection_note: job.selection_note.clone(),
        mode_note: job.quality.as_ref().map(|q| q.honest_note.clone()),
        tool_used: None,
        warnings: {
            let mut warnings = job.verification_errors.clone();
            for key in ["direct_metadata_warning", "direct_artwork_warning"] {
                if let Some(msg) = job
                    .track
                    .original_metadata
                    .get(key)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if !warnings.iter().any(|existing| existing == msg) {
                        warnings.push(msg.to_string());
                    }
                }
            }
            warnings
        },
        session_id: Some(job.session_id.clone()),
        batch_id: None,
    }
}

/// Normalize a `DirectDownloadJob` (Direct HTTP or HLS/M3U8) into an `ActivityJob`.
pub fn from_direct_job(job: &DirectDownloadJob) -> ActivityJob {
    let is_hls = job.kind.eq_ignore_ascii_case("hls");
    let source = if is_hls { SOURCE_M3U8 } else { SOURCE_DIRECT };
    let status = match job.status {
        DirectDownloadStatus::Pending => "pending",
        DirectDownloadStatus::Inspecting => "resolving",
        DirectDownloadStatus::Downloading => "downloading",
        DirectDownloadStatus::Paused => "paused",
        DirectDownloadStatus::Completed => "completed",
        DirectDownloadStatus::Failed => "failed",
        DirectDownloadStatus::Cancelled => "cancelled",
    };
    let stage = match job.status {
        DirectDownloadStatus::Pending => "queued",
        DirectDownloadStatus::Inspecting => "inspecting",
        DirectDownloadStatus::Downloading => {
            if is_hls {
                "recording hls"
            } else {
                "downloading"
            }
        }
        DirectDownloadStatus::Paused => "paused",
        DirectDownloadStatus::Completed => "completed",
        DirectDownloadStatus::Failed => "failed",
        DirectDownloadStatus::Cancelled => "cancelled",
    };
    let fmt = ext_from_path(job.output_path.as_deref().or(Some(&job.filename)));
    let media_category = if is_hls {
        "video".to_string()
    } else if let Some(mc) = mime_category(job.content_type.as_deref()) {
        mc.to_string()
    } else {
        category_from_format(fmt.as_deref(), "other")
    };
    let has_file = job
        .output_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());
    let completed_at = (status == "completed").then(|| job.updated_at.clone());
    let provider = if is_hls { "hls" } else { "direct" }.to_string();
    let is_active = matches!(status, "downloading" | "resolving");

    ActivityJob {
        id: format!("{source}:{}", job.id),
        source_job_id: job.id.clone(),
        source: source.to_string(),
        provider_label: provider_display_name(&provider),
        provider,
        original_url: job.url.clone(),
        title: job.filename.clone(),
        subtitle: job
            .variant_label
            .clone()
            .or_else(|| job.content_type.clone())
            .unwrap_or_default(),
        description: if job.is_live {
            "Live HLS stream".to_string()
        } else if is_hls {
            "HLS playlist download".to_string()
        } else {
            "Direct HTTP download".to_string()
        },
        thumbnail_url: None,
        media_category,
        input_format: fmt.clone(),
        output_format: fmt,
        operation: "download".to_string(),
        download_mode: if is_hls { "video" } else { "file" }.to_string(),
        status: status.to_string(),
        stage: stage.to_string(),
        progress_percent: job.progress_percent.clamp(0.0, 100.0),
        speed_text: job.speed_text.clone(),
        eta_text: job.eta_text.clone(),
        total_bytes: job.total_bytes,
        downloaded_bytes: job.downloaded_bytes,
        output_path: job.output_path.clone(),
        destination_dir: Some(job.destination_dir.clone()),
        created_at: job.created_at.clone(),
        updated_at: job.updated_at.clone(),
        completed_at,
        error_message: job.error_message.clone(),
        error_kind: None,
        conversion_state: None,
        retries_used: job.retries_used,
        can_retry: matches!(status, "failed" | "cancelled"),
        can_pause: is_active && !is_hls,
        can_resume: status == "paused",
        can_cancel: is_active,
        can_review: false,
        can_remove: !is_active,
        can_open_file: has_file && status == "completed",
        can_open_folder: has_file || !job.destination_dir.trim().is_empty(),
        can_delete_file: has_file && !is_active,
        collection_name: None,
        source_kind: Some(job.kind.clone()),
        is_fallback_source: false,
        selection_note: None,
        mode_note: job.variant_label.clone(),
        tool_used: is_hls.then(|| "ffmpeg".to_string()),
        warnings: Vec::new(),
        session_id: None,
        batch_id: None,
    }
}

/// Normalize a `UniversalJob` (Direct URL, HLS, Generic Media, or Local Convert) into an `ActivityJob`.
pub fn from_universal_job(job: &UniversalJob) -> ActivityJob {
    let is_local = job.kind == UniversalJobKind::LocalConvert;
    let is_hls = job.kind == UniversalJobKind::Hls;
    let source = if is_local {
        SOURCE_CONVERSION
    } else if is_hls {
        SOURCE_M3U8
    } else {
        SOURCE_UNIVERSAL
    };
    let status = match job.status {
        UniversalJobStatus::Pending => "pending",
        UniversalJobStatus::InspectingUrl | UniversalJobStatus::ResolvingResource => "resolving",
        UniversalJobStatus::Downloading | UniversalJobStatus::DownloadCompleted => "downloading",
        UniversalJobStatus::PreparingConversion | UniversalJobStatus::Converting => "converting",
        UniversalJobStatus::VerifyingOutput => "verifying",
        UniversalJobStatus::Paused => "paused",
        UniversalJobStatus::Completed => "completed",
        UniversalJobStatus::Failed => "failed",
        UniversalJobStatus::Cancelled => "cancelled",
    };
    let stage = match job.status {
        UniversalJobStatus::Pending => "queued",
        UniversalJobStatus::InspectingUrl => "inspecting url",
        UniversalJobStatus::ResolvingResource => "resolving",
        UniversalJobStatus::Downloading => "downloading",
        UniversalJobStatus::DownloadCompleted => "download complete",
        UniversalJobStatus::PreparingConversion => "preparing conversion",
        UniversalJobStatus::Converting => "converting",
        UniversalJobStatus::VerifyingOutput => "verifying output",
        UniversalJobStatus::Paused => "paused",
        UniversalJobStatus::Completed => "completed",
        UniversalJobStatus::Failed => "failed",
        UniversalJobStatus::Cancelled => "cancelled",
    };
    let progress_percent = match job.status {
        UniversalJobStatus::Completed => 100.0,
        UniversalJobStatus::PreparingConversion
        | UniversalJobStatus::Converting
        | UniversalJobStatus::VerifyingOutput => job.conversion_progress.unwrap_or(0.0),
        _ => job.download_progress,
    }
    .clamp(0.0, 100.0);

    let operation = if is_local {
        "convert"
    } else if job.convert_after_download && job.target_format.is_some() {
        "download_convert"
    } else {
        "download"
    };
    let input_fmt = job
        .detected_format
        .clone()
        .or_else(|| ext_from_path(Some(&job.filename)));
    let output_fmt = job
        .target_format
        .clone()
        .or_else(|| ext_from_path(job.output_path.as_deref()))
        .or_else(|| input_fmt.clone());
    let media_category = normalize_universal_category(
        job.detected_category.as_deref(),
        output_fmt.as_deref().or(input_fmt.as_deref()),
        job.detected_mime.as_deref(),
    );
    let conversion_state = if is_local || job.convert_after_download {
        Some(match job.status {
            UniversalJobStatus::PreparingConversion => "preparing".to_string(),
            UniversalJobStatus::Converting => "running".to_string(),
            UniversalJobStatus::VerifyingOutput => "verifying".to_string(),
            UniversalJobStatus::Completed => "done".to_string(),
            UniversalJobStatus::Failed => "failed".to_string(),
            UniversalJobStatus::Cancelled => "cancelled".to_string(),
            _ => "pending".to_string(),
        })
    } else {
        None
    };

    let provider = if is_local {
        "local".to_string()
    } else if is_hls {
        "hls".to_string()
    } else {
        url::Url::parse(&job.source)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
            .unwrap_or_else(|| "direct".to_string())
    };
    let provider_lbl = if is_local {
        "Local File".to_string()
    } else if is_hls {
        "HLS / M3U8".to_string()
    } else if provider == "direct" {
        "Direct HTTP".to_string()
    } else {
        provider.clone()
    };

    let subtitle = match (&input_fmt, &output_fmt, operation) {
        (Some(i), Some(o), "convert" | "download_convert") if i != o => {
            format!("{} → {}", i.to_uppercase(), o.to_uppercase())
        }
        (_, _, _) => job
            .mode_note
            .clone()
            .or_else(|| job.tool_used.clone())
            .unwrap_or_default(),
    };

    let is_active = matches!(
        status,
        "downloading" | "converting" | "resolving" | "verifying"
    );
    let has_file = job
        .output_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());
    let completed_at = (status == "completed").then(|| job.updated_at.clone());

    ActivityJob {
        id: format!("{source}:{}", job.id),
        source_job_id: job.id.clone(),
        source: source.to_string(),
        provider,
        provider_label: provider_lbl,
        original_url: if is_local {
            String::new()
        } else {
            job.source.clone()
        },
        title: job.filename.clone(),
        subtitle,
        description: match job.kind {
            UniversalJobKind::LocalConvert => "Local file conversion".to_string(),
            UniversalJobKind::Hls => "Universal HLS download".to_string(),
            UniversalJobKind::GenericMedia => "Universal media download".to_string(),
            UniversalJobKind::DirectUrl => {
                if job.convert_after_download {
                    "Download and convert".to_string()
                } else {
                    "Universal file download".to_string()
                }
            }
        },
        thumbnail_url: None,
        media_category: media_category.clone(),
        input_format: input_fmt,
        output_format: output_fmt,
        operation: operation.to_string(),
        download_mode: if is_local {
            "local_convert".to_string()
        } else {
            media_category
        },
        status: status.to_string(),
        stage: stage.to_string(),
        progress_percent,
        speed_text: job.speed_text.clone(),
        eta_text: job.eta_text.clone(),
        total_bytes: job.total_bytes,
        downloaded_bytes: job.downloaded_bytes,
        output_path: job.output_path.clone(),
        destination_dir: Some(job.destination_dir.clone()),
        created_at: job.created_at.clone(),
        updated_at: job.updated_at.clone(),
        completed_at,
        error_message: job.error_message.clone(),
        error_kind: None,
        conversion_state,
        retries_used: job.retries_used,
        can_retry: matches!(status, "failed" | "cancelled"),
        can_pause: is_active && !is_local && !is_hls && status == "downloading",
        can_resume: status == "paused",
        can_cancel: is_active || status == "pending",
        can_review: false,
        can_remove: !is_active,
        can_open_file: has_file && status == "completed",
        can_open_folder: has_file || !job.destination_dir.trim().is_empty(),
        can_delete_file: has_file && !is_active,
        collection_name: job.relative_subpath.clone(),
        source_kind: Some(
            match job.kind {
                UniversalJobKind::DirectUrl => "direct_url",
                UniversalJobKind::Hls => "hls",
                UniversalJobKind::GenericMedia => "generic_media",
                UniversalJobKind::LocalConvert => "local_convert",
            }
            .to_string(),
        ),
        is_fallback_source: false,
        selection_note: None,
        mode_note: job.mode_note.clone(),
        tool_used: job.tool_used.clone(),
        warnings: job.warnings.clone(),
        session_id: None,
        batch_id: None,
    }
}

/// Normalize a `SocialDownloadJob` (Instagram, Threads, Facebook) into an `ActivityJob`.
pub fn from_social_job(job: &SocialDownloadJob) -> ActivityJob {
    let status = match job.status {
        SocialJobStatus::Resolving => "resolving",
        SocialJobStatus::PreviewReady => "pending",
        SocialJobStatus::AwaitingAuthorization => "awaiting_authorization",
        SocialJobStatus::Pending => "pending",
        SocialJobStatus::Downloading => "downloading",
        SocialJobStatus::Converting => "converting",
        SocialJobStatus::Verifying => "verifying",
        SocialJobStatus::Paused => "paused",
        SocialJobStatus::Completed => "completed",
        SocialJobStatus::Failed => "failed",
        SocialJobStatus::Cancelled => "cancelled",
    };
    let stage = match job.status {
        SocialJobStatus::Resolving => "resolving",
        SocialJobStatus::PreviewReady => "preview ready",
        SocialJobStatus::AwaitingAuthorization => "awaiting authorization",
        SocialJobStatus::Pending => "queued",
        SocialJobStatus::Downloading => "downloading",
        SocialJobStatus::Converting => "converting",
        SocialJobStatus::Verifying => "verifying",
        SocialJobStatus::Paused => "paused",
        SocialJobStatus::Completed => "completed",
        SocialJobStatus::Failed => "failed",
        SocialJobStatus::Cancelled => "cancelled",
    };
    let has_convert = !job.target_format.is_empty()
        && !job.target_format.eq_ignore_ascii_case("original")
        && !job
            .target_format
            .eq_ignore_ascii_case(&job.original_format);
    let output_fmt = if has_convert {
        Some(job.target_format.to_lowercase())
    } else {
        ext_from_path(job.output_path.as_deref())
            .or_else(|| (!job.original_format.is_empty()).then(|| job.original_format.to_lowercase()))
    };
    let media_category = match job.media_type.to_lowercase().as_str() {
        "image" => "image".to_string(),
        "video" => "video".to_string(),
        "audio" => "music".to_string(),
        _ => category_from_format(output_fmt.as_deref(), "other"),
    };
    let title = job
        .caption_snippet
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let line = s.lines().next().unwrap_or(s);
            if line.chars().count() > 68 {
                format!("{}…", line.chars().take(68).collect::<String>())
            } else {
                line.to_string()
            }
        })
        .unwrap_or_else(|| format!("{} · {}", job.platform.display_name(), job.filename_hint));

    let is_active = matches!(
        status,
        "downloading" | "converting" | "resolving" | "verifying"
    );
    let has_file = job
        .output_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());
    let completed_at = (status == "completed").then(|| job.updated_at.clone());
    let error_kind = match job.error_kind {
        crate::social::SocialErrorKind::None => None,
        other => serde_json::to_value(other)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string)),
    };

    ActivityJob {
        id: format!("{SOURCE_SOCIAL}:{}", job.job_id),
        source_job_id: job.job_id.clone(),
        source: SOURCE_SOCIAL.to_string(),
        provider: job.platform.as_str().to_string(),
        provider_label: job.platform.display_name().to_string(),
        original_url: job.permalink.clone(),
        title,
        subtitle: if job.author_label.is_empty() {
            job.filename_hint.clone()
        } else {
            format!("@{} · #{}", job.author_label.trim_start_matches('@'), job.asset_index)
        },
        description: job.caption_snippet.clone().unwrap_or_default(),
        thumbnail_url: None,
        media_category,
        input_format: (!job.original_format.is_empty()).then(|| job.original_format.to_lowercase()),
        output_format: output_fmt,
        operation: if has_convert {
            "download_convert".to_string()
        } else {
            "download".to_string()
        },
        download_mode: job.media_type.clone(),
        status: status.to_string(),
        stage: stage.to_string(),
        progress_percent: job.progress_percent.clamp(0.0, 100.0),
        speed_text: job.speed_text.clone(),
        eta_text: String::new(),
        total_bytes: job.total_bytes,
        downloaded_bytes: job.downloaded_bytes,
        output_path: job.output_path.clone(),
        destination_dir: Some(job.destination_dir.clone()),
        created_at: job.created_at.clone(),
        updated_at: job.updated_at.clone(),
        completed_at,
        error_message: job.error_message.clone(),
        error_kind,
        conversion_state: has_convert.then(|| match job.status {
            SocialJobStatus::Converting | SocialJobStatus::Verifying => "running".to_string(),
            SocialJobStatus::Completed => "done".to_string(),
            SocialJobStatus::Failed => "failed".to_string(),
            SocialJobStatus::Cancelled => "cancelled".to_string(),
            _ => "pending".to_string(),
        }),
        retries_used: job.retries_used,
        can_retry: matches!(status, "failed" | "cancelled"),
        can_pause: false,
        can_resume: status == "paused",
        can_cancel: is_active || status == "pending",
        can_review: status == "awaiting_authorization",
        can_remove: !is_active,
        can_open_file: has_file && status == "completed",
        can_open_folder: has_file || !job.destination_dir.trim().is_empty(),
        can_delete_file: has_file && !is_active,
        collection_name: job.batch_id.clone(),
        source_kind: Some(job.media_type.clone()),
        is_fallback_source: false,
        selection_note: None,
        mode_note: job.mode_note.clone(),
        tool_used: job.tool_used.clone(),
        warnings: job.warnings.clone(),
        session_id: Some(job.session_id.clone()),
        batch_id: job.batch_id.clone(),
    }
}

/// Authoritative unified activity aggregation and action dispatch.
pub fn list_all(
    db: &Database,
    social: &SocialService,
    limit: usize,
) -> Vec<ActivityJob> {
    let per_source = limit.max(200);
    let mut items: Vec<ActivityJob> = Vec::new();
    for j in db.list_recent_jobs(per_source) {
        items.push(from_track_job(&j));
    }
    for s in social.list_jobs(per_source) {
        items.push(from_social_job(&s));
    }
    for u in db.list_universal_jobs(per_source) {
        items.push(from_universal_job(&u));
    }
    for d in db.list_direct_downloads(per_source) {
        items.push(from_direct_job(&d));
    }
    items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    items.truncate(limit);
    items
}

pub fn list_failed(
    db: &Database,
    social: &SocialService,
    limit: usize,
) -> Vec<ActivityJob> {
    list_all(db, social, limit.max(500))
        .into_iter()
        .filter(|item| {
            matches!(
                item.status.as_str(),
                "failed" | "awaiting_review" | "awaiting_authorization"
            )
        })
        .take(limit)
        .collect()
}

pub fn list_history(
    db: &Database,
    social: &SocialService,
    limit: usize,
) -> Vec<ActivityJob> {
    list_all(db, social, limit.max(1000))
        .into_iter()
        .filter(|item| {
            matches!(
                item.status.as_str(),
                "completed" | "skipped" | "failed" | "cancelled"
            )
        })
        .take(limit)
        .collect()
}

pub fn get_details(
    db: &Database,
    social: &SocialService,
    id: &str,
) -> Option<ActivityJob> {
    let (source, raw_id) = parse_activity_id(id)?;
    match source {
        SOURCE_MUSIC_VIDEO => db.get_job(raw_id).as_ref().map(from_track_job),
        SOURCE_SOCIAL => social.get_job(raw_id).as_ref().map(from_social_job),
        SOURCE_UNIVERSAL | SOURCE_CONVERSION => {
            db.get_universal_job(raw_id).as_ref().map(from_universal_job)
        }
        SOURCE_DIRECT => db.get_direct_download(raw_id).as_ref().map(from_direct_job),
        SOURCE_M3U8 => {
            if raw_id.starts_with("ujob_") {
                db.get_universal_job(raw_id).as_ref().map(from_universal_job)
            } else {
                db.get_direct_download(raw_id).as_ref().map(from_direct_job)
            }
        }
        _ => None,
    }
}

pub fn compute_unified_summary(
    db: &Database,
    pipeline: &PipelineService,
    social: &SocialService,
) -> ActivitySummary {
    let mut summary = pipeline.activity_summary();
    let all = list_all(db, social, 1000);
    summary.universal_running = 0;
    summary.universal_pending = 0;
    summary.social_running = 0;
    summary.social_pending = 0;
    summary.conversion_running = 0;
    summary.failed_total = 0;
    summary.attention_total = 0;
    for item in &all {
        match item.source.as_str() {
            SOURCE_SOCIAL => match item.status.as_str() {
                "downloading" | "converting" | "resolving" | "verifying" => {
                    summary.social_running += 1
                }
                "pending" => summary.social_pending += 1,
                _ => {}
            },
            SOURCE_UNIVERSAL => match item.status.as_str() {
                "downloading" | "converting" | "resolving" | "verifying" => {
                    summary.universal_running += 1
                }
                "pending" => summary.universal_pending += 1,
                _ => {}
            },
            SOURCE_CONVERSION => {
                if matches!(item.status.as_str(), "converting" | "verifying") {
                    summary.conversion_running += 1;
                }
            }
            _ => {}
        }
        if item.status == "converting" && item.source != SOURCE_CONVERSION {
            summary.conversion_running += 1;
        }
        if item.status == "failed" {
            summary.failed_total += 1;
            summary.attention_total += 1;
        } else if matches!(
            item.status.as_str(),
            "awaiting_review" | "awaiting_authorization"
        ) {
            summary.attention_total += 1;
        }
    }
    summary
}

pub async fn pause(
    pipeline: &PipelineService,
    direct_dl: &DirectDownloadService,
    universal: &UniversalService,
    id: &str,
) -> Result<(), String> {
    let (source, raw_id) =
        parse_activity_id(id).ok_or_else(|| format!("Invalid activity ID: {id}"))?;
    match source {
        SOURCE_MUSIC_VIDEO => {
            pipeline.pause_job(raw_id).await;
            Ok(())
        }
        SOURCE_DIRECT => {
            direct_dl.pause_or_cancel(raw_id, true).await;
            Ok(())
        }
        SOURCE_UNIVERSAL => {
            universal.pause_or_cancel(raw_id, true).await;
            Ok(())
        }
        SOURCE_M3U8 if raw_id.starts_with("ujob_") => {
            universal.pause_or_cancel(raw_id, true).await;
            Ok(())
        }
        _ => Err("Pause is not supported for this job type.".to_string()),
    }
}

pub async fn cancel(
    pipeline: &PipelineService,
    direct_dl: &DirectDownloadService,
    universal: &UniversalService,
    social: &SocialService,
    id: &str,
) -> Result<(), String> {
    let (source, raw_id) =
        parse_activity_id(id).ok_or_else(|| format!("Invalid activity ID: {id}"))?;
    match source {
        SOURCE_MUSIC_VIDEO => {
            pipeline.cancel_job(raw_id).await;
            Ok(())
        }
        SOURCE_SOCIAL => {
            social.cancel_job(raw_id);
            Ok(())
        }
        SOURCE_DIRECT => {
            direct_dl.pause_or_cancel(raw_id, false).await;
            Ok(())
        }
        SOURCE_UNIVERSAL | SOURCE_CONVERSION => {
            universal.pause_or_cancel(raw_id, false).await;
            Ok(())
        }
        SOURCE_M3U8 => {
            if raw_id.starts_with("ujob_") {
                universal.pause_or_cancel(raw_id, false).await;
            } else {
                direct_dl.pause_or_cancel(raw_id, false).await;
            }
            Ok(())
        }
        _ => Err(format!("Unknown activity source: {source}")),
    }
}

pub async fn retry_or_resume(
    pipeline: &PipelineService,
    direct_dl: &DirectDownloadService,
    universal: &UniversalService,
    social: &SocialService,
    settings: AppSettings,
    id: &str,
) -> Result<(), String> {
    let (source, raw_id) =
        parse_activity_id(id).ok_or_else(|| format!("Invalid activity ID: {id}"))?;
    match source {
        SOURCE_MUSIC_VIDEO => pipeline.retry_job(raw_id, settings).await,
        SOURCE_SOCIAL => social.retry_job(raw_id).map(|_| ()),
        SOURCE_DIRECT => direct_dl.retry(raw_id, settings).await.map(|_| ()),
        SOURCE_UNIVERSAL | SOURCE_CONVERSION => universal.retry(raw_id, settings).await.map(|_| ()),
        SOURCE_M3U8 => {
            if raw_id.starts_with("ujob_") {
                universal.retry(raw_id, settings).await.map(|_| ())
            } else {
                direct_dl.retry(raw_id, settings).await.map(|_| ())
            }
        }
        _ => Err(format!("Unknown activity source: {source}")),
    }
}

pub async fn remove_bulk(
    pipeline: &PipelineService,
    direct_dl: &DirectDownloadService,
    universal: &UniversalService,
    social: &SocialService,
    ids: Vec<String>,
) -> Result<usize, String> {
    let mut mv = Vec::new();
    let mut soc = Vec::new();
    let mut uni = Vec::new();
    let mut dir = Vec::new();
    for id in ids {
        let Some((source, raw_id)) = parse_activity_id(&id) else {
            continue;
        };
        match source {
            SOURCE_MUSIC_VIDEO => mv.push(raw_id.to_string()),
            SOURCE_SOCIAL => soc.push(raw_id.to_string()),
            SOURCE_UNIVERSAL | SOURCE_CONVERSION => uni.push(raw_id.to_string()),
            SOURCE_DIRECT => dir.push(raw_id.to_string()),
            SOURCE_M3U8 => {
                if raw_id.starts_with("ujob_") {
                    uni.push(raw_id.to_string());
                } else {
                    dir.push(raw_id.to_string());
                }
            }
            _ => {}
        }
    }
    let mut total = 0usize;
    if !mv.is_empty() {
        total += pipeline.remove_jobs(mv).await?;
    }
    if !soc.is_empty() {
        total += social.remove_jobs(soc)?;
    }
    if !uni.is_empty() {
        total += universal.remove_bulk(uni).await?;
    }
    if !dir.is_empty() {
        total += direct_dl.remove_bulk(dir).await?;
    }
    Ok(total)
}

pub async fn clear_by_status(
    db: &Database,
    pipeline: &PipelineService,
    direct_dl: &DirectDownloadService,
    universal: &UniversalService,
    social: &SocialService,
    statuses: Vec<String>,
) -> Result<usize, String> {
    let wanted: std::collections::HashSet<&str> = statuses
        .iter()
        .map(String::as_str)
        .filter(|s| {
            !matches!(
                *s,
                "downloading" | "converting" | "resolving" | "verifying" | "running" | "ready"
            )
        })
        .collect();
    if wanted.is_empty() {
        return Ok(0);
    }
    let to_remove: Vec<String> = list_all(db, social, 5000)
        .into_iter()
        .filter(|item| wanted.contains(item.status.as_str()) && item.can_remove)
        .map(|item| item.id)
        .collect();
    remove_bulk(pipeline, direct_dl, universal, social, to_remove).await
}

pub async fn clear_history(
    pipeline: &PipelineService,
    direct_dl: &DirectDownloadService,
    universal: &UniversalService,
    social: &SocialService,
) -> Result<usize, String> {
    let mut total = 0usize;
    total += pipeline.clear_history().await.unwrap_or(0);
    total += direct_dl.clear_history().await.unwrap_or(0);
    total += universal.clear_history().await.unwrap_or(0);
    total += social.clear_history().unwrap_or(0);
    Ok(total)
}

/// Separate explicit action: delete the actual file on disk for an inactive job.
pub async fn delete_disk_file(
    db: &Database,
    pipeline: &PipelineService,
    social: &SocialService,
    id: &str,
) -> Result<bool, String> {
    let item = get_details(db, social, id).ok_or_else(|| "Activity record not found.".to_string())?;
    if matches!(
        item.status.as_str(),
        "downloading" | "converting" | "resolving" | "verifying"
    ) {
        return Err("Cancel this active job before deleting its file.".to_string());
    }
    if item.source == SOURCE_MUSIC_VIDEO {
        return pipeline.delete_downloaded_file(&item.source_job_id).await;
    }
    let Some(ref out_path) = item.output_path else {
        return Ok(false);
    };
    let p = Path::new(out_path);
    if p.is_file() {
        std::fs::remove_file(p).map_err(|e| format!("Failed to delete file: {e}"))?;
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DownloadMode, TrackMetadata};
    use crate::social::{SocialErrorKind, SocialPlatform};

    #[test]
    fn projects_all_subsystems_with_namespaced_ids() {
        let mut tj = TrackJob::new(
            "ses_1".into(),
            TrackMetadata {
                title: "Track One".into(),
                primary_artist: "Artist A".into(),
                media_mode: DownloadMode::Audio,
                ..Default::default()
            },
        );
        tj.job_id = "job_1".into();
        let a_mv = from_track_job(&tj);
        assert_eq!(a_mv.id, "music_video:job_1");
        assert_eq!(a_mv.media_category, "music");
        assert!(a_mv.can_pause);

        let dj = DirectDownloadJob {
            id: "dl_1".into(),
            url: "https://example.com/file.pdf".into(),
            final_url: "https://example.com/file.pdf".into(),
            kind: "direct".into(),
            filename: "report.pdf".into(),
            destination_dir: "C:\\Downloads".into(),
            output_path: Some("C:\\Downloads\\report.pdf".into()),
            temp_path: None,
            content_type: Some("application/pdf".into()),
            total_bytes: Some(1024),
            downloaded_bytes: 1024,
            accepts_ranges: true,
            variant_index: None,
            variant_label: None,
            is_live: false,
            progress_percent: 100.0,
            speed_text: String::new(),
            eta_text: String::new(),
            status: DirectDownloadStatus::Completed,
            error_message: None,
            retries_used: 0,
            created_at: "2026-12-30T10:00:00+00:00".into(),
            updated_at: "2026-12-30T10:01:00+00:00".into(),
        };
        let a_dir = from_direct_job(&dj);
        assert_eq!(a_dir.id, "direct:dl_1");
        assert_eq!(a_dir.media_category, "document");
        assert!(a_dir.can_open_file);
        assert!(!a_dir.can_pause);

        let uj = UniversalJob {
            id: "ujob_1".into(),
            kind: UniversalJobKind::LocalConvert,
            source: "C:\\a.docx".into(),
            final_url: None,
            filename: "a.docx".into(),
            destination_dir: "C:\\out".into(),
            relative_subpath: None,
            detected_format: Some("docx".into()),
            detected_category: Some("document".into()),
            detected_mime: None,
            target_format: Some("pdf".into()),
            convert_after_download: true,
            keep_original: true,
            delete_temp_on_success: true,
            conflict_policy: crate::models::ConflictPolicy::Rename,
            variant_index: None,
            variant_label: None,
            is_live: false,
            total_bytes: Some(2048),
            downloaded_bytes: 2048,
            accepts_ranges: false,
            download_progress: 100.0,
            conversion_progress: Some(50.0),
            speed_text: String::new(),
            eta_text: String::new(),
            status: UniversalJobStatus::Converting,
            tool_used: Some("libreoffice".into()),
            mode_note: None,
            temp_path: None,
            original_path: Some("C:\\a.docx".into()),
            output_path: None,
            warnings: Vec::new(),
            error_message: None,
            retries_used: 0,
            conversion_options_json: None,
            created_at: "2026-12-30T10:00:00+00:00".into(),
            updated_at: "2026-12-30T10:02:00+00:00".into(),
        };
        let a_conv = from_universal_job(&uj);
        assert_eq!(a_conv.id, "conversion:ujob_1");
        assert_eq!(a_conv.operation, "convert");
        assert_eq!(a_conv.status, "converting");
        assert!(!a_conv.can_pause);

        let sj = SocialDownloadJob {
            job_id: "sjob_1".into(),
            session_id: "sses_1".into(),
            batch_id: None,
            platform: SocialPlatform::Instagram,
            post_id: "ABC".into(),
            asset_id: "a1".into(),
            asset_index: 1,
            permalink: "https://www.instagram.com/reel/ABC/".into(),
            author_label: "creator".into(),
            caption_snippet: Some("My Reel".into()),
            published_at: None,
            media_type: "video".into(),
            original_format: "mp4".into(),
            target_format: "original".into(),
            variant_id: None,
            ytdlp_format_id: None,
            is_ytdlp_source: false,
            conversion_options_json: None,
            destination_dir: "C:\\Social".into(),
            folder_template: "{platform}".into(),
            filename_hint: "reel.mp4".into(),
            conflict_policy: crate::models::ConflictPolicy::Skip,
            save_metadata_sidecar: false,
            use_authenticated_session: false,
            status: SocialJobStatus::AwaitingAuthorization,
            error_kind: SocialErrorKind::LoginRequired,
            error_message: Some("Login required".into()),
            progress_percent: 0.0,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_text: String::new(),
            output_path: None,
            tool_used: None,
            mode_note: None,
            warnings: Vec::new(),
            retries_used: 0,
            refreshed_url_once: false,
            created_at: "2026-12-30T10:00:00+00:00".into(),
            updated_at: "2026-12-30T10:03:00+00:00".into(),
        };
        let a_soc = from_social_job(&sj);
        assert_eq!(a_soc.id, "social:sjob_1");
        assert_eq!(a_soc.status, "awaiting_authorization");
        assert!(a_soc.can_review);
        assert!(!a_soc.can_retry);
    }
}
