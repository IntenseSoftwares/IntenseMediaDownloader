//! Artwork fetching, decoding, mandatory 1:1 square center-cropping, resizing,
//! playlist-collage filtering, and SHA-256 atomic disk caching.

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
/// Order: Spotify/YTM square album art -> Release square art -> YTM square thumb -> 16:9 center-crop fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ArtworkSourceKind {
    SquareAlbumArt = 1,
    SquareReleaseArt = 2,
    SquareYtmThumbnail = 3,
    VideoThumbnailCropFallback = 4,
}

pub fn detect_is_likely_playlist_collage(url: Option<&str>) -> bool {
    let Some(u) = url else { return false };
    let low = u.to_lowercase();
    low.contains("mosaic.scdn.co") || low.contains("playlist-cover")
}

/// Upgrade Google/YouTube Music square thumbnail URLs (e.g. `=w120-h120-l90-rj`, `=w544-h544-l90-rj`)
/// to high-resolution square artwork (`=w1200-h1200-l90-rj`) without touching 16:9 `i.ytimg.com` URLs.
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
        // Replace sizing directives like `w120-h120-l90-rj`, `s900-c-k-c0x00ffffff-no-rj`, `w544-h544-l90-rj`
        if params.starts_with('w') && params.contains("-h") {
            return format!("{base}=w1200-h1200-l90-rj");
        }
        if params.starts_with('s') {
            return format!("{base}=s1200-c-k-c0x00ffffff-no-rj");
        }
    }
    trimmed.to_string()
}

/// Compute SHA-256 hex digest for arbitrary bytes (used for icon cache reuse).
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

pub struct ArtworkManager {
    client: reqwest::Client,
    cache_dir: PathBuf,
    max_size_px: u32,
}

impl ArtworkManager {
    pub fn new(max_size_px: u32, timeout_secs: u64, cache_dir: Option<PathBuf>) -> Self {
        let dir = cache_dir.unwrap_or_else(get_artwork_cache_dir);
        let _ = std::fs::create_dir_all(&dir);
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.max(5)))
            .build()
            .unwrap_or_default();
        Self {
            client,
            cache_dir: dir,
            max_size_px: max_size_px.clamp(300, 3000),
        }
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

    async fn fetch_and_validate_inner(
        &self,
        url_or_path: &str,
        force_square: bool,
    ) -> Option<ArtworkAsset> {
        let target = url_or_path.trim();
        if target.is_empty() {
            return None;
        }
        let local = Path::new(target);
        if local.is_file() {
            let bytes = std::fs::read(local).ok()?;
            return self.validate_bytes_inner(&bytes, Some(local.to_path_buf()), force_square);
        }

        let cache_tag = if force_square { "sq:" } else { "raw:" };
        let key = sha256_bytes(format!("{cache_tag}{target}").as_bytes());
        let img_file = self.cache_dir.join(format!("{key}.img"));
        let mime_file = self.cache_dir.join(format!("{key}.mime"));

        if img_file.is_file() && mime_file.is_file() {
            if let Ok(bytes) = std::fs::read(&img_file) {
                if let Some(asset) =
                    self.validate_bytes_inner(&bytes, Some(img_file.clone()), force_square)
                {
                    return Some(asset);
                }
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
        let mut asset = self.validate_bytes_inner(&bytes, None, force_square)?;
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

    fn validate_bytes_inner(
        &self,
        raw: &[u8],
        cache_path: Option<PathBuf>,
        force_square: bool,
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
}
