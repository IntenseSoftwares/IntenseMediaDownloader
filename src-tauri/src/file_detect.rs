//! Real file-format detection using magic-byte signatures, MIME types, compound extensions,
//! and safe lightweight header inspection (never trusting filename extensions alone).

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FileCategory {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    #[default]
    Other,
}

impl FileCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            FileCategory::Image => "image",
            FileCategory::Video => "video",
            FileCategory::Audio => "audio",
            FileCategory::Document => "document",
            FileCategory::Archive => "archive",
            FileCategory::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedFormat {
    /// Canonical lowercase format key (e.g. "jpg", "png", "webp", "svg", "tar.gz", "mkv", "pdf").
    pub format: String,
    pub category: FileCategory,
    pub mime: String,
    pub display_name: String,
    /// Where the decision came from: "signature" | "container_probe" | "mime" | "extension" | "unknown".
    pub detected_by: String,
    /// True when the filename extension contradicted the actual file signature.
    pub extension_mismatch: bool,
    pub declared_extension: Option<String>,
    pub is_animated: bool,
    pub notes: Vec<String>,
}

/// Normalize compound and alias extensions into canonical format IDs.
pub fn normalize_format_id(raw: &str) -> String {
    let low = raw.trim().trim_start_matches('.').to_lowercase();
    match low.as_str() {
        "jpeg" | "jpe" | "jfif" => "jpg".into(),
        "tif" => "tiff".into(),
        "htm" | "xhtml" => "html".into(),
        "markdown" | "mdown" | "mkd" => "md".into(),
        "tgz" => "tar.gz".into(),
        "tbz" | "tbz2" => "tar.bz2".into(),
        "txz" => "tar.xz".into(),
        "tex" | "ltx" => "latex".into(),
        "mpeg" | "mpe" => "mpg".into(),
        "heif" => "heic".into(),
        "oga" => "ogg".into(),
        "m2ts" | "mts" => "ts".into(),
        "aif" => "aiff".into(),
        "wave" => "wav".into(),
        "svgz" => "svg".into(),
        "gzip" => "gz".into(),
        "bzip2" => "bz2".into(),
        "7zip" => "7z".into(),
        other => other.to_string(),
    }
}

/// Extract compound archive extensions such as `tar.gz`, `tar.bz2`, `tar.xz` from a filename or path.
pub fn extract_compound_extension(name: &str) -> Option<String> {
    let base = name
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(name)
        .split('?')
        .next()
        .unwrap_or(name)
        .split('#')
        .next()
        .unwrap_or(name)
        .to_lowercase();

    for compound in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"] {
        if base.ends_with(compound) {
            return Some(compound.trim_start_matches('.').to_string());
        }
    }
    let (_, ext) = base.rsplit_once('.')?;
    if !ext.is_empty() && ext.len() <= 10 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(normalize_format_id(ext))
    } else {
        None
    }
}

pub fn category_for_format(fmt: &str) -> FileCategory {
    let f = normalize_format_id(fmt);
    match f.as_str() {
        "jpg" | "png" | "webp" | "avif" | "gif" | "bmp" | "tiff" | "ico" | "svg" | "jxl"
        | "heic" => FileCategory::Image,
        "mp4" | "mkv" | "mov" | "webm" | "avi" | "m4v" | "mpg" | "ts" | "flv" | "3gp" | "wmv"
        | "ogv" => FileCategory::Video,
        "mp3" | "m4a" | "aac" | "flac" | "wav" | "opus" | "ogg" | "wma" | "aiff" | "alac"
        | "ac3" | "mka" | "ape" | "wv" => FileCategory::Audio,
        "pdf" | "docx" | "doc" | "odt" | "rtf" | "txt" | "html" | "md" | "epub" | "latex"
        | "pptx" | "ppt" | "xlsx" | "xls" | "ods" | "odp" => FileCategory::Document,
        "zip" | "7z" | "tar" | "tar.gz" | "gz" | "tar.bz2" | "bz2" | "tar.xz" | "xz" | "rar"
        | "tar.zst" | "zst" => FileCategory::Archive,
        _ => FileCategory::Other,
    }
}

