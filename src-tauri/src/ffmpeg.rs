//! FFprobe inspection, FFmpeg conversion, honest quality comparison, and first-frame extraction.

use crate::constants::{LOSSLESS_FORMATS, LOSSY_FORMATS};
use crate::models::{AudioProbeInfo, QualityComparison, QualityMode};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn apply_no_window(cmd: &mut Command) {
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

#[derive(Clone, Debug)]
pub struct FFmpegTools {
    pub ffmpeg_path: Option<PathBuf>,
    pub ffprobe_path: Option<PathBuf>,
}

impl FFmpegTools {
    pub fn new(ffmpeg_path: Option<PathBuf>, ffprobe_path: Option<PathBuf>) -> Self {
        Self {
            ffmpeg_path,
            ffprobe_path,
        }
    }

    pub async fn probe_file(&self, file_path: &Path) -> AudioProbeInfo {
        let mut info = AudioProbeInfo {
            file_path: file_path.to_string_lossy().to_string(),
            ..Default::default()
        };
        if !file_path.is_file() {
            info.error = Some("File does not exist.".to_string());
            return info;
        }
        info.file_size_bytes = std::fs::metadata(file_path).map(|m| m.len()).unwrap_or(0);
        let Some(ref ffprobe) = self.ffprobe_path else {
            info.error = Some("FFprobe binary not found.".to_string());
            return info;
        };

        let mut cmd = Command::new(ffprobe);
        apply_no_window(&mut cmd);
        cmd.args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(file_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

        let out = match tokio::time::timeout(Duration::from_secs(30), cmd.output()).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => {
                info.error = Some(format!("FFprobe execution failed: {e}"));
                return info;
            }
            Err(_) => {
                info.error = Some("FFprobe timed out.".to_string());
                return info;
            }
        };

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            info.error = Some(if err.is_empty() {
                "FFprobe returned non-zero exit code.".to_string()
            } else {
                err
            });
            return info;
        }

        let Ok(data) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
            info.error = Some("Malformed FFprobe JSON output.".to_string());
            return info;
        };

        let streams = data
            .get("streams")
            .and_then(|s| s.as_array())
            .cloned()
            .unwrap_or_default();
        let fmt = data.get("format");

        let audio_stream = streams
            .iter()
            .find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("audio"));
        let real_video_stream = streams.iter().find(|s| {
            s.get("codec_type").and_then(|v| v.as_str()) == Some("video")
                && s.get("disposition")
                    .and_then(|d| d.get("attached_pic"))
                    .and_then(|v| v.as_i64())
                    != Some(1)
        });
        info.has_attached_pic = streams.iter().any(|s| {
            s.get("codec_type").and_then(|v| v.as_str()) == Some("video")
                && s.get("disposition")
                    .and_then(|d| d.get("attached_pic"))
                    .and_then(|v| v.as_i64())
                    == Some(1)
        });

        if let Some(vs) = real_video_stream {
            info.video_codec = vs
                .get("codec_name")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            info.width = vs.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
            info.height = vs.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
        }

        if audio_stream.is_none() && real_video_stream.is_none() {
            info.error = Some("No audio or video stream detected in file.".to_string());
            return info;
        }

        if let Some(a) = audio_stream {
            info.codec_name = a
                .get("codec_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            info.codec_long_name = a
                .get("codec_long_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            info.sample_rate = parse_json_u32(a.get("sample_rate"));
            info.channels = parse_json_u32(a.get("channels"));
            info.bits_per_sample = parse_json_u32(a.get("bits_per_raw_sample"))
                .or_else(|| parse_json_u32(a.get("bits_per_sample")));
            info.duration_seconds = parse_json_f64(a.get("duration"));
            if let Some(br) = parse_json_f64(a.get("bit_rate")) {
                info.bitrate_kbps = Some((br / 100.0).round() / 10.0);
            }
            info.is_lossless = LOSSLESS_FORMATS.contains(&info.codec_name.as_str());
        }

        if let Some(f) = fmt {
            info.container_format = f
                .get("format_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if info.duration_seconds.is_none() {
                info.duration_seconds = parse_json_f64(f.get("duration"));
            }
            if info.bitrate_kbps.is_none() {
                if let Some(br) = parse_json_f64(f.get("bit_rate")) {
                    info.bitrate_kbps = Some((br / 100.0).round() / 10.0);
                }
            }
            if let Some(sz) = parse_json_u64(f.get("size")) {
                info.file_size_bytes = sz;
            }
            let mut tags = HashMap::new();
            if let Some(obj) = f.get("tags").and_then(|t| t.as_object()) {
                for (k, v) in obj {
                    if let Some(s) = v.as_str() {
                        tags.insert(k.to_string(), s.to_string());
                    }
                }
            }
            info.tags = tags;
        }
        info
    }

    pub async fn convert_audio(
        &self,
        input_path: &Path,
        output_path: &Path,
        target_format: &str,
        bitrate_kbps: u32,
        quality_mode: QualityMode,
    ) -> Result<(AudioProbeInfo, QualityComparison), String> {
        let ffmpeg = self.ffmpeg_path.as_ref().ok_or_else(|| {
            "FFmpeg binary not found. Configure or install it in Settings → Dependencies."
                .to_string()
        })?;
        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let fmt = target_format.trim_start_matches('.').to_lowercase();
        let probe_in = self.probe_file(input_path).await;
        if let Some(err) = &probe_in.error {
            return Err(format!("Source file failed FFprobe verification: {err}"));
        }

        let can_copy = quality_mode == QualityMode::PreserveOriginal
            && codec_compatible_with_ext(&probe_in.codec_name, &fmt);

        let mut cmd = Command::new(ffmpeg);
        apply_no_window(&mut cmd);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(input_path)
            .args(["-vn", "-map_metadata", "-1"]);

        if can_copy {
            cmd.args(["-c:a", "copy"]);
            if fmt == "aac" {
                cmd.args(["-f", "adts"]);
            }
        } else {
            for arg in build_codec_args(&fmt, bitrate_kbps, quality_mode, &probe_in)? {
                cmd.arg(arg);
            }
        }
        cmd.arg(output_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let out = tokio::time::timeout(Duration::from_secs(900), cmd.output())
            .await
            .map_err(|_| "FFmpeg conversion timed out.".to_string())?
            .map_err(|e| format!("Failed to spawn FFmpeg: {e}"))?;

        if !out.status.success() || !output_path.is_file() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("FFmpeg error ({fmt}): {err}"));
        }
        let sz = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
        if sz == 0 {
            return Err(format!("FFmpeg produced an empty {fmt} file."));
        }

        let probe_out = self.probe_file(output_path).await;
        if let Some(err) = &probe_out.error {
            return Err(format!("Output file failed FFprobe verification: {err}"));
        }
        if let Err(err) =
            verify_duration_preserved(probe_in.duration_seconds, probe_out.duration_seconds, &fmt)
        {
            let _ = std::fs::remove_file(output_path);
            return Err(err);
        }
        let comparison = build_quality_comparison(&probe_in, &probe_out, &fmt);
        Ok((probe_out, comparison))
    }

    /// Decode the actual first video frame from a direct media stream URL (ported from playlist_album_icon.py).
    pub async fn extract_first_frame(
        &self,
        stream_url: &str,
        http_headers: &HashMap<String, String>,
        output_png: &Path,
        timeout_secs: u64,
    ) -> Result<PathBuf, String> {
        let ffmpeg = self
            .ffmpeg_path
            .as_ref()
            .ok_or_else(|| "FFmpeg not found; cannot extract first video frame.".to_string())?;
        if let Some(parent) = output_png.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(output_png);

        let mut cmd = Command::new(ffmpeg);
        apply_no_window(&mut cmd);
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-y",
            "-rw_timeout",
            "8000000",
        ]);
        let mut hdr_lines = String::new();
        for (k, v) in http_headers {
            let low = k.to_lowercase();
            if low == "host" || low == "content-length" || v.is_empty() {
                continue;
            }
            hdr_lines.push_str(&format!("{k}: {v}\r\n"));
        }
        if !hdr_lines.is_empty() {
            cmd.args(["-headers", &hdr_lines]);
        }
        cmd.args([
            "-i",
            stream_url,
            "-frames:v",
            "1",
            "-an",
            "-sn",
            "-dn",
            "-update",
            "1",
        ])
        .arg(output_png)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

        let out = tokio::time::timeout(Duration::from_secs(timeout_secs.max(8)), cmd.output())
            .await
            .map_err(|_| "FFmpeg timed out while reading video stream frame.".to_string())?
            .map_err(|e| format!("Failed to spawn FFmpeg for frame extraction: {e}"))?;

        if !out.status.success() || !output_png.is_file() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("FFmpeg frame extraction failed: {err}"));
        }
        let bytes = std::fs::read(output_png).map_err(|e| e.to_string())?;
        image::load_from_memory(&bytes)
            .map_err(|e| format!("Extracted frame is not a valid image: {e}"))?;
        Ok(output_png.to_path_buf())
    }
}

