//! Native Rust image conversion engine + secure SVG raster/vector rendering + optional libvips adapter.
//!
//! Security:
//! - SVG files are parsed via `usvg` with `resources_dir = None` and a blocking `image_href_resolver`
//!   so external HTTP/file resources and scripts are never loaded or executed.
//! - Rejects corrupted or zero-byte images cleanly and verifies output dimensions and readability.

use crate::converter::registry::{ConversionOptions, ConversionOutcome, ConverterTools};
use crate::file_detect::normalize_format_id;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use std::io::BufWriter;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn parse_hex_color(raw: Option<&str>) -> Rgba<u8> {
    let s = raw.unwrap_or("#ffffff").trim().trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(255);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(255);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(255);
        return Rgba([r, g, b, 255]);
    }
    if s.len() == 3 {
        let expand = |c: &str| u8::from_str_radix(&format!("{c}{c}"), 16).unwrap_or(255);
        return Rgba([expand(&s[0..1]), expand(&s[1..2]), expand(&s[2..3]), 255]);
    }
    Rgba([255, 255, 255, 255])
}

/// Flatten an RGBA image over a solid background color (for opaque formats like JPG / BMP).
fn flatten_onto_bg(img: &DynamicImage, bg: Rgba<u8>) -> RgbaImage {
    let (w, h) = img.dimensions();
    let rgba = img.to_rgba8();
    let mut out = RgbaImage::new(w, h);
    let br = bg[0] as f32;
    let bg_g = bg[1] as f32;
    let bb = bg[2] as f32;
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        let r = (px[0] as f32 * a + br * inv).round().clamp(0.0, 255.0) as u8;
        let g = (px[1] as f32 * a + bg_g * inv).round().clamp(0.0, 255.0) as u8;
        let b = (px[2] as f32 * a + bb * inv).round().clamp(0.0, 255.0) as u8;
        out.put_pixel(x, y, Rgba([r, g, b, 255]));
    }
    out
}

fn compute_target_size(
    src_w: u32,
    src_h: u32,
    req_w: Option<u32>,
    req_h: Option<u32>,
    preserve_aspect: bool,
    allow_upscale: bool,
) -> (u32, u32) {
    let (tw, th) = match (req_w.filter(|&w| w > 0), req_h.filter(|&h| h > 0)) {
        (None, None) => (src_w, src_h),
        (Some(w), None) => {
            let eff_w = if allow_upscale { w } else { w.min(src_w) };
            let eff_h = ((src_h as f64) * (eff_w as f64 / src_w.max(1) as f64))
                .round()
                .max(1.0) as u32;
            (eff_w.max(1), eff_h)
        }
        (None, Some(h)) => {
            let eff_h = if allow_upscale { h } else { h.min(src_h) };
            let eff_w = ((src_w as f64) * (eff_h as f64 / src_h.max(1) as f64))
                .round()
                .max(1.0) as u32;
            (eff_w, eff_h.max(1))
        }
        (Some(w), Some(h)) => {
            if preserve_aspect {
                let scale = (w as f64 / src_w.max(1) as f64)
                    .min(h as f64 / src_h.max(1) as f64);
                let eff_scale = if allow_upscale { scale } else { scale.min(1.0) };
                (
                    ((src_w as f64) * eff_scale).round().max(1.0) as u32,
                    ((src_h as f64) * eff_scale).round().max(1.0) as u32,
                )
            } else if allow_upscale {
                (w.max(1), h.max(1))
            } else {
                (w.min(src_w).max(1), h.min(src_h).max(1))
            }
        }
    };
    (tw.min(16384).max(1), th.min(16384).max(1))
}

fn build_safe_usvg_options() -> resvg::usvg::Options<'static> {
    let mut opts = resvg::usvg::Options {
        resources_dir: None, // Never resolve external filesystem hrefs
        ..Default::default()
    };
    // Explicitly block ALL external URLs and local file references in SVG <image> tags.
    opts.image_href_resolver = resvg::usvg::ImageHrefResolver {
        resolve_string: Box::new(|_href: &str, _opts| None),
        ..Default::default()
    };
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_system_fonts();
    opts.fontdb = std::sync::Arc::new(db);
    opts
}

