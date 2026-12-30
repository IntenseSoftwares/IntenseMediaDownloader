//! Combined output builders for Social Media batch downloads:
//! - ZIP Archive (`package_files_to_zip`)
//! - Multi-page PDF from selected images (`combine_images_to_pdf`, pure-Rust PDF 1.4!)
//! - Contact sheet grid from selected images (`combine_images_to_contact_sheet`)
//! - Video concatenation via FFmpeg (`combine_videos_ffmpeg` — remux first, honest re-encode fallback)
//! - Animated GIF from selected compatible images (`combine_images_to_animated_gif`)
//!
//! Strictly refuses meaningless mixed image+video combinations.

use crate::converter::media_conv::probe_media_details;
use crate::converter::registry::ConverterTools;
use crate::file_detect::{category_for_format, extract_compound_extension, FileCategory};
use image::codecs::gif::{GifEncoder, Repeat};
use image::imageops::FilterType;
use image::{Delay, DynamicImage, Frame, GenericImageView, Rgba, RgbaImage};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn file_category(path: &Path) -> FileCategory {
    let ext = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(extract_compound_extension)
        .unwrap_or_default();
    category_for_format(&ext)
}

/// Package any list of existing files into one deterministic DEFLATE ZIP archive.
pub fn package_files_to_zip(files: &[PathBuf], output_zip: &Path) -> Result<(PathBuf, Vec<String>), String> {
    if files.is_empty() {
        return Err("No files available to package into a ZIP archive.".to_string());
    }
    if let Some(parent) = output_zip.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = output_zip.with_extension("zip.tmp");
    let f = std::fs::File::create(&tmp).map_err(|e| format!("Failed creating ZIP: {e}"))?;
    let mut zw = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(6));

    let mut used_names = std::collections::HashSet::new();
    let mut warnings = Vec::new();
    let mut added = 0usize;

    for p in files {
        if !p.is_file() {
            warnings.push(format!("Skipped missing file: {}", p.display()));
            continue;
        }
        let base_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let entry_name = dedup_zip_name(&base_name, &mut used_names);
        zw.start_file(&entry_name, opts)
            .map_err(|e| format!("ZIP entry error: {e}"))?;
        let mut src = std::fs::File::open(p).map_err(|e| format!("Failed reading {}: {e}", p.display()))?;
        std::io::copy(&mut src, &mut zw).map_err(|e| format!("ZIP write error: {e}"))?;
        added += 1;
    }
    if added == 0 {
        let _ = std::fs::remove_file(&tmp);
        return Err("None of the selected files existed on disk to add to the ZIP.".to_string());
    }
    zw.finish().map_err(|e| format!("Failed finalizing ZIP: {e}"))?;
    if output_zip.exists() {
        let _ = std::fs::remove_file(output_zip);
    }
    std::fs::rename(&tmp, output_zip).map_err(|e| format!("Failed moving ZIP output: {e}"))?;
    Ok((output_zip.to_path_buf(), warnings))
}

fn dedup_zip_name(raw: &str, used: &mut std::collections::HashSet<String>) -> String {
    if used.insert(raw.to_string()) {
        return raw.to_string();
    }
    let (stem, ext) = raw.rsplit_once('.').map(|(a, b)| (a, Some(b))).unwrap_or((raw, None));
    for i in 2..10000 {
        let cand = match ext {
            Some(e) => format!("{stem}_{i}.{e}"),
            None => format!("{stem}_{i}"),
        };
        if used.insert(cand.clone()) {
            return cand;
        }
    }
    raw.to_string()
}

