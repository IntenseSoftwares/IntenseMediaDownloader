//! Modular Universal Conversion Engine facade.
//! Coordinates format detection, capability registry lookup, disk-space checks,
//! engine dispatch (Image/SVG, FFmpeg, Documents, Archives), and output verification.

pub mod archive_conv;
pub mod doc_conv;
pub mod image_conv;
pub mod media_conv;
pub mod registry;

use crate::converter::registry::{
    resolve_capability, ConversionOptions, ConversionOutcome, ConverterTools,
};
use crate::file_detect::detect_file_format;
use crate::ytdlp::ControlSignal;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::watch;

/// Lightweight free disk space guard (best-effort on Windows via GetDiskFreeSpaceExW).
pub fn ensure_sufficient_disk_space(target_dir: &Path, required_bytes: u64) -> Result<(), String> {
    if required_bytes == 0 {
        return Ok(());
    }
    let check_dir = if target_dir.exists() {
        target_dir
    } else {
        target_dir.parent().unwrap_or_else(|| Path::new("."))
    };
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = check_dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                &mut total,
                &mut total_free,
            )
        };
        if ok != 0 && free_avail < required_bytes {
            return Err(format!(
                "Insufficient disk space at '{}': need at least {:.1} MB free, {:.1} MB available.",
                check_dir.display(),
                required_bytes as f64 / (1024.0 * 1024.0),
                free_avail as f64 / (1024.0 * 1024.0)
            ));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (check_dir, required_bytes);
    }
    Ok(())
}

