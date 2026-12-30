//! Windows Explorer folder icon generator.
//! - Generates multi-resolution `.ico` (16..256) from validated square artwork.
//! - Reuses valid existing icons by checking file existence and ICO integrity (no `.sha256` sidecars).
//! - Uses atomic temp-file writes to prevent partial icon or `desktop.ini` files.
//! - Preserves unrelated sections/keys in existing `desktop.ini`.
//! - Applies Win32 hidden/system/readonly attributes and broadcasts `SHChangeNotify`.

use crate::artwork::{atomic_write_bytes, crop_center_square, ArtworkManager};
use crate::ffmpeg::FFmpegTools;
use image::imageops::FilterType;
use image::DynamicImage;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

const ICON_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
pub const DEFAULT_ICO_FILENAME: &str = "album_cover.ico";
const LEGACY_ICON_HASH_FILENAME: &str = ".imd_icon.sha256";

/// Safely remove legacy thumbnail/icon SHA-256 sidecar files (never deletes actual images
/// or executable/installer verification checksums).
pub fn cleanup_stale_thumbnail_checksum_sidecars(folder: &Path) -> usize {
    if !folder.is_dir() {
        return 0;
    }
    let mut removed = 0usize;
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    const IMAGE_EXTS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".ico", ".gif", ".bmp", ".img"];
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let low = name.to_lowercase();
        let is_thumb_sidecar = low == LEGACY_ICON_HASH_FILENAME
            || (low.ends_with(".sha256")
                && IMAGE_EXTS
                    .iter()
                    .any(|ext| low.strip_suffix(".sha256").is_some_and(|stem| stem.ends_with(ext))))
            || (low.starts_with("album_cover.") && low.ends_with(".sha256"));
        if is_thumb_sidecar {
            #[cfg(target_os = "windows")]
            clear_windows_attributes(&p);
            if std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Remove stale temporary video clips and legacy icon `.sha256` sidecars left by older versions.
pub fn cleanup_stale_temp_clips(folder: &Path) {
    for ext in ["mp4", "webm", "mkv", "m4v", "part"] {
        let candidate = folder.join(format!("album_cover.{ext}"));
        if candidate.is_file() {
            let _ = std::fs::remove_file(candidate);
        }
    }
    let _ = cleanup_stale_thumbnail_checksum_sidecars(folder);
}

/// Return true if `folder` already has a valid `album_cover.ico` and `desktop.ini` reference.
pub fn has_committed_folder_icon(folder: &Path) -> bool {
    let ico_path = folder.join(DEFAULT_ICO_FILENAME);
    let ini_path = folder.join("desktop.ini");
    if !is_valid_ico_file(&ico_path) {
        return false;
    }
    std::fs::read_to_string(&ini_path)
        .is_ok_and(|c| c.contains(&format!("IconResource={DEFAULT_ICO_FILENAME},0")))
}

/// Check if an existing ICO file on disk is readable and contains at least one valid icon entry.
pub fn is_valid_ico_file(ico_path: &Path) -> bool {
    if !ico_path.is_file() {
        return false;
    }
    let Ok(bytes) = std::fs::read(ico_path) else {
        return false;
    };
    ico::IconDir::read(Cursor::new(&bytes)).is_ok_and(|dir| !dir.entries().is_empty())
}

/// Convert any decoded image bytes to a multi-resolution Windows `.ico` file (atomic write).
pub fn write_multi_size_ico(image_bytes: &[u8], ico_path: &Path) -> Result<PathBuf, String> {
    let img = image::load_from_memory(image_bytes)
        .map_err(|e| format!("Failed to decode artwork for ICO conversion: {e}"))?;
    write_image_as_ico(&img, ico_path)
}

pub fn write_image_as_ico(img: &DynamicImage, ico_path: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = ico_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    let square = crop_center_square(img);
    for &size in ICON_SIZES {
        let resized = square
            .resize_exact(size, size, FilterType::Lanczos3)
            .to_rgba8();
        let icon_img = ico::IconImage::from_rgba_data(size, size, resized.into_raw());
        let entry = ico::IconDirEntry::encode(&icon_img)
            .map_err(|e| format!("Failed to encode {size}px ICO entry: {e}"))?;
        icon_dir.add_entry(entry);
    }
    let mut buf = Cursor::new(Vec::new());
    icon_dir
        .write(&mut buf)
        .map_err(|e| format!("Failed to encode ICO {}: {e}", ico_path.display()))?;

    #[cfg(target_os = "windows")]
    clear_windows_attributes(ico_path);
    atomic_write_bytes(ico_path, &buf.into_inner())?;
    Ok(ico_path.to_path_buf())
}

/// Merge icon settings into an existing `desktop.ini` content while preserving unrelated sections/keys.
pub fn merge_desktop_ini(existing: &str, ico_filename: &str, folder_type: &str) -> String {
    let mut section_order: Vec<String> = Vec::new();
    let mut sections: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut current_section: Option<String> = None;

    for raw_line in existing.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() > 2 {
            let name = line[1..line.len() - 1].trim().to_string();
            let key = name.to_lowercase();
            if !sections.contains_key(&key) {
                section_order.push(name.clone());
                sections.insert(key.clone(), Vec::new());
            }
            current_section = Some(key);
            continue;
        }
        if let Some(ref sec_key) = current_section {
            if let Some((k, v)) = raw_line.split_once('=') {
                let k_trim = k.trim().to_string();
                let v_trim = v.trim().to_string();
                if let Some(entries) = sections.get_mut(sec_key) {
                    if let Some(pos) = entries
                        .iter()
                        .position(|(ek, _)| ek.eq_ignore_ascii_case(&k_trim))
                    {
                        entries[pos] = (k_trim, v_trim);
                    } else {
                        entries.push((k_trim, v_trim));
                    }
                }
            }
        }
    }

    let upsert = |order: &mut Vec<String>,
                  map: &mut HashMap<String, Vec<(String, String)>>,
                  sec_name: &str,
                  k: &str,
                  v: &str| {
        let sec_key = sec_name.to_lowercase();
        if !map.contains_key(&sec_key) {
            order.push(sec_name.to_string());
            map.insert(sec_key.clone(), Vec::new());
        }
        let entries = map.get_mut(&sec_key).unwrap();
        if let Some(pos) = entries
            .iter()
            .position(|(ek, _)| ek.eq_ignore_ascii_case(k))
        {
            entries[pos] = (k.to_string(), v.to_string());
        } else {
            entries.push((k.to_string(), v.to_string()));
        }
    };

    upsert(
        &mut section_order,
        &mut sections,
        ".ShellClassInfo",
        "IconResource",
        &format!("{ico_filename},0"),
    );
    upsert(
        &mut section_order,
        &mut sections,
        ".ShellClassInfo",
        "IconFile",
        ico_filename,
    );
    upsert(
        &mut section_order,
        &mut sections,
        ".ShellClassInfo",
        "IconIndex",
        "0",
    );
    upsert(
        &mut section_order,
        &mut sections,
        "ViewState",
        "FolderType",
        folder_type,
    );

    let mut out = String::new();
    for sec_name in section_order {
        out.push_str(&format!("[{sec_name}]\r\n"));
        if let Some(entries) = sections.get(&sec_name.to_lowercase()) {
            for (k, v) in entries {
                out.push_str(&format!("{k}={v}\r\n"));
            }
        }
    }
    out
}