/// Reject converted audio outputs that are materially shorter than the downloaded source.
/// Allows minor codec frame/container padding drift (`2%` clamped to `2s..10s`).
pub fn verify_duration_preserved(
    source_duration: Option<f64>,
    output_duration: Option<f64>,
    target_format: &str,
) -> Result<(), String> {
    let (Some(src), Some(out)) = (source_duration, output_duration) else {
        return Ok(());
    };
    if !src.is_finite() || !out.is_finite() || src <= 1.0 {
        return Ok(());
    }
    let allowed_drop = (src * 0.02).clamp(2.0, 10.0);
    if out + allowed_drop < src {
        return Err(format!(
            "Converted {target_format} audio is unexpectedly shorter than the downloaded source (source: {src:.1}s, output: {out:.1}s). Refusing to mark truncated output as complete."
        ));
    }
    Ok(())
}

pub fn build_quality_comparison(
    source: &AudioProbeInfo,
    output: &AudioProbeInfo,
    target_format: &str,
) -> QualityComparison {
    let fmt = target_format.trim_start_matches('.').to_lowercase();
    let src_lossy = LOSSY_FORMATS.contains(&source.codec_name.as_str())
        || (!source.is_lossless && !source.codec_name.is_empty());
    let out_lossless =
        output.is_lossless || ["flac", "wav", "alac", "aiff"].contains(&fmt.as_str());
    let transcoded_to_lossless = src_lossy && out_lossless;
    let mut upscaled_lossy = false;

    let note = if transcoded_to_lossless {
        format!(
            "Note: Source was lossy ({} {} kbps). Saved in {} container, but this is NOT genuine lossless audio.",
            source.codec_name.to_uppercase(),
            source.bitrate_kbps.map(|b| b.round().to_string()).unwrap_or_else(|| "?".into()),
            fmt.to_uppercase()
        )
    } else if src_lossy
        && !out_lossless
        && source.bitrate_kbps.is_some()
        && output.bitrate_kbps.is_some()
        && output.bitrate_kbps.unwrap() > source.bitrate_kbps.unwrap() * 1.18
    {
        upscaled_lossy = true;
        format!(
            "Note: Encoded at ~{} kbps from a lower-bitrate lossy source (~{} kbps {}). Re-encoding cannot restore lost fidelity.",
            output.bitrate_kbps.unwrap().round(),
            source.bitrate_kbps.unwrap().round(),
            source.codec_name.to_uppercase()
        )
    } else if out_lossless && source.is_lossless {
        "True lossless source preserved in lossless output.".to_string()
    } else {
        format!(
            "Source {} → Output {}.",
            source.quality_label(),
            output.quality_label()
        )
    };

    QualityComparison {
        source_codec: if source.codec_name.is_empty() {
            "unknown".into()
        } else {
            source.codec_name.clone()
        },
        source_bitrate_kbps: source.bitrate_kbps,
        source_sample_rate: source.sample_rate,
        source_is_lossless: source.is_lossless,
        output_format: fmt.clone(),
        output_codec: if output.codec_name.is_empty() {
            fmt
        } else {
            output.codec_name.clone()
        },
        output_bitrate_kbps: output.bitrate_kbps,
        output_sample_rate: output.sample_rate,
        output_is_lossless: output.is_lossless,
        is_upscaled_lossy: upscaled_lossy,
        is_transcoded_lossy_to_lossless: transcoded_to_lossless,
        honest_note: note,
    }
}

