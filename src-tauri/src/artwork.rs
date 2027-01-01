//! Artwork fetching, decoding, strict Audio-mode eligibility checks, 1:1 square validation,
//! resizing, playlist-collage filtering, and atomic disk caching (no SHA-256 sidecar files).

use crate::constants::USER_AGENT;
use crate::paths::get_artwork_cache_dir;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ArtworkAsset {
    pub data: Vec<u8>,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub source_sha256: String,
    pub cache_path: Option<PathBuf>,
}

/// Priority classification for artwork sources.
/// In Audio mode, only validated official music sources (variants 1..=5) are eligible.
/// `OrdinaryVideoThumbnail` must NEVER be used as album, playlist, release, or channel artwork in Audio mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ArtworkSourceKind {
    OfficialAlbumArt = 1,
    OfficialPlaylistArt = 2,
    OfficialArtistChannelArt = 3,
    OfficialArtTrackArt = 4,
    VerifiedCatalogueSquareArt = 5,
    OrdinaryVideoThumbnail = 99,
}

impl ArtworkSourceKind {
    /// Whether this source kind is eligible to become Audio-mode album/release/track artwork.
    /// Channel avatars (`OfficialArtistChannelArt`) are handled separately for channel folders only.
    pub fn is_eligible_for_release_or_track_audio(self) -> bool {
        matches!(
            self,
            Self::OfficialAlbumArt
                | Self::OfficialPlaylistArt
                | Self::OfficialArtTrackArt
                | Self::VerifiedCatalogueSquareArt
        )
    }

    /// Whether this source kind is eligible for a channel/artist root folder icon.
    pub fn is_eligible_for_channel_folder(self) -> bool {
        matches!(self, Self::OfficialArtistChannelArt)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OfficialAlbumArt => "official_album_art",
            Self::OfficialPlaylistArt => "official_playlist_art",
            Self::OfficialArtistChannelArt => "official_artist_channel_art",
            Self::OfficialArtTrackArt => "official_art_track",
            Self::VerifiedCatalogueSquareArt => "verified_catalogue_square",
            Self::OrdinaryVideoThumbnail => "ordinary_video_thumbnail",
        }
    }
}

/// Detect ordinary YouTube video thumbnail hosts/URLs (16:9 frames, never official album covers)
/// and wide YouTube channel banners (`fcrop64`).
pub fn is_ordinary_video_thumbnail_url(url: &str) -> bool {
    let low = url.trim().to_lowercase();
    if low.is_empty() {
        return false;
    }
    if low.contains("fcrop64") {
        return true;
    }
    if low.contains("i.ytimg.com")
        || low.contains("img.youtube.com")
        || low.contains("i1.ytimg.com")
        || low.contains("i2.ytimg.com")
        || low.contains("i3.ytimg.com")
        || low.contains("i4.ytimg.com")
        || low.contains("i9.ytimg.com")
    {
        return true;
    }
    // Check explicit Google CDN non-square sizing params like `=w320-h180-l90-rj`.
    if (low.contains("yt3.googleusercontent.com")
        || low.contains("lh3.googleusercontent.com")
        || low.contains("yt3.ggpht.com"))
        && has_non_square_google_size_param(&low)
    {
        return true;
    }
    false
}

/// Parse `=w<W>-h<H>...` on Google/YouTube CDN URLs; returns Some((w, h)) when both are present.
pub fn parse_google_cdn_dims(url: &str) -> Option<(u32, u32)> {
    let (_base, params) = url.trim().rsplit_once('=')?;
    let mut w: Option<u32> = None;
    let mut h: Option<u32> = None;
    for token in params.split('-') {
        if let Some(rest) = token.strip_prefix('w') {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                w = rest.parse::<u32>().ok();
            }
        } else if let Some(rest) = token.strip_prefix('h') {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                h = rest.parse::<u32>().ok();
            }
        }
    }
    match (w, h) {
        (Some(width), Some(height)) if width > 0 && height > 0 => Some((width, height)),
        _ => None,
    }
}

pub fn is_square_aspect(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let ratio = (width.max(height) as f64) / (width.min(height) as f64);
    ratio <= 1.12
}

fn has_non_square_google_size_param(low_url: &str) -> bool {
    parse_google_cdn_dims(low_url).is_some_and(|(w, h)| !is_square_aspect(w, h))
}

/// Strict Audio-mode eligibility check combining source classification and URL sanity.
pub fn is_audio_artwork_source_eligible(url: &str, kind: ArtworkSourceKind) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !kind.is_eligible_for_release_or_track_audio() {
        return false;
    }
    if detect_is_likely_playlist_collage(Some(trimmed)) {
        return false;
    }
    if is_ordinary_video_thumbnail_url(trimmed) {
        return false;
    }
    true
}