/// Write `desktop.ini` referencing `ico_filename,0` (preserving existing keys) and set Windows Explorer folder attributes.
pub fn apply_windows_folder_icon(
    folder: &Path,
    ico_filename: &str,
    folder_type: &str,
) -> Result<(), String> {
    if !folder.is_dir() {
        return Err(format!("Folder does not exist: {}", folder.display()));
    }
    let ini_path = folder.join("desktop.ini");
    let existing = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let merged = merge_desktop_ini(&existing, ico_filename, folder_type);

    // Clear hidden/system before replacing so overwrite succeeds reliably on Windows
    #[cfg(target_os = "windows")]
    clear_windows_attributes(&ini_path);
    atomic_write_bytes(&ini_path, merged.as_bytes())?;

    #[cfg(target_os = "windows")]
    {
        set_folder_icon_attributes(folder, &ini_path, &folder.join(ico_filename));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn to_wide_null(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
fn clear_windows_attributes(path: &Path) {
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
    if path.exists() {
        let w = to_wide_null(path);
        unsafe {
            SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        }
    }
}

#[cfg(target_os = "windows")]
fn set_hidden_attribute(path: &Path) {
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
    if path.exists() {
        let w = to_wide_null(path);
        unsafe {
            SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_HIDDEN);
        }
    }
}

#[cfg(target_os = "windows")]
fn set_folder_icon_attributes(folder: &Path, ini_path: &Path, ico_path: &Path) {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_SYSTEM, INVALID_FILE_ATTRIBUTES,
    };
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEDIR, SHCNF_PATHW};

    unsafe {
        let fw = to_wide_null(folder);
        let cur_f = GetFileAttributesW(fw.as_ptr());
        if cur_f != INVALID_FILE_ATTRIBUTES {
            // Explorer reads desktop.ini reliably when the folder carries +r and +s.
            SetFileAttributesW(
                fw.as_ptr(),
                cur_f | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_READONLY,
            );
        }

        let iw = to_wide_null(ini_path);
        SetFileAttributesW(iw.as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);

        if ico_path.exists() {
            let icw = to_wide_null(ico_path);
            SetFileAttributesW(icw.as_ptr(), FILE_ATTRIBUTE_HIDDEN);
        }

        SHChangeNotify(
            SHCNE_UPDATEDIR as i32,
            SHCNF_PATHW,
            fw.as_ptr() as *const _,
            std::ptr::null(),
        );
    }
}