pub fn display_name_for_format(fmt: &str) -> String {
    match normalize_format_id(fmt).as_str() {
        "jpg" => "JPEG Image",
        "png" => "PNG Image",
        "webp" => "WebP Image",
        "avif" => "AVIF Image",
        "gif" => "GIF Image",
        "bmp" => "BMP Image",
        "tiff" => "TIFF Image",
        "ico" => "Windows Icon (ICO)",
        "svg" => "SVG Vector",
        "jxl" => "JPEG XL Image",
        "heic" => "HEIC / HEIF Image",
        "mp4" => "MP4 Video",
        "mkv" => "Matroska Video (MKV)",
        "mov" => "QuickTime Video (MOV)",
        "webm" => "WebM Video",
        "avi" => "AVI Video",
        "m4v" => "M4V Video",
        "mpg" => "MPEG Video",
        "ts" => "MPEG-TS Video",
        "flv" => "Flash Video (FLV)",
        "3gp" => "3GPP Video",
        "wmv" => "WMV Video",
        "ogv" => "Ogg Video",
        "mp3" => "MP3 Audio",
        "m4a" => "M4A Audio",
        "aac" => "AAC Audio",
        "flac" => "FLAC Lossless Audio",
        "wav" => "WAV Audio",
        "opus" => "Opus Audio",
        "ogg" => "Ogg Vorbis Audio",
        "wma" => "WMA Audio",
        "aiff" => "AIFF Audio",
        "alac" => "ALAC Lossless Audio",
        "pdf" => "PDF Document",
        "docx" => "Word Document (DOCX)",
        "doc" => "Word 97–2003 (DOC)",
        "odt" => "OpenDocument Text (ODT)",
        "rtf" => "Rich Text Format (RTF)",
        "txt" => "Plain Text (TXT)",
        "html" => "HTML Document",
        "md" => "Markdown (MD)",
        "epub" => "EPUB eBook",
        "latex" => "LaTeX Document",
        "zip" => "ZIP Archive",
        "7z" => "7-Zip Archive",
        "tar" => "TAR Archive",
        "tar.gz" => "TAR.GZ Archive",
        "gz" => "GZip File",
        "tar.bz2" => "TAR.BZ2 Archive",
        "bz2" => "BZip2 File",
        "tar.xz" => "TAR.XZ Archive",
        "xz" => "XZ File",
        "rar" => "RAR Archive",
        "exe" => "Windows Executable",
        "msi" => "Windows Installer",
        "dll" => "Dynamic Library",
        "iso" => "ISO Disc Image",
        "csv" => "CSV Data",
        "json" => "JSON Data",
        "xml" => "XML Data",
        "bin" => "Binary File",
        other => return other.to_uppercase(),
    }
    .to_string()
}

pub fn mime_for_format(fmt: &str) -> &'static str {
    match normalize_format_id(fmt).as_str() {
        "jpg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tiff" => "image/tiff",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "jxl" => "image/jxl",
        "heic" => "image/heic",
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mpg" => "video/mpeg",
        "ts" => "video/mp2t",
        "flv" => "video/x-flv",
        "3gp" => "video/3gpp",
        "wmv" => "video/x-ms-wmv",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "m4a" | "alac" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "opus" => "audio/opus",
        "ogg" => "audio/ogg",
        "wma" => "audio/x-ms-wma",
        "aiff" => "audio/aiff",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "odt" => "application/vnd.oasis.opendocument.text",
        "rtf" => "application/rtf",
        "txt" => "text/plain",
        "html" => "text/html",
        "md" => "text/markdown",
        "epub" => "application/epub+zip",
        "latex" => "application/x-latex",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "tar" => "application/x-tar",
        "tar.gz" => "application/gzip",
        "gz" => "application/gzip",
        "tar.bz2" => "application/x-bzip2",
        "bz2" => "application/x-bzip2",
        "tar.xz" => "application/x-xz",
        "xz" => "application/x-xz",
        "rar" => "application/vnd.rar",
        "json" => "application/json",
        "csv" => "text/csv",
        "xml" => "application/xml",
        _ => "application/octet-stream",
    }
}

