//! Safe archive extraction and repacking engine (ZIP, TAR, TAR.GZ, GZ, TAR.BZ2, BZ2, TAR.XZ, XZ,
//! plus optional 7-Zip CLI adapter for 7Z/RAR).
//!
//! Security protections:
//! - Enforces entry count, single-file size, total extracted bytes, and compression ratio guards (zip-bomb defense).
//! - Blocks path traversal (`..`, absolute paths, Windows drive letters) and refuses symlinks/hardlinks.
//! - Never bypasses encrypted/password-protected archives.
//! - Never executes extracted files.
//! - Verifies the repacked output archive by opening and reading its entry listing before marking success.

use crate::converter::registry::{ConversionOptions, ConversionOutcome, ConverterTools};
use crate::file_detect::normalize_format_id;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression as GzCompression;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_ARCHIVE_ENTRIES: usize = 25_000;
const MAX_SINGLE_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_TOTAL_EXTRACT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_COMPRESSION_RATIO: u64 = 200;

fn safe_rel_path(raw: &str) -> Result<PathBuf, String> {
    let norm = raw.replace('\\', "/");
    if norm.contains(':') {
        return Err(format!("Blocked unsafe archive entry with drive/scheme prefix: {raw}"));
    }
    let mut out = PathBuf::new();
    for comp in Path::new(&norm).components() {
        match comp {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Blocked unsafe path-traversal archive entry: {raw}"));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err("Blocked empty archive entry path.".into());
    }
    Ok(out)
}

fn check_ratio(compressed: u64, uncompressed: u64, name: &str) -> Result<(), String> {
    if uncompressed > 1024 * 1024 && compressed > 0 {
        let ratio = uncompressed / compressed;
        if ratio > MAX_COMPRESSION_RATIO {
            return Err(format!(
                "Aborted: suspicious compression ratio ({ratio}:1) in archive entry '{name}' (possible zip bomb)."
            ));
        }
    }
    if uncompressed > MAX_SINGLE_FILE_BYTES {
        return Err(format!(
            "Aborted: archive entry '{name}' exceeds single-file safety limit (512 MB)."
        ));
    }
    Ok(())
}

fn copy_bounded<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    total_so_far: &mut u64,
    entry_name: &str,
) -> Result<u64, String> {
    let mut buf = [0u8; 64 * 1024];
    let mut file_bytes = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Failed reading archive entry '{entry_name}': {e}"))?;
        if n == 0 {
            break;
        }
        file_bytes += n as u64;
        *total_so_far += n as u64;
        if file_bytes > MAX_SINGLE_FILE_BYTES {
            return Err(format!(
                "Aborted: archive entry '{entry_name}' exceeded 512 MB single-file limit."
            ));
        }
        if *total_so_far > MAX_TOTAL_EXTRACT_BYTES {
            return Err(
                "Aborted: archive exceeded 2 GB total safe extraction limit (zip-bomb protection)."
                    .into(),
            );
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("Failed writing extracted file '{entry_name}': {e}"))?;
    }
    Ok(file_bytes)
}

fn extract_zip_safe(input_path: &Path, stage_dir: &Path) -> Result<usize, String> {
    let file = File::open(input_path).map_err(|e| format!("Failed opening ZIP: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Invalid or corrupted ZIP archive: {e}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "ZIP contains {} entries (exceeds safety limit of {MAX_ARCHIVE_ENTRIES}).",
            archive.len()
        ));
    }
    let mut total_written = 0u64;
    let mut count = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed reading ZIP entry #{i}: {e}"))?;
        let name = entry.name().to_string();
        if entry.encrypted() {
            return Err("Archive is password-protected / encrypted. Password-protected ZIP conversion requires 7-Zip with your explicit password.".into());
        }
        // Reject Unix symlinks (mode 0o120000)
        if entry
            .unix_mode()
            .is_some_and(|m| (m & 0o170000) == 0o120000)
        {
            continue;
        }
        if entry.is_dir() {
            if let Ok(rel) = safe_rel_path(&name) {
                let _ = std::fs::create_dir_all(stage_dir.join(rel));
            }
            continue;
        }
        check_ratio(entry.compressed_size(), entry.size(), &name)?;
        let rel = safe_rel_path(&name)?;
        let target = stage_dir.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out_file =
            File::create(&target).map_err(|e| format!("Failed creating {}: {e}", target.display()))?;
        copy_bounded(&mut entry, &mut out_file, &mut total_written, &name)?;
        count += 1;
    }
    Ok(count)
}