/// Pure-Rust ISO 32000-1 PDF 1.4 builder combining selected images (one page per image).
/// Embeds JPEGs directly via `/DCTDecode` (zero re-encoding!) and other raster images via JPEG/FlateDecode.
pub fn combine_images_to_pdf(images: &[PathBuf], output_pdf: &Path) -> Result<(PathBuf, Vec<String>), String> {
    if images.is_empty() {
        return Err("No image files selected to combine into a PDF.".to_string());
    }
    if images.iter().any(|p| file_category(p) != FileCategory::Image) {
        return Err("PDF combination only supports image files — do not mix videos or audio into an image PDF.".to_string());
    }

    struct PdfImage {
        width: u32,
        height: u32,
        filter: &'static str,
        data: Vec<u8>,
    }

    let mut pages = Vec::new();
    let mut warnings = Vec::new();
    for p in images {
        let raw_bytes = std::fs::read(p).map_err(|e| format!("Failed reading {}: {e}", p.display()))?;
        let img = image::load_from_memory(&raw_bytes)
            .map_err(|e| format!("Failed decoding image {}: {e}", p.display()))?;
        let (w, h) = img.dimensions();

        // Direct lossless passthrough for standard RGB/Gray JPEGs without alpha
        let is_jpeg = raw_bytes.starts_with(&[0xFF, 0xD8, 0xFF]) && !img.color().has_alpha();
        if is_jpeg && matches!(img.color(), image::ColorType::Rgb8) {
            pages.push(PdfImage {
                width: w,
                height: h,
                filter: "/DCTDecode",
                data: raw_bytes,
            });
        } else {
            // Flatten alpha onto white and encode clean high-quality JPEG stream
            if img.color().has_alpha() {
                warnings.push(format!(
                    "Flattened transparency onto white for '{}' in PDF.",
                    p.file_name().and_then(|n| n.to_str()).unwrap_or("image")
                ));
            }
            let rgb = flatten_to_rgb(&img, Rgba([255, 255, 255, 255]));
            let mut buf = Cursor::new(Vec::new());
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 92);
            enc.encode_image(&DynamicImage::ImageRgb8(rgb))
                .map_err(|e| format!("JPEG encode for PDF failed: {e}"))?;
            pages.push(PdfImage {
                width: w,
                height: h,
                filter: "/DCTDecode",
                data: buf.into_inner(),
            });
        }
    }

    let mut pdf = Vec::<u8>::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = vec![0usize]; // object 0 (free)

    // Object 1: Catalog, Object 2: Pages
    let mut page_obj_ids = Vec::new();
    let first_page_id = 3usize;
    for i in 0..pages.len() {
        page_obj_ids.push(first_page_id + i * 3);
    }

    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    let kids: Vec<String> = page_obj_ids.iter().map(|id| format!("{id} 0 R")).collect();
    offsets.push(pdf.len());
    pdf.extend_from_slice(
        format!(
            "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
            kids.join(" "),
            pages.len()
        )
        .as_bytes(),
    );

    for (i, img) in pages.iter().enumerate() {
        let page_id = first_page_id + i * 3;
        let img_id = page_id + 1;
        let content_id = page_id + 2;
        // Scale nicely so longest edge is max 612pt (8.5in) for comfortable viewing/printing while keeping exact aspect ratio.
        let max_px = img.width.max(img.height).max(1) as f64;
        let scale = 612.0 / max_px;
        let pw = (img.width as f64 * scale).max(72.0);
        let ph = (img.height as f64 * scale).max(72.0);

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n"
            )
            .as_bytes(),
        );

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{img_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter {} /Length {} >>\nstream\n",
                img.width,
                img.height,
                img.filter,
                img.data.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(&img.data);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");

        let stream = format!("q\n{pw:.2} 0 0 {ph:.2} 0 0 cm\n/Im0 Do\nQ\n");
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{content_id} 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n",
                stream.len()
            )
            .as_bytes(),
        );
    }

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );

    if let Some(parent) = output_pdf.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(output_pdf, &pdf).map_err(|e| format!("Failed writing PDF: {e}"))?;
    if !pdf.starts_with(b"%PDF-") {
        return Err("PDF failed signature verification.".to_string());
    }
    Ok((output_pdf.to_path_buf(), warnings))
}