pub fn mime_to_format(mime: &str) -> Option<String> {
    let base = mime.split(';').next().unwrap_or(mime).trim().to_lowercase();
    let fmt = match base.as_str() {
        "image/jpeg" | "image/jpg" | "image/pjpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/gif" => "gif",
        "image/bmp" | "image/x-ms-bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/x-icon" | "image/vnd.microsoft.icon" => "ico",
        "image/svg+xml" => "svg",
        "image/jxl" => "jxl",
        "image/heic" | "image/heif" | "image/heic-sequence" | "image/heif-sequence" => "heic",
        "video/mp4" => "mp4",
        "video/x-matroska" | "video/matroska" => "mkv",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "video/x-msvideo" | "video/avi" => "avi",
        "video/x-m4v" => "m4v",
        "video/mpeg" => "mpg",
        "video/mp2t" => "ts",
        "video/x-flv" => "flv",
        "video/3gpp" | "video/3gpp2" => "3gp",
        "video/x-ms-wmv" => "wmv",
        "video/ogg" => "ogv",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/aac" | "audio/aacp" | "audio/x-aac" => "aac",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => "wav",
        "audio/opus" => "opus",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/x-ms-wma" => "wma",
        "audio/aiff" | "audio/x-aiff" => "aiff",
        "application/pdf" => "pdf",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/msword" => "doc",
        "application/vnd.oasis.opendocument.text" => "odt",
        "application/rtf" | "text/rtf" => "rtf",
        "text/plain" => "txt",
        "text/html" | "application/xhtml+xml" => "html",
        "text/markdown" | "text/x-markdown" => "md",
        "application/epub+zip" => "epub",
        "application/x-latex" | "text/x-tex" => "latex",
        "application/zip" | "application/x-zip-compressed" => "zip",
        "application/x-7z-compressed" => "7z",
        "application/x-tar" => "tar",
        "application/gzip" | "application/x-gzip" => "gz",
        "application/x-bzip2" => "bz2",
        "application/x-xz" => "xz",
        "application/vnd.rar" | "application/x-rar-compressed" => "rar",
        "application/json" => "json",
        "text/csv" => "csv",
        "application/xml" | "text/xml" => "xml",
        "application/x-msdownload" | "application/vnd.microsoft.portable-executable" => "exe",
        "application/x-msi" => "msi",
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" | "audio/mpegurl" => "m3u8",
        _ => return None,
    };
    Some(fmt.to_string())
}