/// Convert any supported local input file into `output_format`, dispatching through the central
/// capability registry and verifying the resulting output before returning `Ok`.
#[allow(clippy::too_many_arguments)]
pub async fn convert_file(
    input_path: &Path,
    output_path: &Path,
    target_format: &str,
    options: &ConversionOptions,
    tools: &ConverterTools,
    control: watch::Receiver<ControlSignal>,
    on_progress: Arc<dyn Fn(f64, String) + Send + Sync>,
) -> Result<ConversionOutcome, String> {
    let detected = detect_file_format(input_path, None)?;
    let cap = resolve_capability(&detected.format, target_format, tools).ok_or_else(|| {
        format!(
            "Unsupported conversion: {} ({}) → {}.",
            detected.display_name,
            detected.format.to_uppercase(),
            target_format.to_uppercase()
        )
    })?;
    if !cap.available {
        return Err(format!(
            "Conversion {} → {} requires {} which is not installed or configured. Open Settings → Updates & Dependencies.",
            detected.format.to_uppercase(),
            cap.output_format.to_uppercase(),
            cap.required_tool_label
        ));
    }

    let in_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        // Reserve at least input size + 10 MB headroom before writing temp/converted output
        ensure_sufficient_disk_space(parent, in_size.saturating_add(10 * 1024 * 1024))?;
    }

    let mut outcome = match cap.required_tool.as_str() {
        "builtin_svg" => {
            let ip = input_path.to_path_buf();
            let op = output_path.to_path_buf();
            let fmt = cap.output_format.clone();
            let opts = options.clone();
            on_progress(-1.0, String::new());
            tokio::task::spawn_blocking(move || image_conv::render_svg_to_image(&ip, &op, &fmt, &opts))
                .await
                .map_err(|e| format!("SVG conversion worker failed: {e}"))??
        }
        "builtin_image" => {
            let ip = input_path.to_path_buf();
            let op = output_path.to_path_buf();
            let det_in = detected.format.clone();
            let fmt = cap.output_format.clone();
            let anim = detected.is_animated;
            let opts = options.clone();
            on_progress(-1.0, String::new());
            tokio::task::spawn_blocking(move || {
                image_conv::convert_raster_native(&ip, &op, &det_in, &fmt, anim, &opts)
            })
            .await
            .map_err(|e| format!("Image conversion worker failed: {e}"))??
        }
        "libvips" => {
            on_progress(-1.0, String::new());
            image_conv::convert_image_libvips(
                input_path,
                output_path,
                &detected.format,
                &cap.output_format,
                options,
                tools,
            )
            .await?
        }
        "ffmpeg" => {
            if detected.category == crate::file_detect::FileCategory::Image {
                on_progress(-1.0, String::new());
                image_conv::convert_image_ffmpeg(
                    input_path,
                    output_path,
                    &detected.format,
                    &cap.output_format,
                    options,
                    tools,
                )
                .await?
            } else {
                media_conv::convert_media_ffmpeg(
                    input_path,
                    output_path,
                    &detected.format,
                    &cap.output_format,
                    options,
                    tools,
                    control,
                    on_progress,
                )
                .await?
            }
        }
        "builtin_markdown" => {
            let ip = input_path.to_path_buf();
            let op = output_path.to_path_buf();
            let opts = options.clone();
            on_progress(-1.0, String::new());
            tokio::task::spawn_blocking(move || doc_conv::convert_markdown_to_html(&ip, &op, &opts))
                .await
                .map_err(|e| format!("Markdown worker failed: {e}"))??
        }
        "libreoffice" => {
            on_progress(-1.0, String::new());
            doc_conv::convert_with_libreoffice(
                input_path,
                output_path,
                &detected.format,
                &cap.output_format,
                tools,
            )
            .await?
        }
        "pandoc" => {
            on_progress(-1.0, String::new());
            doc_conv::convert_with_pandoc(
                input_path,
                output_path,
                &detected.format,
                &cap.output_format,
                tools,
            )
            .await?
        }
        "builtin_archive" | "7z" => {
            on_progress(-1.0, String::new());
            archive_conv::convert_archive(
                input_path,
                output_path,
                &detected.format,
                &cap.output_format,
                options,
                tools,
            )
            .await?
        }
        other => return Err(format!("No converter adapter registered for '{other}'.")),
    };

    for n in detected.notes {
        if !outcome.warnings.contains(&n) {
            outcome.warnings.push(n);
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgba, RgbaImage};

    #[tokio::test]
    async fn converts_images_svg_markdown_and_archives_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        let tools = ConverterTools::default();
        let opts = ConversionOptions::sensible_default();
        let (_tx, rx) = watch::channel(ControlSignal::Running);
        let noop = Arc::new(|_p: f64, _s: String| {});

        // 1. JPG -> PNG & PNG -> WebP
        let src_jpg = tmp.path().join("sample.jpg");
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 24, Rgba([40, 120, 220, 255])));
        img.to_rgb8().save(&src_jpg).unwrap();
        let out_png = tmp.path().join("out.png");
        let r1 = convert_file(&src_jpg, &out_png, "png", &opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        assert_eq!(r1.width, Some(32));
        assert_eq!(r1.height, Some(24));
        assert!(image::open(&out_png).is_ok());

        let out_webp = tmp.path().join("out.webp");
        let r2 = convert_file(&out_png, &out_webp, "webp", &opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        assert_eq!(r2.output_format, "webp");
        assert!(image::open(&out_webp).is_ok());

        // 2. TIFF -> PNG
        let src_tiff = tmp.path().join("sample.tiff");
        img.save(&src_tiff).unwrap();
        let tiff_png = tmp.path().join("tiff_out.png");
        convert_file(&src_tiff, &tiff_png, "png", &opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        assert!(image::open(&tiff_png).is_ok());

        // 3. SVG -> PNG, SVG -> WebP, SVG -> PDF (with <script> & external href blocked!)
        let src_svg = tmp.path().join("icon.svg");
        std::fs::write(
            &src_svg,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48" viewBox="0 0 64 48">
                <script>alert('xss')</script>
                <rect width="64" height="48" fill="#3159cf"/>
                <circle cx="32" cy="24" r="14" fill="#ffffff"/>
                <image href="http://127.0.0.1/evil.png" width="10" height="10"/>
            </svg>"##,
        )
        .unwrap();
        let svg_png = tmp.path().join("svg_out.png");
        let mut svg_opts = opts.clone();
        svg_opts.image_width = Some(128);
        let rs1 = convert_file(&src_svg, &svg_png, "png", &svg_opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        assert_eq!(rs1.width, Some(128));
        assert_eq!(rs1.height, Some(96));
        let svg_webp = tmp.path().join("svg_out.webp");
        convert_file(&src_svg, &svg_webp, "webp", &svg_opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        assert!(image::open(&svg_webp).is_ok());
        let svg_pdf = tmp.path().join("svg_out.pdf");
        convert_file(&src_svg, &svg_pdf, "pdf", &opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        assert!(std::fs::read(&svg_pdf).unwrap().starts_with(b"%PDF-"));

        // 4. Markdown -> sanitized HTML
        let src_md = tmp.path().join("doc.md");
        std::fs::write(&src_md, "# Hello\n\n<script>bad()</script>\n\n- item 1\n").unwrap();
        let out_html = tmp.path().join("doc.html");
        convert_file(&src_md, &out_html, "html", &opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        let html_str = std::fs::read_to_string(&out_html).unwrap();
        assert!(html_str.contains("<h1>Hello</h1>"));
        assert!(!html_str.contains("<script>bad()</script>"));

        // 5. ZIP -> TAR.GZ (and verify contents survive)
        let src_zip = tmp.path().join("pkg.zip");
        {
            let f = std::fs::File::create(&src_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("sub/hello.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            use std::io::Write;
            zw.write_all(b"world!").unwrap();
            zw.finish().unwrap();
        }
        let out_tgz = tmp.path().join("pkg.tar.gz");
        convert_file(&src_zip, &out_tgz, "tar.gz", &opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        let f_tgz = std::fs::File::open(&out_tgz).unwrap();
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(f_tgz));
        let names: Vec<String> = tar
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().to_string())
            .collect();
        assert!(names.iter().any(|n| n.ends_with("hello.txt")));

        // 6. Corrupted input & unsupported format fail cleanly
        let bad_img = tmp.path().join("corrupt.png");
        std::fs::write(&bad_img, b"\x89PNG\r\n\x1a\nGARBAGE").unwrap();
        assert!(convert_file(&bad_img, &tmp.path().join("x.jpg"), "jpg", &opts, &tools, rx.clone(), noop.clone())
            .await
            .is_err());

        let fake_exe = tmp.path().join("app.exe");
        std::fs::write(&fake_exe, b"MZ\x90\x00test").unwrap();
        assert!(convert_file(&fake_exe, &tmp.path().join("x.png"), "png", &opts, &tools, rx, noop)
            .await
            .is_err());
    }
}
