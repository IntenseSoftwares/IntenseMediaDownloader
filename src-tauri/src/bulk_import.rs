//! Local, sandboxed bulk URL extraction and Telegram export parser.
//!
//! Security posture:
//! - All archives, folders, HTML, JSON, and text inputs are treated as untrusted.
//! - Archives are NEVER extracted to disk; only relevant message export files are read in memory.
//! - Exported JavaScript, CSS, images, and attachments are ignored and never executed or rendered.
//! - Enforces strict path-traversal, entry-count, file-size, total-read, ratio, and link-count limits.
//! - All parsing runs strictly locally with zero external network calls or credential requirements.

use crate::models::{
    new_id, BulkExtractResult, BulkImportItem, BulkItemStatus, DownloadMode, ResourceType,
};
use crate::url_parser::parse_input;
use chrono::DateTime;
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{ElementRef, Html, Node, Selector};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use url::Url;
use walkdir::WalkDir;
use zip::ZipArchive;

/// Maximum accepted archive file size on disk (200 MiB).
pub const MAX_ARCHIVE_FILE_BYTES: u64 = 200 * 1024 * 1024;
/// Maximum number of entries scanned in a ZIP archive or folder.
pub const MAX_ZIP_ENTRIES: usize = 10_000;
/// Maximum uncompressed size read for any single HTML/JSON/text file (32 MiB).
pub const MAX_SINGLE_DOC_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum total bytes read across all export files in one import (128 MiB).
pub const MAX_TOTAL_EXTRACTED_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum compression ratio permitted on entries larger than 1 MiB (zip-bomb defense).
pub const MAX_COMPRESSION_RATIO: u64 = 200;
/// Maximum pasted text payload size (16 MiB).
pub const MAX_INPUT_TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of extracted links kept per import.
pub const MAX_EXTRACTED_LINKS: usize = 5_000;
/// Maximum directory depth scanned when selecting an export folder directly.
const MAX_FOLDER_DEPTH: usize = 6;

const IGNORED_ARCHIVE_DIRS: &[&str] = &[
    "css",
    "js",
    "images",
    "photos",
    "video_files",
    "voice_messages",
    "round_video_messages",
    "stickers",
    "files",
    "thumbs",
    "__macosx",
    ".git",
    "node_modules",
];

static TELEGRAM_MESSAGES_HTML_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^messages(\d*)\.html?$").unwrap());

static URL_SCAN_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)(?:https?://[^\s<>"'`]+|spotify:(?:track|album|playlist|artist|episode|show):[A-Za-z0-9]{22}|(?:^|[\s(\[{,;:'"])(?:(?:www\.|m\.|music\.)?youtube\.com|youtu\.be|open\.spotify\.com|play\.spotify\.com|spotify\.link|(?:www\.)?instagram\.com|(?:www\.)?threads\.(?:net|com)|(?:www\.|m\.)?facebook\.com|fb\.watch)/[^\s<>"'`]+)"#,
    )
    .unwrap()
});

static NEXT_URL_PREFIX_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)[,;](?:https?://|spotify:|(?:www\.|m\.|music\.)?youtube\.com/|youtu\.be/|open\.spotify\.com/|play\.spotify\.com/|spotify\.link/|(?:www\.)?instagram\.com/|(?:www\.)?threads\.(?:net|com)/|(?:www\.|m\.)?facebook\.com/|fb\.watch/)",
    )
    .unwrap()
});

static MARKDOWN_ESCAPED_CHAR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\\([_\-=&?./~()])").unwrap());

static BARE_HOST_PREFIX_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:(?:www\.|m\.|music\.)?youtube\.com|youtu\.be|open\.spotify\.com|play\.spotify\.com|spotify\.link|(?:www\.)?instagram\.com|(?:www\.)?threads\.(?:net|com)|(?:www\.|m\.)?facebook\.com|fb\.watch)/")
        .unwrap()
});

static SEL_MESSAGE: Lazy<Selector> = Lazy::new(|| Selector::parse(".message").unwrap());
static SEL_HEADER_TITLE: Lazy<Selector> =
    Lazy::new(|| Selector::parse(".page_header .text, .page_header .content").unwrap());
static SEL_DATE: Lazy<Selector> =
    Lazy::new(|| Selector::parse(".date[title], time[datetime]").unwrap());
static SEL_TEXT: Lazy<Selector> = Lazy::new(|| {
    Selector::parse(".text, .caption, .media_wrap .title, .media_wrap .description").unwrap()
});
static SEL_BODY: Lazy<Selector> = Lazy::new(|| Selector::parse("body").unwrap());

/// Existing DB records queried for duplicate detection (never modifies DB).
#[derive(Debug, Clone, Default)]
pub struct ExistingHistoryIndex {
    /// Canonical dedup keys of currently active/pending/ready/paused/awaiting-review jobs.
    pub active_keys: HashSet<String>,
    /// Canonical dedup keys of previously completed jobs (mode-aware for YouTube).
    pub completed_keys: HashSet<String>,
    /// Canonical dedup keys recorded in prior bulk import batches.
    pub imported_keys: HashSet<String>,
}

#[derive(Debug, Clone)]
struct RawCandidate {
    url: String,
    message_date: Option<String>,
}

#[derive(Debug, Default)]
struct RawExtraction {
    source_type: String,
    source_label: String,
    chat_title: Option<String>,
    messages_scanned: usize,
    messages_skipped: usize,
    candidates: Vec<RawCandidate>,
    warnings: Vec<String>,
}

/// Extract and classify URLs from a local file path (ZIP, HTML, JSON, TXT, MD, CSV) or folder.
pub fn extract_from_path(
    path: &Path,
    mode: DownloadMode,
    history: &ExistingHistoryIndex,
) -> Result<BulkExtractResult, String> {
    if !path.exists() {
        return Err(format!("Selected path does not exist: {}", path.display()));
    }
    let raw = if path.is_dir() {
        extract_raw_from_folder(path)?
    } else {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        match ext.as_str() {
            "zip" => extract_raw_from_zip(path)?,
            "html" | "htm" => extract_raw_from_html_file(path)?,
            "json" => extract_raw_from_json_file(path)?,
            "txt" | "md" | "csv" | "log" | "m3u" | "m3u8" => extract_raw_from_text_file(path)?,
            _ => {
                return Err(format!(
                    "Unsupported file type '.{ext}'. Choose a Telegram export ZIP, HTML, JSON, TXT, MD, CSV file, or an extracted export folder."
                ));
            }
        }
    };
    Ok(finalize_extraction(raw, mode, history))
}

/// Extract and classify URLs from pasted text, paragraphs, Markdown, or URL lists.
pub fn extract_from_text(
    text: &str,
    mode: DownloadMode,
    source_label: &str,
    history: &ExistingHistoryIndex,
) -> Result<BulkExtractResult, String> {
    let mut warnings = Vec::new();
    let slice = if text.len() > MAX_INPUT_TEXT_BYTES {
        warnings.push(format!(
            "Pasted text exceeded {} MB and was truncated to keep parsing responsive.",
            MAX_INPUT_TEXT_BYTES / (1024 * 1024)
        ));
        let mut end = MAX_INPUT_TEXT_BYTES;
        while !text.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        &text[..end]
    } else {
        text
    };

    let urls = extract_urls_from_text(slice);
    let non_empty_lines = slice.lines().filter(|l| !l.trim().is_empty()).count();
    let candidates = urls
        .into_iter()
        .take(MAX_EXTRACTED_LINKS)
        .map(|u| RawCandidate {
            url: u,
            message_date: None,
        })
        .collect();

    let raw = RawExtraction {
        source_type: "pasted_text".to_string(),
        source_label: source_label.to_string(),
        chat_title: None,
        messages_scanned: non_empty_lines,
        messages_skipped: 0,
        candidates,
        warnings,
    };
    Ok(finalize_extraction(raw, mode, history))
}

fn extract_raw_from_html_file(path: &Path) -> Result<RawExtraction, String> {
    let bytes = read_file_bounded(path, MAX_SINGLE_DOC_BYTES)?;
    let html = String::from_utf8_lossy(&bytes);
    let mut raw = parse_html_document(&html, MAX_EXTRACTED_LINKS);
    raw.source_type = "telegram_html".to_string();
    raw.source_label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("messages.html")
        .to_string();
    Ok(raw)
}