/// Composes selected images into a clean, aspect-preserving contact sheet grid image.
pub fn combine_images_to_contact_sheet(images: &[PathBuf], output_path: &Path) -> Result<(PathBuf, Vec<String>), String> {
    if images.is_empty() {
        return Err("No images selected to build a contact sheet.".to_string());
    }
    if images.iter().any(|p| file_category(p) != FileCategory::Image) {
        return Err("Contact sheets only support image files — deselect videos/audio first.".to_string());
    }
    let count = images.len();
    let cols = (count as f64).sqrt().ceil() as usize;
    let rows = (count + cols - 1) / cols;
    let cell = 480u32;
    let pad = 20u32;
    let canvas_w = cols as u32 * cell + (cols as u32 + 1) * pad;
    let canvas_h = rows as u32 * cell + (rows as u32 + 1) * pad;

    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([22, 26, 34, 255]));
    for (idx, p) in images.iter().enumerate() {
        let img = image::open(p).map_err(|e| format!("Failed decoding {}: {e}", p.display()))?;
        let fitted = img.resize(cell, cell, FilterType::Lanczos3).to_rgba8();
        let col = (idx % cols) as u32;
        let row = (idx / cols) as u32;
        let x0 = pad + col * (cell + pad) + (cell - fitted.width()) / 2;
        let y0 = pad + row * (cell + pad) + (cell - fitted.height()) / 2;
        image::imageops::overlay(&mut canvas, &fitted, x0 as i64, y0 as i64);
    }

    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let ext = output_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();
    let dyn_out = DynamicImage::ImageRgba8(canvas);
    if ext == "jpg" || ext == "jpeg" {
        dyn_out
            .to_rgb8()
            .save_with_format(output_path, image::ImageFormat::Jpeg)
            .map_err(|e| e.to_string())?;
    } else {
        dyn_out
            .save_with_format(output_path, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
    }
    Ok((output_path.to_path_buf(), Vec::new()))
}

/// Creates an animated GIF from multiple compatible images (or refuses mixed image+video inputs).
pub fn combine_images_to_animated_gif(images: &[PathBuf], output_gif: &Path) -> Result<(PathBuf, Vec<String>), String> {
    if images.len() < 2 {
        return Err("Select at least 2 images to create an animated GIF.".to_string());
    }
    if images.iter().any(|p| file_category(p) != FileCategory::Image) {
        return Err("Animated GIF creation from multiple items only supports image files.".to_string());
    }
    let first = image::open(&images[0]).map_err(|e| format!("Failed opening first image: {e}"))?;
    let max_edge = first.width().max(first.height()).min(720).max(1);
    let scale = max_edge as f64 / first.width().max(first.height()).max(1) as f64;
    let tw = ((first.width() as f64 * scale).round() as u32).max(1);
    let th = ((first.height() as f64 * scale).round() as u32).max(1);

    if let Some(parent) = output_gif.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(output_gif).map_err(|e| e.to_string())?;
    let mut enc = GifEncoder::new(file);
    enc.set_repeat(Repeat::Infinite)
        .map_err(|e| e.to_string())?;

    for p in images {
        let img = image::open(p).map_err(|e| format!("Failed decoding {}: {e}", p.display()))?;
        let fitted = img.resize_exact(tw, th, FilterType::Triangle).to_rgba8();
        let frame = Frame::from_parts(fitted, 0, 0, Delay::from_numer_denom_ms(1200, 1));
        enc.encode_frame(frame)
            .map_err(|e| format!("GIF encode error: {e}"))?;
    }
    Ok((
        output_gif.to_path_buf(),
        vec!["Images were scaled to fit uniform GIF frame dimensions (256-color palette).".into()],
    ))
}

