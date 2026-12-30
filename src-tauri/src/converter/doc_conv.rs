//! Document conversion adapters:
//! - Pure-Rust Markdown -> sanitized HTML (`pulldown-cmark`).
//! - Optional LibreOffice headless (`soffice --headless --convert-to ...`) for office & PDF fidelity.
//! - Optional Pandoc (`pandoc`) for markup, EPUB, LaTeX, and text conversions.
//! Never fakes DOCX->PDF with raw HTML hacks, and sanitizes untrusted scripts/external resources.

use crate::converter::registry::{ConversionOptions, ConversionOutcome, ConverterTools};
use crate::file_detect::normalize_format_id;
use pulldown_cmark::{html, Event, Options, Parser};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Built-in pure-Rust Markdown -> HTML conversion with strict script/HTML escaping when enabled.
pub fn convert_markdown_to_html(
    input_path: &Path,
    output_path: &Path,
    options: &ConversionOptions,
) -> Result<ConversionOutcome, String> {
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    if input_size > 32 * 1024 * 1024 {
        return Err("Markdown file exceeds the 32 MB safety limit.".to_string());
    }
    let md = std::fs::read_to_string(input_path)
        .map_err(|e| format!("Failed reading Markdown file: {e}"))?;

    let mut md_opts = Options::empty();
    md_opts.insert(Options::ENABLE_TABLES);
    md_opts.insert(Options::ENABLE_STRIKETHROUGH);
    md_opts.insert(Options::ENABLE_TASKLISTS);
    md_opts.insert(Options::ENABLE_FOOTNOTES);

    let parser = Parser::new_ext(&md, md_opts);
    let mut body = String::new();
    if options.doc_sanitize_html {
        // Escape any raw inline/block HTML embedded in untrusted Markdown so no <script> or event handlers survive.
        let safe_events = parser.map(|ev| match ev {
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            other => other,
        });
        html::push_html(&mut body, safe_events);
    } else {
        html::push_html(&mut body, parser);
    }

    let final_html = if options.doc_standalone_html {
        let title = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Document")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!(
            "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n<style>body{{font-family:system-ui,-apple-system,Segoe UI,sans-serif;line-height:1.6;max-width:860px;margin:2rem auto;padding:0 1.25rem;color:#1b2028}}pre,code{{font-family:Consolas,ui-monospace,monospace;background:#f3f5f8;border-radius:4px}}pre{{padding:12px;overflow-x:auto}}code{{padding:1px 4px}}table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid #d5dce7;padding:6px 10px;text-align:left}}blockquote{{border-left:3px solid #3159cf;margin:1rem 0;padding:0.2rem 1rem;color:#4a5568}}</style>\n</head>\n<body>\n{body}\n</body>\n</html>\n"
        )
    } else {
        body
    };

    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(output_path, final_html.as_bytes())
        .map_err(|e| format!("Failed writing HTML output: {e}"))?;
    let out_size = final_html.len() as u64;
    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: "md".into(),
        output_format: "html".into(),
        tool_used: "builtin_markdown (pulldown-cmark)".into(),
        mode_note: if options.doc_sanitize_html {
            "Rendered sanitized HTML".into()
        } else {
            "Rendered HTML".into()
        },
        is_lossless: false,
        warnings: if options.doc_sanitize_html {
            vec!["Raw embedded HTML/scripts in Markdown were escaped for security.".into()]
        } else {
            Vec::new()
        },
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: None,
        height: None,
        duration_seconds: None,
    })
}