fn extract_raw_from_json_file(path: &Path) -> Result<RawExtraction, String> {
    let bytes = read_file_bounded(path, MAX_SINGLE_DOC_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut raw = parse_json_document(&text, MAX_EXTRACTED_LINKS)?;
    raw.source_type = "telegram_json".to_string();
    raw.source_label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("result.json")
        .to_string();
    Ok(raw)
}

fn extract_raw_from_text_file(path: &Path) -> Result<RawExtraction, String> {
    let bytes = read_file_bounded(path, MAX_SINGLE_DOC_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let urls = extract_urls_from_text(&text);
    Ok(RawExtraction {
        source_type: "text_file".to_string(),
        source_label: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("links.txt")
            .to_string(),
        chat_title: None,
        messages_scanned: text.lines().filter(|l| !l.trim().is_empty()).count(),
        messages_skipped: 0,
        candidates: urls
            .into_iter()
            .take(MAX_EXTRACTED_LINKS)
            .map(|u| RawCandidate {
                url: u,
                message_date: None,
            })
            .collect(),
        warnings: Vec::new(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ExportFileKind {
    TelegramMessagesHtml(u32),
    TelegramResultJson,
    OtherJson,
    OtherHtml,
    PlainText,
}

fn classify_export_filename(rel_path: &str) -> Option<ExportFileKind> {
    let normalized = rel_path.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    // Skip asset / script / style / media directories inside Telegram exports.
    for dir in &parts[..parts.len() - 1] {
        if IGNORED_ARCHIVE_DIRS.contains(&dir.to_lowercase().as_str()) {
            return None;
        }
    }
    let file_name = parts.last()?;
    let lower = file_name.to_lowercase();

    if let Some(cap) = TELEGRAM_MESSAGES_HTML_RE.captures(&lower) {
        let num_str = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let order = if num_str.is_empty() {
            1
        } else {
            num_str.parse::<u32>().unwrap_or(u32::MAX)
        };
        return Some(ExportFileKind::TelegramMessagesHtml(order));
    }
    if lower == "result.json" {
        return Some(ExportFileKind::TelegramResultJson);
    }
    if lower.ends_with(".json") {
        return Some(ExportFileKind::OtherJson);
    }
    if lower.ends_with(".html") || lower.ends_with(".htm") {
        return Some(ExportFileKind::OtherHtml);
    }
    if lower.ends_with(".txt") || lower.ends_with(".md") || lower.ends_with(".csv") {
        return Some(ExportFileKind::PlainText);
    }
    None
}

fn is_safe_archive_entry_name(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') {
        return false;
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    // Reject Windows drive prefixes like "C:\..." or "C:foo"
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return false;
    }
    let normalized = name.replace('\\', "/");
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
            Component::Normal(_) | Component::CurDir => {}
        }
    }
    true
}

fn select_prioritized_entries<T>(
    mut entries: Vec<(String, ExportFileKind, T)>,
) -> Vec<(String, ExportFileKind, T)> {
    // 1. Prefer Telegram messages*.html (sorted numerically: messages.html, messages2.html, ...)
    let has_tg_html = entries
        .iter()
        .any(|(_, k, _)| matches!(k, ExportFileKind::TelegramMessagesHtml(_)));
    if has_tg_html {
        entries.retain(|(_, k, _)| matches!(k, ExportFileKind::TelegramMessagesHtml(_)));
        entries.sort_by(|a, b| match (&a.1, &b.1) {
            (
                ExportFileKind::TelegramMessagesHtml(na),
                ExportFileKind::TelegramMessagesHtml(nb),
            ) => na.cmp(nb).then_with(|| a.0.cmp(&b.0)),
            _ => a.0.cmp(&b.0),
        });
        return entries;
    }

    // 2. Otherwise prefer Telegram result.json
    let has_result_json = entries
        .iter()
        .any(|(_, k, _)| matches!(k, ExportFileKind::TelegramResultJson));
    if has_result_json {
        entries.retain(|(_, k, _)| matches!(k, ExportFileKind::TelegramResultJson));
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        return entries;
    }

    // 3. Otherwise other .json files
    let has_other_json = entries
        .iter()
        .any(|(_, k, _)| matches!(k, ExportFileKind::OtherJson));
    if has_other_json {
        entries.retain(|(_, k, _)| matches!(k, ExportFileKind::OtherJson));
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        return entries;
    }

    // 4. Otherwise other .html files
    let has_other_html = entries
        .iter()
        .any(|(_, k, _)| matches!(k, ExportFileKind::OtherHtml));
    if has_other_html {
        entries.retain(|(_, k, _)| matches!(k, ExportFileKind::OtherHtml));
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        return entries;
    }

    // 5. Fallback: plain text / markdown / csv
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn read_file_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Cannot read file metadata for {}: {e}", path.display()))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeds the {} MB safety limit.",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
            max_bytes / (1024 * 1024)
        ));
    }
    let file = File::open(path).map_err(|e| format!("Failed opening {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    let read_len = file
        .take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    if (read_len as u64) > max_bytes {
        return Err(format!(
            "File '{}' exceeded the {} MB safety limit while reading.",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(buf)
}

fn read_zip_entry_bounded<R: Read>(
    reader: R,
    entry_name: &str,
    compressed_size: u64,
    total_read: &mut u64,
) -> Result<Vec<u8>, String> {
    let remaining_total = MAX_TOTAL_EXTRACTED_BYTES.saturating_sub(*total_read);
    if remaining_total == 0 {
        return Err(format!(
            "Archive exceeded total extracted safety limit ({} MB).",
            MAX_TOTAL_EXTRACTED_BYTES / (1024 * 1024)
        ));
    }
    let limit = MAX_SINGLE_DOC_BYTES.min(remaining_total);
    let mut buf = Vec::new();
    let mut limited = reader.take(limit + 1);
    let n = limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading archive entry '{entry_name}': {e}"))?
        as u64;
    if n > limit {
        return Err(format!(
            "Archive entry '{entry_name}' exceeded the safety size limit ({} MB).",
            MAX_SINGLE_DOC_BYTES / (1024 * 1024)
        ));
    }
    // Zip-bomb compression ratio guard for entries > 1 MiB uncompressed.
    if n > 1_048_576 && compressed_size > 0 && (n / compressed_size) > MAX_COMPRESSION_RATIO {
        return Err(format!(
            "Archive entry '{entry_name}' rejected due to suspicious compression ratio (possible zip bomb)."
        ));
    }
    *total_read = total_read.saturating_add(n);
    Ok(buf)
}

fn extract_raw_from_zip(zip_path: &Path) -> Result<RawExtraction, String> {
    let meta =
        std::fs::metadata(zip_path).map_err(|e| format!("Cannot read archive metadata: {e}"))?;
    if meta.len() == 0 {
        return Err("Selected ZIP archive is empty.".to_string());
    }
    if meta.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(format!(
            "ZIP archive exceeds the {} MB safety limit.",
            MAX_ARCHIVE_FILE_BYTES / (1024 * 1024)
        ));
    }

    let file = File::open(zip_path).map_err(|e| format!("Failed opening ZIP archive: {e}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Invalid or corrupted ZIP archive: {e}"))?;

    let entry_count = archive.len();
    if entry_count > MAX_ZIP_ENTRIES {
        return Err(format!(
            "ZIP archive contains too many entries ({entry_count} > {MAX_ZIP_ENTRIES} safety limit)."
        ));
    }

    let mut warnings = Vec::new();
    let mut traversal_skipped = 0usize;
    let mut discovered: Vec<(String, ExportFileKind, usize)> = Vec::new();

    for idx in 0..entry_count {
        let entry = match archive.by_index_raw(idx) {
            Ok(e) => e,
            Err(_) => {
                warnings.push(format!("Skipped unreadable archive entry #{idx}."));
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().to_string();
        if !is_safe_archive_entry_name(&raw_name) || entry.enclosed_name().is_none() {
            traversal_skipped += 1;
            continue;
        }
        // Skip symlinks stored inside ZIP archives (Unix mode S_IFLNK = 0o120000).
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                traversal_skipped += 1;
                continue;
            }
        }
        if let Some(kind) = classify_export_filename(&raw_name) {
            discovered.push((raw_name, kind, idx));
        }
    }

    if traversal_skipped > 0 {
        warnings.push(format!(
            "Skipped {traversal_skipped} unsafe archive entry(ies) (path traversal or symlink)."
        ));
    }

    let label = zip_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export.zip")
        .to_string();

    if discovered.is_empty() {
        warnings.push(
            "No supported export files (messages.html, result.json, HTML, JSON, or text) were found in the archive."
                .to_string(),
        );
        return Ok(RawExtraction {
            source_type: "telegram_zip".to_string(),
            source_label: label,
            warnings,
            ..Default::default()
        });
    }

    let selected = select_prioritized_entries(discovered);
    let mut total_read = 0u64;
    let mut combined = RawExtraction {
        source_type: "telegram_zip".to_string(),
        source_label: label,
        warnings,
        ..Default::default()
    };

    for (entry_name, kind, idx) in selected {
        if combined.candidates.len() >= MAX_EXTRACTED_LINKS {
            combined.warnings.push(format!(
                "Reached the {MAX_EXTRACTED_LINKS} link limit; remaining archive entries were skipped."
            ));
            break;
        }
        let mut entry = match archive.by_index(idx) {
            Ok(e) => e,
            Err(e) => {
                combined.warnings.push(format!(
                    "Skipped encrypted or unreadable entry '{entry_name}': {e}"
                ));
                continue;
            }
        };
        let compressed_size = entry.compressed_size();
        let bytes =
            read_zip_entry_bounded(&mut entry, &entry_name, compressed_size, &mut total_read)?;
        let content = String::from_utf8_lossy(&bytes);
        let remaining_links = MAX_EXTRACTED_LINKS.saturating_sub(combined.candidates.len());

        match kind {
            ExportFileKind::TelegramMessagesHtml(_) | ExportFileKind::OtherHtml => {
                let part = parse_html_document(&content, remaining_links);
                merge_raw_extraction(&mut combined, part);
            }
            ExportFileKind::TelegramResultJson | ExportFileKind::OtherJson => {
                match parse_json_document(&content, remaining_links) {
                    Ok(part) => merge_raw_extraction(&mut combined, part),
                    Err(err) => combined
                        .warnings
                        .push(format!("Skipped invalid JSON '{entry_name}': {err}")),
                }
            }
            ExportFileKind::PlainText => {
                let urls = extract_urls_from_text(&content);
                combined.messages_scanned +=
                    content.lines().filter(|l| !l.trim().is_empty()).count();
                for u in urls.into_iter().take(remaining_links) {
                    combined.candidates.push(RawCandidate {
                        url: u,
                        message_date: None,
                    });
                }
            }
        }
    }

    Ok(combined)
}

fn extract_raw_from_folder(folder_path: &Path) -> Result<RawExtraction, String> {
    let mut warnings = Vec::new();
    let mut visited = 0usize;
    let mut discovered: Vec<(String, ExportFileKind, PathBuf)> = Vec::new();

    for entry_res in WalkDir::new(folder_path)
        .follow_links(false)
        .max_depth(MAX_FOLDER_DEPTH)
    {
        visited += 1;
        if visited > MAX_ZIP_ENTRIES {
            warnings.push(format!(
                "Stopped folder scan after {MAX_ZIP_ENTRIES} entries (safety limit)."
            ));
            break;
        }
        let Ok(entry) = entry_res else {
            continue;
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(folder_path) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if let Some(kind) = classify_export_filename(&rel_str) {
            discovered.push((rel_str, kind, entry.path().to_path_buf()));
        }
    }

    let label = folder_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Export Folder")
        .to_string();

    if discovered.is_empty() {
        warnings.push(
            "No supported export files (messages.html, result.json, HTML, JSON, or text) were found in the selected folder."
                .to_string(),
        );
        return Ok(RawExtraction {
            source_type: "telegram_folder".to_string(),
            source_label: label,
            warnings,
            ..Default::default()
        });
    }

    let selected = select_prioritized_entries(discovered);
    let mut total_read = 0u64;
    let mut combined = RawExtraction {
        source_type: "telegram_folder".to_string(),
        source_label: label,
        warnings,
        ..Default::default()
    };

    for (rel_str, kind, full_path) in selected {
        if combined.candidates.len() >= MAX_EXTRACTED_LINKS {
            combined.warnings.push(format!(
                "Reached the {MAX_EXTRACTED_LINKS} link limit; remaining files were skipped."
            ));
            break;
        }
        let remaining_total = MAX_TOTAL_EXTRACTED_BYTES.saturating_sub(total_read);
        if remaining_total == 0 {
            combined.warnings.push(format!(
                "Reached the {} MB total folder read safety limit.",
                MAX_TOTAL_EXTRACTED_BYTES / (1024 * 1024)
            ));
            break;
        }
        let limit = MAX_SINGLE_DOC_BYTES.min(remaining_total);
        let bytes = match read_file_bounded(&full_path, limit) {
            Ok(b) => b,
            Err(e) => {
                combined.warnings.push(format!("Skipped '{rel_str}': {e}"));
                continue;
            }
        };
        total_read = total_read.saturating_add(bytes.len() as u64);
        let content = String::from_utf8_lossy(&bytes);
        let remaining_links = MAX_EXTRACTED_LINKS.saturating_sub(combined.candidates.len());

        match kind {
            ExportFileKind::TelegramMessagesHtml(_) | ExportFileKind::OtherHtml => {
                let part = parse_html_document(&content, remaining_links);
                merge_raw_extraction(&mut combined, part);
            }
            ExportFileKind::TelegramResultJson | ExportFileKind::OtherJson => {
                match parse_json_document(&content, remaining_links) {
                    Ok(part) => merge_raw_extraction(&mut combined, part),
                    Err(err) => combined
                        .warnings
                        .push(format!("Skipped invalid JSON '{rel_str}': {err}")),
                }
            }
            ExportFileKind::PlainText => {
                let urls = extract_urls_from_text(&content);
                combined.messages_scanned +=
                    content.lines().filter(|l| !l.trim().is_empty()).count();
                for u in urls.into_iter().take(remaining_links) {
                    combined.candidates.push(RawCandidate {
                        url: u,
                        message_date: None,
                    });
                }
            }
        }
    }

    Ok(combined)
}

fn merge_raw_extraction(dst: &mut RawExtraction, src: RawExtraction) {
    if dst.chat_title.is_none() {
        dst.chat_title = src.chat_title;
    }
    dst.messages_scanned += src.messages_scanned;
    dst.messages_skipped += src.messages_skipped;
    dst.candidates.extend(src.candidates);
    dst.warnings.extend(src.warnings);
}

/// Parse an HTML document using html5ever (`scraper::Html`). Never executes scripts or styles.
fn parse_html_document(html: &str, max_links: usize) -> RawExtraction {
    let document = Html::parse_document(html);
    let mut out = RawExtraction::default();

    let messages: Vec<ElementRef<'_>> = document.select(&SEL_MESSAGE).collect();
    if !messages.is_empty() {
        // Telegram Desktop HTML export structure.
        if let Some(hdr) = document.select(&SEL_HEADER_TITLE).next() {
            let title = hdr
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !title.is_empty() {
                out.chat_title = Some(title);
            }
        }

        for msg in messages {
            if out.candidates.len() >= max_links {
                break;
            }
            let classes: Vec<&str> = msg.value().classes().collect();
            // Skip service messages (date dividers, channel creation events, pin notices).
            if classes.iter().any(|c| c.eq_ignore_ascii_case("service")) {
                out.messages_skipped += 1;
                continue;
            }
            out.messages_scanned += 1;

            let message_date = msg.select(&SEL_DATE).next().and_then(|d| {
                d.value()
                    .attr("title")
                    .or_else(|| d.value().attr("datetime"))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            });

            let mut msg_urls: Vec<String> = Vec::new();
            let mut msg_seen: HashSet<String> = HashSet::new();

            let text_els: Vec<ElementRef<'_>> = msg.select(&SEL_TEXT).collect();
            if text_els.is_empty() {
                // Media-only message with no text/caption/link preview.
                out.messages_skipped += 1;
                continue;
            }
            for el in text_els {
                collect_urls_from_element(el, &mut msg_urls, &mut msg_seen);
            }
            if msg_urls.is_empty() {
                // E.g. empty message, ".", or non-link text.
                continue;
            }
            for u in msg_urls {
                if out.candidates.len() >= max_links {
                    break;
                }
                out.candidates.push(RawCandidate {
                    url: u,
                    message_date: message_date.clone(),
                });
            }
        }
    } else {
        // Generic HTML fallback: scan <body> (or document root), skipping scripts/styles/head.
        out.messages_scanned = 1;
        let mut urls = Vec::new();
        let mut seen = HashSet::new();
        if let Some(body) = document.select(&SEL_BODY).next() {
            collect_urls_from_element(body, &mut urls, &mut seen);
        } else {
            collect_urls_from_element(document.root_element(), &mut urls, &mut seen);
        }
        for u in urls.into_iter().take(max_links) {
            out.candidates.push(RawCandidate {
                url: u,
                message_date: None,
            });
        }
    }

    out
}

fn collect_urls_from_element(
    el: ElementRef<'_>,
    out_urls: &mut Vec<String>,
    seen_in_msg: &mut HashSet<String>,
) {
    fn push_unique(raw: &str, out_urls: &mut Vec<String>, seen_in_msg: &mut HashSet<String>) {
        if let Some(cleaned) = clean_and_validate_extracted_url(raw, false) {
            if seen_in_msg.insert(cleaned.clone()) {
                out_urls.push(cleaned);
            }
        }
    }

    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                for u in extract_urls_from_text(&t.text) {
                    push_unique(&u, out_urls, seen_in_msg);
                }
            }
            Node::Element(elem) => {
                let tag = elem.name().to_lowercase();
                if matches!(
                    tag.as_str(),
                    "script" | "style" | "head" | "noscript" | "template"
                ) {
                    continue;
                }
                if tag == "a" {
                    if let Some(href) = elem.attr("href") {
                        let trimmed = href.trim();
                        if !trimmed.is_empty() {
                            push_unique(trimmed, out_urls, seen_in_msg);
                        }
                    }
                    if let Some(child_ref) = ElementRef::wrap(child) {
                        let visible = child_ref.text().collect::<Vec<_>>().join("");
                        for u in extract_urls_from_text(&visible) {
                            push_unique(&u, out_urls, seen_in_msg);
                        }
                    }
                    continue;
                }
                if let Some(child_ref) = ElementRef::wrap(child) {
                    collect_urls_from_element(child_ref, out_urls, seen_in_msg);
                }
            }
            _ => {}
        }
    }
}

/// Parse Telegram Desktop JSON exports (single-chat `result.json`, multi-chat `chats.list`,
/// bare message arrays, or arrays of URL strings).
fn parse_json_document(json_text: &str, max_links: usize) -> Result<RawExtraction, String> {
    let root: Value =
        serde_json::from_str(json_text).map_err(|e| format!("Invalid JSON format: {e}"))?;

    let mut out = RawExtraction::default();

    // Collect (chat_title, messages_slice) pairs across common Telegram JSON schemas.
    let mut message_lists: Vec<(Option<String>, &Vec<Value>)> = Vec::new();
    if let Some(msgs) = root.get("messages").and_then(|v| v.as_array()) {
        let title = root
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        message_lists.push((title, msgs));
    } else if let Some(chats) = root
        .get("chats")
        .and_then(|c| c.get("list"))
        .and_then(|l| l.as_array())
    {
        for chat in chats {
            if let Some(msgs) = chat.get("messages").and_then(|v| v.as_array()) {
                let title = chat
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                message_lists.push((title, msgs));
            }
        }
    } else if let Some(arr) = root.as_array() {
        message_lists.push((None, arr));
    } else {
        return Err(
            "Unrecognized JSON export structure. Expected a Telegram 'messages' array or 'chats.list'."
                .to_string(),
        );
    }

    for (title, msgs) in message_lists {
        if out.chat_title.is_none() {
            out.chat_title = title;
        }
        for item in msgs {
            if out.candidates.len() >= max_links {
                break;
            }
            if let Some(s) = item.as_str() {
                out.messages_scanned += 1;
                for u in extract_urls_from_text(s) {
                    if out.candidates.len() >= max_links {
                        break;
                    }
                    out.candidates.push(RawCandidate {
                        url: u,
                        message_date: None,
                    });
                }
                continue;
            }
            let Some(obj) = item.as_object() else {
                out.messages_skipped += 1;
                continue;
            };
            if let Some(msg_type) = obj.get("type").and_then(|v| v.as_str()) {
                if msg_type.eq_ignore_ascii_case("service") {
                    out.messages_skipped += 1;
                    continue;
                }
            }
            out.messages_scanned += 1;
            let msg_date = extract_json_message_date(obj);

            let mut msg_urls: Vec<String> = Vec::new();
            let mut msg_seen: HashSet<String> = HashSet::new();

            if let Some(text_val) = obj.get("text") {
                collect_urls_from_json_text_field(text_val, &mut msg_urls, &mut msg_seen);
            }
            if let Some(entities) = obj.get("text_entities").and_then(|v| v.as_array()) {
                collect_urls_from_json_entities(entities, &mut msg_urls, &mut msg_seen);
            }
            if let Some(caption_val) = obj.get("caption") {
                collect_urls_from_json_text_field(caption_val, &mut msg_urls, &mut msg_seen);
            }
            if let Some(cap_entities) = obj.get("caption_entities").and_then(|v| v.as_array()) {
                collect_urls_from_json_entities(cap_entities, &mut msg_urls, &mut msg_seen);
            }

            if msg_urls.is_empty() {
                out.messages_skipped += 1;
                continue;
            }
            for u in msg_urls {
                if out.candidates.len() >= max_links {
                    break;
                }
                out.candidates.push(RawCandidate {
                    url: u,
                    message_date: msg_date.clone(),
                });
            }
        }
    }

    Ok(out)
}

fn extract_json_message_date(obj: &serde_json::Map<String, Value>) -> Option<String> {
    if let Some(d) = obj.get("date").and_then(|v| v.as_str()) {
        let trimmed = d.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.replace('T', " "));
        }
    }
    let unix = obj.get("date_unixtime").and_then(|v| match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    })?;
    DateTime::from_timestamp(unix, 0).map(|dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
}