/// Apply pre-fetched validated square artwork bytes directly to `folder` as its Explorer icon
/// using atomic writes (without creating any `.sha256` sidecar file).
/// If `overwrite_existing` is false and a valid `album_cover.ico` already exists, it is reused
/// (repairing `desktop.ini` if missing).
pub fn apply_folder_icon_from_bytes(
    folder: &Path,
    image_bytes: &[u8],
    folder_type: &str,
    save_preview_png: bool,
) -> Result<String, String> {
    apply_folder_icon_from_bytes_inner(folder, image_bytes, folder_type, save_preview_png, true)
}

pub fn commit_folder_icon_if_absent(
    folder: &Path,
    image_bytes: &[u8],
    folder_type: &str,
    save_preview_png: bool,
) -> Result<String, String> {
    apply_folder_icon_from_bytes_inner(folder, image_bytes, folder_type, save_preview_png, false)
}

fn apply_folder_icon_from_bytes_inner(
    folder: &Path,
    image_bytes: &[u8],
    folder_type: &str,
    save_preview_png: bool,
    overwrite_existing: bool,
) -> Result<String, String> {
    if !folder.is_dir() {
        return Err(format!("Target folder missing: {}", folder.display()));
    }
    cleanup_stale_temp_clips(folder);

    let ico_path = folder.join(DEFAULT_ICO_FILENAME);
    let ini_path = folder.join("desktop.ini");
    let png_path = folder.join("album_cover.png");

    // Reuse existing valid icon when not overwriting, or when preview PNG matches byte-for-byte.
    let existing_ico_valid = is_valid_ico_file(&ico_path);
    let matches_existing_png = save_preview_png
        && existing_ico_valid
        && png_path.is_file()
        && std::fs::read(&png_path).is_ok_and(|existing| {
            image::load_from_memory(image_bytes)
                .ok()
                .and_then(|img| {
                    let sq = crop_center_square(&img);
                    let mut buf = Cursor::new(Vec::new());
                    sq.write_to(&mut buf, image::ImageFormat::Png).ok()?;
                    Some(buf.into_inner() == existing)
                })
                .unwrap_or(false)
        });

    if (!overwrite_existing && existing_ico_valid) || matches_existing_png {
        let ini_ok = std::fs::read_to_string(&ini_path)
            .is_ok_and(|c| c.contains(&format!("IconResource={DEFAULT_ICO_FILENAME},0")));
        if !ini_ok {
            apply_windows_folder_icon(folder, DEFAULT_ICO_FILENAME, folder_type)?;
            return Ok("Folder icon reused (desktop.ini repaired)".to_string());
        }
        return Ok("Folder icon reused (unchanged)".to_string());
    }

    if save_preview_png {
        if let Ok(img) = image::load_from_memory(image_bytes) {
            let sq = crop_center_square(&img);
            let mut png_buf = Cursor::new(Vec::new());
            if sq.write_to(&mut png_buf, image::ImageFormat::Png).is_ok() {
                #[cfg(target_os = "windows")]
                clear_windows_attributes(&png_path);
                let _ = atomic_write_bytes(&png_path, &png_buf.into_inner());
                #[cfg(target_os = "windows")]
                set_hidden_attribute(&png_path);
            }
        }
    }

    write_multi_size_ico(image_bytes, &ico_path)?;
    apply_windows_folder_icon(folder, DEFAULT_ICO_FILENAME, folder_type)?;
    Ok("Folder icon applied".to_string())
}