/// Concatenates compatible videos using FFmpeg.
/// Attempts lossless concat demuxer (`-c copy`) when streams match; re-encodes only when allowed & needed.
pub async fn combine_videos_ffmpeg(
    videos: &[PathBuf],
    output_video: &Path,
    tools: &ConverterTools,
    allow_reencode: bool,
) -> Result<(PathBuf, Vec<String>), String> {
    if videos.len() < 2 {
        return Err("Select at least 2 video files to combine into one video.".to_string());
    }
    if videos.iter().any(|p| file_category(p) != FileCategory::Video) {
        return Err("Video concatenation only supports video files — do not mix images with videos.".to_string());
    }
    let ffmpeg = tools
        .ffmpeg
        .as_ref()
        .ok_or_else(|| "FFmpeg is required to combine videos. Install it in Settings → Updates & Dependencies.".to_string())?;

    let mut probes = Vec::new();
    for v in videos {
        probes.push(probe_media_details(v, tools).await);
    }

    let first_v = probes[0].video_streams.first();
    let first_a = probes[0].audio_streams.first();
    let identical_streams = probes.iter().all(|p| {
        let pv = p.video_streams.first();
        let pa = p.audio_streams.first();
        let v_ok = match (first_v, pv) {
            (Some(a), Some(b)) => {
                a.codec_name == b.codec_name && a.width == b.width && a.height == b.height
            }
            _ => false,
        };
        let a_ok = match (first_a, pa) {
            (Some(a), Some(b)) => a.codec_name == b.codec_name && a.sample_rate == b.sample_rate,
            (None, None) => true,
            _ => false,
        };
        v_ok && a_ok
    });

    if let Some(parent) = output_video.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut warnings = Vec::new();

    if identical_streams {
        let tmp_list = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        {
            let mut f = tmp_list.as_file();
            for v in videos {
                let escaped = v.to_string_lossy().replace('\'', "'\\''");
                writeln!(f, "file '{escaped}'").map_err(|e| e.to_string())?;
            }
        }
        let mut cmd = Command::new(ffmpeg);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i"])
            .arg(tmp_list.path())
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(output_video)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = tokio::time::timeout(Duration::from_secs(600), cmd.output())
            .await
            .map_err(|_| "FFmpeg video concat timed out.".to_string())?
            .map_err(|e| e.to_string())?;
        if out.status.success() && output_video.is_file() {
            return Ok((output_video.to_path_buf(), warnings));
        }
        if !allow_reencode {
            return Err("Videos could not be concatenated losslessly (stream copy failed). Enable re-encoding to combine them.".to_string());
        }
    } else if !allow_reencode {
        return Err("Selected videos have different codecs, resolutions, or audio streams. Combining them requires re-encoding — enable 'Allow re-encoding when combining' to proceed.".to_string());
    }

    // Re-encode concat filter normalized to first video's resolution (capped even dimensions)
    warnings.push("Videos had differing codecs or dimensions and were re-encoded to combine cleanly.".into());
    let tw = first_v.and_then(|v| v.width).unwrap_or(1280).max(2) & !1;
    let th = first_v.and_then(|v| v.height).unwrap_or(720).max(2) & !1;
    let mut cmd = Command::new(ffmpeg);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error"]);
    for v in videos {
        cmd.arg("-i").arg(v);
    }
    let has_any_audio = probes.iter().any(|p| !p.audio_streams.is_empty());
    let mut filters = Vec::new();
    let mut concat_inputs = String::new();
    for (i, p) in probes.iter().enumerate() {
        filters.push(format!(
            "[{i}:v]scale={tw}:{th}:force_original_aspect_ratio=decrease,pad={tw}:{th}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p[v{i}]"
        ));
        if has_any_audio {
            if !p.audio_streams.is_empty() {
                filters.push(format!(
                    "[{i}:a]aformat=sample_rates=48000:channel_layouts=stereo[a{i}]"
                ));
            } else {
                let dur = p.duration_seconds.unwrap_or(1.0).max(0.1);
                filters.push(format!("anullsrc=r=48000:cl=stereo:d={dur:.2}[a{i}]"));
            }
            concat_inputs.push_str(&format!("[v{i}][a{i}]"));
        } else {
            concat_inputs.push_str(&format!("[v{i}]"));
        }
    }
    let n = videos.len();
    if has_any_audio {
        filters.push(format!("{concat_inputs}concat=n={n}:v=1:a=1[outv][outa]"));
        cmd.args(["-filter_complex", &filters.join(";"), "-map", "[outv]", "-map", "[outa]"])
            .args(["-c:v", "libx264", "-crf", "21", "-preset", "medium", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]);
    } else {
        filters.push(format!("{concat_inputs}concat=n={n}:v=1:a=0[outv]"));
        cmd.args(["-filter_complex", &filters.join(";"), "-map", "[outv]"])
            .args(["-c:v", "libx264", "-crf", "21", "-preset", "medium", "-movflags", "+faststart"]);
    }
    cmd.arg(output_video)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(1800), cmd.output())
        .await
        .map_err(|_| "FFmpeg re-encode concat timed out.".to_string())?
        .map_err(|e| e.to_string())?;
    if !out.status.success() || !output_video.is_file() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("FFmpeg concat failed: {err}"));
    }
    Ok((output_video.to_path_buf(), warnings))
}