fn sanitize_svg_markup(raw: &str) -> Result<String, String> {
    let low = raw.to_lowercase();
    if low.contains("<!entity") {
        return Err("Rejected SVG containing unsafe XML entity declarations.".to_string());
    }
    if !low.contains("<svg") {
        return Err("Input file is not a valid SVG document.".to_string());
    }
    // Strip <script>...</script> blocks defensively (usvg already ignores scripts, this adds defense-in-depth).
    let mut cleaned = raw.to_string();
    while let Some(start) = cleaned.to_lowercase().find("<script") {
        let rest = &cleaned[start..];
        if let Some(end_rel) = rest.to_lowercase().find("</script>") {
            let end = start + end_rel + "</script>".len();
            cleaned.replace_range(start..end, "");
        } else {
            return Err("Rejected malformed SVG containing an unclosed <script> tag.".to_string());
        }
    }
    Ok(cleaned)
}

pub fn render_svg_to_image(
    input_path: &Path,
    output_path: &Path,
    out_fmt: &str,
    options: &ConversionOptions,
) -> Result<ConversionOutcome, String> {
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    if input_size > 64 * 1024 * 1024 {
        return Err("SVG file exceeds the 64 MB safety limit.".to_string());
    }
    let raw = std::fs::read_to_string(input_path)
        .map_err(|e| format!("Failed reading SVG as UTF-8 text: {e}"))?;
    let clean_svg = sanitize_svg_markup(&raw)?;
    let fmt = normalize_format_id(out_fmt);
    let opts = build_safe_usvg_options();
    let tree = resvg::usvg::Tree::from_str(&clean_svg, &opts)
        .map_err(|e| format!("Failed parsing SVG vector document: {e}"))?;

    let svg_size = tree.size();
    let src_w = svg_size.width().ceil().max(1.0) as u32;
    let src_h = svg_size.height().ceil().max(1.0) as u32;

    // For vector SVG -> raster, allow rendering at explicit larger dimensions (vectors scale losslessly!).
    let (target_w, target_h) = compute_target_size(
        src_w,
        src_h,
        options.image_width,
        options.image_height,
        options.preserve_aspect_ratio,
        true,
    );

    // Pure-Rust vector-preserving SVG -> PDF
    if fmt == "pdf" {
        let pdf_bytes = svg2pdf::to_pdf(
            &tree,
            svg2pdf::ConversionOptions::default(),
            svg2pdf::PageOptions::default(),
        )
        .map_err(|e| format!("Vector SVG-to-PDF conversion failed: {e}"))?;
        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(output_path, &pdf_bytes)
            .map_err(|e| format!("Failed writing PDF output: {e}"))?;
        if !pdf_bytes.starts_with(b"%PDF-") {
            return Err("Generated PDF failed signature verification.".to_string());
        }
        return Ok(ConversionOutcome {
            output_path: output_path.to_string_lossy().to_string(),
            input_format: "svg".into(),
            output_format: "pdf".into(),
            tool_used: "builtin_svg (svg2pdf)".into(),
            mode_note: "Vector-preserving SVG → PDF".into(),
            is_lossless: true,
            warnings: vec![
                "External SVG links and embedded scripts were blocked during conversion.".into(),
            ],
            input_size_bytes: input_size,
            output_size_bytes: pdf_bytes.len() as u64,
            width: Some(src_w),
            height: Some(src_h),
            duration_seconds: None,
        });
    }

    // Cap extreme pixel dimensions (protect RAM)
    let (tw, th) = if fmt == "ico" {
        (target_w.min(256), target_h.min(256))
    } else {
        (target_w.min(8192), target_h.min(8192))
    };

    let mut pixmap = resvg::tiny_skia::Pixmap::new(tw, th)
        .ok_or_else(|| format!("Requested SVG render size {tw}×{th} is too large or invalid."))?;

    let needs_bg = matches!(fmt.as_str(), "jpg" | "bmp") || !options.preserve_transparency;
    if needs_bg {
        let bg = parse_hex_color(options.background_color.as_deref());
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(bg[0], bg[1], bg[2], 255));
    }

    let sx = tw as f32 / svg_size.width().max(1.0);
    let sy = th as f32 / svg_size.height().max(1.0);
    let transform = resvg::tiny_skia::Transform::from_scale(sx, sy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // Un-premultiply RGBA from tiny_skia
    let mut rgba = RgbaImage::new(tw, th);
    for (i, px) in pixmap.pixels().iter().enumerate() {
        let x = (i as u32) % tw;
        let y = (i as u32) / tw;
        let d = px.demultiply();
        rgba.put_pixel(x, y, Rgba([d.red(), d.green(), d.blue(), d.alpha()]));
    }
    let dyn_img = DynamicImage::ImageRgba8(rgba);
    let mut warnings = vec![
        "Vector SVG was rasterized to fixed pixel dimensions; external resources and scripts were blocked.".into(),
    ];
    let (out_size, w, h) = save_raster_image(&dyn_img, output_path, &fmt, options, &mut warnings)?;

    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: "svg".into(),
        output_format: fmt.clone(),
        tool_used: "builtin_svg (resvg)".into(),
        mode_note: format!("Rendered SVG vector to {w}×{h} {}", fmt.to_uppercase()),
        is_lossless: matches!(fmt.as_str(), "png" | "tiff" | "bmp"),
        warnings,
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: Some(w),
        height: Some(h),
        duration_seconds: None,
    })
}