fn extract_tar_reader_safe<R: Read>(reader: R, stage_dir: &Path) -> Result<usize, String> {
    let mut archive = tar::Archive::new(reader);
    let mut total_written = 0u64;
    let mut count = 0usize;
    for item in archive
        .entries()
        .map_err(|e| format!("Invalid or corrupted TAR archive: {e}"))?
    {
        let mut entry = item.map_err(|e| format!("Failed reading TAR entry: {e}"))?;
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            return Err(format!(
                "TAR archive exceeded entry safety limit ({MAX_ARCHIVE_ENTRIES})."
            ));
        }
        let etype = entry.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() {
            continue;
        }
        let path_raw = entry
            .path()
            .map_err(|e| format!("Invalid TAR entry path: {e}"))?
            .to_string_lossy()
            .to_string();
        if etype.is_dir() {
            if let Ok(rel) = safe_rel_path(&path_raw) {
                let _ = std::fs::create_dir_all(stage_dir.join(rel));
            }
            continue;
        }
        if !etype.is_file() {
            continue;
        }
        let rel = safe_rel_path(&path_raw)?;
        let target = stage_dir.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out_file = File::create(&target).map_err(|e| e.to_string())?;
        copy_bounded(&mut entry, &mut out_file, &mut total_written, &path_raw)?;
    }
    Ok(count)
}

fn extract_single_stream_file<R: Read>(
    mut reader: R,
    input_path: &Path,
    stage_dir: &Path,
) -> Result<usize, String> {
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("extracted");
    let safe_name = crate::direct_dl::sanitize_download_filename(stem, "extracted", None);
    let target = stage_dir.join(safe_name);
    let mut out_file = File::create(&target).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    copy_bounded(&mut reader, &mut out_file, &mut total, stem)?;
    Ok(1)
}

fn extract_native_safe(input_path: &Path, in_fmt: &str, stage_dir: &Path) -> Result<usize, String> {
    let file = File::open(input_path).map_err(|e| format!("Failed opening archive: {e}"))?;
    match in_fmt {
        "zip" => extract_zip_safe(input_path, stage_dir),
        "tar" => extract_tar_reader_safe(BufReader::new(file), stage_dir),
        "tar.gz" => extract_tar_reader_safe(GzDecoder::new(BufReader::new(file)), stage_dir),
        "gz" => {
            let mut decoded = Vec::new();
            let mut dec = GzDecoder::new(BufReader::new(file));
            let mut limited = (&mut dec).take(MAX_SINGLE_FILE_BYTES + 1);
            // Peek first 512 bytes to check whether this `.gz` actually wraps a `.tar`
            let mut peek = [0u8; 512];
            let n = limited.read(&mut peek).map_err(|e| format!("Invalid GZip stream: {e}"))?;
            if n > 262 && &peek[257..262] == b"ustar" {
                let chained = io::Cursor::new(peek[..n].to_vec()).chain(limited);
                extract_tar_reader_safe(chained, stage_dir)
            } else {
                decoded.extend_from_slice(&peek[..n]);
                let chained = io::Cursor::new(decoded).chain(limited);
                extract_single_stream_file(chained, input_path, stage_dir)
            }
        }
        "tar.bz2" => {
            extract_tar_reader_safe(bzip2::read::BzDecoder::new(BufReader::new(file)), stage_dir)
        }
        "bz2" => extract_single_stream_file(
            bzip2::read::BzDecoder::new(BufReader::new(file)),
            input_path,
            stage_dir,
        ),
        "tar.xz" => {
            let mut decomp = Vec::new();
            lzma_rs::xz_decompress(&mut BufReader::new(file), &mut decomp)
                .map_err(|e| format!("Invalid XZ stream: {e}"))?;
            extract_tar_reader_safe(io::Cursor::new(decomp), stage_dir)
        }
        "xz" => {
            let mut decomp = Vec::new();
            lzma_rs::xz_decompress(&mut BufReader::new(file), &mut decomp)
                .map_err(|e| format!("Invalid XZ stream: {e}"))?;
            extract_single_stream_file(io::Cursor::new(decomp), input_path, stage_dir)
        }
        other => Err(format!("Built-in archive engine cannot extract '{other}'.")),
    }
}