/// Classify a known URL heuristically when caller only has a URL and knows whether it came
/// from a verified ATV track or a validated YouTube Music catalogue song entry.
pub fn classify_audio_artwork_url(url: &str, from_verified_atv: bool) -> ArtworkSourceKind {
    let low = url.trim().to_lowercase();
    if low.is_empty() || is_ordinary_video_thumbnail_url(&low) {
        return ArtworkSourceKind::OrdinaryVideoThumbnail;
    }
    if low.contains("i.scdn.co") || low.contains("coverartarchive.org") {
        return ArtworkSourceKind::OfficialAlbumArt;
    }
    if low.contains("mzstatic.com") {
        return ArtworkSourceKind::VerifiedCatalogueSquareArt;
    }
    if from_verified_atv
        && (low.contains("yt3.googleusercontent.com")
            || low.contains("lh3.googleusercontent.com")
            || low.contains("yt3.ggpht.com"))
    {
        return ArtworkSourceKind::OfficialArtTrackArt;
    }
    if low.contains("yt3.googleusercontent.com")
        || low.contains("lh3.googleusercontent.com")
        || low.contains("yt3.ggpht.com")
    {
        // Only square Google CDN covers from official catalogue entries qualify.
        if let Some((w, h)) = parse_google_cdn_dims(&low) {
            if is_square_aspect(w, h) {
                return ArtworkSourceKind::VerifiedCatalogueSquareArt;
            }
        }
        return ArtworkSourceKind::OrdinaryVideoThumbnail;
    }
    ArtworkSourceKind::OrdinaryVideoThumbnail
}

pub fn detect_is_likely_playlist_collage(url: Option<&str>) -> bool {
    let Some(u) = url else { return false };
    let low = u.to_lowercase();
    low.contains("mosaic.scdn.co") || low.contains("playlist-cover")
}

/// Upgrade genuinely square Google/YouTube Music thumbnail URLs (e.g. `=w120-h120-l90-rj`,
/// `=w544-h544-l90-rj`, `=s900-...`) to high-resolution square artwork (`=w1200-h1200-l90-rj`).
/// Leaves 16:9 `i.ytimg.com` URLs, wide `fcrop64` banners, and non-square `w320-h180` thumbnails untouched.
pub fn upgrade_ytm_square_artwork_url(url: &str) -> String {
    let trimmed = url.trim();
    let low = trimmed.to_lowercase();
    if !(low.contains("yt3.googleusercontent.com")
        || low.contains("lh3.googleusercontent.com")
        || low.contains("yt3.ggpht.com"))
    {
        return trimmed.to_string();
    }
    if let Some((base, params)) = trimmed.rsplit_once('=') {
        // Leave banner crop URLs untouched (`fcrop64` indicates wide channel banner)
        if params.contains("fcrop64") {
            return trimmed.to_string();
        }
        // Only rewrite sizing directives that are ALREADY near-square (`w` ~= `h`)!
        if let Some((w, h)) = parse_google_cdn_dims(trimmed) {
            if is_square_aspect(w, h) {
                return format!("{base}=w1200-h1200-l90-rj");
            }
            return trimmed.to_string();
        }
        if params.starts_with('s') {
            let digits: String = params[1..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                return format!("{base}=s1200-c-k-c0x00ffffff-no-rj");
            }
        }
    }
    trimmed.to_string()
}

/// Compute SHA-256 hex digest in memory (used only for artwork cache key derivation —
/// no `.sha256` sidecar files are written to disk for thumbnails).
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Crop an image from the exact center into a 1:1 square. Never stretches or distorts.
pub fn crop_center_square(img: &DynamicImage) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w == h {
        return img.clone();
    }
    let side = w.min(h);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    img.crop_imm(x, y, side, side)
}