/// Detect file format from leading bytes (magic signatures) alone.
pub fn detect_from_bytes(head: &[u8], declared_ext: Option<&str>) -> Option<(String, bool)> {
    let ext_low = declared_ext.map(normalize_format_id);

    // Images
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("jpg".into(), false));
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        let is_apng = head.windows(4).any(|w| w == b"acTL");
        return Some(("png".into(), is_apng));
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        let is_anim = head.windows(4).any(|w| w == b"ANIM")
            || (head.len() >= 21 && &head[12..16] == b"VP8X" && (head[20] & 0x02) != 0);
        return Some(("webp".into(), is_anim));
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        // GIF animation detection is checked more thoroughly on the full file if needed;
        // here we conservatively sniff for multiple image descriptors (0x2C) or NETSCAPE2.0.
        let is_anim = head.windows(11).any(|w| w == b"NETSCAPE2.0");
        return Some(("gif".into(), is_anim));
    }
    if head.len() >= 14 && &head[0..2] == b"BM" {
        // Confirm reserved bytes are 0 to avoid false positives on plain text starting with "BM"
        if &head[6..10] == &[0, 0, 0, 0] {
            return Some(("bmp".into(), false));
        }
    }
    if head.starts_with(&[b'I', b'I', 0x2A, 0x00]) || head.starts_with(&[b'M', b'M', 0x00, 0x2A]) {
        return Some(("tiff".into(), false));
    }
    if head.starts_with(&[0x00, 0x00, 0x01, 0x00]) && head.len() >= 6 {
        let count = u16::from_le_bytes([head[4], head[5]]);
        if (1..=64).contains(&count) {
            return Some(("ico".into(), false));
        }
    }
    if head.starts_with(&[0xFF, 0x0A])
        || head.starts_with(&[
            0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A,
        ])
    {
        return Some(("jxl".into(), false));
    }

    // ISO BMFF / ftyp box (MP4, MOV, M4A, M4V, AVIF, HEIC, 3GP)
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        let brand = String::from_utf8_lossy(&head[8..12]).to_lowercase();
        let compat = if head.len() >= 32 {
            String::from_utf8_lossy(&head[16..head.len().min(64)]).to_lowercase()
        } else {
            String::new()
        };
        if brand == "avif" || brand == "avis" || compat.contains("avif") {
            return Some(("avif".into(), brand == "avis"));
        }
        if matches!(
            brand.as_str(),
            "heic" | "heix" | "hevc" | "hevx" | "mif1" | "msf1" | "heif"
        ) {
            if compat.contains("heic")
                || compat.contains("heix")
                || brand.starts_with("he")
                || ext_low.as_deref() == Some("heic")
            {
                return Some(("heic".into(), brand == "msf1"));
            }
            if compat.contains("avif") {
                return Some(("avif".into(), false));
            }
            return Some(("heic".into(), false));
        }
        if brand.starts_with("qt") {
            return Some(("mov".into(), false));
        }
        if brand.starts_with("m4a") || brand == "m4b " {
            return Some(("m4a".into(), false));
        }
        if brand == "m4v " {
            return Some(("m4v".into(), false));
        }
        if brand.starts_with("3gp") || brand.starts_with("3g2") {
            return Some(("3gp".into(), false));
        }
        if matches!(
            ext_low.as_deref(),
            Some("m4a") | Some("alac") | Some("mov") | Some("m4v")
        ) {
            return Some((ext_low.unwrap(), false));
        }
        return Some(("mp4".into(), false));
    }

    // RIFF containers (WAV, AVI)
    if head.len() >= 12 && &head[0..4] == b"RIFF" {
        if &head[8..12] == b"WAVE" {
            return Some(("wav".into(), false));
        }
        if &head[8..12] == b"AVI " {
            return Some(("avi".into(), false));
        }
    }
    if head.len() >= 12 && &head[0..4] == b"FORM" && &head[8..12] == b"AIFF" {
        return Some(("aiff".into(), false));
    }

    // Matroska / WebM EBML header
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        let slice = &head[..head.len().min(128)];
        if slice.windows(4).any(|w| w == b"webm") {
            return Some(("webm".into(), false));
        }
        return Some(("mkv".into(), false));
    }

    // Audio
    if head.starts_with(b"fLaC") {
        return Some(("flac".into(), false));
    }
    if head.starts_with(b"ID3")
        || (head.len() >= 2 && head[0] == 0xFF && (head[1] & 0xE0) == 0xE0)
    {
        if head.len() >= 2 && head[0] == 0xFF && (head[1] & 0xF6) == 0xF0 {
            return Some(("aac".into(), false));
        }
        return Some(("mp3".into(), false));
    }
    if head.starts_with(b"OggS") {
        if head.windows(8).any(|w| w == b"OpusHead") {
            return Some(("opus".into(), false));
        }
        if head.windows(7).any(|w| w == b"\x01vorbis") {
            return Some(("ogg".into(), false));
        }
        if head.windows(7).any(|w| w == b"\x80theora") {
            return Some(("ogv".into(), false));
        }
        if ext_low.as_deref() == Some("opus") {
            return Some(("opus".into(), false));
        }
        return Some(("ogg".into(), false));
    }

    // Video containers
    if head.starts_with(b"FLV\x01") {
        return Some(("flv".into(), false));
    }
    if head.starts_with(&[0x00, 0x00, 0x01, 0xBA]) || head.starts_with(&[0x00, 0x00, 0x01, 0xB3]) {
        return Some(("mpg".into(), false));
    }
    if head.len() >= 377 && head[0] == 0x47 && head[188] == 0x47 && head[376] == 0x47 {
        return Some(("ts".into(), false));
    }
    if head.starts_with(&[
        0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE,
        0x6C,
    ]) {
        if ext_low.as_deref() == Some("wmv") {
            return Some(("wmv".into(), false));
        }
        return Some(("wma".into(), false));
    }

    // Documents
    if head.starts_with(b"%PDF-") {
        return Some(("pdf".into(), false));
    }
    if head.starts_with(b"{\\rtf") {
        return Some(("rtf".into(), false));
    }
    if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        // OLE2 Compound File (legacy .doc, .xls, .ppt, .msi)
        return match ext_low.as_deref() {
            Some("xls") => Some(("xls".into(), false)),
            Some("ppt") => Some(("ppt".into(), false)),
            Some("msi") => Some(("msi".into(), false)),
            _ => Some(("doc".into(), false)),
        };
    }

    // Archives
    if head.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Some(("7z".into(), false));
    }
    if head.starts_with(b"Rar!\x1A\x07") {
        return Some(("rar".into(), false));
    }
    if head.starts_with(&[0x1F, 0x8B]) {
        if matches!(ext_low.as_deref(), Some("tar.gz") | Some("tgz")) {
            return Some(("tar.gz".into(), false));
        }
        return Some(("gz".into(), false));
    }
    if head.starts_with(b"BZh") && head.len() >= 4 && (b'1'..=b'9').contains(&head[3]) {
        if matches!(ext_low.as_deref(), Some("tar.bz2") | Some("tbz2")) {
            return Some(("tar.bz2".into(), false));
        }
        return Some(("bz2".into(), false));
    }
    if head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00]) {
        if matches!(ext_low.as_deref(), Some("tar.xz") | Some("txz")) {
            return Some(("tar.xz".into(), false));
        }
        return Some(("xz".into(), false));
    }
    if head.len() >= 262 && &head[257..262] == b"ustar" {
        return Some(("tar".into(), false));
    }
    // ZIP / ZIP-based formats (DOCX, ODT, EPUB, XLSX, PPTX)
    if head.starts_with(&[b'P', b'K', 0x03, 0x04])
        || head.starts_with(&[b'P', b'K', 0x05, 0x06])
        || head.starts_with(&[b'P', b'K', 0x07, 0x08])
    {
        if let Some(ref e) = ext_low {
            if matches!(
                e.as_str(),
                "docx" | "odt" | "epub" | "xlsx" | "pptx" | "ods" | "odp"
            ) {
                return Some((e.clone(), false));
            }
        }
        return Some(("zip".into(), false));
    }

    // Windows PE executable / DLL
    if head.starts_with(b"MZ") {
        if ext_low.as_deref() == Some("dll") {
            return Some(("dll".into(), false));
        }
        return Some(("exe".into(), false));
    }

    // Text-based markup formats (SVG, HTML, XML, JSON, Markdown, LaTeX)
    if let Ok(text) = std::str::from_utf8(&head[..head.len().min(4096)]) {
        let trimmed = text.trim_start_matches('\u{feff}').trim_start();
        let low = trimmed.to_lowercase();
        if low.starts_with("<svg")
            || (low.starts_with("<?xml") && low.contains("<svg"))
            || (low.starts_with("<!doctype svg"))
        {
            return Some(("svg".into(), false));
        }
        if low.starts_with("<!doctype html") || low.starts_with("<html") {
            return Some(("html".into(), false));
        }
        if low.starts_with("#extm3u") {
            return Some(("m3u8".into(), false));
        }
        if low.starts_with("<?xml") {
            if ext_low.as_deref() == Some("svg") {
                return Some(("svg".into(), false));
            }
            return Some(("xml".into(), false));
        }
        if (trimmed.starts_with("\\documentclass") || trimmed.starts_with("\\begin{document}"))
            && ext_low.as_deref() != Some("txt")
        {
            return Some(("latex".into(), false));
        }
        if matches!(ext_low.as_deref(), Some("md") | Some("json") | Some("csv") | Some("txt") | Some("latex")) {
            return Some((ext_low.unwrap(), false));
        }
    }

    None
}