fn collect_staged_files(stage_dir: &Path, preserve_dirs: bool) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(stage_dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let abs = entry.path().to_path_buf();
        let rel_name = if preserve_dirs {
            abs.strip_prefix(stage_dir)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|| entry.file_name().to_string_lossy().to_string())
        } else {
            entry.file_name().to_string_lossy().to_string()
        };
        files.push((abs, rel_name));
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    files
}

fn pack_native_archive(
    stage_dir: &Path,
    output_path: &Path,
    out_fmt: &str,
    options: &ConversionOptions,
) -> Result<usize, String> {
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let files = collect_staged_files(stage_dir, options.preserve_dir_structure);
    let level = options.compression_level.unwrap_or(6).min(9) as u32;

    match out_fmt {
        "zip" => {
            let file = File::create(output_path).map_err(|e| e.to_string())?;
            let mut zw = zip::ZipWriter::new(BufWriter::new(file));
            let zip_opts = zip::write::SimpleFileOptions::default()
                .compression_method(if level == 0 {
                    zip::CompressionMethod::Stored
                } else {
                    zip::CompressionMethod::Deflated
                })
                .compression_level(Some(level as i64));
            for (abs, rel) in &files {
                zw.start_file(rel, zip_opts)
                    .map_err(|e| format!("Failed adding '{rel}' to ZIP: {e}"))?;
                let mut f = File::open(abs).map_err(|e| e.to_string())?;
                io::copy(&mut f, &mut zw).map_err(|e| e.to_string())?;
            }
            zw.finish().map_err(|e| format!("Failed finalizing ZIP: {e}"))?;
        }
        "tar" => {
            let file = File::create(output_path).map_err(|e| e.to_string())?;
            let mut builder = tar::Builder::new(BufWriter::new(file));
            for (abs, rel) in &files {
                builder
                    .append_path_with_name(abs, rel)
                    .map_err(|e| format!("Failed adding '{rel}' to TAR: {e}"))?;
            }
            builder.finish().map_err(|e| format!("Failed finalizing TAR: {e}"))?;
        }
        "tar.gz" => {
            let file = File::create(output_path).map_err(|e| e.to_string())?;
            let gz = GzEncoder::new(BufWriter::new(file), GzCompression::new(level));
            let mut builder = tar::Builder::new(gz);
            for (abs, rel) in &files {
                builder
                    .append_path_with_name(abs, rel)
                    .map_err(|e| format!("Failed adding '{rel}' to TAR.GZ: {e}"))?;
            }
            let gz = builder.into_inner().map_err(|e| e.to_string())?;
            gz.finish().map_err(|e| e.to_string())?;
        }
        "tar.bz2" => {
            let file = File::create(output_path).map_err(|e| e.to_string())?;
            let bz = bzip2::write::BzEncoder::new(
                BufWriter::new(file),
                bzip2::Compression::new(level.clamp(1, 9)),
            );
            let mut builder = tar::Builder::new(bz);
            for (abs, rel) in &files {
                builder
                    .append_path_with_name(abs, rel)
                    .map_err(|e| format!("Failed adding '{rel}' to TAR.BZ2: {e}"))?;
            }
            let bz = builder.into_inner().map_err(|e| e.to_string())?;
            bz.finish().map_err(|e| e.to_string())?;
        }
        "tar.xz" => {
            // Build TAR into memory/temp file then XZ-compress cleanly via pure-Rust lzma-rs.
            let mut tar_bytes = Vec::new();
            {
                let mut builder = tar::Builder::new(&mut tar_bytes);
                for (abs, rel) in &files {
                    builder
                        .append_path_with_name(abs, rel)
                        .map_err(|e| format!("Failed adding '{rel}' to TAR.XZ: {e}"))?;
                }
                builder.finish().map_err(|e| e.to_string())?;
            }
            let out_file = File::create(output_path).map_err(|e| e.to_string())?;
            let mut writer = BufWriter::new(out_file);
            lzma_rs::xz_compress(&mut io::Cursor::new(tar_bytes), &mut writer)
                .map_err(|e| format!("XZ compression failed: {e}"))?;
            writer.flush().map_err(|e| e.to_string())?;
        }
        other => return Err(format!("Built-in archive engine cannot create '{other}'.")),
    }
    Ok(files.len())
}

