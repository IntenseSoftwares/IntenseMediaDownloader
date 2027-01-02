//! Central conversion capability registry.
//! Declares every valid (input, output) conversion path, its required engine/tool,
//! lossless/re-encode/lossy properties, support level ("full" | "best_effort"),
//! honest caveats, and dynamically filters outputs/presets against actually installed tools.

use crate::file_detect::{category_for_format, display_name_for_format, normalize_format_id, FileCategory};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct ConverterTools {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub sevenzip: Option<PathBuf>,
    pub pandoc: Option<PathBuf>,
    pub libreoffice: Option<PathBuf>,
    pub libvips: Option<PathBuf>,
}

impl ConverterTools {
    pub fn has_tool(&self, tool_id: &str) -> bool {
        match tool_id {
            "builtin_image" | "builtin_svg" | "builtin_markdown" | "builtin_archive" => true,
            "ffmpeg" => self.ffmpeg.as_ref().is_some_and(|p| p.is_file()),
            "ffprobe" => self.ffprobe.as_ref().is_some_and(|p| p.is_file()),
            "7z" => self.sevenzip.as_ref().is_some_and(|p| p.is_file()),
            "pandoc" => self.pandoc.as_ref().is_some_and(|p| p.is_file()),
            "libreoffice" => self.libreoffice.as_ref().is_some_and(|p| p.is_file()),
            "libvips" => self.libvips.as_ref().is_some_and(|p| p.is_file()),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ConversionOptions {
    // Image options
    pub image_quality: Option<u8>,       // 1..=100 (for JPG, WebP, AVIF)
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub preserve_aspect_ratio: bool,
    pub allow_upscale: bool,
    pub background_color: Option<String>, // "#ffffff"
    pub preserve_transparency: bool,
    pub lossless: bool,
    pub preserve_animation: bool,

    // Video options
    pub video_codec: Option<String>,      // "copy" | "h264" | "h265" | "vp9" | "av1"
    pub audio_codec: Option<String>,      // "copy" | "aac" | "opus" | "mp3" | "flac" | "none"
    pub video_crf: Option<u8>,            // 0..=51
    pub video_bitrate_kbps: Option<u32>,
    pub video_resolution: Option<String>, // "original" | "2160" | "1440" | "1080" | "720" | "480"
    pub video_fps: Option<u32>,
    pub remux_if_compatible: bool,
    pub keep_subtitles: bool,
    pub preserve_chapters: bool,
    pub audio_track_index: Option<usize>,
    pub subtitle_track_index: Option<usize>,

    // Audio options
    pub audio_bitrate_kbps: Option<u32>,
    pub audio_sample_rate: Option<u32>,
    pub audio_channels: Option<u8>,
    pub preserve_metadata: bool,

    // Document options
    pub pdf_page_size: Option<String>, // "A4" | "Letter"
    pub doc_standalone_html: bool,
    pub doc_sanitize_html: bool,

    // Archive options
    pub compression_level: Option<u8>, // 0..=9
    pub preserve_dir_structure: bool,
    pub archive_password: Option<String>,
}

impl ConversionOptions {
    pub fn sensible_default() -> Self {
        Self {
            image_quality: Some(100),
            preserve_aspect_ratio: true,
            allow_upscale: false,
            background_color: Some("#ffffff".into()),
            preserve_transparency: true,
            lossless: false,
            preserve_animation: true,
            remux_if_compatible: true,
            keep_subtitles: true,
            preserve_chapters: true,
            audio_bitrate_kbps: Some(192),
            preserve_metadata: true,
            doc_standalone_html: true,
            doc_sanitize_html: true,
            compression_level: Some(6),
            preserve_dir_structure: true,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionCapability {
    pub input_format: String,
    pub output_format: String,
    pub output_display_name: String,
    pub input_category: FileCategory,
    pub output_category: FileCategory,
    pub required_tool: String,
    pub required_tool_label: String,
    pub available: bool,
    pub is_lossless: bool,
    pub requires_reencode: bool,
    pub potentially_lossy: bool,
    pub preserves_vector: bool,
    /// "full" | "best_effort"
    pub support_level: String,
    pub quality_options: Vec<String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionPreset {
    pub id: String,
    pub label: String,
    pub category: FileCategory,
    pub input_formats: Vec<String>,
    pub output_format: String,
    pub required_tool: String,
    pub description: String,
    pub available: bool,
    pub options: ConversionOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionOutcome {
    pub output_path: String,
    pub input_format: String,
    pub output_format: String,
    pub tool_used: String,
    pub mode_note: String, // e.g. "Remuxed (stream copy)" | "Transcoded" | "Rendered SVG"
    pub is_lossless: bool,
    pub warnings: Vec<String>,
    pub input_size_bytes: u64,
    pub output_size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_seconds: Option<f64>,
}

pub const RASTER_NATIVE_IN: &[&str] = &["jpg", "png", "webp", "gif", "bmp", "tiff", "ico"];
pub const RASTER_NATIVE_OUT: &[&str] = &["jpg", "png", "webp", "gif", "bmp", "tiff", "ico"];
pub const RASTER_VIPS_EXT: &[&str] = &["avif", "heic", "jxl"];
pub const VIDEO_FORMATS: &[&str] = &[
    "mp4", "mkv", "mov", "webm", "avi", "m4v", "mpg", "ts", "flv", "3gp", "wmv", "ogv",
];
pub const AUDIO_FORMATS: &[&str] = &[
    "mp3", "m4a", "aac", "flac", "wav", "opus", "ogg", "wma", "aiff", "alac",
];
pub const NATIVE_ARCHIVE_OUT: &[&str] = &["zip", "tar", "tar.gz", "tar.bz2", "tar.xz"];
pub const NATIVE_ARCHIVE_IN: &[&str] = &[
    "zip", "tar", "tar.gz", "gz", "tar.bz2", "bz2", "tar.xz", "xz",
];

fn tool_display_name(tool: &str) -> &'static str {
    match tool {
        "builtin_image" => "Built-in Image Engine",
        "builtin_svg" => "Built-in SVG Renderer (resvg / svg2pdf)",
        "builtin_markdown" => "Built-in Markdown Engine",
        "builtin_archive" => "Built-in Archive Engine",
        "ffmpeg" => "FFmpeg",
        "7z" => "7-Zip",
        "pandoc" => "Pandoc",
        "libreoffice" => "LibreOffice",
        "libvips" => "libvips",
        _ => "External Tool",
    }
}

/// Resolve the single best conversion capability for a given `(input_format, output_format)` pair.
pub fn resolve_capability(
    raw_in: &str,
    raw_out: &str,
    tools: &ConverterTools,
) -> Option<ConversionCapability> {
    let inp = normalize_format_id(raw_in);
    let out = normalize_format_id(raw_out);
    if inp.is_empty() || out.is_empty() || inp == out {
        return None;
    }

    let in_cat = category_for_format(&inp);
    let out_cat = category_for_format(&out);

    // 1. SVG vector conversions
    if inp == "svg" {
        if out == "pdf" {
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "builtin_svg".into(),
                required_tool_label: tool_display_name("builtin_svg").into(),
                available: true,
                is_lossless: true,
                requires_reencode: false,
                potentially_lossy: false,
                preserves_vector: true,
                support_level: "full".into(),
                quality_options: vec!["dimensions".into()],
                warning: Some("Vector paths are preserved in PDF. External SVG references and scripts are blocked for security.".into()),
            });
        }
        if matches!(out.as_str(), "png" | "webp" | "jpg" | "bmp" | "tiff" | "ico") {
            let opaque = matches!(out.as_str(), "jpg" | "bmp");
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "builtin_svg".into(),
                required_tool_label: tool_display_name("builtin_svg").into(),
                available: true,
                is_lossless: matches!(out.as_str(), "png" | "tiff" | "bmp"),
                requires_reencode: true,
                potentially_lossy: matches!(out.as_str(), "jpg" | "webp"),
                preserves_vector: false,
                support_level: "full".into(),
                quality_options: vec![
                    "dimensions".into(),
                    "aspect_ratio".into(),
                    "background_color".into(),
                    "transparency".into(),
                    "quality".into(),
                ],
                warning: Some(if opaque {
                    "Rasterizes vector SVG into pixels and flattens transparency onto the selected background color.".into()
                } else {
                    "Rasterizes vector SVG into fixed-resolution pixels (external links and scripts are blocked for security).".into()
                }),
            });
        }
        return None;
    }

    // 2. Native raster -> native raster
    if RASTER_NATIVE_IN.contains(&inp.as_str()) && RASTER_NATIVE_OUT.contains(&out.as_str()) {
        let out_lossy = out == "jpg";
        let out_lossless = matches!(out.as_str(), "png" | "bmp" | "tiff");
        let warning = if inp == "gif" && out != "gif" {
            Some("Animated GIFs will be converted to a static image (first frame) unless an animated output is supported.".into())
        } else if matches!(inp.as_str(), "png" | "webp" | "tiff" | "ico" | "gif")
            && matches!(out.as_str(), "jpg" | "bmp")
        {
            Some("Transparency will be flattened onto the selected background color.".into())
        } else if out == "ico" {
            Some("ICO outputs are capped at 256×256 pixels.".into())
        } else if out == "webp" {
            Some("Built-in WebP encoder writes lossless WebP; choose JPG or install libvips/FFmpeg for custom lossy WebP compression.".into())
        } else {
            None
        };
        return Some(ConversionCapability {
            input_format: inp,
            output_format: out.clone(),
            output_display_name: display_name_for_format(&out),
            input_category: in_cat,
            output_category: out_cat,
            required_tool: "builtin_image".into(),
            required_tool_label: tool_display_name("builtin_image").into(),
            available: true,
            is_lossless: out_lossless,
            requires_reencode: true,
            potentially_lossy: out_lossy || out == "gif",
            preserves_vector: false,
            support_level: "full".into(),
            quality_options: if out == "jpg" {
                vec!["quality".into(), "dimensions".into(), "background_color".into()]
            } else if out == "webp" {
                vec!["lossless".into(), "quality".into(), "dimensions".into(), "transparency".into()]
            } else {
                vec!["dimensions".into(), "transparency".into()]
            },
            warning,
        });
    }

    // 3. Extended raster images (AVIF / HEIC / JXL) via optional libvips (or FFmpeg for AVIF/HEIC -> raster)
    if (RASTER_VIPS_EXT.contains(&inp.as_str()) || RASTER_VIPS_EXT.contains(&out.as_str()))
        && in_cat == FileCategory::Image
        && out_cat == FileCategory::Image
        && out != "svg"
    {
        if tools.has_tool("libvips") {
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "libvips".into(),
                required_tool_label: tool_display_name("libvips").into(),
                available: true,
                is_lossless: matches!(out.as_str(), "png" | "tiff" | "bmp"),
                requires_reencode: true,
                potentially_lossy: matches!(out.as_str(), "jpg" | "webp" | "avif" | "heic" | "jxl"),
                preserves_vector: false,
                support_level: "full".into(),
                quality_options: vec!["quality".into(), "dimensions".into(), "lossless".into()],
                warning: Some("Uses installed libvips runtime; exact codec support depends on your libvips build.".into()),
            });
        }
        // Fallback: allow AVIF/HEIC decode/encode via FFmpeg when available (honest best-effort)
        if out != "jxl" && inp != "jxl" && tools.has_tool("ffmpeg") && matches!(out.as_str(), "jpg" | "png" | "webp" | "bmp" | "tiff") {
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "ffmpeg".into(),
                required_tool_label: tool_display_name("ffmpeg").into(),
                available: true,
                is_lossless: matches!(out.as_str(), "png" | "tiff" | "bmp"),
                requires_reencode: true,
                potentially_lossy: matches!(out.as_str(), "jpg" | "webp"),
                preserves_vector: false,
                support_level: "best_effort".into(),
                quality_options: vec!["quality".into(), "dimensions".into()],
                warning: Some("Uses FFmpeg image decoding (best-effort). Install libvips for full HEIC/AVIF/JXL support.".into()),
            });
        }
        return Some(ConversionCapability {
            input_format: inp,
            output_format: out.clone(),
            output_display_name: display_name_for_format(&out),
            input_category: in_cat,
            output_category: out_cat,
            required_tool: "libvips".into(),
            required_tool_label: tool_display_name("libvips").into(),
            available: false,
            is_lossless: false,
            requires_reencode: true,
            potentially_lossy: true,
            preserves_vector: false,
            support_level: "best_effort".into(),
            quality_options: vec![],
            warning: Some("Requires optional libvips installation (see Settings → Updates & Dependencies).".into()),
        });
    }

    // 4. Video -> Video / Video -> Audio / Video -> GIF via FFmpeg
    if VIDEO_FORMATS.contains(&inp.as_str()) {
        if VIDEO_FORMATS.contains(&out.as_str()) {
            let avail = tools.has_tool("ffmpeg");
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "ffmpeg".into(),
                required_tool_label: tool_display_name("ffmpeg").into(),
                available: avail,
                is_lossless: false,
                requires_reencode: false, // remux checked dynamically by FFprobe
                potentially_lossy: true,
                preserves_vector: false,
                support_level: "full".into(),
                quality_options: vec![
                    "remux_if_compatible".into(),
                    "video_codec".into(),
                    "audio_codec".into(),
                    "video_crf".into(),
                    "video_bitrate_kbps".into(),
                    "video_resolution".into(),
                    "video_fps".into(),
                    "keep_subtitles".into(),
                    "preserve_chapters".into(),
                ],
                warning: Some("Attempts lossless remux (stream copy) first when codecs match the target container; transcodes only if required.".into()),
            });
        }
        if AUDIO_FORMATS.contains(&out.as_str()) {
            let out_lossless = matches!(out.as_str(), "flac" | "wav" | "aiff" | "alac");
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "ffmpeg".into(),
                required_tool_label: tool_display_name("ffmpeg").into(),
                available: tools.has_tool("ffmpeg"),
                is_lossless: out_lossless,
                requires_reencode: true,
                potentially_lossy: !out_lossless,
                preserves_vector: false,
                support_level: "full".into(),
                quality_options: vec![
                    "audio_bitrate_kbps".into(),
                    "audio_sample_rate".into(),
                    "audio_channels".into(),
                    "preserve_metadata".into(),
                ],
                warning: Some("Extracts audio track only; video stream is omitted.".into()),
            });
        }
        if out == "gif" {
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "ffmpeg".into(),
                required_tool_label: tool_display_name("ffmpeg").into(),
                available: tools.has_tool("ffmpeg"),
                is_lossless: false,
                requires_reencode: true,
                potentially_lossy: true,
                preserves_vector: false,
                support_level: "full".into(),
                quality_options: vec!["video_resolution".into(), "video_fps".into()],
                warning: Some("GIF is limited to 256 colors and drops audio. Consider WebM or MP4 for higher quality.".into()),
            });
        }
    }

    // 5. Audio -> Audio via FFmpeg
    if AUDIO_FORMATS.contains(&inp.as_str()) && AUDIO_FORMATS.contains(&out.as_str()) {
        let src_lossless = matches!(inp.as_str(), "flac" | "wav" | "aiff" | "alac");
        let dst_lossless = matches!(out.as_str(), "flac" | "wav" | "aiff" | "alac");
        let warning = if !src_lossless && dst_lossless {
            Some("Converting a lossy source to a lossless format does NOT restore lost audio fidelity.".into())
        } else if src_lossless && !dst_lossless {
            Some("Lossy encoding will discard audio detail that cannot be recovered.".into())
        } else {
            None
        };
        return Some(ConversionCapability {
            input_format: inp,
            output_format: out.clone(),
            output_display_name: display_name_for_format(&out),
            input_category: in_cat,
            output_category: out_cat,
            required_tool: "ffmpeg".into(),
            required_tool_label: tool_display_name("ffmpeg").into(),
            available: tools.has_tool("ffmpeg"),
            is_lossless: src_lossless && dst_lossless,
            requires_reencode: true,
            potentially_lossy: !dst_lossless,
            preserves_vector: false,
            support_level: "full".into(),
            quality_options: vec![
                "audio_bitrate_kbps".into(),
                "audio_sample_rate".into(),
                "audio_channels".into(),
                "preserve_metadata".into(),
            ],
            warning,
        });
    }

    // 6. Document conversions
    // 6a. Built-in pure Rust Markdown -> HTML
    if inp == "md" && out == "html" {
        return Some(ConversionCapability {
            input_format: inp,
            output_format: out.clone(),
            output_display_name: display_name_for_format(&out),
            input_category: in_cat,
            output_category: out_cat,
            required_tool: "builtin_markdown".into(),
            required_tool_label: tool_display_name("builtin_markdown").into(),
            available: true,
            is_lossless: false,
            requires_reencode: true,
            potentially_lossy: false,
            preserves_vector: false,
            support_level: "full".into(),
            quality_options: vec!["doc_standalone_html".into(), "doc_sanitize_html".into()],
            warning: None,
        });
    }

    // 6b. LibreOffice office / PDF conversions (authoritative engine for DOCX/DOC/ODT/RTF/HTML -> PDF)
    let lo_in = ["docx", "doc", "odt", "rtf", "txt", "html", "pptx", "ppt", "xlsx", "xls", "ods", "odp"];
    let lo_out = ["pdf", "docx", "odt", "rtf", "txt", "html"];
    if lo_in.contains(&inp.as_str()) && lo_out.contains(&out.as_str()) {
        // Prefer LibreOffice for PDF and legacy DOC/office fidelity; Pandoc as alternative for non-PDF markup.
        let lo_avail = tools.has_tool("libreoffice");
        let pandoc_ok = out != "pdf"
            && matches!(inp.as_str(), "docx" | "odt" | "rtf" | "html" | "md" | "epub" | "latex" | "txt")
            && matches!(out.as_str(), "docx" | "odt" | "rtf" | "html" | "md" | "epub" | "latex" | "txt");
        let pandoc_avail = pandoc_ok && tools.has_tool("pandoc");

        if lo_avail {
            return Some(ConversionCapability {
                input_format: inp.clone(),
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "libreoffice".into(),
                required_tool_label: tool_display_name("libreoffice").into(),
                available: true,
                is_lossless: false,
                requires_reencode: true,
                potentially_lossy: true,
                preserves_vector: out == "pdf",
                support_level: if out == "pdf" && matches!(inp.as_str(), "docx" | "odt" | "rtf") {
                    "full".into()
                } else {
                    "best_effort".into()
                },
                quality_options: vec!["pdf_page_size".into()],
                warning: (out != "pdf" || inp == "html")
                    .then(|| "Complex styling, fonts, or macros may vary between document formats.".into()),
            });
        }
        if pandoc_avail {
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "pandoc".into(),
                required_tool_label: tool_display_name("pandoc").into(),
                available: true,
                is_lossless: false,
                requires_reencode: true,
                potentially_lossy: true,
                preserves_vector: false,
                support_level: "best_effort".into(),
                quality_options: vec![],
                warning: Some("Converted via Pandoc; exact visual layout from word processors may not be preserved.".into()),
            });
        }
        // Advertise unavailable only cleanly via resolve_capability (list_valid_outputs skips unavailable by default).
        if out == "pdf" {
            return Some(ConversionCapability {
                input_format: inp,
                output_format: out.clone(),
                output_display_name: display_name_for_format(&out),
                input_category: in_cat,
                output_category: out_cat,
                required_tool: "libreoffice".into(),
                required_tool_label: tool_display_name("libreoffice").into(),
                available: false,
                is_lossless: false,
                requires_reencode: true,
                potentially_lossy: true,
                preserves_vector: true,
                support_level: "full".into(),
                quality_options: vec![],
                warning: Some("Requires LibreOffice (optional engine). Install or configure its path in Settings → Updates & Dependencies.".into()),
            });
        }
    }

    // 6c. Pandoc markup / ebook conversions (EPUB, MD, LaTeX, DOCX, ODT, RTF, HTML, TXT)
    let pan_in = ["md", "html", "docx", "odt", "rtf", "epub", "latex", "txt"];
    let pan_out = ["md", "html", "docx", "odt", "rtf", "epub", "latex", "txt", "pdf"];
    if pan_in.contains(&inp.as_str()) && pan_out.contains(&out.as_str()) {
        // EPUB/MD/LaTeX -> PDF requires Pandoc + PDF engine (or LibreOffice unavailable here); treat honestly as best_effort!
        let avail = if out == "pdf" {
            tools.has_tool("pandoc") && tools.has_tool("libreoffice")
        } else {
            tools.has_tool("pandoc")
        };
        let req_tool = if out == "pdf" && !tools.has_tool("pandoc") {
            "pandoc"
        } else if out == "pdf" && !tools.has_tool("libreoffice") {
            "libreoffice"
        } else {
            "pandoc"
        };
        return Some(ConversionCapability {
            input_format: inp,
            output_format: out.clone(),
            output_display_name: display_name_for_format(&out),
            input_category: in_cat,
            output_category: out_cat,
            required_tool: req_tool.into(),
            required_tool_label: tool_display_name(req_tool).into(),
            available: avail,
            is_lossless: false,
            requires_reencode: true,
            potentially_lossy: true,
            preserves_vector: out == "pdf",
            support_level: "best_effort".into(),
            quality_options: if out == "pdf" { vec!["pdf_page_size".into()] } else { vec![] },
            warning: Some(if out == "pdf" {
                "Renders document via Pandoc + LibreOffice (best-effort layout fidelity).".into()
            } else {
                "Structural conversion via Pandoc; visual styling may differ from the original.".into()
            }),
        });
    }

    // 7. Archive conversions (repacking safely — never changing inner file formats!)
    let arch_in_native = NATIVE_ARCHIVE_IN.contains(&inp.as_str());
    let arch_in_7z = matches!(inp.as_str(), "7z" | "rar");
    let arch_out_native = NATIVE_ARCHIVE_OUT.contains(&out.as_str());
    let arch_out_7z = out == "7z";

    if (arch_in_native || arch_in_7z) && (arch_out_native || arch_out_7z) {
        let needs_7z = arch_in_7z || arch_out_7z;
        let req_tool = if needs_7z { "7z" } else { "builtin_archive" };
        let avail = tools.has_tool(req_tool);
        return Some(ConversionCapability {
            input_format: inp,
            output_format: out.clone(),
            output_display_name: display_name_for_format(&out),
            input_category: in_cat,
            output_category: out_cat,
            required_tool: req_tool.into(),
            required_tool_label: tool_display_name(req_tool).into(),
            available: avail,
            is_lossless: true,
            requires_reencode: true,
            potentially_lossy: false,
            preserves_vector: false,
            support_level: "full".into(),
            quality_options: vec![
                "compression_level".into(),
                "preserve_dir_structure".into(),
                "archive_password".into(),
            ],
            warning: Some(
                "Repacks the archive container safely without altering the formats of files inside."
                    .into(),
            ),
        });
    }

    None
}