pub fn convert_raster_native(
    input_path: &Path,
    output_path: &Path,
    detected_in: &str,
    out_fmt: &str,
    is_animated_input: bool,
    options: &ConversionOptions,
) -> Result<ConversionOutcome, String> {
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    let in_fmt = normalize_format_id(detected_in);
    let fmt = normalize_format_id(out_fmt);
    let mut warnings = Vec::new();

    let img = image::open(input_path)
        .map_err(|e| format!("Failed decoding {in_fmt} image (file may be corrupted or unsupported): {e}"))?;

    let (src_w, src_h) = img.dimensions();
    if is_animated_input && fmt != "gif" {
        warnings.push(
            "Source image is animated; the built-in raster converter saved only the first frame as a static image."
                .into(),
        );
    }

    let (mut tw, mut th) = compute_target_size(
        src_w,
        src_h,
        options.image_width,
        options.image_height,
        options.preserve_aspect_ratio,
        options.allow_upscale,
    );
    if fmt == "ico" && (tw > 256 || th > 256) {
        let scale = 256.0 / (tw.max(th) as f64);
        tw = ((tw as f64) * scale).round().max(1.0) as u32;
        th = ((th as f64) * scale).round().max(1.0) as u32;
        warnings.push("ICO dimensions were capped to fit within 256×256 pixels.".into());
    }

    let resized = if tw != src_w || th != src_h {
        img.resize_exact(tw, th, FilterType::Lanczos3)
    } else {
        img
    };

    let (out_size, fw, fh) = save_raster_image(&resized, output_path, &fmt, options, &mut warnings)?;

    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: in_fmt,
        output_format: fmt.clone(),
        tool_used: "builtin_image".into(),
        mode_note: if tw != src_w || th != src_h {
            format!("Resized {src_w}×{src_h} → {fw}×{fh} ({})", fmt.to_uppercase())
        } else {
            format!("Converted to {} ({fw}×{fh})", fmt.to_uppercase())
        },
        is_lossless: matches!(fmt.as_str(), "png" | "tiff" | "bmp"),
        warnings,
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: Some(fw),
        height: Some(fh),
        duration_seconds: None,
    })
}