fn verify_native_archive(path: &Path, out_fmt: &str) -> Result<usize, String> {
    let f = File::open(path).map_err(|e| format!("Verification failed opening archive: {e}"))?;
    match out_fmt {
        "zip" => {
            let z = zip::ZipArchive::new(f)
                .map_err(|e| format!("ZIP verification failed: {e}"))?;
            Ok(z.len())
        }
        "tar" => {
            let mut a = tar::Archive::new(BufReader::new(f));
            Ok(a.entries().map_err(|e| e.to_string())?.count())
        }
        "tar.gz" => {
            let mut a = tar::Archive::new(GzDecoder::new(BufReader::new(f)));
            Ok(a.entries().map_err(|e| e.to_string())?.count())
        }
        "tar.bz2" => {
            let mut a = tar::Archive::new(bzip2::read::BzDecoder::new(BufReader::new(f)));
            Ok(a.entries().map_err(|e| e.to_string())?.count())
        }
        "tar.xz" => {
            let mut buf = Vec::new();
            lzma_rs::xz_decompress(&mut BufReader::new(f), &mut buf)
                .map_err(|e| format!("TAR.XZ verification failed: {e}"))?;
            let mut a = tar::Archive::new(io::Cursor::new(buf));
            Ok(a.entries().map_err(|e| e.to_string())?.count())
        }
        _ => Ok(0),
    }
}

pub async fn convert_archive(
    input_path: &Path,
    output_path: &Path,
    detected_in: &str,
    out_fmt: &str,
    options: &ConversionOptions,
    tools: &ConverterTools,
) -> Result<ConversionOutcome, String> {
    let input_size = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
    let in_fmt = normalize_format_id(detected_in);
    let fmt = normalize_format_id(out_fmt);
    let stage = tempfile::tempdir().map_err(|e| format!("Failed creating staging dir: {e}"))?;

    let needs_7z_in = matches!(in_fmt.as_str(), "7z" | "rar");
    let needs_7z_out = fmt == "7z";

    // Step 1: Safe extraction into isolated temporary staging directory
    let extracted_count = if needs_7z_in {
        extract_with_7z(input_path, stage.path(), options, tools).await?
    } else {
        extract_native_safe(input_path, &in_fmt, stage.path())?
    };

    // Step 2: Repack into destination archive
    let packed_count = if needs_7z_out {
        pack_with_7z(stage.path(), output_path, options, tools).await?
    } else {
        let p = stage.path().to_path_buf();
        let o = output_path.to_path_buf();
        let f_clone = fmt.clone();
        let opts_clone = options.clone();
        tokio::task::spawn_blocking(move || pack_native_archive(&p, &o, &f_clone, &opts_clone))
            .await
            .map_err(|e| e.to_string())??
    };

    // Step 3: Verify resulting archive
    let out_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    if out_size == 0 {
        return Err("Repacked archive is empty (0 bytes).".into());
    }
    if needs_7z_out {
        verify_with_7z(output_path, options, tools).await?;
    } else {
        verify_native_archive(output_path, &fmt)?;
    }

    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: in_fmt,
        output_format: fmt.clone(),
        tool_used: if needs_7z_in || needs_7z_out {
            "7z".into()
        } else {
            "builtin_archive".into()
        },
        mode_note: format!(
            "Repacked {} file(s) safely into {}",
            packed_count.max(extracted_count),
            fmt.to_uppercase()
        ),
        is_lossless: true,
        warnings: vec![
            "Archive container was repacked; internal file formats were kept untouched. No files were executed.".into(),
        ],
        input_size_bytes: input_size,
        output_size_bytes: out_size,
        width: None,
        height: None,
        duration_seconds: None,
    })
}