/// Complete high-level folder icon builder:
/// 1. If `prefer_artwork` and `artwork_url` resolves to a valid square image -> apply it.
/// 2. Else if `allow_first_frame_fallback` and we have a direct stream URL -> extract actual first frame via FFmpeg.
///
/// Never fails the parent download if icon creation fails.
#[allow(clippy::too_many_arguments)]
pub async fn create_folder_icon(
    folder: &Path,
    artwork_url: Option<&str>,
    first_frame_stream: Option<(&str, &HashMap<String, String>)>,
    artwork_mgr: &ArtworkManager,
    ffmpeg: &FFmpegTools,
    prefer_artwork: bool,
    allow_first_frame: bool,
    folder_type: &str,
) -> Result<String, String> {
    if !folder.is_dir() {
        return Err(format!("Target folder missing: {}", folder.display()));
    }
    cleanup_stale_temp_clips(folder);

    let png_path = folder.join("album_cover.png");

    let try_artwork = async {
        let url = artwork_url?.trim();
        if url.is_empty() {
            return None;
        }
        let upgraded = crate::artwork::upgrade_ytm_square_artwork_url(url);
        let asset = match artwork_mgr.fetch_and_validate(&upgraded).await {
            Some(a) => a,
            None if upgraded != url => artwork_mgr.fetch_and_validate(url).await?,
            None => return None,
        };
        let status = apply_folder_icon_from_bytes(folder, &asset.data, folder_type, true).ok()?;
        Some(format!("{status} (artwork)"))
    };

    let try_frame = async {
        if !allow_first_frame {
            return None;
        }
        let (stream_url, headers) = first_frame_stream?;
        ffmpeg
            .extract_first_frame(stream_url, headers, &png_path, 15)
            .await
            .ok()?;
        let bytes = std::fs::read(&png_path).ok()?;
        let status = apply_folder_icon_from_bytes(folder, &bytes, folder_type, false).ok()?;
        #[cfg(target_os = "windows")]
        set_hidden_attribute(&png_path);
        Some(format!("{status} (first_frame)"))
    };

    let result = if prefer_artwork {
        match try_artwork.await {
            Some(s) => Some(s),
            None => try_frame.await,
        }
    } else {
        match try_frame.await {
            Some(s) => Some(s),
            None => try_artwork.await,
        }
    };

    result.ok_or_else(|| {
        "No valid artwork or first video frame available for folder icon.".to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_multi_size_ico_and_preserves_desktop_ini_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let existing_ini = "[.ShellClassInfo]\r\nInfoTip=Artist Discography\r\nIconResource=old.ico,0\r\n[CustomSection]\r\nKeepMe=yes\r\n";
        let ini_path = tmp.path().join("desktop.ini");
        std::fs::write(&ini_path, existing_ini).unwrap();

        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            320,
            240,
            image::Rgb([91, 95, 239]),
        ));
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png_bytes = png.into_inner();

        let st1 = apply_folder_icon_from_bytes(tmp.path(), &png_bytes, "Music", true).unwrap();
        assert!(st1.contains("applied"));

        let ico_path = tmp.path().join(DEFAULT_ICO_FILENAME);
        let parsed = ico::IconDir::read(Cursor::new(std::fs::read(&ico_path).unwrap())).unwrap();
        assert_eq!(parsed.entries().len(), ICON_SIZES.len());
        assert!(parsed.entries().iter().any(|e| e.width() == 256));
        assert!(parsed.entries().iter().any(|e| e.width() == 16));

        let ini = std::fs::read_to_string(&ini_path).unwrap();
        assert!(ini.contains("IconResource=album_cover.ico,0"));
        assert!(
            ini.contains("InfoTip=Artist Discography"),
            "Must preserve unrelated keys!"
        );
        assert!(
            ini.contains("[CustomSection]"),
            "Must preserve unrelated sections!"
        );
        assert!(ini.contains("KeepMe=yes"));
        assert!(ini.contains("FolderType=Music"));

        // Second call with identical image bytes reuses valid ICO!
        let st2 = apply_folder_icon_from_bytes(tmp.path(), &png_bytes, "Music", true).unwrap();
        assert!(st2.contains("reused"), "Expected reuse, got: {st2}");

        // Must never create a `.sha256` sidecar file for icons/thumbnails.
        assert!(!tmp.path().join(LEGACY_ICON_HASH_FILENAME).exists());

        // Legacy sidecar files are cleaned up safely while keeping real image files.
        std::fs::write(tmp.path().join(LEGACY_ICON_HASH_FILENAME), "deadbeef").unwrap();
        std::fs::write(tmp.path().join("album_cover.png.sha256"), "deadbeef").unwrap();
        std::fs::write(tmp.path().join("setup.exe.sha256"), "keep-me").unwrap();
        let cleaned = cleanup_stale_thumbnail_checksum_sidecars(tmp.path());
        assert_eq!(cleaned, 2);
        assert!(tmp.path().join("album_cover.png").is_file());
        assert!(tmp.path().join(DEFAULT_ICO_FILENAME).is_file());
        assert!(
            tmp.path().join("setup.exe.sha256").is_file(),
            "Must never remove installer/executable checksum files"
        );

        // Delete desktop.ini and verify recovery!
        #[cfg(target_os = "windows")]
        clear_windows_attributes(&ini_path);
        std::fs::remove_file(&ini_path).unwrap();
        let st3 = apply_folder_icon_from_bytes(tmp.path(), &png_bytes, "Music", true).unwrap();
        assert!(
            st3.contains("repaired"),
            "Expected desktop.ini recovery, got: {st3}"
        );
        assert!(ini_path.is_file());
    }
}