/// Check ZIP archive internal structure to accurately distinguish DOCX / ODT / EPUB from plain ZIP.
fn refine_zip_container(path: &Path, fallback: &str) -> String {
    let Ok(file) = File::open(path) else {
        return fallback.to_string();
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return fallback.to_string();
    };
    let mut has_word_doc = false;
    let mut has_excel = false;
    let mut has_ppt = false;
    let mut is_epub = false;
    let mut is_odt = false;
    for i in 0..archive.len().min(64) {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().to_lowercase();
        if name == "word/document.xml" {
            has_word_doc = true;
            break;
        }
        if name == "xl/workbook.xml" {
            has_excel = true;
            break;
        }
        if name == "ppt/presentation.xml" {
            has_ppt = true;
            break;
        }
        if name == "mimetype" {
            let mut buf = String::new();
            let _ = entry.take(128).read_to_string(&mut buf);
            let mt = buf.trim().to_lowercase();
            if mt == "application/epub+zip" {
                is_epub = true;
                break;
            }
            if mt == "application/vnd.oasis.opendocument.text" {
                is_odt = true;
                break;
            }
        }
    }
    if has_word_doc {
        "docx".into()
    } else if has_excel {
        "xlsx".into()
    } else if has_ppt {
        "pptx".into()
    } else if is_epub {
        "epub".into()
    } else if is_odt {
        "odt".into()
    } else {
        fallback.to_string()
    }
}