fn save_raster_image(
    img: &DynamicImage,
    output_path: &Path,
    fmt: &str,
    options: &ConversionOptions,
    warnings: &mut Vec<String>,
) -> Result<(u64, u32, u32), String> {
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let has_alpha = img.color().has_alpha();
    let needs_bg = matches!(fmt, "jpg" | "bmp") || (has_alpha && !options.preserve_transparency);
    let working = if needs_bg {
        if has_alpha && matches!(fmt, "jpg" | "bmp") {
            warnings.push(
                "Transparency was flattened onto the selected background color.".into(),
            );
        }
        DynamicImage::ImageRgba8(flatten_onto_bg(
            img,
            parse_hex_color(options.background_color.as_deref()),
        ))
    } else {
        img.clone()
    };

    let (w, h) = working.dimensions();
    match fmt {
        "jpg" => {
            let quality = options.image_quality.unwrap_or(100).clamp(1, 100);
            let file = std::fs::File::create(output_path)
                .map_err(|e| format!("Failed creating JPEG output: {e}"))?;
            let writer = BufWriter::new(file);
            let mut enc = JpegEncoder::new_with_quality(writer, quality);
            enc.encode_image(&working.to_rgb8())
                .map_err(|e| format!("JPEG encoding failed: {e}"))?;
        }
        "png" => {
            working
                .save_with_format(output_path, ImageFormat::Png)
                .map_err(|e| format!("PNG encoding failed: {e}"))?;
        }
        "webp" => {
            working
                .save_with_format(output_path, ImageFormat::WebP)
                .map_err(|e| format!("WebP encoding failed: {e}"))?;
        }
        "gif" => {
            working
                .save_with_format(output_path, ImageFormat::Gif)
                .map_err(|e| format!("GIF encoding failed: {e}"))?;
        }
        "bmp" => {
            working
                .to_rgb8()
                .save_with_format(output_path, ImageFormat::Bmp)
                .map_err(|e| format!("BMP encoding failed: {e}"))?;
        }
        "tiff" => {
            working
                .save_with_format(output_path, ImageFormat::Tiff)
                .map_err(|e| format!("TIFF encoding failed: {e}"))?;
        }
        "ico" => {
            let rgba = working.to_rgba8();
            let icon_img = ico::IconImage::from_rgba_data(w, h, rgba.into_raw());
            let mut dir = ico::IconDir::new(ico::ResourceType::Icon);
            dir.add_entry(
                ico::IconDirEntry::encode(&icon_img)
                    .map_err(|e| format!("ICO encoding failed: {e}"))?,
            );
            let file = std::fs::File::create(output_path)
                .map_err(|e| format!("Failed creating ICO output: {e}"))?;
            dir.write(file)
                .map_err(|e| format!("Failed writing ICO output: {e}"))?;
        }
        other => {
            return Err(format!("Built-in image engine cannot write format '{other}'."));
        }
    }

    // Verify the written file actually decodes properly!
    let sz = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    if sz == 0 {
        return Err("Converted image output is empty (0 bytes).".to_string());
    }
    let check = image::open(output_path)
        .map_err(|e| format!("Output image failed verification decode: {e}"))?;
    Ok((sz, check.width(), check.height()))
}