async fn extract_with_7z(
    input_path: &Path,
    stage_dir: &Path,
    options: &ConversionOptions,
    tools: &ConverterTools,
) -> Result<usize, String> {
    let sevenz = tools
        .sevenzip
        .as_ref()
        .ok_or_else(|| "7-Zip is not installed or configured. Set it up in Settings → Updates & Dependencies.".to_string())?;
    let mut cmd = Command::new(sevenz);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["x", "-y", "-bd"]);
    if let Some(pw) = options.archive_password.as_deref().filter(|s| !s.is_empty()) {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p"); // Never hang waiting for stdin password
    }
    cmd.arg(format!("-o{}", stage_dir.display()))
        .arg(input_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(300), cmd.output())
        .await
        .map_err(|_| "7-Zip extraction timed out.".to_string())?
        .map_err(|e| format!("Failed spawning 7-Zip: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if err.to_lowercase().contains("password") || err.to_lowercase().contains("encrypted") {
            return Err("Archive is encrypted or password was incorrect. Intense Media Downloader never bypasses archive passwords.".into());
        }
        return Err(format!("7-Zip extraction failed: {err}"));
    }
    // Check extracted total bytes & remove any unsafe symlinks defensively
    let mut total = 0u64;
    let mut count = 0usize;
    for entry in walkdir::WalkDir::new(stage_dir).into_iter().flatten() {
        if entry.file_type().is_symlink() {
            let _ = std::fs::remove_file(entry.path());
            continue;
        }
        if entry.file_type().is_file() {
            total += entry.metadata().map(|m| m.len()).unwrap_or(0);
            count += 1;
            if total > MAX_TOTAL_EXTRACT_BYTES {
                return Err("Aborted: extracted archive exceeded 2 GB safety limit.".into());
            }
        }
    }
    Ok(count)
}

async fn pack_with_7z(
    stage_dir: &Path,
    output_path: &Path,
    options: &ConversionOptions,
    tools: &ConverterTools,
) -> Result<usize, String> {
    let sevenz = tools
        .sevenzip
        .as_ref()
        .ok_or_else(|| "7-Zip is not installed or configured.".to_string())?;
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(output_path);
    let level = options.compression_level.unwrap_or(5).min(9);
    let mut cmd = Command::new(sevenz);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.current_dir(stage_dir)
        .args(["a", "-t7z", &format!("-mx={level}"), "-y", "-bd"]);
    if let Some(pw) = options.archive_password.as_deref().filter(|s| !s.is_empty()) {
        cmd.arg(format!("-p{pw}")).arg("-mhe=on");
    }
    cmd.arg(output_path)
        .arg(".")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(300), cmd.output())
        .await
        .map_err(|_| "7-Zip packing timed out.".to_string())?
        .map_err(|e| format!("Failed spawning 7-Zip: {e}"))?;
    if !out.status.success() || !output_path.is_file() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("7-Zip packing failed: {err}"));
    }
    Ok(collect_staged_files(stage_dir, options.preserve_dir_structure).len())
}

async fn verify_with_7z(
    archive_path: &Path,
    options: &ConversionOptions,
    tools: &ConverterTools,
) -> Result<(), String> {
    let sevenz = tools.sevenzip.as_ref().ok_or("7-Zip missing")?;
    let mut cmd = Command::new(sevenz);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["t", "-bd"]);
    if let Some(pw) = options.archive_password.as_deref().filter(|s| !s.is_empty()) {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
    cmd.arg(archive_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = tokio::time::timeout(Duration::from_secs(120), cmd.output())
        .await
        .map_err(|_| "7-Zip integrity test timed out.".to_string())?
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("Repacked 7Z archive failed integrity test.".into());
    }
    Ok(())
}