/// Inspect a GIF file for multiple image descriptor frames (to know accurately if it's animated).
fn gif_has_multiple_frames(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    if bytes.len() < 14 || (!bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a")) {
        return false;
    }
    // Check via `image::codecs::gif::GifDecoder` via std::io::Cursor
    if let Ok(dec) = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&bytes)) {
        use image::AnimationDecoder;
        let mut frames = dec.into_frames();
        if frames.next().is_some() && frames.next().is_some() {
            return true;
        }
        return false;
    }
    bytes.windows(11).any(|w| w == b"NETSCAPE2.0")
}

/// Detect the real format of a local file using signature bytes, container inspection, MIME hint,
/// and extension (flagging mismatches such as a PNG renamed to `photo.jpg`).
pub fn detect_file_format(path: &Path, mime_hint: Option<&str>) -> Result<DetectedFormat, String> {
    if !path.is_file() {
        return Err(format!("File does not exist: {}", path.display()));
    }
    let meta = std::fs::metadata(path).map_err(|e| format!("Failed reading file metadata: {e}"))?;
    if meta.len() == 0 {
        return Err("File is empty (0 bytes).".to_string());
    }

    let declared_ext = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(extract_compound_extension);

    let mut file = File::open(path).map_err(|e| format!("Failed opening file: {e}"))?;
    let mut head = vec![0u8; 8192.min(meta.len() as usize)];
    let n = file.read(&mut head).map_err(|e| format!("Failed reading file header: {e}"))?;
    head.truncate(n);

    let mut notes = Vec::new();
    let (mut format, mut detected_by, mut is_animated) =
        if let Some((sig_fmt, anim)) = detect_from_bytes(&head, declared_ext.as_deref()) {
            (sig_fmt, "signature".to_string(), anim)
        } else if let Some(mime_fmt) = mime_hint.and_then(mime_to_format) {
            (mime_fmt, "mime".to_string(), false)
        } else if let Some(ref ext) = declared_ext {
            (ext.clone(), "extension".to_string(), false)
        } else {
            ("bin".to_string(), "unknown".to_string(), false)
        };

    // Refine ZIP-based office/ebook containers (DOCX, ODT, EPUB, XLSX, PPTX).
    if matches!(
        format.as_str(),
        "zip" | "docx" | "odt" | "epub" | "xlsx" | "pptx"
    ) && head.starts_with(&[b'P', b'K'])
    {
        let refined = refine_zip_container(path, &format);
        if refined != format {
            format = refined;
            detected_by = "container_probe".to_string();
        }
    }

    // Refine GIF animation count reliably on moderate-sized files (< 50 MB).
    if format == "gif" && meta.len() <= 50 * 1024 * 1024 {
        is_animated = gif_has_multiple_frames(path);
    }

    // Check if the declared filename extension disagrees with the detected signature format.
    let extension_mismatch = if let (Some(ref ext), true) =
        (&declared_ext, detected_by == "signature" || detected_by == "container_probe")
    {
        let mismatch = ext != &format
            && !(ext == "tar.gz" && format == "gz")
            && !(ext == "tar.bz2" && format == "bz2")
            && !(ext == "tar.xz" && format == "xz")
            && !(ext == "alac" && format == "m4a")
            && !(ext == "m4v" && format == "mp4")
            && !(ext == "mov" && format == "mp4")
            && !(ext == "ts" && format == "mpg")
            && !(ext == "wmv" && format == "wma");
        if mismatch {
            notes.push(format!(
                "Extension is '.{ext}', but actual file signature is {} ({}).",
                display_name_for_format(&format),
                format.to_uppercase()
            ));
        }
        mismatch
    } else {
        false
    };

    let category = category_for_format(&format);
    let mime = mime_for_format(&format).to_string();
    let display_name = display_name_for_format(&format);

    Ok(DetectedFormat {
        format,
        category,
        mime,
        display_name,
        detected_by,
        extension_mismatch,
        declared_extension: declared_ext,
        is_animated,
        notes,
    })
}