fn flatten_to_rgb(img: &DynamicImage, bg: Rgba<u8>) -> image::RgbImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut out = image::RgbImage::new(w, h);
    let (br, bgg, bb) = (bg[0] as f32, bg[1] as f32, bg[2] as f32);
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        out.put_pixel(
            x,
            y,
            image::Rgb([
                (px[0] as f32 * a + br * inv).round().clamp(0.0, 255.0) as u8,
                (px[1] as f32 * a + bgg * inv).round().clamp(0.0, 255.0) as u8,
                (px[2] as f32 * a + bb * inv).round().clamp(0.0, 255.0) as u8,
            ]),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgba, RgbaImage};

    #[test]
    fn builds_valid_zip_pdf_contact_sheet_and_animated_gif() {
        let tmp = tempfile::tempdir().unwrap();
        let i1 = tmp.path().join("01_a.jpg");
        let i2 = tmp.path().join("02_b.png");
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 48, Rgba([40, 120, 220, 255])))
            .to_rgb8()
            .save(&i1)
            .unwrap();
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(48, 64, Rgba([220, 90, 40, 255])))
            .save(&i2)
            .unwrap();

        let (zp, _) = package_files_to_zip(&[i1.clone(), i2.clone()], &tmp.path().join("pack.zip")).unwrap();
        assert!(zp.is_file());
        let zr = zip::ZipArchive::new(std::fs::File::open(&zp).unwrap()).unwrap();
        assert_eq!(zr.len(), 2);

        let (pp, _) = combine_images_to_pdf(&[i1.clone(), i2.clone()], &tmp.path().join("out.pdf")).unwrap();
        let pbytes = std::fs::read(&pp).unwrap();
        assert!(pbytes.starts_with(b"%PDF-1.4"));
        assert!(String::from_utf8_lossy(&pbytes).contains("%%EOF"));

        let (sp, _) = combine_images_to_contact_sheet(&[i1.clone(), i2.clone()], &tmp.path().join("sheet.png")).unwrap();
        assert!(image::open(&sp).is_ok());

        let (gp, _) = combine_images_to_animated_gif(&[i1.clone(), i2.clone()], &tmp.path().join("anim.gif")).unwrap();
        assert!(image::open(&gp).is_ok());

        // Refuses mixed image+video inputs for PDF/contact sheet/GIF
        let fake_vid = tmp.path().join("03_v.mp4");
        std::fs::write(&fake_vid, b"mp4").unwrap();
        assert!(combine_images_to_pdf(&[i1.clone(), fake_vid.clone()], &tmp.path().join("bad.pdf")).is_err());
        assert!(combine_images_to_contact_sheet(&[i1, fake_vid], &tmp.path().join("bad.png")).is_err());
    }
}