/// Optional external image conversion via `libvips` (`vips copy` / `vips thumbnail`) for AVIF/HEIC/JXL.
pub async fn convert_image_libvips(
    input_path: &Path,
    output_path: &Path,
    detected_in: &str,
    out_fmt: &str,
    options: &ConversionOptions,
    tools: &ConverterTools,
) -> Result<ConversionOutcome, String> {
    let vips = tools
        .libvips
        .as_ref()
        .ok_or_else(|| "libvips binary is not installed or configured.".to_string())?;
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let fmt = normalize_format_id(out_fmt);
    let q = options.image_quality.unwrap_or(100).clamp(1, 100);
    let mut target_spec = output_path.to_string_lossy().to_string();
    if matches!(fmt.as_str(), "jpg" | "webp" | "avif" | "heic" | "jxl") {
        let mut params = vec![format!("Q={q}")];
        if options.lossless && matches!(fmt.as_str(), "webp" | "avif" | "jxl") {
            params.push("lossless=true".into());
        }
        target_spec = format!("{target_spec}[{}]", params.join(","));
    }

    let mut cmd = Command::new(vips);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.arg("copy")
        .arg(input_path)
        .arg(&target_spec)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(180), cmd.output())
        .await
        .map_err(|_| "libvips conversion timed out.".to_string())?
        .map_err(|e| format!("Failed spawning libvips: {e}"))?;

    if !out.status.success() || !output_path.is_file() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("libvips error: {err}"));
    }
    let out_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    if out_size == 0 {
        return Err("libvips produced an empty output file.".to_string());
    }
    let dims = image::image_dimensions(output_path).ok();
    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: normalize_format_id(detected_in),
        output_format: fmt.clone(),
        tool_used: "libvips".into(),
        mode_note: format!("Converted via libvips ({})", fmt.to_uppercase()),
        is_lossless: options.lossless || matches!(fmt.as_str(), "png" | "tiff" | "bmp"),
        warnings: Vec::new(),
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: dims.map(|d| d.0),
        height: dims.map(|d| d.1),
        duration_seconds: None,
    })
}

/// Best-effort FFmpeg single-image fallback (e.g. AVIF/HEIC -> JPG/PNG/WebP when libvips isn't installed).
pub async fn convert_image_ffmpeg(
    input_path: &Path,
    output_path: &Path,
    detected_in: &str,
    out_fmt: &str,
    options: &ConversionOptions,
    tools: &ConverterTools,
) -> Result<ConversionOutcome, String> {
    let ffmpeg = tools
        .ffmpeg
        .as_ref()
        .ok_or_else(|| "FFmpeg is not installed or configured.".to_string())?;
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let fmt = normalize_format_id(out_fmt);
    let mut cmd = Command::new(ffmpeg);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(input_path)
        .args(["-frames:v", "1"]);
    if let Some(w) = options.image_width.filter(|&x| x > 0) {
        let h = options
            .image_height
            .filter(|&x| x > 0)
            .map(|x| x as i32)
            .unwrap_or(-1);
        cmd.args(["-vf", &format!("scale='min({w},iw)':'min({h},ih)':force_original_aspect_ratio=decrease")]);
    }
    if fmt == "jpg" {
        let q = options.image_quality.unwrap_or(100).clamp(1, 100);
        let qscale = ((100 - q) as f32 * 0.29 + 2.0).round() as u32;
        cmd.args(["-q:v", &qscale.clamp(2, 31).to_string()]);
    } else if fmt == "webp" {
        let q = options.image_quality.unwrap_or(100).clamp(1, 100);
        cmd.args(["-q:v", &q.to_string()]);
    }
    cmd.arg(output_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(120), cmd.output())
        .await
        .map_err(|_| "FFmpeg image conversion timed out.".to_string())?
        .map_err(|e| format!("Failed spawning FFmpeg: {e}"))?;
    if !out.status.success() || !output_path.is_file() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("FFmpeg image conversion failed: {err}"));
    }
    let check = image::open(output_path)
        .map_err(|e| format!("Converted image failed verification: {e}"))?;
    let out_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: normalize_format_id(detected_in),
        output_format: fmt.clone(),
        tool_used: "ffmpeg".into(),
        mode_note: format!("Converted via FFmpeg ({}×{})", check.width(), check.height()),
        is_lossless: matches!(fmt.as_str(), "png" | "tiff" | "bmp"),
        warnings: vec!["Converted via FFmpeg best-effort image fallback.".into()],
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: Some(check.width()),
        height: Some(check.height()),
        duration_seconds: None,
    })
}