fn collect_urls_from_json_text_field(
    val: &Value,
    out_urls: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    match val {
        Value::String(s) => {
            for u in extract_urls_from_text(s) {
                if seen.insert(u.clone()) {
                    out_urls.push(u);
                }
            }
        }
        Value::Array(parts) => {
            // Reconstruct concatenated text for split plain/formatted URLs while also checking entities directly.
            let mut combined_text = String::new();
            for part in parts {
                match part {
                    Value::String(s) => combined_text.push_str(s),
                    Value::Object(map) => {
                        if let Some(href) = map.get("href").and_then(|v| v.as_str()) {
                            if let Some(c) = clean_and_validate_extracted_url(href, false) {
                                if seen.insert(c.clone()) {
                                    out_urls.push(c);
                                }
                            }
                        }
                        if let Some(t) = map.get("text").and_then(|v| v.as_str()) {
                            combined_text.push_str(t);
                            // If this is a structured link entity, check it directly first to preserve order.
                            let ent_type = map.get("type").and_then(|v| v.as_str()).unwrap_or("");
                            if matches!(ent_type, "link" | "text_link" | "code" | "pre") {
                                for u in extract_urls_from_text(t) {
                                    if seen.insert(u.clone()) {
                                        out_urls.push(u);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            for u in extract_urls_from_text(&combined_text) {
                if seen.insert(u.clone()) {
                    out_urls.push(u);
                }
            }
        }
        _ => {}
    }
}

fn collect_urls_from_json_entities(
    entities: &[Value],
    out_urls: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    for ent in entities {
        let Some(map) = ent.as_object() else {
            continue;
        };
        if let Some(href) = map.get("href").and_then(|v| v.as_str()) {
            if let Some(c) = clean_and_validate_extracted_url(href, false) {
                if seen.insert(c.clone()) {
                    out_urls.push(c);
                }
            }
        }
        if let Some(t) = map.get("text").and_then(|v| v.as_str()) {
            for u in extract_urls_from_text(t) {
                if seen.insert(u.clone()) {
                    out_urls.push(u);
                }
            }
        }
    }
}

/// Extract ordered URLs and Spotify URIs from arbitrary prose, Markdown, or delimited lists.
pub fn extract_urls_from_text(text: &str) -> Vec<String> {
    let mut found_with_pos: Vec<(usize, String)> = Vec::new();
    let mut md_spans: Vec<(usize, usize)> = Vec::new();

    // 1. Parse Markdown links `[label](destination)` including `<url>` and balanced parens in URLs.
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            // Find matching ']'
            let Some(close_bracket) = find_matching_delim(text, i, '[', ']') else {
                i += 1;
                continue;
            };
            if close_bracket + 1 < bytes.len() && bytes[close_bracket + 1] == b'(' {
                let dest_start = close_bracket + 2;
                if let Some((dest_raw, close_paren)) = parse_markdown_destination(text, dest_start)
                {
                    let label = &text[i + 1..close_bracket];
                    let trimmed_dest = dest_raw.trim();
                    let dest_clean = clean_and_validate_extracted_url(trimmed_dest, false);
                    let mut pushed_dest = false;
                    if let Some(ref d) = dest_clean {
                        found_with_pos.push((i, d.clone()));
                        pushed_dest = true;
                    }
                    // Also check label for any distinct embedded URL.
                    let label_urls = scan_plain_urls(label);
                    for lu in label_urls {
                        if !pushed_dest || dest_clean.as_deref() != Some(lu.as_str()) {
                            found_with_pos.push((i + 1, lu));
                        }
                    }
                    md_spans.push((i, close_paren + 1));
                    i = close_paren + 1;
                    continue;
                }
            }
        }
        i += 1;
    }

    // 2. Scan all regions outside matched Markdown links so order is preserved without duplicating destinations.
    let mut cursor = 0usize;
    let mut spans_to_scan: Vec<(usize, usize)> = Vec::new();
    for (start, end) in md_spans {
        if start > cursor {
            spans_to_scan.push((cursor, start));
        }
        cursor = cursor.max(end);
    }
    if cursor < text.len() {
        spans_to_scan.push((cursor, text.len()));
    }

    for (span_start, span_end) in spans_to_scan {
        let slice = &text[span_start..span_end];
        for m in URL_SCAN_RE.find_iter(slice) {
            let abs_start = span_start + m.start();
            let raw_match = m.as_str();
            let leading_char = raw_match.chars().next();
            let stripped_lead = if let Some(ch) = leading_char {
                if matches!(
                    ch,
                    ' ' | '\t' | '\r' | '\n' | '(' | '[' | '{' | ',' | ';' | ':' | '\'' | '"'
                ) {
                    &raw_match[ch.len_utf8()..]
                } else {
                    raw_match
                }
            } else {
                raw_match
            };
            // Check if the character immediately before the match was a Markdown emphasis wrapper ('_' or '*').
            let wrapped_underscore =
                abs_start > 0 && text.as_bytes().get(abs_start.saturating_sub(1)) == Some(&b'_');

            let parts = split_concatenated_urls(stripped_lead);
            for (offset, part) in parts.into_iter().enumerate() {
                if let Some(cleaned) =
                    clean_and_validate_extracted_url(part, wrapped_underscore && offset == 0)
                {
                    found_with_pos.push((abs_start + offset, cleaned));
                }
            }
        }
    }

    found_with_pos.sort_by_key(|(pos, _)| *pos);
    found_with_pos.into_iter().map(|(_, u)| u).collect()
}

fn scan_plain_urls(slice: &str) -> Vec<String> {
    let mut out = Vec::new();
    for m in URL_SCAN_RE.find_iter(slice) {
        let raw_match = m.as_str();
        let stripped_lead = match raw_match.chars().next() {
            Some(ch)
                if matches!(
                    ch,
                    ' ' | '\t' | '\r' | '\n' | '(' | '[' | '{' | ',' | ';' | ':' | '\'' | '"'
                ) =>
            {
                &raw_match[ch.len_utf8()..]
            }
            _ => raw_match,
        };
        let wrapped_underscore =
            m.start() > 0 && slice.as_bytes().get(m.start() - 1) == Some(&b'_');
        for (offset, part) in split_concatenated_urls(stripped_lead)
            .into_iter()
            .enumerate()
        {
            if let Some(cleaned) =
                clean_and_validate_extracted_url(part, wrapped_underscore && offset == 0)
            {
                out.push(cleaned);
            }
        }
    }
    out
}

fn find_matching_delim(s: &str, start_idx: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut escaped = false;
    for (rel_idx, ch) in s[start_idx..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(start_idx + rel_idx);
            }
        } else if ch == '\n' && rel_idx > 2000 {
            return None;
        }
    }
    None
}

fn parse_markdown_destination(s: &str, start_idx: usize) -> Option<(String, usize)> {
    let rest = &s[start_idx..];
    if let Some(after_lt) = rest.strip_prefix('<') {
        let end_gt = after_lt.find('>')?;
        let dest = after_lt[..end_gt].trim().to_string();
        let after_gt = &after_lt[end_gt + 1..];
        let close_rel = after_gt.find(')')?;
        if !after_gt[..close_rel].trim().is_empty()
            && !after_gt[..close_rel].trim().starts_with('"')
            && !after_gt[..close_rel].trim().starts_with('\'')
        {
            return None;
        }
        return Some((dest, start_idx + 1 + end_gt + 1 + close_rel));
    }

    let mut depth = 1usize;
    let mut escaped = false;
    for (rel_idx, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                let inside = rest[..rel_idx].trim();
                // Support optional Markdown title: `(https://example.com "Title")`
                let dest = inside.split_whitespace().next().unwrap_or("");
                return Some((dest.to_string(), start_idx + rel_idx));
            }
        } else if ch == '\n' || ch == '\r' {
            return None;
        }
    }
    None
}

fn split_concatenated_urls(token: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    while start < token.len() {
        let slice = &token[start..];
        if let Some(m) = NEXT_URL_PREFIX_RE.find(slice) {
            if m.start() > 0 {
                parts.push(&slice[..m.start()]);
            }
            // Start next slice right after the ',' or ';' delimiter.
            start += m.start() + 1;
        } else {
            parts.push(slice);
            break;
        }
    }
    parts
}

fn unescape_markdown_url(raw: &str) -> String {
    MARKDOWN_ESCAPED_CHAR_RE.replace_all(raw, "$1").into_owned()
}

fn clean_and_validate_extracted_url(raw: &str, wrapped_underscore: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Reject non-http(s) / non-spotify schemes immediately.
    let low = trimmed.to_lowercase();
    if low.starts_with('#')
        || low.starts_with("javascript:")
        || low.starts_with("mailto:")
        || low.starts_with("tel:")
        || low.starts_with("tg:")
        || low.starts_with("data:")
        || low.starts_with("file:")
        || low.starts_with("ftp:")
    {
        return None;
    }

    let mut s = unescape_markdown_url(trimmed);

    // Strip leading wrappers if somehow present
    while s.starts_with('<') || s.starts_with('"') || s.starts_with('\'') || s.starts_with('`') {
        s.remove(0);
    }

    // Strip trailing sentence/Markdown punctuation without corrupting valid query parameters or underscores.
    loop {
        let last = s.chars().last()?;
        let strip = match last {
            ',' | ';' | '.' | '!' | '>' | '"' | '\'' | '`' | '*' | '…' | '—' | '–' | '|' | '»'
            | '”' | '’' | ':' | '、' | '。' => true,
            '?' => s.matches('?').count() == 1,
            ')' => s.matches(')').count() > s.matches('(').count(),
            ']' => s.matches(']').count() > s.matches('[').count(),
            '}' => s.matches('}').count() > s.matches('{').count(),
            '_' => wrapped_underscore,
            _ => last.is_whitespace(),
        };
        if strip {
            s.pop();
        } else {
            break;
        }
    }

    if s.is_empty() {
        return None;
    }

    // Spotify URI
    if s.to_lowercase().starts_with("spotify:") {
        let p = parse_input(&s, DownloadMode::Audio);
        if p.provider == "spotify" && p.is_valid {
            return Some(s);
        }
        return None;
    }

    // Ensure known bare host URLs get an https:// scheme; reject relative paths.
    let candidate =
        if s.to_lowercase().starts_with("http://") || s.to_lowercase().starts_with("https://") {
            s
        } else if BARE_HOST_PREFIX_RE.is_match(&s) {
            format!("https://{s}")
        } else {
            return None;
        };

    let parsed = Url::parse(&candidate).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() || !host.contains('.') {
        return None;
    }
    Some(candidate)
}

/// Compute a canonical deduplication key across equivalent Spotify, YouTube, Social, HLS, and direct URLs.
/// Never keys by song title so distinct songs with similar titles are never merged.
pub fn canonical_dedup_key(raw_url: &str, mode: DownloadMode) -> Option<String> {
    let parsed = parse_input(raw_url, mode);
    if is_supported_parsed_input(&parsed) {
        match parsed.provider.as_str() {
            "spotify" => {
                if let (Some(uri), true) = (&parsed.spotify_uri, parsed.resource_id.is_some()) {
                    return Some(uri.to_lowercase_prefix());
                }
                if parsed
                    .canonical_url
                    .as_deref()
                    .is_some_and(|u| u.contains("spotify.link"))
                {
                    let u = parsed.canonical_url.unwrap_or_else(|| raw_url.to_string());
                    let path = Url::parse(&u)
                        .ok()
                        .map(|x| x.path().trim_matches('/').to_string())
                        .unwrap_or_default();
                    return (!path.is_empty()).then(|| format!("spotify:short:{path}"));
                }
                return None;
            }
            "youtube" | "youtube_music" => {
                if parsed.resource_type == ResourceType::Playlist {
                    return parsed
                        .playlist_id
                        .as_deref()
                        .or(parsed.resource_id.as_deref())
                        .map(|id| format!("youtube:playlist:{id}"));
                }
                if parsed.resource_type == ResourceType::Track {
                    return parsed
                        .video_id
                        .as_deref()
                        .or(parsed.resource_id.as_deref())
                        .map(|id| format!("youtube:video:{id}"));
                }
                if matches!(parsed.resource_type, ResourceType::Album) {
                    return parsed
                        .resource_id
                        .as_deref()
                        .map(|id| format!("youtube:album:{id}"));
                }
                if matches!(
                    parsed.resource_type,
                    ResourceType::Channel
                        | ResourceType::ChannelReleases
                        | ResourceType::ChannelPlaylists
                        | ResourceType::ChannelVideos
                        | ResourceType::ChannelShorts
                        | ResourceType::ChannelStreams
                ) {
                    let canon = parsed.canonical_url.as_deref().unwrap_or(raw_url);
                    if let Ok(u) = Url::parse(canon) {
                        let norm_path = u.path().trim_end_matches('/').to_lowercase();
                        return Some(format!("youtube:channel:{norm_path}"));
                    }
                }
                return parsed.canonical_url.clone();
            }
            _ => {}
        }
    }

    if let Some(social) = crate::social::url::parse_social_url(raw_url) {
        if social.unsupported_reason.is_none() {
            return Some(format!(
                "social:{}:{}",
                social.platform.as_str(),
                social.post_id
            ));
        }
    }

    if let Ok(mut u) = Url::parse(raw_url) {
        if matches!(u.scheme(), "http" | "https") {
            u.set_fragment(None);
            if is_m3u8_url(raw_url) {
                return Some(format!("hls:{}", u.as_str()));
            }
            return Some(format!("url:{}", u.as_str()));
        }
    }
    None
}

const DIRECT_FILE_EXTENSIONS: &[&str] = &[
    // Audio
    "mp3", "m4a", "aac", "opus", "ogg", "flac", "wav", "wma", "aiff", "alac",
    // Video
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "mpg", "mpeg", "ts", "flv", "3gp", "wmv", "ogv",
    // Image
    "jpg", "jpeg", "png", "webp", "gif", "bmp", "tiff", "tif", "ico", "svg", "avif", "heic",
    "heif", "jxl",
    // Documents
    "pdf", "docx", "doc", "odt", "rtf", "txt", "md", "epub", "pptx", "ppt", "xlsx", "xls",
    "ods", "odp", "csv", "json", "xml",
    // Archives & installers
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "exe", "msi", "apk", "iso", "dmg",
];

pub fn is_m3u8_url(raw_url: &str) -> bool {
    let path = Url::parse(raw_url)
        .ok()
        .map(|u| u.path().to_lowercase())
        .unwrap_or_else(|| raw_url.to_lowercase());
    path.ends_with(".m3u8") || path.ends_with(".m3u")
}

pub fn direct_file_extension(raw_url: &str) -> Option<String> {
    let u = Url::parse(raw_url).ok()?;
    let path = u.path().to_lowercase();
    for compound in [".tar.gz", ".tar.bz2", ".tar.xz"] {
        if path.ends_with(compound) {
            return Some(compound.trim_start_matches('.').to_string());
        }
    }
    let last = path.rsplit('/').next()?;
    let (_, ext) = last.rsplit_once('.')?;
    if DIRECT_FILE_EXTENSIONS.contains(&ext) {
        Some(ext.to_string())
    } else {
        None
    }
}

trait SpotifyUriNorm {
    fn to_lowercase_prefix(&self) -> String;
}

impl SpotifyUriNorm for String {
    fn to_lowercase_prefix(&self) -> String {
        let mut parts = self.splitn(3, ':');
        let p0 = parts.next().unwrap_or("spotify").to_lowercase();
        let p1 = parts.next().unwrap_or("").to_lowercase();
        let p2 = parts.next().unwrap_or("");
        format!("{p0}:{p1}:{p2}")
    }
}

/// Convert a bulk dedup key to mode-specific DB `track_identity` equivalents (for completed/active job checks).
pub fn db_identities_for_key(key: &str, mode: DownloadMode) -> Vec<String> {
    if let Some(id) = key.strip_prefix("youtube:video:") {
        let mode_str = match mode {
            DownloadMode::Audio => "audio",
            DownloadMode::Video => "video",
        };
        return vec![format!("youtube:{mode_str}:{id}")];
    }
    if let Some(rest) = key.strip_prefix("spotify:track:") {
        return vec![format!("spotify:{rest}")];
    }
    Vec::new()
}

pub fn is_supported_parsed_input(parsed: &crate::models::ParsedInput) -> bool {
    if !parsed.is_valid {
        return false;
    }
    match parsed.provider.as_str() {
        "spotify" => {
            matches!(
                parsed.resource_type,
                ResourceType::Track
                    | ResourceType::Album
                    | ResourceType::Playlist
                    | ResourceType::Artist
                    | ResourceType::Episode
                    | ResourceType::Show
            ) || parsed
                .canonical_url
                .as_deref()
                .is_some_and(|u| u.contains("spotify.link"))
        }
        "youtube" | "youtube_music" => matches!(
            parsed.resource_type,
            ResourceType::Track
                | ResourceType::Album
                | ResourceType::Playlist
                | ResourceType::Channel
                | ResourceType::ChannelReleases
                | ResourceType::ChannelPlaylists
                | ResourceType::ChannelVideos
                | ResourceType::ChannelShorts
                | ResourceType::ChannelStreams
        ),
        _ => false,
    }
}

pub fn bulk_display_type(resource_type: &ResourceType, mode: DownloadMode) -> String {
    match resource_type {
        ResourceType::Track => match mode {
            DownloadMode::Audio => "Song".to_string(),
            DownloadMode::Video => "Video".to_string(),
        },
        ResourceType::Album => "Album".to_string(),
        ResourceType::Playlist => "Playlist".to_string(),
        ResourceType::Artist => "Artist".to_string(),
        ResourceType::Episode => "Episode".to_string(),
        ResourceType::Show => "Show".to_string(),
        ResourceType::Channel => "Channel".to_string(),
        ResourceType::ChannelReleases => "Channel Releases".to_string(),
        ResourceType::ChannelPlaylists => "Channel Playlists".to_string(),
        ResourceType::ChannelVideos => "Channel Videos".to_string(),
        ResourceType::ChannelShorts => "Channel Shorts".to_string(),
        ResourceType::ChannelStreams => "Channel Streams".to_string(),
        _ => "Unsupported".to_string(),
    }
}

fn finalize_extraction(
    raw: RawExtraction,
    mode: DownloadMode,
    history: &ExistingHistoryIndex,
) -> BulkExtractResult {
    let mut items: Vec<BulkImportItem> = Vec::with_capacity(raw.candidates.len());
    let mut seen_in_import: HashMap<String, usize> = HashMap::new();
    let mut seen_unsupported: HashSet<String> = HashSet::new();
    let mut supported_count = 0usize;
    let mut valid_count = 0usize;
    let mut duplicate_count = 0usize;
    let mut unsupported_count = 0usize;
    let mut warnings = raw.warnings;

    for cand in raw.candidates {
        let parsed = parse_input(&cand.url, mode);
        let mv_supported = is_supported_parsed_input(&parsed);
        let social_opt = if !mv_supported {
            crate::social::url::parse_social_url(&cand.url)
        } else {
            None
        };
        let is_social = social_opt.is_some();
        let is_m3u8 = !mv_supported && !is_social && is_m3u8_url(&cand.url);
        let direct_ext = if !mv_supported && !is_social && !is_m3u8 {
            direct_file_extension(&cand.url)
        } else {
            None
        };
        let parsed_http_url = Url::parse(&cand.url)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());

        // Reject only malformed Spotify/YouTube URLs, invalid social URLs, or non-HTTP(S) schemes.
        let (provider, route, resource_type, display_type, canonical_url, unsupported_reason) =
            if mv_supported {
                let dt = if parsed.resource_type == ResourceType::Unknown
                    && parsed
                        .canonical_url
                        .as_deref()
                        .is_some_and(|u| u.contains("spotify.link"))
                {
                    "Short Link".to_string()
                } else {
                    bulk_display_type(&parsed.resource_type, mode)
                };
                (
                    parsed.provider.clone(),
                    "music_video".to_string(),
                    parsed.resource_type.clone(),
                    dt,
                    parsed.canonical_url.clone(),
                    None,
                )
            } else if matches!(
                parsed.provider.as_str(),
                "spotify" | "youtube" | "youtube_music"
            ) {
                (
                    parsed.provider.clone(),
                    "music_video".to_string(),
                    ResourceType::Unknown,
                    "Unsupported".to_string(),
                    None,
                    Some(
                        parsed
                            .error
                            .clone()
                            .unwrap_or_else(|| "Unsupported Spotify or YouTube link format.".to_string()),
                    ),
                )
            } else if let Some(soc) = social_opt {
                if let Some(reason) = soc.unsupported_reason {
                    (
                        soc.platform.as_str().to_string(),
                        "social".to_string(),
                        ResourceType::Unknown,
                        format!("{} (Unsupported)", soc.platform.display_name()),
                        Some(soc.normalized_url),
                        Some(reason),
                    )
                } else {
                    (
                        soc.platform.as_str().to_string(),
                        "social".to_string(),
                        ResourceType::DirectUrl,
                        format!("{} {}", soc.platform.display_name(), soc.content_type.display_name()),
                        Some(soc.normalized_url),
                        None,
                    )
                }
            } else if is_m3u8 && parsed_http_url.is_some() {
                (
                    "hls".to_string(),
                    "m3u8".to_string(),
                    ResourceType::DirectUrl,
                    "HLS / M3U8 Stream".to_string(),
                    parsed_http_url.as_ref().map(|u| u.as_str().to_string()),
                    None,
                )
            } else if let (Some(ext), Some(u)) = (direct_ext, &parsed_http_url) {
                (
                    "direct".to_string(),
                    "universal".to_string(),
                    ResourceType::DirectUrl,
                    format!("Direct File ({})", ext.to_uppercase()),
                    Some(u.as_str().to_string()),
                    None,
                )
            } else if let Some(u) = parsed_http_url {
                let host = u
                    .host_str()
                    .map(|h| h.trim_start_matches("www.").to_string())
                    .unwrap_or_else(|| "web".to_string());
                (
                    host,
                    "universal_inspect".to_string(),
                    ResourceType::DirectUrl,
                    "Webpage (Inspect)".to_string(),
                    Some(u.as_str().to_string()),
                    None,
                )
            } else {
                let host = Url::parse(&cand.url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_string))
                    .unwrap_or_else(|| "unknown".to_string());
                (
                    host,
                    "unsupported".to_string(),
                    ResourceType::Unknown,
                    "Unsupported".to_string(),
                    None,
                    Some("Invalid or unsupported URL scheme.".to_string()),
                )
            };

        if let Some(reason) = unsupported_reason {
            let dedup_u = cand.url.to_lowercase();
            if !seen_unsupported.insert(dedup_u) {
                continue;
            }
            let order = items.len() + 1;
            unsupported_count += 1;
            items.push(BulkImportItem {
                item_id: new_id("bitem"),
                item_order: order,
                original_url: cand.url,
                canonical_url,
                canonical_key: None,
                provider,
                route,
                resource_type,
                display_type,
                title: None,
                artist: None,
                duration_seconds: None,
                artwork_url: None,
                status: BulkItemStatus::Unsupported,
                duplicate_reason: None,
                message_date: cand.message_date,
                error_message: Some(reason),
                selected: false,
                session_id: None,
                job_id: None,
            });
            continue;
        }

        supported_count += 1;
        let canon_key = canonical_dedup_key(&cand.url, mode)
            .or_else(|| canonical_url.clone())
            .unwrap_or_else(|| cand.url.clone());
        let order = items.len() + 1;

        let (status, dup_reason) = if let Some(&first_order) = seen_in_import.get(&canon_key) {
            duplicate_count += 1;
            (
                BulkItemStatus::Duplicate,
                Some(format!("Duplicate in this import (matches #{first_order})")),
            )
        } else {
            seen_in_import.insert(canon_key.clone(), order);
            let mode_ids = db_identities_for_key(&canon_key, mode);
            let is_active = history.active_keys.contains(&canon_key)
                || mode_ids.iter().any(|id| history.active_keys.contains(id));
            let is_completed = history.completed_keys.contains(&canon_key)
                || mode_ids
                    .iter()
                    .any(|id| history.completed_keys.contains(id));
            let is_imported = history.imported_keys.contains(&canon_key);

            if is_active {
                duplicate_count += 1;
                (
                    BulkItemStatus::Duplicate,
                    Some("Already active in queue".to_string()),
                )
            } else if is_completed {
                duplicate_count += 1;
                (
                    BulkItemStatus::Duplicate,
                    Some("Already downloaded".to_string()),
                )
            } else if is_imported {
                duplicate_count += 1;
                (
                    BulkItemStatus::Duplicate,
                    Some("Previously imported".to_string()),
                )
            } else {
                valid_count += 1;
                (BulkItemStatus::Valid, None)
            }
        };

        let selected = status == BulkItemStatus::Valid;
        items.push(BulkImportItem {
            item_id: new_id("bitem"),
            item_order: order,
            original_url: cand.url,
            canonical_url,
            canonical_key: Some(canon_key),
            provider,
            route,
            resource_type,
            display_type,
            title: None,
            artist: None,
            duration_seconds: None,
            artwork_url: None,
            status,
            duplicate_reason: dup_reason,
            message_date: cand.message_date,
            error_message: None,
            selected,
            session_id: None,
            job_id: None,
        });
    }

    if supported_count == 0 && unsupported_count == 0 {
        warnings.push("No valid HTTP/HTTPS or Spotify links were found.".to_string());
    } else if supported_count == 0 && unsupported_count > 0 {
        warnings.push(format!(
            "No supported links were found ({unsupported_count} unsupported link(s) detected)."
        ));
    }

    BulkExtractResult {
        source_type: raw.source_type,
        source_label: raw.source_label,
        chat_title: raw.chat_title,
        media_mode: mode,
        total_found: items.len(),
        supported_count,
        valid_count,
        duplicate_count,
        unsupported_count,
        messages_scanned: raw.messages_scanned,
        messages_skipped: raw.messages_skipped,
        items,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    const EXPECTED_15_URLS: &[&str] = &[
        "https://music.youtube.com/watch?v=pacvx0CKG_w",
        "https://music.youtube.com/watch?v=FnZalcLKMuA",
        "https://music.youtube.com/watch?v=MwfM5tH1xsA",
        "https://music.youtube.com/watch?v=NK-ZBrDQyX4",
        "https://music.youtube.com/watch?v=jsIvuiOEo3I",
        "https://music.youtube.com/watch?v=3qOOmekWRjE",
        "https://music.youtube.com/watch?v=t1NXNL3WF5A",
        "https://music.youtube.com/watch?v=rgTDVF46NE0",
        "https://music.youtube.com/watch?v=_xe_4INI6mI",
        "https://music.youtube.com/watch?v=85Z4NGO1lk8",
        "https://music.youtube.com/watch?v=R9PNVbuWnhM",
        "https://music.youtube.com/watch?v=oVjj6N6wFEU",
        "https://music.youtube.com/watch?v=u_UDBYmhfpY",
        "https://music.youtube.com/watch?v=g_JKQYH-1-Y",
        "https://music.youtube.com/watch?v=QQyDleaHeMo",
    ];

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn regression_fixture_chatexport_zip_extracts_all_15_in_order() {
        // Build a deterministic synthetic Telegram Desktop export ZIP so this test
        // never depends on a developer's untracked local export or private user data.
        let tmp = tempfile::tempdir().unwrap();
        let fixture = tmp.path().join("synthetic_chatexport_15.zip");

        let mut page1 = String::from(
            r#"<!doctype html><html><body><div class="page_header"><div class="content"><div class="text bold">Download songs</div></div></div><div class="history"><div class="message service"><div class="body details">29 December 2026</div></div>"#,
        );
        let mut page2 = String::from(r#"<!doctype html><html><body><div class="history">"#);

        for (i, url) in EXPECTED_15_URLS.iter().enumerate() {
            let minute = i;
            let msg = format!(
                r#"<div class="message default"><div class="body"><div class="date" title="29.12.2026 10:{minute:02}:00 UTC+00:00">10:{minute:02}</div><div class="text"><a href="{url}">{url}</a></div></div></div>"#
            );
            if i < 8 {
                page1.push_str(&msg);
            } else {
                page2.push_str(&msg);
            }
        }
        page1.push_str("</div></body></html>");
        page2.push_str("</div></body></html>");

        write_zip(
            &fixture,
            &[
                ("ChatExport_synthetic/messages2.html", page2.as_bytes()),
                ("ChatExport_synthetic/messages.html", page1.as_bytes()),
                ("ChatExport_synthetic/js/script.js", b"alert('ignored')"),
            ],
        );

        let res = extract_from_path(
            &fixture,
            DownloadMode::Audio,
            &ExistingHistoryIndex::default(),
        )
        .unwrap();
        assert_eq!(res.source_type, "telegram_zip");
        assert_eq!(res.chat_title.as_deref(), Some("Download songs"));
        assert_eq!(res.total_found, 15);
        assert_eq!(res.supported_count, 15);
        assert_eq!(res.valid_count, 15);
        assert_eq!(res.duplicate_count, 0);
        assert_eq!(res.unsupported_count, 0);

        let urls: Vec<&str> = res.items.iter().map(|i| i.original_url.as_str()).collect();
        assert_eq!(urls, EXPECTED_15_URLS);
        for item in &res.items {
            assert_eq!(item.provider, "youtube_music");
            assert_eq!(item.resource_type, ResourceType::Track);
            assert_eq!(item.display_type, "Song");
            assert_eq!(item.status, BulkItemStatus::Valid);
            assert!(
                item.message_date.is_some(),
                "Expected Telegram date retained"
            );
        }
    }

    #[test]
    fn zip_with_root_messages_html_and_split_pages_preserves_order() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("root.zip");
        let html1 = r#"<!doctype html><html><body><div class="history">
            <div class="message service"><div class="body details">1 January 2026</div></div>
            <div class="message default"><div class="body"><div class="date" title="01.01.2026 10:00:00 UTC+00:00">10:00</div>
            <div class="text"><a href="https://music.youtube.com/watch?v=pacvx0CKG_w">https://music.youtube.com/watch?v=pacvx0CKG_w</a></div></div></div>
        </div></body></html>"#;
        let html2 = r#"<!doctype html><html><body><div class="history">
            <div class="message default"><div class="body"><div class="date" title="01.01.2026 10:05:00 UTC+00:00">10:05</div>
            <div class="text"><a href="https://music.youtube.com/watch?v=FnZalcLKMuA">Song 2</a></div></div></div>
        </div></body></html>"#;
        let html10 = r#"<!doctype html><html><body><div class="history">
            <div class="message default"><div class="body"><div class="date" title="01.01.2026 11:00:00 UTC+00:00">11:00</div>
            <div class="text"><a href="https://music.youtube.com/watch?v=QQyDleaHeMo">Song 10</a></div></div></div>
        </div></body></html>"#;

        write_zip(
            &zip_path,
            &[
                ("messages10.html", html10.as_bytes()),
                ("messages2.html", html2.as_bytes()),
                ("messages.html", html1.as_bytes()),
                ("js/script.js", b"alert('nope')"),
            ],
        );

        let res = extract_from_path(
            &zip_path,
            DownloadMode::Audio,
            &ExistingHistoryIndex::default(),
        )
        .unwrap();
        let urls: Vec<&str> = res.items.iter().map(|i| i.original_url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://music.youtube.com/watch?v=pacvx0CKG_w",
                "https://music.youtube.com/watch?v=FnZalcLKMuA",
                "https://music.youtube.com/watch?v=QQyDleaHeMo",
            ]
        );
    }

    #[test]
    fn extracted_folder_with_html_export_works() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("ChatExport");
        std::fs::create_dir_all(folder.join("js")).unwrap();
        std::fs::write(folder.join("js/script.js"), "throw new Error('xss')").unwrap();
        let html = r#"<html><head><title>Exported Data</title></head><body>
            <div class="page_header"><div class="text bold">My Songs</div></div>
            <div class="message default"><div class="body">
              <div class="date" title="28.12.2026 12:00:00 UTC+05:30">12:00</div>
              <div class="text">
                Check this: <a href="https://music.youtube.com/watch?v=_xe_4INI6mI">link</a>
                and <a href="https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=xyz">spotify</a>
              </div>
            </div></div>
        </body></html>"#;
        std::fs::write(folder.join("messages.html"), html).unwrap();

        let res = extract_from_path(
            &folder,
            DownloadMode::Audio,
            &ExistingHistoryIndex::default(),
        )
        .unwrap();
        assert_eq!(res.source_type, "telegram_folder");
        assert_eq!(res.chat_title.as_deref(), Some("My Songs"));
        assert_eq!(res.valid_count, 2);
        assert_eq!(
            res.items[0].original_url,
            "https://music.youtube.com/watch?v=_xe_4INI6mI"
        );
        assert_eq!(res.items[1].provider, "spotify");
    }

    #[test]
    fn parses_telegram_json_with_entities_unicode_and_service_messages() {
        let json = r#"{
            "name": "Música 🎵",
            "type": "private_channel",
            "messages": [
                {"id": 1, "type": "service", "date": "2026-12-27T10:00:00", "action": "create_channel"},
                {"id": 2, "type": "message", "date": "2026-12-27T10:05:00", "text": ""},
                {"id": 3, "type": "message", "date": "2026-12-27T10:06:00", "photo": "photos/1.jpg", "text": ""},
                {
                    "id": 4,
                    "type": "message",
                    "date": "2026-12-27T12:00:00",
                    "text": [
                        "Listen: ",
                        {"type": "link", "text": "https://music.youtube.com/watch?v=pacvx0CKG_w"},
                        " and ",
                        {"type": "text_link", "text": "Night Drive", "href": "https://open.spotify.com/album/1ATL5GLyefJaxhQzSPVrLX"}
                    ],
                    "text_entities": [
                        {"type": "plain", "text": "Listen: "},
                        {"type": "link", "text": "https://music.youtube.com/watch?v=pacvx0CKG_w"},
                        {"type": "plain", "text": " and "},
                        {"type": "text_link", "text": "Night Drive", "href": "https://open.spotify.com/album/1ATL5GLyefJaxhQzSPVrLX"}
                    ]
                },
                {
                    "id": 5,
                    "type": "message",
                    "date_unixtime": "1766836800",
                    "text": "Unsupported: https://example.com/article"
                }
            ]
        }"#;

        let raw = parse_json_document(json, MAX_EXTRACTED_LINKS).unwrap();
        let res = finalize_extraction(raw, DownloadMode::Audio, &ExistingHistoryIndex::default());
        assert_eq!(res.chat_title.as_deref(), Some("Música 🎵"));
        assert_eq!(res.supported_count, 3);
        assert_eq!(res.valid_count, 3);
        assert_eq!(res.duplicate_count, 0); // text + text_entities in same message MUST NOT double-count!
        assert_eq!(res.unsupported_count, 0);
        assert_eq!(
            res.items[0].message_date.as_deref(),
            Some("2026-12-27 12:00:00")
        );
        assert_eq!(res.items[1].resource_type, ResourceType::Album);
        assert_eq!(res.items[2].route, "universal_inspect");
        assert_eq!(res.items[2].status, BulkItemStatus::Valid);
    }

    #[test]
    fn extracts_paragraphs_markdown_underscores_punctuation_and_mixed_types() {
        let paragraph = r#"
Download these songs later.

https://music.youtube.com/watch?v=pacvx0CKG_w, https://youtu.be/FnZalcLKMuA;
Check ([this song](https://music.youtube.com/watch?v=\_xe\_4INI6mI)).
Also https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abc123!
Here is another playlist:
https://music.youtube.com/playlist?list=PL1234567890abcdef.
And the artist releases:
https://www.youtube.com/@Timecop1983/releases)
Plus generic site https://example.org/docs.
Concatenated: https://youtu.be/MwfM5tH1xsA,https://youtu.be/NK-ZBrDQyX4
"#;
        let res = extract_from_text(
            paragraph,
            DownloadMode::Audio,
            "Pasted text",
            &ExistingHistoryIndex::default(),
        )
        .unwrap();

        assert_eq!(res.items.len(), 9);
        assert_eq!(res.unsupported_count, 0);
        assert_eq!(
            res.items[0].original_url,
            "https://music.youtube.com/watch?v=pacvx0CKG_w"
        );
        assert_eq!(res.items[1].original_url, "https://youtu.be/FnZalcLKMuA");
        assert_eq!(
            res.items[2].original_url,
            "https://music.youtube.com/watch?v=_xe_4INI6mI"
        );
        assert_eq!(
            res.items[3].original_url,
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abc123"
        );
        assert_eq!(res.items[4].resource_type, ResourceType::Playlist);
        assert_eq!(
            res.items[4].original_url,
            "https://music.youtube.com/playlist?list=PL1234567890abcdef"
        );
        assert_eq!(res.items[5].resource_type, ResourceType::ChannelReleases);
        assert_eq!(
            res.items[5].original_url,
            "https://www.youtube.com/@Timecop1983/releases"
        );
        assert_eq!(res.items[6].original_url, "https://example.org/docs");
        assert_eq!(res.items[6].route, "universal_inspect");
        assert_eq!(res.items[7].original_url, "https://youtu.be/MwfM5tH1xsA");
        assert_eq!(res.items[8].original_url, "https://youtu.be/NK-ZBrDQyX4");
    }

    #[test]
    fn classifies_all_supported_provider_categories_in_one_paragraph() {
        let text = r#"
Mix of links:
1. Spotify: https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT
2. YouTube: https://youtu.be/pacvx0CKG_w
3. Instagram: https://www.instagram.com/reel/Cxyz12345/
4. Threads: https://www.threads.net/@meta/post/Cabc98765
5. Facebook: https://www.facebook.com/watch/?v=123456789012345
6. HLS: https://cdn.example.com/live/master.m3u8?token=abc_123
7. Direct file: https://files.example.com/report_final.pdf
8. Webpage: https://docs.example.com/page/intro
"#;
        let res = extract_from_text(
            text,
            DownloadMode::Audio,
            "All Providers",
            &ExistingHistoryIndex::default(),
        )
        .unwrap();
        assert_eq!(res.total_found, 8);
        assert_eq!(res.valid_count, 8);
        assert_eq!(res.unsupported_count, 0);
        let routes: Vec<(&str, &str)> = res
            .items
            .iter()
            .map(|i| (i.provider.as_str(), i.route.as_str()))
            .collect();
        assert_eq!(
            routes,
            vec![
                ("spotify", "music_video"),
                ("youtube_music", "music_video"),
                ("instagram", "social"),
                ("threads", "social"),
                ("facebook", "social"),
                ("hls", "m3u8"),
                ("direct", "universal"),
                ("docs.example.com", "universal_inspect"),
            ]
        );
        assert_eq!(
            res.items[5].original_url,
            "https://cdn.example.com/live/master.m3u8?token=abc_123"
        );
    }

    #[test]
    fn detects_equivalent_duplicates_and_history_without_merging_different_songs() {
        let mut history = ExistingHistoryIndex::default();
        history
            .completed_keys
            .insert("youtube:audio:g_JKQYH-1-Y".to_string());
        history
            .active_keys
            .insert("spotify:4cOdK2wGLETKBW3PvgPWqT".to_string());
        history
            .imported_keys
            .insert("youtube:video:QQyDleaHeMo".to_string());

        let text = r#"
https://music.youtube.com/watch?v=pacvx0CKG_w
https://www.youtube.com/watch?v=pacvx0CKG_w&feature=share
https://m.youtube.com/watch?v=pacvx0CKG_w
https://youtu.be/pacvx0CKG_w
https://music.youtube.com/watch?v=g_JKQYH-1-Y
https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT
https://music.youtube.com/watch?v=QQyDleaHeMo
https://music.youtube.com/watch?v=FnZalcLKMuA
"#;
        let res = extract_from_text(text, DownloadMode::Audio, "Dup Test", &history).unwrap();
        assert_eq!(res.supported_count, 8);
        assert_eq!(res.valid_count, 2); // pacvx0CKG_w and FnZalcLKMuA
        assert_eq!(res.duplicate_count, 6);
        assert_eq!(res.items[0].status, BulkItemStatus::Valid);
        assert!(res.items[1]
            .duplicate_reason
            .as_deref()
            .unwrap()
            .contains("matches #1"));
        assert_eq!(
            res.items[4].duplicate_reason.as_deref(),
            Some("Already downloaded")
        );
        assert_eq!(
            res.items[5].duplicate_reason.as_deref(),
            Some("Already active in queue")
        );
        assert_eq!(
            res.items[6].duplicate_reason.as_deref(),
            Some("Previously imported")
        );
        assert_eq!(res.items[7].status, BulkItemStatus::Valid);
    }

    #[test]
    fn rejects_malformed_zip_traversal_entries_and_handles_empty_exports() {
        let tmp = tempfile::tempdir().unwrap();

        // Malformed ZIP
        let bad_zip = tmp.path().join("corrupt.zip");
        std::fs::write(&bad_zip, b"not a zip archive at all").unwrap();
        assert!(extract_from_path(
            &bad_zip,
            DownloadMode::Audio,
            &ExistingHistoryIndex::default()
        )
        .is_err());

        // Path traversal entries ignored safely
        let traversal_zip = tmp.path().join("evil.zip");
        write_zip(
            &traversal_zip,
            &[
                ("../../etc/passwd.txt", b"https://youtu.be/pacvx0CKG_w"),
                ("/abs/messages.html", b"https://youtu.be/FnZalcLKMuA"),
                (
                    "safe/messages.html",
                    br#"<div class="message default"><div class="text"><a href="https://music.youtube.com/watch?v=MwfM5tH1xsA">ok</a></div></div>"#,
                ),
            ],
        );
        let res = extract_from_path(
            &traversal_zip,
            DownloadMode::Audio,
            &ExistingHistoryIndex::default(),
        )
        .unwrap();
        assert_eq!(res.valid_count, 1);
        assert_eq!(
            res.items[0].original_url,
            "https://music.youtube.com/watch?v=MwfM5tH1xsA"
        );
        assert!(res.warnings.iter().any(|w| w.contains("unsafe")));

        // Empty export HTML
        let empty_zip = tmp.path().join("empty.zip");
        write_zip(
            &empty_zip,
            &[(
                "ChatExport/messages.html",
                b"<html><body><div class='history'></div></body></html>",
            )],
        );
        let empty_res = extract_from_path(
            &empty_zip,
            DownloadMode::Audio,
            &ExistingHistoryIndex::default(),
        )
        .unwrap();
        assert_eq!(empty_res.total_found, 0);
        assert!(!empty_res.warnings.is_empty());

        // Plain text file
        let txt_path = tmp.path().join("links.txt");
        std::fs::write(
            &txt_path,
            "https://music.youtube.com/watch?v=pacvx0CKG_w\nhttps://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M\n",
        )
        .unwrap();
        let txt_res = extract_from_path(
            &txt_path,
            DownloadMode::Audio,
            &ExistingHistoryIndex::default(),
        )
        .unwrap();
        assert_eq!(txt_res.source_type, "text_file");
        assert_eq!(txt_res.valid_count, 2);
    }

    #[test]
    fn preserves_query_parameters_and_ignores_script_tags_and_timestamps() {
        let html = r#"<!doctype html><html><head>
            <script>var bad = "https://music.youtube.com/watch?v=pacvx0CKG_w";</script>
            <style>.x { background: url("https://music.youtube.com/watch?v=FnZalcLKMuA"); }</style>
        </head><body>
            <div class="page_header"><div class="text">Download songs https://youtu.be/3qOOmekWRjE</div></div>
            <div class="message service"><div class="body details">29 December 2026 https://youtu.be/t1NXNL3WF5A</div></div>
            <div class="message default"><div class="body">
                <div class="date" title="29.12.2026 00:02:44 UTC+05:30">00:02</div>
                <div class="text">
                    <a href="https://music.youtube.com/watch?v=_xe_4INI6mI&amp;si=AbCd_1234&amp;t=45">song</a>
                    <script>window.evil = "https://youtu.be/rgTDVF46NE0";</script>
                </div>
            </div></div>
        </body></html>"#;
        let raw = parse_html_document(html, MAX_EXTRACTED_LINKS);
        let res = finalize_extraction(raw, DownloadMode::Audio, &ExistingHistoryIndex::default());
        assert_eq!(res.valid_count, 1);
        assert_eq!(
            res.items[0].original_url,
            "https://music.youtube.com/watch?v=_xe_4INI6mI&si=AbCd_1234&t=45"
        );
    }
}