/// Optional LibreOffice headless conversion (for DOCX/DOC/ODT/RTF/HTML/TXT -> PDF/DOCX/ODT/RTF/TXT).
pub async fn convert_with_libreoffice(
    input_path: &Path,
    output_path: &Path,
    detected_in: &str,
    out_fmt: &str,
    tools: &ConverterTools,
) -> Result<ConversionOutcome, String> {
    let soffice = tools.libreoffice.as_ref().ok_or_else(|| {
        "LibreOffice (soffice) is not installed or configured. Set it up in Settings → Updates & Dependencies.".to_string()
    })?;
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    let fmt = normalize_format_id(out_fmt);
    let lo_fmt = match fmt.as_str() {
        "pdf" => "pdf",
        "docx" => "docx",
        "odt" => "odt",
        "rtf" => "rtf",
        "txt" => "txt",
        "html" => "html",
        other => return Err(format!("Unsupported LibreOffice output format: {other}")),
    };

    // Isolate LibreOffice inside a unique temp user profile & output directory so parallel/existing windows never collide.
    let work = tempfile::tempdir().map_err(|e| format!("Failed creating temp work dir: {e}"))?;
    let profile_dir = work.path().join("profile");
    let out_dir = work.path().join("out");
    std::fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let profile_uri = format!(
        "file:///{}",
        profile_dir.to_string_lossy().replace('\\', "/").trim_start_matches('/')
    );

    // On Windows, prefer sibling `soffice.com` (console-mode wrapper) with CREATE_NO_WINDOW
    // so LibreOffice runs strictly synchronously with stderr attached and zero visible window.
    let launch_exe = {
        #[cfg(target_os = "windows")]
        {
            if soffice
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("soffice.exe"))
            {
                let sibling_com = soffice.with_file_name("soffice.com");
                if sibling_com.is_file() {
                    sibling_com
                } else {
                    soffice.clone()
                }
            } else {
                soffice.clone()
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            soffice.clone()
        }
    };

    let mut cmd = Command::new(&launch_exe);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.arg(format!("-env:UserInstallation={profile_uri}"))
        .args([
            "--headless",
            "--nologo",
            "--nofirststartwizard",
            "--norestore",
            "--nodefault",
            "--nolockcheck",
            "--convert-to",
            lo_fmt,
            "--outdir",
        ])
        .arg(&out_dir)
        .arg(input_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(180), cmd.output())
        .await
        .map_err(|_| "LibreOffice conversion timed out.".to_string())?
        .map_err(|e| format!("Failed spawning LibreOffice: {e}"))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("LibreOffice conversion failed: {err}"));
    }

    // Locate the emitted file inside out_dir
    let produced = std::fs::read_dir(&out_dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_file())
        .ok_or_else(|| "LibreOffice finished without creating an output file.".to_string())?;

    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if std::fs::rename(&produced, output_path).is_err() {
        std::fs::copy(&produced, output_path).map_err(|e| e.to_string())?;
    }
    let out_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    if out_size == 0 {
        return Err("LibreOffice created an empty output file.".to_string());
    }
    if fmt == "pdf" {
        let mut head = [0u8; 5];
        if let Ok(mut f) = std::fs::File::open(output_path) {
            use std::io::Read;
            let _ = f.read(&mut head);
        }
        if &head != b"%PDF-" {
            return Err("Output PDF from LibreOffice failed signature verification.".to_string());
        }
    }

    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: normalize_format_id(detected_in),
        output_format: fmt.clone(),
        tool_used: "libreoffice".into(),
        mode_note: format!("Converted via LibreOffice headless ({})", fmt.to_uppercase()),
        is_lossless: false,
        warnings: if fmt != "pdf" {
            vec!["Formatting may vary slightly between office document formats.".into()]
        } else {
            Vec::new()
        },
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: None,
        height: None,
        duration_seconds: None,
    })
}

/// Optional Pandoc document conversion (markup, EPUB, LaTeX, DOCX, ODT, RTF, HTML, TXT).
pub async fn convert_with_pandoc(
    input_path: &Path,
    output_path: &Path,
    detected_in: &str,
    out_fmt: &str,
    tools: &ConverterTools,
) -> Result<ConversionOutcome, String> {
    let pandoc = tools.pandoc.as_ref().ok_or_else(|| {
        "Pandoc is not installed or configured. Set it up in Settings → Updates & Dependencies.".to_string()
    })?;
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    let in_fmt = normalize_format_id(detected_in);
    let fmt = normalize_format_id(out_fmt);
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // For PDF output via Pandoc (e.g. EPUB/MD/LaTeX -> PDF), route through intermediate HTML -> LibreOffice
    // so users do not need a multi-gigabyte TeX distribution.
    if fmt == "pdf" {
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mid_html = tmp.path().join("intermediate.html");
        run_pandoc_raw(pandoc, input_path, &mid_html, &in_fmt, "html").await?;
        let mut res = convert_with_libreoffice(&mid_html, output_path, "html", "pdf", tools).await?;
        res.input_format = in_fmt;
        res.tool_used = "pandoc + libreoffice".into();
        res.mode_note = "Converted via Pandoc → HTML → LibreOffice PDF".into();
        res.warnings.push(
            "Best-effort document conversion via Pandoc and LibreOffice; complex pagination or styles may differ."
                .into(),
        );
        res.input_size_bytes = input_size;
        return Ok(res);
    }

    run_pandoc_raw(pandoc, input_path, output_path, &in_fmt, &fmt).await?;
    let out_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    if out_size == 0 {
        return Err("Pandoc produced an empty output file.".to_string());
    }

    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: in_fmt,
        output_format: fmt.clone(),
        tool_used: "pandoc".into(),
        mode_note: format!("Converted via Pandoc ({})", fmt.to_uppercase()),
        is_lossless: false,
        warnings: vec!["Structural document conversion via Pandoc; visual layout may vary.".into()],
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: None,
        height: None,
        duration_seconds: None,
    })
}

async fn run_pandoc_raw(
    pandoc: &Path,
    input_path: &Path,
    output_path: &Path,
    in_fmt: &str,
    out_fmt: &str,
) -> Result<(), String> {
    let pan_out = match out_fmt {
        "md" => "markdown",
        "latex" => "latex",
        "txt" => "plain",
        other => other,
    };
    let mut cmd = Command::new(pandoc);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    // Sandbox: disable remote resource fetching by passing `--sandbox` when supported by Pandoc 3+.
    cmd.arg("--sandbox")
        .arg("-o")
        .arg(output_path)
        .arg("-t")
        .arg(pan_out);
    if out_fmt == "html" {
        cmd.arg("--standalone");
    }
    if in_fmt == "md" {
        cmd.args(["-f", "markdown"]);
    } else if in_fmt == "latex" {
        cmd.args(["-f", "latex"]);
    } else if in_fmt == "txt" {
        cmd.args(["-f", "markdown"]);
    }
    cmd.arg(input_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(120), cmd.output())
        .await
        .map_err(|_| "Pandoc conversion timed out.".to_string())?
        .map_err(|e| format!("Failed spawning Pandoc: {e}"))?;
    if !out.status.success() || !output_path.is_file() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("Pandoc error: {err}"));
    }
    Ok(())
}