/// Returns all VALID output formats for `input_format`.
/// When `include_unavailable` is `false`, only outputs whose required engine is installed are returned.
pub fn list_valid_outputs(
    input_format: &str,
    tools: &ConverterTools,
    include_unavailable: bool,
) -> Vec<ConversionCapability> {
    let inp = normalize_format_id(input_format);
    let candidates: &[&str] = &[
        // Images
        "png", "jpg", "webp", "gif", "bmp", "tiff", "ico", "avif", "heic", "jxl",
        // Video
        "mp4", "mkv", "mov", "webm", "avi", "m4v", "mpg", "ts", "flv", "3gp", "wmv", "ogv",
        // Audio
        "mp3", "m4a", "aac", "flac", "wav", "opus", "ogg", "wma", "aiff", "alac",
        // Documents
        "pdf", "docx", "odt", "rtf", "txt", "html", "md", "epub", "latex",
        // Archives
        "zip", "7z", "tar", "tar.gz", "tar.bz2", "tar.xz",
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for c in candidates {
        if *c == inp || !seen.insert(*c) {
            continue;
        }
        if let Some(cap) = resolve_capability(&inp, c, tools) {
            if include_unavailable || cap.available {
                out.push(cap);
            }
        }
    }
    out
}

/// Sensible presets filtered so only genuinely available presets are exposed as active choices.
pub fn list_available_presets(tools: &ConverterTools, only_available: bool) -> Vec<ConversionPreset> {
    let mk = |id: &str,
              label: &str,
              category: FileCategory,
              ins: &[&str],
              out: &str,
              req: &str,
              desc: &str,
              opts: ConversionOptions| {
        ConversionPreset {
            id: id.into(),
            label: label.into(),
            category,
            input_formats: ins.iter().map(|s| (*s).to_string()).collect(),
            output_format: out.into(),
            required_tool: req.into(),
            description: desc.into(),
            available: tools.has_tool(req),
            options: opts,
        }
    };
    let def = ConversionOptions::sensible_default();
    let all = vec![
        // Images
        mk("jpg_to_png", "JPG → PNG", FileCategory::Image, &["jpg"], "png", "builtin_image", "Lossless PNG output without re-compression artifacts", def.clone()),
        mk("png_to_webp", "PNG → WebP", FileCategory::Image, &["png"], "webp", "builtin_image", "Compact lossless WebP image preserving transparency", def.clone()),
        mk("jpg_to_webp", "JPG → WebP", FileCategory::Image, &["jpg"], "webp", "builtin_image", "Convert JPEG to modern WebP format", def.clone()),
        mk("svg_to_png", "SVG → PNG", FileCategory::Image, &["svg"], "png", "builtin_svg", "Safely rasterize vector SVG to transparent PNG", def.clone()),
        mk("svg_to_webp", "SVG → WebP", FileCategory::Image, &["svg"], "webp", "builtin_svg", "Safely rasterize vector SVG to WebP", def.clone()),
        mk("svg_to_pdf", "SVG → PDF (Vector)", FileCategory::Image, &["svg"], "pdf", "builtin_svg", "Preserve scalable vector paths inside PDF", def.clone()),
        mk("gif_to_webp", "GIF → WebP", FileCategory::Image, &["gif"], "webp", "builtin_image", "Convert GIF to static WebP (first frame)", def.clone()),
        mk("tiff_to_png", "TIFF → PNG", FileCategory::Image, &["tiff"], "png", "builtin_image", "Lossless PNG from TIFF image", def.clone()),
        // Video
        mk("mkv_to_mp4", "MKV → MP4", FileCategory::Video, &["mkv"], "mp4", "ffmpeg", "Remux without re-encoding when codecs match MP4; otherwise transcode", def.clone()),
        mk("mov_to_mp4", "MOV → MP4", FileCategory::Video, &["mov"], "mp4", "ffmpeg", "Compatible MP4 container (stream copy if possible)", def.clone()),
        mk("avi_to_mp4", "AVI → MP4", FileCategory::Video, &["avi"], "mp4", "ffmpeg", "Convert legacy AVI video to widely supported H.264/AAC MP4", def.clone()),
        mk("mp4_to_webm", "MP4 → WebM", FileCategory::Video, &["mp4"], "webm", "ffmpeg", "Transcode MP4 to open WebM (VP9/Opus)", def.clone()),
        mk("video_to_mp3", "Video → MP3 Audio", FileCategory::Video, VIDEO_FORMATS, "mp3", "ffmpeg", "Extract audio track as MP3", def.clone()),
        mk("video_to_gif", "Video → GIF", FileCategory::Video, VIDEO_FORMATS, "gif", "ffmpeg", "Create animated GIF using two-pass palette", def.clone()),
        // Audio
        mk("wav_to_mp3", "WAV → MP3", FileCategory::Audio, &["wav"], "mp3", "ffmpeg", "Encode WAV to compact MP3 (192 kbps default)", def.clone()),
        mk("flac_to_mp3", "FLAC → MP3", FileCategory::Audio, &["flac"], "mp3", "ffmpeg", "Encode lossless FLAC to portable MP3", def.clone()),
        mk("mp3_to_wav", "MP3 → WAV", FileCategory::Audio, &["mp3"], "wav", "ffmpeg", "Decode MP3 to uncompressed PCM WAV (does not restore lost quality)", def.clone()),
        mk("m4a_to_mp3", "M4A → MP3", FileCategory::Audio, &["m4a"], "mp3", "ffmpeg", "Transcode M4A/AAC to MP3", def.clone()),
        mk("flac_to_wav", "FLAC → WAV", FileCategory::Audio, &["flac"], "wav", "ffmpeg", "Lossless decode from FLAC to PCM WAV", def.clone()),
        // Documents
        mk("md_to_html", "Markdown → HTML", FileCategory::Document, &["md"], "html", "builtin_markdown", "Safe standalone HTML document with script sanitization", def.clone()),
        mk("docx_to_pdf", "DOCX → PDF", FileCategory::Document, &["docx"], "pdf", "libreoffice", "High-fidelity PDF export via LibreOffice", def.clone()),
        mk("html_to_pdf", "HTML → PDF", FileCategory::Document, &["html"], "pdf", "libreoffice", "Best-effort PDF export via LibreOffice", def.clone()),
        mk("epub_to_pdf", "EPUB → PDF", FileCategory::Document, &["epub"], "pdf", "pandoc", "Convert EPUB eBook to PDF (requires Pandoc + LibreOffice)", def.clone()),
        mk("docx_to_odt", "DOCX → ODT", FileCategory::Document, &["docx"], "odt", "libreoffice", "Convert Word document to OpenDocument Text", def.clone()),
        // Archives
        mk("zip_to_targz", "ZIP → TAR.GZ", FileCategory::Archive, &["zip"], "tar.gz", "builtin_archive", "Safely extract and repack ZIP contents as TAR.GZ", def.clone()),
        mk("zip_to_7z", "ZIP → 7Z", FileCategory::Archive, &["zip"], "7z", "7z", "Repack ZIP archive as high-compression 7-Zip archive", def.clone()),
    ];
    all.into_iter()
        .filter(|p| !only_available || p.available)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_unavailable_optional_tools_and_blocks_impossible_pairs() {
        let minimal = ConverterTools::default();
        // Native conversions always available
        assert!(resolve_capability("jpg", "png", &minimal).unwrap().available);
        assert!(resolve_capability("svg", "webp", &minimal).unwrap().available);
        assert!(resolve_capability("svg", "pdf", &minimal).unwrap().available);
        assert!(resolve_capability("md", "html", &minimal).unwrap().available);
        assert!(resolve_capability("zip", "tar.gz", &minimal).unwrap().available);
        // Optional tools unavailable when missing
        assert!(!resolve_capability("docx", "pdf", &minimal).unwrap().available);
        assert!(!resolve_capability("zip", "7z", &minimal).unwrap().available);
        assert!(!resolve_capability("mkv", "mp4", &minimal).unwrap().available);
        // Impossible pairs strictly None
        assert!(resolve_capability("exe", "png", &minimal).is_none());
        assert!(resolve_capability("zip", "mp3", &minimal).is_none());
        assert!(resolve_capability("png", "docx", &minimal).is_none());
        assert!(resolve_capability("jpg", "jpg", &minimal).is_none());
        // list_valid_outputs with only_available=true hides unavailable
        let outs = list_valid_outputs("docx", &minimal, false);
        assert!(outs.is_empty());
        let presets = list_available_presets(&minimal, true);
        assert!(presets.iter().all(|p| p.available));
        assert!(!presets.iter().any(|p| p.id == "docx_to_pdf"));
    }
}