fn codec_compatible_with_ext(codec: &str, ext: &str) -> bool {
    match ext {
        "mp3" => codec == "mp3",
        "m4a" => matches!(codec, "aac" | "alac"),
        "aac" => codec == "aac",
        "opus" => codec == "opus",
        "flac" => codec == "flac",
        "wav" => matches!(codec, "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "pcm_f32le"),
        _ => false,
    }
}

fn build_codec_args(
    fmt: &str,
    bitrate_kbps: u32,
    quality_mode: QualityMode,
    source_probe: &AudioProbeInfo,
) -> Result<Vec<String>, String> {
    let mut eff = bitrate_kbps.clamp(32, 512);
    match quality_mode {
        QualityMode::BestAvailable => {
            eff = match fmt {
                "mp3" => 320,
                "m4a" | "aac" => 256,
                "opus" => 160,
                _ => eff,
            };
        }
        QualityMode::PreserveOriginal => {
            if let Some(sbr) = source_probe.bitrate_kbps {
                eff = ((sbr / 32.0).round() as u32 * 32).clamp(64, 320);
            }
        }
        _ => {}
    }

    let args: Vec<&str> = match fmt {
        "mp3" => {
            return Ok(vec![
                "-c:a".into(),
                "libmp3lame".into(),
                "-b:a".into(),
                format!("{eff}k"),
                "-id3v2_version".into(),
                "3".into(),
            ])
        }
        "m4a" => {
            return Ok(vec![
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                format!("{eff}k"),
                "-movflags".into(),
                "+faststart".into(),
            ])
        }
        "aac" => {
            return Ok(vec![
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                format!("{eff}k"),
                "-f".into(),
                "adts".into(),
            ])
        }
        "opus" => {
            return Ok(vec![
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                format!("{}k", eff.min(256)),
                "-vbr".into(),
                "on".into(),
            ])
        }
        "flac" => vec!["-c:a", "flac", "-compression_level", "5"],
        "wav" => vec!["-c:a", "pcm_s16le"],
        _ => return Err(format!("Unsupported audio output format: {fmt}")),
    };
    Ok(args.iter().map(|s| (*s).to_string()).collect())
}

fn parse_json_u32(v: Option<&serde_json::Value>) -> Option<u32> {
    parse_json_u64(v).map(|n| n as u32)
}

fn parse_json_u64(v: Option<&serde_json::Value>) -> Option<u64> {
    let val = v?;
    val.as_u64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

fn parse_json_f64(v: Option<&serde_json::Value>) -> Option<f64> {
    let val = v?;
    val.as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}