/// Write bytes atomically via temp file + rename to prevent partial artwork files.
pub fn atomic_write_bytes(target: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating dir: {e}"))?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        target.file_name().and_then(|n| n.to_str()).unwrap_or("art"),
        uuid::Uuid::new_v4().simple()
    );
    let tmp = target
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(tmp_name);
    std::fs::write(&tmp, data).map_err(|e| format!("Failed writing temp file: {e}"))?;
    if std::fs::rename(&tmp, target).is_err() {
        if let Err(e) = std::fs::copy(&tmp, target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Failed replacing {}: {e}", target.display()));
        }
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

pub const MAX_DIRECT_THUMBNAIL_BYTES: usize = 15 * 1024 * 1024;

pub struct ArtworkManager {
    client: reqwest::Client,
    cache_dir: PathBuf,
    max_size_px: u32,
    timeout_secs: u64,
}

impl ArtworkManager {
    pub fn new(max_size_px: u32, timeout_secs: u64, cache_dir: Option<PathBuf>) -> Self {
        let dir = cache_dir.unwrap_or_else(get_artwork_cache_dir);
        let _ = std::fs::create_dir_all(&dir);
        let timeout = timeout_secs.max(5);
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(timeout))
            .build()
            .unwrap_or_default();
        Self {
            client,
            cache_dir: dir,
            max_size_px: max_size_px.clamp(300, 3000),
            timeout_secs: timeout,
        }
    }

    /// Fetch, safety-validate, and decode the source thumbnail for an explicit `DirectSourceAudio`
    /// job. This is an intentional exception to the strict 1:1 catalogue-artwork rules: ordinary
    /// 16:9 YouTube thumbnails are accepted and their original aspect ratio is preserved.
    pub async fn fetch_direct_source_thumbnail(&self, url: &str) -> Result<ArtworkAsset, String> {
        self.fetch_direct_source_thumbnail_inner(url, false).await
    }

    async fn fetch_direct_source_thumbnail_inner(
        &self,
        url: &str,
        allow_local_network: bool,
    ) -> Result<ArtworkAsset, String> {
        let target = url.trim();
        if target.is_empty() {
            return Err("Source thumbnail URL is empty.".to_string());
        }
        let parsed = crate::universal_resolver::validate_url_safety(target, allow_local_network)?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("Thumbnail URL with embedded credentials is not allowed.".to_string());
        }

        let key = sha256_bytes(format!("direct_src:{target}").as_bytes());
        let img_file = self.cache_dir.join(format!("{key}.img"));
        let mime_file = self.cache_dir.join(format!("{key}.mime"));

        if img_file.is_file() && mime_file.is_file() {
            if let Ok(bytes) = std::fs::read(&img_file) {
                let mime_hint = std::fs::read_to_string(&mime_file).ok();
                if let Ok(asset) = self.validate_direct_thumbnail_bytes(
                    &bytes,
                    mime_hint.as_deref(),
                    Some(img_file.clone()),
                ) {
                    return Ok(asset);
                }
                let _ = std::fs::remove_file(&img_file);
                let _ = std::fs::remove_file(&mime_file);
            }
        }

        let safe_client = crate::universal_resolver::build_safe_http_client(
            self.timeout_secs.min(30),
            allow_local_network,
        );
        let resp = safe_client
            .get(target)
            .header("Accept", "image/jpeg,image/png,image/webp,image/*;q=0.8")
            .send()
            .await
            .map_err(|e| format!("Failed downloading source thumbnail: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "Source thumbnail returned HTTP {}.",
                resp.status().as_u16()
            ));
        }
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.split(';').next().unwrap_or(s).trim().to_ascii_lowercase());
        if let Some(ref ct) = content_type {
            if ct.starts_with("text/")
                || ct.contains("html")
                || ct.contains("json")
                || ct.contains("xml")
                || ct.contains("javascript")
            {
                return Err(format!(
                    "Source thumbnail response was not an image (Content-Type: {ct})."
                ));
            }
        }
        if let Some(len) = resp.content_length() {
            if len > MAX_DIRECT_THUMBNAIL_BYTES as u64 {
                return Err(format!(
                    "Source thumbnail exceeds {} MB size limit.",
                    MAX_DIRECT_THUMBNAIL_BYTES / (1024 * 1024)
                ));
            }
        }

        use futures_util::StreamExt;
        let mut stream = resp.bytes_stream();
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|e| format!("Error reading thumbnail bytes: {e}"))?;
            if buf.len().saturating_add(bytes.len()) > MAX_DIRECT_THUMBNAIL_BYTES {
                return Err(format!(
                    "Source thumbnail exceeds {} MB size limit.",
                    MAX_DIRECT_THUMBNAIL_BYTES / (1024 * 1024)
                ));
            }
            buf.extend_from_slice(&bytes);
        }

        let mut asset =
            self.validate_direct_thumbnail_bytes(&buf, content_type.as_deref(), None)?;
        let _ = atomic_write_bytes(&img_file, &asset.data);
        let _ = atomic_write_bytes(&mime_file, asset.mime_type.as_bytes());
        asset.cache_path = Some(img_file);
        Ok(asset)
    }

    /// Validate raw source-thumbnail bytes while preserving the original aspect ratio (never cropping
    /// 16:9 YouTube video thumbnails into a square). Rejects HTML error pages, corrupt bytes,
    /// unsupported formats, tiny images (< 64px), and payloads larger than 15 MB.
    pub fn validate_direct_thumbnail_bytes(
        &self,
        raw: &[u8],
        content_type: Option<&str>,
        cache_path: Option<PathBuf>,
    ) -> Result<ArtworkAsset, String> {
        if raw.len() < 128 {
            return Err("Source thumbnail file is empty or too small.".to_string());
        }
        if raw.len() > MAX_DIRECT_THUMBNAIL_BYTES {
            return Err(format!(
                "Source thumbnail exceeds {} MB size limit.",
                MAX_DIRECT_THUMBNAIL_BYTES / (1024 * 1024)
            ));
        }
        if let Some(ct) = content_type {
            let low = ct.trim().to_ascii_lowercase();
            if low.starts_with("text/") || low.contains("html") || low.contains("json") {
                return Err(format!(
                    "Source thumbnail returned unsupported Content-Type ({low})."
                ));
            }
        }
        let head_str = String::from_utf8_lossy(&raw[..raw.len().min(64)])
            .trim_start()
            .to_ascii_lowercase();
        if head_str.starts_with("<!doctype")
            || head_str.starts_with("<html")
            || head_str.starts_with("<?xml")
            || head_str.starts_with("<svg")
        {
            return Err("Source thumbnail response was HTML/XML instead of a raster image.".into());
        }
        let detected = image::guess_format(raw)
            .map_err(|_| "Source thumbnail bytes are not a supported image format.".to_string())?;
        if !matches!(
            detected,
            ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif | ImageFormat::Bmp
        ) {
            return Err(format!(
                "Unsupported source thumbnail image format ({detected:?})."
            ));
        }
        let img = image::load_from_memory(raw)
            .map_err(|e| format!("Failed to decode source thumbnail image: {e}"))?;
        let (orig_w, orig_h) = (img.width(), img.height());
        if orig_w < 64 || orig_h < 64 {
            return Err(format!(
                "Source thumbnail dimensions are too small ({orig_w}x{orig_h})."
            ));
        }

        let is_jpeg_or_png = matches!(detected, ImageFormat::Jpeg | ImageFormat::Png);
        let oversized = orig_w.max(orig_h) > self.max_size_px;
        if is_jpeg_or_png && !oversized {
            let mime = match detected {
                ImageFormat::Png => "image/png",
                _ => "image/jpeg",
            };
            return Ok(ArtworkAsset {
                source_sha256: sha256_bytes(raw),
                data: raw.to_vec(),
                mime_type: mime.to_string(),
                width: orig_w,
                height: orig_h,
                cache_path,
            });
        }

        // Preserve exact aspect ratio (`resize` fits within max_size_px without cropping or stretching).
        let resized = if oversized {
            img.resize(self.max_size_px, self.max_size_px, FilterType::Lanczos3)
        } else {
            img
        };
        let mut out = Cursor::new(Vec::new());
        let keep_png = matches!(detected, ImageFormat::Png);
        let (mime, format) = if keep_png {
            ("image/png", ImageFormat::Png)
        } else {
            ("image/jpeg", ImageFormat::Jpeg)
        };
        if format == ImageFormat::Jpeg {
            let rgb = resized.to_rgb8();
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
            enc.encode_image(&rgb)
                .map_err(|e| format!("Failed encoding thumbnail JPEG: {e}"))?;
        } else {
            resized
                .write_to(&mut out, ImageFormat::Png)
                .map_err(|e| format!("Failed encoding thumbnail PNG: {e}"))?;
        }
        let final_bytes = out.into_inner();
        Ok(ArtworkAsset {
            source_sha256: sha256_bytes(&final_bytes),
            data: final_bytes,
            mime_type: mime.to_string(),
            width: resized.width(),
            height: resized.height(),
            cache_path,
        })
    }

    /// Fetch and validate an artwork URL or local file, always enforcing a square 1:1 result
    /// (center-cropped if rectangular, never stretched, never upscaled).
    pub async fn fetch_and_validate(&self, url_or_path: &str) -> Option<ArtworkAsset> {
        self.fetch_and_validate_inner(url_or_path, true).await
    }

    /// Fetch and validate an artwork image while preserving its original aspect ratio (if caller
    /// explicitly opts out of square enforcement — e.g. diagnostics).
    pub async fn fetch_and_validate_raw(&self, url_or_path: &str) -> Option<ArtworkAsset> {
        self.fetch_and_validate_inner(url_or_path, false).await
    }

    /// Try prioritized artwork sources in order; returns the first valid square artwork asset.
    /// Used by Video mode or general artwork consumers.
    pub async fn fetch_best_square(
        &self,
        sources: &[(String, ArtworkSourceKind)],
    ) -> Option<(ArtworkAsset, ArtworkSourceKind)> {
        let mut ordered: Vec<&(String, ArtworkSourceKind)> = sources
            .iter()
            .filter(|(u, _)| !u.trim().is_empty() && !detect_is_likely_playlist_collage(Some(u)))
            .collect();
        ordered.sort_by_key(|(_, kind)| *kind);
        for (url, kind) in ordered {
            let upgraded = upgrade_ytm_square_artwork_url(url);
            if let Some(asset) = self.fetch_and_validate(&upgraded).await {
                return Some((asset, *kind));
            }
            if upgraded != *url {
                if let Some(asset) = self.fetch_and_validate(url).await {
                    return Some((asset, *kind));
                }
            }
        }
        None
    }

    /// Strict Audio-mode album/release/track artwork fetcher.
    /// - Rejects `OrdinaryVideoThumbnail`, `OfficialArtistChannelArt`, collages, `i.ytimg.com`,
    ///   `fcrop64` banners, and non-square images (`max/min > 1.12`).
    /// - Never center-crops a 16:9 video thumbnail into album artwork.
    pub async fn fetch_best_audio_artwork(
        &self,
        sources: &[(String, ArtworkSourceKind)],
    ) -> Option<(ArtworkAsset, ArtworkSourceKind)> {
        let mut ordered: Vec<&(String, ArtworkSourceKind)> = sources
            .iter()
            .filter(|(u, kind)| is_audio_artwork_source_eligible(u, *kind))
            .collect();
        ordered.sort_by_key(|(_, kind)| *kind);
        for (url, kind) in ordered {
            let upgraded = upgrade_ytm_square_artwork_url(url);
            if let Some(asset) = self.fetch_and_validate_strict_square(&upgraded).await {
                return Some((asset, *kind));
            }
            if upgraded != *url {
                if let Some(asset) = self.fetch_and_validate_strict_square(url).await {
                    return Some((asset, *kind));
                }
            }
        }
        None
    }

    /// Strict square fetch for channel/artist avatars (rejects `i.ytimg.com`, banners, and 16:9 frames).
    pub async fn fetch_channel_avatar_square(&self, url: &str) -> Option<ArtworkAsset> {
        let trimmed = url.trim();
        if trimmed.is_empty() || is_ordinary_video_thumbnail_url(trimmed) {
            return None;
        }
        let upgraded = upgrade_ytm_square_artwork_url(trimmed);
        if let Some(asset) = self.fetch_and_validate_strict_square(&upgraded).await {
            return Some(asset);
        }
        if upgraded != trimmed {
            return self.fetch_and_validate_strict_square(trimmed).await;
        }
        None
    }

    /// Fetch and validate an image, strictly rejecting non-square aspect ratios (`max/min > 1.12`).
    pub async fn fetch_and_validate_strict_square(&self, url_or_path: &str) -> Option<ArtworkAsset> {
        self.fetch_and_validate_mode(url_or_path, true, true).await
    }

    async fn fetch_and_validate_inner(
        &self,
        url_or_path: &str,
        force_square: bool,
    ) -> Option<ArtworkAsset> {
        self.fetch_and_validate_mode(url_or_path, force_square, false)
            .await
    }

    async fn fetch_and_validate_mode(
        &self,
        url_or_path: &str,
        force_square: bool,
        reject_non_square: bool,
    ) -> Option<ArtworkAsset> {
        let target = url_or_path.trim();
        if target.is_empty() {
            return None;
        }
        let local = Path::new(target);
        if local.is_file() {
            let bytes = std::fs::read(local).ok()?;
            return self.validate_bytes_mode(
                &bytes,
                Some(local.to_path_buf()),
                force_square,
                reject_non_square,
            );
        }

        let cache_tag = if reject_non_square {
            "strict_sq:"
        } else if force_square {
            "sq:"
        } else {
            "raw:"
        };
        let key = sha256_bytes(format!("{cache_tag}{target}").as_bytes());
        let img_file = self.cache_dir.join(format!("{key}.img"));
        let mime_file = self.cache_dir.join(format!("{key}.mime"));

        if img_file.is_file() && mime_file.is_file() {
            if let Ok(bytes) = std::fs::read(&img_file) {
                if let Some(asset) = self.validate_bytes_mode(
                    &bytes,
                    Some(img_file.clone()),
                    force_square,
                    reject_non_square,
                ) {
                    return Some(asset);
                }
                // Replace corrupted/incomplete cached thumbnail files safely.
                let _ = std::fs::remove_file(&img_file);
                let _ = std::fs::remove_file(&mime_file);
            }
        }

        let resp = self
            .client
            .get(target)
            .header("Accept", "image/*")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        let mut asset = self.validate_bytes_mode(&bytes, None, force_square, reject_non_square)?;
        let _ = atomic_write_bytes(&img_file, &asset.data);
        let _ = atomic_write_bytes(&mime_file, asset.mime_type.as_bytes());
        asset.cache_path = Some(img_file);
        Some(asset)
    }

    /// Validate image bytes with mandatory 1:1 center-crop for audio covers & folder icons.
    /// - Rejects tiny (< 64px) or corrupt images.
    /// - Center-crops rectangular images (e.g. 16:9) without stretching.
    /// - Resizes down proportionally only if exceeding `max_size_px` (never upscales!).
    /// - Preserves PNG transparency when present.
    pub fn validate_bytes(&self, raw: &[u8], cache_path: Option<PathBuf>) -> Option<ArtworkAsset> {
        self.validate_bytes_inner(raw, cache_path, true)
    }

    pub fn validate_bytes_raw(
        &self,
        raw: &[u8],
        cache_path: Option<PathBuf>,
    ) -> Option<ArtworkAsset> {
        self.validate_bytes_inner(raw, cache_path, false)
    }

    pub fn validate_bytes_strict_square(
        &self,
        raw: &[u8],
        cache_path: Option<PathBuf>,
    ) -> Option<ArtworkAsset> {
        self.validate_bytes_mode(raw, cache_path, true, true)
    }

    fn validate_bytes_inner(
        &self,
        raw: &[u8],
        cache_path: Option<PathBuf>,
        force_square: bool,
    ) -> Option<ArtworkAsset> {
        self.validate_bytes_mode(raw, cache_path, force_square, false)
    }

    fn validate_bytes_mode(
        &self,
        raw: &[u8],
        cache_path: Option<PathBuf>,
        force_square: bool,
        reject_non_square: bool,
    ) -> Option<ArtworkAsset> {
        if raw.len() < 128 {
            return None;
        }
        let detected = image::guess_format(raw).ok();
        let img = image::load_from_memory(raw).ok()?;
        let (orig_w, orig_h) = (img.width(), img.height());
        if orig_w < 64 || orig_h < 64 {
            return None;
        }
        if reject_non_square && !is_square_aspect(orig_w, orig_h) {
            return None;
        }

        let is_rect = orig_w != orig_h;
        let cropped = if force_square && is_rect {
            crop_center_square(&img)
        } else {
            img
        };
        if cropped.width() < 64 || cropped.height() < 64 {
            return None;
        }

        let is_jpeg_or_png = matches!(detected, Some(ImageFormat::Jpeg | ImageFormat::Png));
        let oversized = cropped.width().max(cropped.height()) > self.max_size_px;
        let must_reencode = !is_jpeg_or_png || oversized || (force_square && is_rect);

        if !must_reencode {
            let mime = match detected {
                Some(ImageFormat::Png) => "image/png",
                _ => "image/jpeg",
            };
            return Some(ArtworkAsset {
                source_sha256: sha256_bytes(raw),
                data: raw.to_vec(),
                mime_type: mime.to_string(),
                width: orig_w,
                height: orig_h,
                cache_path,
            });
        }

        // Only downscale if larger than max_size_px — never upscale low-resolution artwork!
        let resized = if oversized {
            cropped.resize(self.max_size_px, self.max_size_px, FilterType::Lanczos3)
        } else {
            cropped
        };

        let mut out = Cursor::new(Vec::new());
        let keep_png = matches!(detected, Some(ImageFormat::Png)) && resized.color().has_alpha();
        let (mime, format) = if keep_png {
            ("image/png", ImageFormat::Png)
        } else {
            ("image/jpeg", ImageFormat::Jpeg)
        };
        if format == ImageFormat::Jpeg {
            let rgb = resized.to_rgb8();
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
            enc.encode_image(&rgb).ok()?;
        } else {
            resized.write_to(&mut out, ImageFormat::Png).ok()?;
        }
        let final_bytes = out.into_inner();
        Some(ArtworkAsset {
            source_sha256: sha256_bytes(&final_bytes),
            data: final_bytes,
            mime_type: mime.to_string(),
            width: resized.width(),
            height: resized.height(),
            cache_path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_playlist_collage_tiny_and_corrupt_images() {
        assert!(detect_is_likely_playlist_collage(Some(
            "https://mosaic.scdn.co/640/abc"
        )));
        assert!(!detect_is_likely_playlist_collage(Some(
            "https://i.scdn.co/image/ab67616d0000b273"
        )));

        let mgr = ArtworkManager::new(1200, 10, Some(tempfile::tempdir().unwrap().keep()));
        let tiny = image::RgbaImage::new(32, 32);
        let mut buf = Cursor::new(Vec::new());
        tiny.write_to(&mut buf, ImageFormat::Png).unwrap();
        assert!(mgr.validate_bytes(&buf.into_inner(), None).is_none());

        assert!(mgr
            .validate_bytes(
                b"not an image at all just garbage bytes repeated"
                    .repeat(8)
                    .as_slice(),
                None
            )
            .is_none());
    }

    #[test]
    fn center_crops_16_by_9_to_square_without_upscaling_or_stretching() {
        let mgr = ArtworkManager::new(1200, 10, Some(tempfile::tempdir().unwrap().keep()));
        // Build a 160x90 image with red left/right bars and blue center square (90x90)
        let img = image::RgbImage::from_fn(160, 90, |x, _| {
            if (35..125).contains(&x) {
                image::Rgb([20, 80, 240])
            } else {
                image::Rgb([240, 20, 20])
            }
        });
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImageFormat::Png).unwrap();
        let asset = mgr.validate_bytes(&buf.into_inner(), None).unwrap();
        assert_eq!(asset.width, 90, "Must center-crop to min(160, 90) = 90");
        assert_eq!(asset.height, 90, "Must be square 1:1 without upscaling");
        let decoded = image::load_from_memory(&asset.data).unwrap().to_rgb8();
        let center = decoded.get_pixel(45, 45);
        assert!(center[2] > 200 && center[0] < 60, "Center must remain blue");
        let corner = decoded.get_pixel(2, 2);
        assert!(
            corner[2] > 200 && corner[0] < 60,
            "Outer red bars must be cropped away"
        );
    }

    #[test]
    fn downscales_high_res_and_preserves_png_transparency() {
        let mgr = ArtworkManager::new(1000, 10, Some(tempfile::tempdir().unwrap().keep()));
        let hi_res = image::RgbImage::from_pixel(2000, 1500, image::Rgb([30, 120, 200]));
        let mut buf = Cursor::new(Vec::new());
        hi_res.write_to(&mut buf, ImageFormat::Jpeg).unwrap();
        let asset = mgr.validate_bytes(&buf.into_inner(), None).unwrap();
        assert_eq!(asset.width, 1000);
        assert_eq!(asset.height, 1000);
        assert_eq!(asset.mime_type, "image/jpeg");

        let alpha_img = image::RgbaImage::from_fn(200, 120, |x, _| {
            if x < 100 {
                image::Rgba([0, 0, 0, 0])
            } else {
                image::Rgba([80, 120, 255, 255])
            }
        });
        let mut abuf = Cursor::new(Vec::new());
        alpha_img.write_to(&mut abuf, ImageFormat::Png).unwrap();
        let a_asset = mgr.validate_bytes(&abuf.into_inner(), None).unwrap();
        assert_eq!(a_asset.width, 120);
        assert_eq!(a_asset.height, 120);
        assert_eq!(a_asset.mime_type, "image/png");
    }

    #[test]
    fn upgrades_ytm_square_thumb_urls_safely() {
        let small = "https://yt3.googleusercontent.com/abc123=w120-h120-l90-rj";
        assert_eq!(
            upgrade_ytm_square_artwork_url(small),
            "https://yt3.googleusercontent.com/abc123=w1200-h1200-l90-rj"
        );
        let rect_thumb = "https://lh3.googleusercontent.com/abc123=w320-h180-l90-rj";
        assert_eq!(
            upgrade_ytm_square_artwork_url(rect_thumb),
            rect_thumb,
            "Must never rewrite 16:9 Google CDN video thumbnails into square URLs"
        );
        assert!(is_ordinary_video_thumbnail_url(rect_thumb));
        assert!(is_ordinary_video_thumbnail_url(
            "https://i.ytimg.com/vi/QctPOiCkjt0/maxresdefault.jpg"
        ));
        assert!(!is_audio_artwork_source_eligible(
            "https://i.ytimg.com/vi/QctPOiCkjt0/maxresdefault.jpg",
            ArtworkSourceKind::OfficialAlbumArt
        ));
        assert!(!is_audio_artwork_source_eligible(
            "https://i.scdn.co/image/ab67616d0000b273",
            ArtworkSourceKind::OrdinaryVideoThumbnail
        ));
        assert!(!is_audio_artwork_source_eligible(
            "https://yt3.googleusercontent.com/ytc/AIdro_k=s900-c-k-c0x00ffffff-no-rj",
            ArtworkSourceKind::OfficialArtistChannelArt
        ));
        assert!(is_audio_artwork_source_eligible(
            small,
            ArtworkSourceKind::OfficialArtTrackArt
        ));
        let avatar = "https://yt3.googleusercontent.com/ytc/AIdro_k=s900-c-k-c0x00ffffff-no-rj";
        assert_eq!(
            upgrade_ytm_square_artwork_url(avatar),
            "https://yt3.googleusercontent.com/ytc/AIdro_k=s1200-c-k-c0x00ffffff-no-rj"
        );
        let banner = "https://yt3.googleusercontent.com/abc=w2560-fcrop64=1,00005a57ffffa5a8-k-c0xffffffff-no-nd-rj";
        assert_eq!(upgrade_ytm_square_artwork_url(banner), banner);
        let ytimg = "https://i.ytimg.com/vi/QctPOiCkjt0/maxresdefault.jpg";
        assert_eq!(upgrade_ytm_square_artwork_url(ytimg), ytimg);
    }

    #[test]
    fn strict_square_validation_rejects_16_by_9_video_thumbnails() {
        let mgr = ArtworkManager::new(1200, 10, Some(tempfile::tempdir().unwrap().keep()));
        let wide = image::RgbImage::from_pixel(320, 180, image::Rgb([40, 80, 160]));
        let mut buf = Cursor::new(Vec::new());
        wide.write_to(&mut buf, ImageFormat::Png).unwrap();
        assert!(
            mgr.validate_bytes_strict_square(&buf.into_inner(), None)
                .is_none(),
            "16:9 image must be rejected in strict Audio artwork mode"
        );

        let sq = image::RgbImage::from_pixel(544, 544, image::Rgb([40, 80, 160]));
        let mut sq_buf = Cursor::new(Vec::new());
        sq.write_to(&mut sq_buf, ImageFormat::Png).unwrap();
        let asset = mgr
            .validate_bytes_strict_square(&sq_buf.into_inner(), None)
            .expect("Square album cover must be accepted");
        assert_eq!(asset.width, 544);
        assert_eq!(asset.height, 544);
    }

    #[tokio::test]
    async fn direct_source_thumbnail_preserves_landscape_aspect_and_rejects_html_and_ssrf() {
        let cache_dir = tempfile::tempdir().unwrap();
        let mgr = ArtworkManager::new(1200, 10, Some(cache_dir.path().to_path_buf()));

        // SSRF check must block loopback URLs on the public entry point.
        assert!(mgr
            .fetch_direct_source_thumbnail("http://127.0.0.1:9/thumb.jpg")
            .await
            .is_err());

        // Start a local test HTTP server serving valid 16:9 JPEG, valid WebP, HTML error page, and 404.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let wide_jpg = {
            let img = image::RgbImage::from_fn(640, 360, |x, _| {
                if x < 100 || x >= 540 {
                    image::Rgb([220, 40, 40])
                } else {
                    image::Rgb([30, 90, 220])
                }
            });
            let mut buf = Cursor::new(Vec::new());
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
            enc.encode_image(&img).unwrap();
            buf.into_inner()
        };
        let wide_jpg_c = wide_jpg.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut req = [0u8; 1024];
                let n = sock.read(&mut req).await.unwrap_or(0);
                let line = String::from_utf8_lossy(&req[..n]);
                if line.contains("GET /thumb.jpg ") {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        wide_jpg_c.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&wide_jpg_c).await;
                } else if line.contains("GET /error.html ") {
                    let body = b"<!doctype html><html><body>Access denied error page with extra padding bytes to exceed 128 byte minimum check.</body></html>";
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            }
        });

        let ok_asset = mgr
            .fetch_direct_source_thumbnail_inner(&format!("http://127.0.0.1:{port}/thumb.jpg"), true)
            .await
            .expect("16:9 direct source thumbnail must be accepted");
        assert_eq!(ok_asset.width, 640);
        assert_eq!(ok_asset.height, 360);
        assert_eq!(ok_asset.mime_type, "image/jpeg");
        // Verify outer red bars were NOT cropped off.
        let dec = image::load_from_memory(&ok_asset.data).unwrap().to_rgb8();
        let left_edge = dec.get_pixel(10, 180);
        assert!(left_edge[0] > 180 && left_edge[2] < 80, "landscape edge must be preserved");

        assert!(mgr
            .fetch_direct_source_thumbnail_inner(&format!("http://127.0.0.1:{port}/error.html"), true)
            .await
            .is_err());
        assert!(mgr
            .fetch_direct_source_thumbnail_inner(&format!("http://127.0.0.1:{port}/missing.jpg"), true)
            .await
            .is_err());
        let _ = server.await;
    }
}
