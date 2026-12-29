//! FFmpeg / FFprobe universal audio & video conversion adapter.
//!
//! - Runs FFprobe first to inspect actual video/audio/subtitle/chapter streams and rotation.
//! - Remuxes (stream-copies) without re-encoding whenever codecs are compatible with the target container.
//! - Falls back cleanly to transcoding with explicit codec/CRF/bitrate/resolution/FPS controls.
//! - Reports real FFmpeg progress via `-progress pipe:1` and supports clean cancellation/kill_on_drop.
//! - Verifies every converted output with FFprobe before reporting success.

use crate::converter::registry::{ConversionOptions, ConversionOutcome, ConverterTools, AUDIO_FORMATS};
use crate::file_detect::normalize_format_id;
use crate::ytdlp::ControlSignal;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MediaStreamSummary {
    pub index: usize,
    pub codec_type: String,
    pub codec_name: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub bitrate_kbps: Option<f64>,
    pub rotation: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MediaProbeDetails {
    pub format_name: String,
    pub duration_seconds: Option<f64>,
    pub file_size_bytes: u64,
    pub bitrate_kbps: Option<f64>,
    pub video_streams: Vec<MediaStreamSummary>,
    pub audio_streams: Vec<MediaStreamSummary>,
    pub subtitle_streams: Vec<MediaStreamSummary>,
    pub chapters_count: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemuxCompatibility {
    pub can_remux_video: bool,
    pub can_remux_audio: bool,
    pub can_full_remux: bool,
    pub reason: String,
}

fn apply_no_window(cmd: &mut Command) {
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
}

pub async fn probe_media_details(input_path: &Path, tools: &ConverterTools) -> MediaProbeDetails {
    let mut info = MediaProbeDetails {
        file_size_bytes: std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0),
        ..Default::default()
    };
    let Some(ref ffprobe) = tools.ffprobe else {
        info.error = Some("FFprobe binary not found.".to_string());
        return info;
    };
    if !input_path.is_file() {
        info.error = Some("File does not exist.".to_string());
        return info;
    }

    let mut cmd = Command::new(ffprobe);
    apply_no_window(&mut cmd);
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        "-show_chapters",
    ])
    .arg(input_path)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let out = match tokio::time::timeout(Duration::from_secs(30), cmd.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => {
            info.error = Some(format!("FFprobe failed: {e}"));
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
            "FFprobe could not read this media file (it may be corrupted).".into()
        } else {
            err
        });
        return info;
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        info.error = Some("Invalid FFprobe JSON output.".into());
        return info;
    };

    if let Some(fmt) = json.get("format") {
        info.format_name = fmt
            .get("format_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        info.duration_seconds = parse_f64(fmt.get("duration"));
        info.bitrate_kbps = parse_f64(fmt.get("bit_rate")).map(|b| (b / 100.0).round() / 10.0);
        if let Some(sz) = parse_u64(fmt.get("size")) {
            info.file_size_bytes = sz;
        }
    }
    info.chapters_count = json
        .get("chapters")
        .and_then(|c| c.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    if let Some(streams) = json.get("streams").and_then(|s| s.as_array()) {
        for s in streams {
            let ctype = s
                .get("codec_type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let attached = s
                .get("disposition")
                .and_then(|d| d.get("attached_pic"))
                .and_then(|v| v.as_i64())
                == Some(1);
            if ctype == "video" && attached {
                continue;
            }
            let tags = s.get("tags");
            let rotation = s
                .get("side_data_list")
                .and_then(|a| a.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .find_map(|d| d.get("rotation").and_then(|r| r.as_i64()))
                })
                .map(|r| r as i32);
            let sum = MediaStreamSummary {
                index: s.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                codec_type: ctype.clone(),
                codec_name: s
                    .get("codec_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_lowercase(),
                language: tags
                    .and_then(|t| t.get("language"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                title: tags
                    .and_then(|t| t.get("title"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                width: s.get("width").and_then(|v| v.as_u64()).map(|n| n as u32),
                height: s.get("height").and_then(|v| v.as_u64()).map(|n| n as u32),
                fps: s
                    .get("avg_frame_rate")
                    .and_then(|v| v.as_str())
                    .and_then(parse_ratio),
                sample_rate: parse_u64(s.get("sample_rate")).map(|n| n as u32),
                channels: s.get("channels").and_then(|v| v.as_u64()).map(|n| n as u32),
                bitrate_kbps: parse_f64(s.get("bit_rate")).map(|b| (b / 100.0).round() / 10.0),
                rotation,
            };
            match ctype.as_str() {
                "video" => info.video_streams.push(sum),
                "audio" => info.audio_streams.push(sum),
                "subtitle" => info.subtitle_streams.push(sum),
                _ => {}
            }
        }
    }
    if info.video_streams.is_empty() && info.audio_streams.is_empty() {
        info.error = Some("No playable audio or video streams found.".into());
    }
    info
}

pub fn check_remux_compatibility(probe: &MediaProbeDetails, target_ext: &str) -> RemuxCompatibility {
    let ext = normalize_format_id(target_ext);
    let vcodec = probe
        .video_streams
        .first()
        .map(|s| s.codec_name.as_str())
        .unwrap_or("");
    let acodec = probe
        .audio_streams
        .first()
        .map(|s| s.codec_name.as_str())
        .unwrap_or("");

    let can_v = if vcodec.is_empty() {
        true
    } else {
        match ext.as_str() {
            "mp4" | "m4v" => matches!(vcodec, "h264" | "hevc" | "mpeg4" | "av1"),
            "mov" => matches!(vcodec, "h264" | "hevc" | "prores" | "mpeg4"),
            "mkv" => true, // MKV supports virtually all video codecs
            "webm" => matches!(vcodec, "vp8" | "vp9" | "av1"),
            "avi" => matches!(vcodec, "mpeg4" | "msmpeg4v3" | "mjpeg" | "h264"),
            "ts" => matches!(vcodec, "h264" | "hevc" | "mpeg2video"),
            "flv" => matches!(vcodec, "h264" | "flv1" | "vp6f"),
            "mpg" => matches!(vcodec, "mpeg1video" | "mpeg2video"),
            "3gp" => matches!(vcodec, "h263" | "h264" | "mpeg4"),
            "ogv" => matches!(vcodec, "theora" | "vp8"),
            _ => false,
        }
    };

    let can_a = if acodec.is_empty() {
        true
    } else {
        match ext.as_str() {
            "mp4" | "m4v" => matches!(acodec, "aac" | "mp3" | "alac" | "ac3" | "eac3" | "opus"),
            "mov" => matches!(acodec, "aac" | "alac" | "pcm_s16le" | "pcm_s24le" | "mp3"),
            "mkv" => true,
            "webm" => matches!(acodec, "opus" | "vorbis"),
            "avi" => matches!(acodec, "mp3" | "ac3" | "pcm_s16le"),
            "ts" => matches!(acodec, "aac" | "mp3" | "ac3" | "eac3" | "mp2"),
            "flv" => matches!(acodec, "aac" | "mp3"),
            "mpg" => matches!(acodec, "mp2" | "mp3" | "ac3"),
            "3gp" => matches!(acodec, "aac" | "amr_nb" | "amr_wb"),
            "ogv" => matches!(acodec, "vorbis" | "opus" | "flac"),
            _ => false,
        }
    };

    let can_full = can_v && can_a;
    let reason = if can_full {
        format!(
            "Codecs ({}{}) can be remuxed into {} with zero quality loss.",
            if vcodec.is_empty() { "no video" } else { vcodec },
            if acodec.is_empty() {
                String::new()
            } else {
                format!(" + {acodec}")
            },
            ext.to_uppercase()
        )
    } else {
        format!(
            "Transcoding required: source codecs ({}{}) are not fully compatible with {}.",
            if vcodec.is_empty() { "no video" } else { vcodec },
            if acodec.is_empty() {
                String::new()
            } else {
                format!(" + {acodec}")
            },
            ext.to_uppercase()
        )
    };
    RemuxCompatibility {
        can_remux_video: can_v,
        can_remux_audio: can_a,
        can_full_remux: can_full,
        reason,
    }
}

fn can_copy_audio_only(acodec: &str, out_ext: &str) -> bool {
    match out_ext {
        "mp3" => acodec == "mp3",
        "m4a" => matches!(acodec, "aac" | "alac"),
        "alac" => acodec == "alac",
        "aac" => acodec == "aac",
        "flac" => acodec == "flac",
        "opus" => acodec == "opus",
        "ogg" => acodec == "vorbis",
        "wav" => matches!(acodec, "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "pcm_f32le"),
        "aiff" => matches!(acodec, "pcm_s16be" | "pcm_s24be"),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn convert_media_ffmpeg(
    input_path: &Path,
    output_path: &Path,
    detected_in: &str,
    out_fmt: &str,
    options: &ConversionOptions,
    tools: &ConverterTools,
    mut control: watch::Receiver<ControlSignal>,
    on_progress: Arc<dyn Fn(f64, String) + Send + Sync>,
) -> Result<ConversionOutcome, String> {
    let ffmpeg = tools
        .ffmpeg
        .as_ref()
        .ok_or_else(|| "FFmpeg binary not found. Install it in Settings → Updates & Dependencies.".to_string())?;
    let probe_in = probe_media_details(input_path, tools).await;
    if let Some(ref err) = probe_in.error {
        return Err(format!("Source failed FFprobe verification: {err}"));
    }

    let in_fmt = normalize_format_id(detected_in);
    let fmt = normalize_format_id(out_fmt);
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // Special 2-pass Video -> GIF palette workflow for clean quality
    if fmt == "gif" {
        return convert_video_to_gif(
            ffmpeg,
            input_path,
            output_path,
            &in_fmt,
            &probe_in,
            options,
            control,
            on_progress,
        )
        .await;
    }

    let is_audio_out = AUDIO_FORMATS.contains(&fmt.as_str());
    let mut warnings = Vec::new();
    let mut is_lossless = false;
    let mode_note: String;

    let mut cmd = Command::new(ffmpeg);
    apply_no_window(&mut cmd);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-progress", "pipe:1", "-i"])
        .arg(input_path);

    if is_audio_out {
        // Audio-only output (Audio -> Audio or Video -> Audio extraction)
        cmd.arg("-vn");
        if let Some(aidx) = options.audio_track_index {
            cmd.args(["-map", &format!("0:a:{aidx}")]);
        } else {
            cmd.args(["-map", "0:a:0"]);
        }
        if options.preserve_metadata {
            cmd.args(["-map_metadata", "0"]);
        } else {
            cmd.args(["-map_metadata", "-1"]);
        }
        if let Some(sr) = options.audio_sample_rate.filter(|&r| r >= 8000) {
            cmd.args(["-ar", &sr.to_string()]);
        }
        if let Some(ch) = options.audio_channels.filter(|&c| c == 1 || c == 2) {
            cmd.args(["-ac", &ch.to_string()]);
        }
        let src_ac = probe_in
            .audio_streams
            .first()
            .map(|s| s.codec_name.as_str())
            .unwrap_or("");
        let wants_copy = options.audio_codec.as_deref() == Some("copy")
            || (options.remux_if_compatible
                && options.audio_bitrate_kbps.is_none()
                && options.audio_sample_rate.is_none()
                && options.audio_channels.is_none()
                && can_copy_audio_only(src_ac, &fmt));
        if wants_copy && can_copy_audio_only(src_ac, &fmt) {
            cmd.args(["-c:a", "copy"]);
            if fmt == "aac" {
                cmd.args(["-f", "adts"]);
            }
            mode_note = format!("Stream copied audio ({src_ac} → {})", fmt.to_uppercase());
            is_lossless = true;
        } else {
            let br = options.audio_bitrate_kbps.unwrap_or(192).clamp(32, 512);
            match fmt.as_str() {
                "mp3" => {
                    cmd.args(["-c:a", "libmp3lame", "-b:a", &format!("{br}k"), "-id3v2_version", "3"]);
                    mode_note = format!("Transcoded to MP3 ({br} kbps)");
                }
                "m4a" => {
                    cmd.args(["-c:a", "aac", "-b:a", &format!("{br}k"), "-movflags", "+faststart"]);
                    mode_note = format!("Transcoded to M4A/AAC ({br} kbps)");
                }
                "aac" => {
                    cmd.args(["-c:a", "aac", "-b:a", &format!("{br}k"), "-f", "adts"]);
                    mode_note = format!("Transcoded to AAC ({br} kbps)");
                }
                "opus" => {
                    cmd.args(["-c:a", "libopus", "-b:a", &format!("{}k", br.min(256)), "-vbr", "on"]);
                    mode_note = format!("Transcoded to Opus ({} kbps)", br.min(256));
                }
                "ogg" => {
                    cmd.args(["-c:a", "libvorbis", "-b:a", &format!("{br}k")]);
                    mode_note = format!("Transcoded to Ogg Vorbis ({br} kbps)");
                }
                "wma" => {
                    cmd.args(["-c:a", "wmav2", "-b:a", &format!("{br}k")]);
                    mode_note = format!("Transcoded to WMA ({br} kbps)");
                }
                "flac" => {
                    cmd.args(["-c:a", "flac", "-compression_level", "5"]);
                    mode_note = "Encoded to FLAC".into();
                    is_lossless = matches!(src_ac, "flac" | "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "alac");
                    if !is_lossless {
                        warnings.push(
                            "Source audio was lossy; converting to FLAC does not restore lost fidelity."
                                .into(),
                        );
                    }
                }
                "wav" => {
                    cmd.args(["-c:a", "pcm_s16le"]);
                    mode_note = "Decoded to PCM WAV".into();
                    is_lossless = matches!(src_ac, "flac" | "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "alac");
                    if !is_lossless {
                        warnings.push(
                            "Source audio was lossy; converting to WAV does not restore lost fidelity."
                                .into(),
                        );
                    }
                }
                "aiff" => {
                    cmd.args(["-c:a", "pcm_s16be"]);
                    mode_note = "Decoded to AIFF".into();
                    is_lossless = matches!(src_ac, "flac" | "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "alac");
                }
                "alac" => {
                    cmd.args(["-c:a", "alac", "-f", "mp4"]);
                    mode_note = "Encoded to ALAC".into();
                    is_lossless = matches!(src_ac, "flac" | "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "alac");
                }
                other => return Err(format!("Unsupported audio output format: {other}")),
            }
        }
    } else {
        // Video container output
        let compat = check_remux_compatibility(&probe_in, &fmt);
        let forced_vcodec = options
            .video_codec
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "auto");
        let forced_res = options
            .video_resolution
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "original");
        let needs_vf = forced_res.is_some() || options.video_fps.is_some();

        // Stream mapping (preserve multiple audio tracks, subtitles, chapters, metadata when supported)
        cmd.args(["-map", "0:v:0"]);
        if options.audio_codec.as_deref() != Some("none") {
            if let Some(aidx) = options.audio_track_index {
                cmd.args(["-map", &format!("0:a:{aidx}?")]);
            } else {
                cmd.args(["-map", "0:a?"]);
            }
        }
        let sub_compatible = matches!(fmt.as_str(), "mkv" | "mp4" | "m4v" | "mov");
        if options.keep_subtitles && sub_compatible && !probe_in.subtitle_streams.is_empty() {
            if let Some(sidx) = options.subtitle_track_index {
                cmd.args(["-map", &format!("0:s:{sidx}?")]);
            } else {
                cmd.args(["-map", "0:s?"]);
            }
        }
        if options.preserve_metadata {
            cmd.args(["-map_metadata", "0"]);
        }
        if options.preserve_chapters && probe_in.chapters_count > 0 && matches!(fmt.as_str(), "mkv" | "mp4" | "mov") {
            cmd.args(["-map_chapters", "0"]);
        }

        let can_remux = options.remux_if_compatible
            && !needs_vf
            && (forced_vcodec.is_none() || forced_vcodec == Some("copy"))
            && options.video_bitrate_kbps.is_none()
            && compat.can_full_remux;

        if can_remux {
            cmd.args(["-c:v", "copy", "-c:a", "copy"]);
            if options.keep_subtitles && sub_compatible && !probe_in.subtitle_streams.is_empty() {
                if fmt == "mkv" {
                    cmd.args(["-c:s", "copy"]);
                } else {
                    cmd.args(["-c:s", "mov_text"]);
                }
            }
            mode_note = format!("Remuxed losslessly (stream copy → {})", fmt.to_uppercase());
            is_lossless = true;
        } else {
            if !compat.can_full_remux {
                warnings.push(compat.reason.clone());
            }
            // Video codec selection
            let vcodec_choice = forced_vcodec.unwrap_or(match fmt.as_str() {
                "webm" => "vp9",
                "ogv" => "theora",
                "avi" => "mpeg4",
                "mpg" => "mpeg2",
                "3gp" => "h264",
                _ => "h264",
            });
            let copy_v_allowed = vcodec_choice == "copy" && compat.can_remux_video && !needs_vf;
            if copy_v_allowed {
                cmd.args(["-c:v", "copy"]);
            } else {
                let crf = options.video_crf.unwrap_or(match vcodec_choice {
                    "vp9" => 31,
                    "av1" => 32,
                    "h265" => 24,
                    _ => 21,
                });
                match vcodec_choice {
                    "h265" | "hevc" => {
                        cmd.args(["-c:v", "libx265", "-crf", &crf.min(51).to_string(), "-preset", "medium"]);
                    }
                    "vp9" => {
                        cmd.args(["-c:v", "libvpx-vp9", "-crf", &crf.min(63).to_string(), "-b:v", "0", "-row-mt", "1"]);
                    }
                    "av1" => {
                        cmd.args(["-c:v", "libsvtav1", "-crf", &crf.min(63).to_string(), "-preset", "6"]);
                    }
                    "mpeg4" => {
                        cmd.args(["-c:v", "mpeg4", "-q:v", "4"]);
                    }
                    "mpeg2" => {
                        cmd.args(["-c:v", "mpeg2video", "-q:v", "4"]);
                    }
                    "theora" => {
                        cmd.args(["-c:v", "libtheora", "-q:v", "7"]);
                    }
                    _ => {
                        cmd.args(["-c:v", "libx264", "-crf", &crf.min(51).to_string(), "-preset", "medium", "-pix_fmt", "yuv420p"]);
                    }
                }
                if let Some(vbr) = options.video_bitrate_kbps.filter(|&b| b >= 100) {
                    cmd.args(["-b:v", &format!("{vbr}k")]);
                }
                if let Some(res_str) = forced_res {
                    if let Ok(h) = res_str.parse::<u32>() {
                        cmd.args(["-vf", &format!("scale=-2:'min({h},ih)'")]);
                    }
                }
                if let Some(fps) = options.video_fps.filter(|&f| (1..=240).contains(&f)) {
                    cmd.args(["-r", &fps.to_string()]);
                }
            }

            // Audio codec selection inside video container
            let acodec_choice = options.audio_codec.as_deref().unwrap_or("auto");
            if acodec_choice == "none" {
                cmd.arg("-an");
            } else if acodec_choice == "copy" && compat.can_remux_audio {
                cmd.args(["-c:a", "copy"]);
            } else {
                let abr = options.audio_bitrate_kbps.unwrap_or(192).clamp(48, 512);
                match (fmt.as_str(), acodec_choice) {
                    ("webm", _) | (_, "opus") => {
                        cmd.args(["-c:a", "libopus", "-b:a", &format!("{}k", abr.min(256))]);
                    }
                    ("avi", _) | (_, "mp3") => {
                        cmd.args(["-c:a", "libmp3lame", "-b:a", &format!("{abr}k")]);
                    }
                    ("mpg", _) => {
                        cmd.args(["-c:a", "mp2", "-b:a", &format!("{abr}k")]);
                    }
                    (_, "flac") if fmt == "mkv" => {
                        cmd.args(["-c:a", "flac"]);
                    }
                    ("ogv", _) => {
                        cmd.args(["-c:a", "libvorbis", "-b:a", &format!("{abr}k")]);
                    }
                    _ => {
                        cmd.args(["-c:a", "aac", "-b:a", &format!("{abr}k")]);
                    }
                }
            }

            if options.keep_subtitles && sub_compatible && !probe_in.subtitle_streams.is_empty() {
                if fmt == "mkv" {
                    cmd.args(["-c:s", "copy"]);
                } else {
                    cmd.args(["-c:s", "mov_text"]);
                }
            }
            mode_note = format!("Transcoded to {} ({vcodec_choice})", fmt.to_uppercase());
        }

        if matches!(fmt.as_str(), "mp4" | "m4v" | "mov") {
            cmd.args(["-movflags", "+faststart"]);
        }
    }

    cmd.arg(output_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed spawning FFmpeg: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let err_buf = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
    let eb = err_buf.clone();
    let err_task = tokio::spawn(async move {
        if let Some(se) = stderr {
            let mut lines = BufReader::new(se).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let mut g = eb.lock().await;
                if g.len() > 25 {
                    g.remove(0);
                }
                g.push(l);
            }
        }
    });

    let total_dur = probe_in.duration_seconds;
    let prog_cb = on_progress.clone();
    let prog_task = tokio::spawn(async move {
        if let Some(so) = stdout {
            let mut lines = BufReader::new(so).lines();
            let mut cur_time_us = 0u64;
            let mut cur_speed = String::new();
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(v) = line.strip_prefix("out_time_us=") {
                    cur_time_us = v.trim().parse::<u64>().unwrap_or(cur_time_us);
                } else if let Some(v) = line.strip_prefix("speed=") {
                    let s = v.trim();
                    if s != "N/A" {
                        cur_speed = s.to_string();
                    }
                } else if line.starts_with("progress=") {
                    let is_end = line.trim() == "progress=end";
                    if !is_end && last_emit.elapsed() < Duration::from_millis(180) {
                        continue;
                    }
                    last_emit = Instant::now();
                    if let Some(dur) = total_dur.filter(|&d| d > 0.0) {
                        let secs = cur_time_us as f64 / 1_000_000.0;
                        let pct = (secs / dur * 100.0).clamp(0.0, if is_end { 100.0 } else { 99.5 });
                        prog_cb(pct, cur_speed.clone());
                    } else {
                        // Do not fake percentage if source duration is unknown!
                        prog_cb(-1.0, cur_speed.clone());
                    }
                }
            }
        }
    });

    let status = loop {
        tokio::select! {
            res = tokio::time::timeout(Duration::from_secs(1800), child.wait()) => {
                match res {
                    Ok(Ok(st)) => break st,
                    Ok(Err(e)) => return Err(format!("FFmpeg wait error: {e}")),
                    Err(_) => {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        return Err("FFmpeg conversion timed out (30 min limit).".into());
                    }
                }
            }
            changed = control.changed() => {
                if changed.is_ok() && matches!(*control.borrow(), ControlSignal::Cancelled | ControlSignal::Paused) {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    let _ = err_task.await;
                    let _ = prog_task.await;
                    let _ = std::fs::remove_file(output_path);
                    return Err("__CANCELLED__".into());
                }
            }
        }
    };
    let _ = err_task.await;
    let _ = prog_task.await;

    if !status.success() || !output_path.is_file() {
        let errs = err_buf.lock().await;
        let _ = std::fs::remove_file(output_path);
        return Err(if errs.is_empty() {
            format!("FFmpeg conversion failed (exit {:?}).", status.code())
        } else {
            format!("FFmpeg error: {}", errs.join(" | "))
        });
    }
    let out_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    if out_size == 0 {
        let _ = std::fs::remove_file(output_path);
        return Err("FFmpeg produced an empty output file.".into());
    }

    let probe_out = probe_media_details(output_path, tools).await;
    if let Some(ref err) = probe_out.error {
        return Err(format!("Converted output failed FFprobe verification: {err}"));
    }

    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: in_fmt,
        output_format: fmt,
        tool_used: "ffmpeg".into(),
        mode_note,
        is_lossless,
        warnings,
        input_size_bytes: probe_in.file_size_bytes,
        output_size_bytes: out_size,
        width: probe_out.video_streams.first().and_then(|v| v.width),
        height: probe_out.video_streams.first().and_then(|v| v.height),
        duration_seconds: probe_out.duration_seconds,
    })
}

#[allow(clippy::too_many_arguments)]
async fn convert_video_to_gif(
    ffmpeg: &Path,
    input_path: &Path,
    output_path: &Path,
    in_fmt: &str,
    probe_in: &MediaProbeDetails,
    options: &ConversionOptions,
    mut control: watch::Receiver<ControlSignal>,
    on_progress: Arc<dyn Fn(f64, String) + Send + Sync>,
) -> Result<ConversionOutcome, String> {
    let fps = options.video_fps.unwrap_or(12).clamp(2, 30);
    let max_h = options
        .video_resolution
        .as_deref()
        .and_then(|r| r.parse::<u32>().ok())
        .unwrap_or(480)
        .clamp(120, 1080);
    let vf = format!(
        "fps={fps},scale=-2:'min({max_h},ih)':flags=lanczos,split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer"
    );
    let mut cmd = Command::new(ffmpeg);
    apply_no_window(&mut cmd);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(input_path)
        .args(["-vf", &vf, "-loop", "0"])
        .arg(output_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    on_progress(-1.0, String::new());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed spawning FFmpeg for GIF: {e}"))?;
    let status = loop {
        tokio::select! {
            res = tokio::time::timeout(Duration::from_secs(600), child.wait()) => {
                match res {
                    Ok(Ok(st)) => break st,
                    Ok(Err(e)) => return Err(format!("FFmpeg GIF error: {e}")),
                    Err(_) => {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        return Err("Video-to-GIF conversion timed out.".into());
                    }
                }
            }
            changed = control.changed() => {
                if changed.is_ok() && matches!(*control.borrow(), ControlSignal::Cancelled | ControlSignal::Paused) {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    let _ = std::fs::remove_file(output_path);
                    return Err("__CANCELLED__".into());
                }
            }
        }
    };
    if !status.success() || !output_path.is_file() {
        return Err(format!("FFmpeg GIF creation failed (exit {:?}).", status.code()));
    }
    let check = image::open(output_path)
        .map_err(|e| format!("Generated GIF failed verification decode: {e}"))?;
    let out_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    Ok(ConversionOutcome {
        output_path: output_path.to_string_lossy().to_string(),
        input_format: in_fmt.to_string(),
        output_format: "gif".into(),
        tool_used: "ffmpeg".into(),
        mode_note: format!("Two-pass palette GIF ({}×{}, {fps} fps)", check.width(), check.height()),
        is_lossless: false,
        warnings: vec!["Audio was removed and colors were quantized to a 256-color GIF palette.".into()],
        input_size_bytes: probe_in.file_size_bytes,
        output_size_bytes: out_size,
        width: Some(check.width()),
        height: Some(check.height()),
        duration_seconds: probe_in.duration_seconds,
    })
}

fn parse_f64(v: Option<&serde_json::Value>) -> Option<f64> {
    let val = v?;
    val.as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}

fn parse_u64(v: Option<&serde_json::Value>) -> Option<u64> {
    let val = v?;
    val.as_u64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

fn parse_ratio(raw: &str) -> Option<f64> {
    let (a, b) = raw.split_once('/')?;
    let num: f64 = a.parse().ok()?;
    let den: f64 = b.parse().ok()?;
    if den <= 0.0 {
        None
    } else {
        Some((num / den * 100.0).round() / 100.0)
    }
}