/// Detect format for a remote HTTP response given headers, URL filename, and optional leading bytes.
pub fn detect_remote_format(
    filename_hint: Option<&str>,
    content_type: Option<&str>,
    head_bytes: Option<&[u8]>,
) -> DetectedFormat {
    let declared_ext = filename_hint.and_then(extract_compound_extension);
    let mime_fmt = content_type.and_then(mime_to_format);
    let sig = head_bytes.and_then(|b| detect_from_bytes(b, declared_ext.as_deref()));

    let (format, detected_by, is_animated) = if let Some((f, anim)) = sig {
        (f, "signature", anim)
    } else if let Some(f) = mime_fmt {
        (f, "mime", false)
    } else if let Some(ref f) = declared_ext {
        (f.clone(), "extension", false)
    } else {
        ("bin".to_string(), "unknown", false)
    };

    let extension_mismatch = declared_ext
        .as_deref()
        .is_some_and(|ext| {
            detected_by == "signature"
                && ext != format
                && !(ext == "tar.gz" && format == "gz")
                && !(ext == "tar.bz2" && format == "bz2")
                && !(ext == "tar.xz" && format == "xz")
                && !(ext == "alac" && format == "m4a")
        });

    let mut notes = Vec::new();
    if extension_mismatch {
        if let Some(ref ext) = declared_ext {
            notes.push(format!(
                "URL/filename suggests '.{ext}', but server payload signature is {}.",
                format.to_uppercase()
            ));
        }
    }

    DetectedFormat {
        category: category_for_format(&format),
        mime: mime_for_format(&format).to_string(),
        display_name: display_name_for_format(&format),
        format,
        detected_by: detected_by.to_string(),
        extension_mismatch,
        declared_extension: declared_ext,
        is_animated,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_real_signature_despite_wrong_extension() {
        let png_bytes = [
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];
        let tmp = tempfile::tempdir().unwrap();
        let fake_jpg = tmp.path().join("photo.jpg");
        std::fs::write(&fake_jpg, &png_bytes).unwrap();
        let det = detect_file_format(&fake_jpg, None).unwrap();
        assert_eq!(det.format, "png");
        assert_eq!(det.category, FileCategory::Image);
        assert!(det.extension_mismatch);
        assert_eq!(det.detected_by, "signature");
    }

    #[test]
    fn detects_compound_archive_and_svg_and_pdf() {
        assert_eq!(
            extract_compound_extension("https://example.org/backup.tar.gz?token=1").as_deref(),
            Some("tar.gz")
        );
        let svg = br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"></svg>"#;
        assert_eq!(detect_from_bytes(svg, None).unwrap().0, "svg");
        assert_eq!(detect_from_bytes(b"%PDF-1.7\n", None).unwrap().0, "pdf");
        assert_eq!(
            detect_from_bytes(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C], None)
                .unwrap()
                .0,
            "7z"
        );
        assert_eq!(detect_from_bytes(b"fLaC\x00\x00", None).unwrap().0, "flac");
    }
}
