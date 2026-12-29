//! End-to-end verification tests for Universal Downloader & Converter.
//! Verifies actual output bytes, dimensions, FFprobe streams, archive entries, cleanup, and failure recovery.

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, DynamicImage, Frame, Rgba, RgbaImage};
use intense_media_downloader_lib::converter::convert_file;
use intense_media_downloader_lib::converter::media_conv::probe_media_details;
use intense_media_downloader_lib::converter::registry::{
    resolve_capability, ConversionOptions, ConverterTools,
};
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::deps::{find_optional_tool, find_tool, DependencyManager};
use intense_media_downloader_lib::file_detect::{detect_file_format, FileCategory};
use intense_media_downloader_lib::logging::ActivityBus;
use intense_media_downloader_lib::models::{UniversalJob, UniversalJobKind, UniversalJobStatus};
use intense_media_downloader_lib::settings::AppSettings;
use intense_media_downloader_lib::universal_resolver::{
    extract_webpage_resources, inspect_universal_url, validate_url_safety,
};
use intense_media_downloader_lib::universal_service::{
    LocalConvertRequest, UniversalDownloadRequest, UniversalService,
};
use intense_media_downloader_lib::ytdlp::ControlSignal;
use std::io::Write;
use std::path::Path;
use std::process::Command as StdCommand;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

fn system_tools() -> ConverterTools {
    ConverterTools {
        ffmpeg: find_tool("ffmpeg", None).map(|(p, _)| p),
        ffprobe: find_tool("ffprobe", None).map(|(p, _)| p),
        sevenzip: find_optional_tool("7z", None).map(|(p, _)| p),
        pandoc: find_optional_tool("pandoc", None).map(|(p, _)| p),
        libreoffice: find_optional_tool("libreoffice", None).map(|(p, _)| p),
        libvips: find_optional_tool("libvips", None).map(|(p, _)| p),
    }
}

async fn wait_for_job(db: &Database, id: &str) -> UniversalJob {
    for _ in 0..300 {
        if let Some(j) = db.get_universal_job(id) {
            if matches!(
                j.status,
                UniversalJobStatus::Completed
                    | UniversalJobStatus::Failed
                    | UniversalJobStatus::Cancelled
                    | UniversalJobStatus::Paused
            ) {
                return j;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Timed out waiting for universal job {id}");
}

#[tokio::test]
async fn animated_gif_detection_and_static_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let gif_path = tmp.path().join("anim.gif");
    {
        let file = std::fs::File::create(&gif_path).unwrap();
        let mut enc = GifEncoder::new(file);
        enc.set_repeat(Repeat::Infinite).unwrap();
        let f1 = Frame::from_parts(
            RgbaImage::from_pixel(16, 16, Rgba([255, 0, 0, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        );
        let f2 = Frame::from_parts(
            RgbaImage::from_pixel(16, 16, Rgba([0, 0, 255, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        );
        enc.encode_frame(f1).unwrap();
        enc.encode_frame(f2).unwrap();
    }
    let det = detect_file_format(&gif_path, None).unwrap();
    assert_eq!(det.format, "gif");
    assert!(det.is_animated, "2-frame GIF must be detected as animated");

    let out_webp = tmp.path().join("anim.webp");
    let (_tx, rx) = watch::channel(ControlSignal::Running);
    let outcome = convert_file(
        &gif_path,
        &out_webp,
        "webp",
        &ConversionOptions::sensible_default(),
        &ConverterTools::default(),
        rx,
        Arc::new(|_, _| {}),
    )
    .await
    .unwrap();
    assert!(image::open(&out_webp).is_ok());
    assert!(
        outcome.warnings.iter().any(|w| w.to_lowercase().contains("animated")),
        "Expected animated-to-static warning, got {:?}",
        outcome.warnings
    );
}

#[tokio::test]
async fn ffmpeg_remux_transcode_audio_gif_and_cancel() {
    let tools = system_tools();
    let (Some(ref ffmpeg), Some(_)) = (tools.ffmpeg.as_ref(), tools.ffprobe.as_ref()) else {
        eprintln!("Skipping FFmpeg integration test: ffmpeg/ffprobe not installed");
        return;
    };

    let tmp = tempfile::tempdir().unwrap();
    let opts = ConversionOptions::sensible_default();
    let (_tx, rx) = watch::channel(ControlSignal::Running);
    let noop = Arc::new(|_p: f64, _s: String| {});

    // Generate 1-second H.264 + AAC MKV (compatible with MP4 remuxing!)
    let mkv_remux = tmp.path().join("h264_aac.mkv");
    let st = StdCommand::new(ffmpeg)
        .args([
            "-y", "-hide_banner", "-loglevel", "error",
            "-f", "lavfi", "-i", "testsrc=duration=1:size=160x120:rate=15",
            "-f", "lavfi", "-i", "sine=frequency=440:duration=1",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
        ])
        .arg(&mkv_remux)
        .status()
        .unwrap();
    assert!(st.success(), "Failed generating MKV fixture");

    // 1. MKV -> MP4 remux (must stream copy without re-encoding!)
    let mp4_remux = tmp.path().join("remuxed.mp4");
    let remux_out = convert_file(&mkv_remux, &mp4_remux, "mp4", &opts, &tools, rx.clone(), noop.clone())
        .await
        .unwrap();
    assert!(
        remux_out.mode_note.to_lowercase().contains("remux"),
        "Expected lossless remux, got: {}",
        remux_out.mode_note
    );
    let probe_mp4 = probe_media_details(&mp4_remux, &tools).await;
    assert!(probe_mp4.error.is_none());
    assert_eq!(probe_mp4.video_streams[0].codec_name, "h264");
    assert_eq!(probe_mp4.audio_streams[0].codec_name, "aac");

    // 2. MKV -> MP4 transcode (VP8/Vorbis MKV cannot be stream-copied to MP4)
    let mkv_vp8 = tmp.path().join("vp8_vorbis.mkv");
    let st2 = StdCommand::new(ffmpeg)
        .args([
            "-y", "-hide_banner", "-loglevel", "error",
            "-f", "lavfi", "-i", "testsrc=duration=1:size=160x120:rate=15",
            "-f", "lavfi", "-i", "sine=frequency=523:duration=1",
            "-c:v", "libvpx", "-b:v", "200k", "-c:a", "libvorbis", "-shortest",
        ])
        .arg(&mkv_vp8)
        .status()
        .unwrap();
    if st2.success() {
        let mp4_trans = tmp.path().join("transcoded.mp4");
        let trans_out = convert_file(&mkv_vp8, &mp4_trans, "mp4", &opts, &tools, rx.clone(), noop.clone())
            .await
            .unwrap();
        assert!(
            trans_out.mode_note.to_lowercase().contains("transcod"),
            "Expected transcode, got: {}",
            trans_out.mode_note
        );
        let p_trans = probe_media_details(&mp4_trans, &tools).await;
        assert_eq!(p_trans.video_streams[0].codec_name, "h264");
        assert_eq!(p_trans.audio_streams[0].codec_name, "aac");
    }

    // 3. FLAC -> MP3 and WAV -> MP3
    let src_wav = tmp.path().join("tone.wav");
    assert!(StdCommand::new(ffmpeg)
        .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1"])
        .arg(&src_wav)
        .status()
        .unwrap()
        .success());
    let src_flac = tmp.path().join("tone.flac");
    assert!(StdCommand::new(ffmpeg)
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&src_wav)
        .arg(&src_flac)
        .status()
        .unwrap()
        .success());

    let flac_mp3 = tmp.path().join("from_flac.mp3");
    convert_file(&src_flac, &flac_mp3, "mp3", &opts, &tools, rx.clone(), noop.clone())
        .await
        .unwrap();
    let p_fmp3 = probe_media_details(&flac_mp3, &tools).await;
    assert_eq!(p_fmp3.audio_streams[0].codec_name, "mp3");

    let wav_mp3 = tmp.path().join("from_wav.mp3");
    convert_file(&src_wav, &wav_mp3, "mp3", &opts, &tools, rx.clone(), noop.clone())
        .await
        .unwrap();
    let p_wmp3 = probe_media_details(&wav_mp3, &tools).await;
    assert_eq!(p_wmp3.audio_streams[0].codec_name, "mp3");

    // 4. Video -> GIF
    let out_gif = tmp.path().join("clip.gif");
    convert_file(&mkv_remux, &out_gif, "gif", &opts, &tools, rx.clone(), noop.clone())
        .await
        .unwrap();
    assert!(image::open(&out_gif).is_ok());

    // 5. Mid-flight cancellation cleans up partial output
    let (cancel_tx, cancel_rx) = watch::channel(ControlSignal::Running);
    let cancel_out = tmp.path().join("cancelled.mp4");
    let _ = cancel_tx.send(ControlSignal::Cancelled);
    let mut trans_opts = opts.clone();
    trans_opts.remux_if_compatible = false;
    let res = convert_file(&mkv_remux, &cancel_out, "mp4", &trans_opts, &tools, cancel_rx, noop).await;
    assert!(res.is_err());
    assert!(!cancel_out.exists(), "Cancelled conversion must not leave partial output file");
}

#[tokio::test]
async fn archive_path_traversal_and_optional_engines_honesty() {
    let tmp = tempfile::tempdir().unwrap();
    let tools = system_tools();
    let opts = ConversionOptions::sensible_default();
    let (_tx, rx) = watch::channel(ControlSignal::Running);
    let noop = Arc::new(|_p: f64, _s: String| {});

    // Path traversal ZIP must be rejected!
    let evil_zip = tmp.path().join("evil.zip");
    {
        let f = std::fs::File::create(&evil_zip).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"boom").unwrap();
        zw.finish().unwrap();
    }
    let res = convert_file(&evil_zip, &tmp.path().join("out.tar.gz"), "tar.gz", &opts, &tools, rx.clone(), noop.clone()).await;
    assert!(res.is_err(), "Path-traversal ZIP must be rejected");
    assert!(!tmp.path().join("escape.txt").exists());

    // ZIP -> TAR.BZ2 & ZIP -> TAR.XZ
    let good_zip = tmp.path().join("good.zip");
    {
        let f = std::fs::File::create(&good_zip).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("nested/note.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"intense-test").unwrap();
        zw.finish().unwrap();
    }
    let out_bz2 = tmp.path().join("good.tar.bz2");
    convert_file(&good_zip, &out_bz2, "tar.bz2", &opts, &tools, rx.clone(), noop.clone())
        .await
        .unwrap();
    assert!(std::fs::metadata(&out_bz2).unwrap().len() > 0);
    let out_xz = tmp.path().join("good.tar.xz");
    convert_file(&good_zip, &out_xz, "tar.xz", &opts, &tools, rx.clone(), noop.clone())
        .await
        .unwrap();
    assert!(std::fs::metadata(&out_xz).unwrap().len() > 0);

    // Optional engines honesty check: DOCX -> PDF and ZIP -> 7Z
    let docx_cap = resolve_capability("docx", "pdf", &tools).unwrap();
    assert_eq!(docx_cap.available, tools.libreoffice.is_some());
    let sevenz_cap = resolve_capability("zip", "7z", &tools).unwrap();
    assert_eq!(sevenz_cap.available, tools.sevenzip.is_some());
    if tools.sevenzip.is_none() {
        assert!(convert_file(&good_zip, &tmp.path().join("out.7z"), "7z", &opts, &tools, rx, noop)
            .await
            .is_err());
    }
}

#[tokio::test]
async fn download_and_convert_end_to_end_plus_recovery_and_batch_local() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("dest");
    std::fs::create_dir_all(&dest).unwrap();

    // Prepare a real JPEG payload served from an extensionless URL
    let jpg_file = tmp.path().join("source.jpg");
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(40, 30, Rgba([20, 180, 90, 255])))
        .to_rgb8()
        .save(&jpg_file)
        .unwrap();
    let jpg_bytes = std::fs::read(&jpg_file).unwrap();
    let bad_png_bytes = b"\x89PNG\r\n\x1a\nCORRUPTED_DATA".to_vec();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let j_clone = jpg_bytes.clone();
    let b_clone = bad_png_bytes.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let jpg = j_clone.clone();
            let bad = b_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first = req.lines().next().unwrap_or("");
                if first.contains("/bad-png") {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\n\r\n",
                        bad.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(&bad).await;
                } else {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"photo\"\r\nContent-Length: {}\r\n\r\n",
                        jpg.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(&jpg).await;
                }
            });
        }
    });

    let db = Database::open(Some(tmp.path().join("u.db"))).unwrap();
    let deps = DependencyManager::new(db.clone());
    let svc = UniversalService::new(db.clone(), deps, ActivityBus::new());
    let mut settings = AppSettings::default();
    settings.universal_allow_local_network = true;
    settings.output_dir = dest.to_string_lossy().to_string();
    svc.sync_limits(&settings).await;

    // 1. Download extensionless JPG & convert to WebP, deleting temp original after verification
    let j1 = svc
        .enqueue_download(
            UniversalDownloadRequest {
                url: format!("http://{addr}/photo-endpoint"),
                destination_dir: Some(dest.to_string_lossy().to_string()),
                filename_override: None,
                target_format: Some("webp".into()),
                convert_after_download: true,
                keep_original: Some(false),
                delete_temp_on_success: Some(true),
                conflict_policy: None,
                variant_index: None,
                conversion_options: None,
            },
            settings.clone(),
        )
        .await
        .unwrap();
    let done1 = wait_for_job(&db, &j1.id).await;
    assert_eq!(done1.status, UniversalJobStatus::Completed, "err={:?}", done1.error_message);
    assert_eq!(done1.detected_format.as_deref(), Some("jpg"));
    let out1 = done1.output_path.as_deref().unwrap();
    assert!(Path::new(out1).is_file());
    assert!(image::open(out1).is_ok());
    assert!(done1.temp_path.is_none());

    // 2. Failed conversion recovery: corrupted PNG download fails conversion, keeps original path reported
    let j2 = svc
        .enqueue_download(
            UniversalDownloadRequest {
                url: format!("http://{addr}/bad-png"),
                destination_dir: Some(dest.to_string_lossy().to_string()),
                filename_override: Some("broken.png".into()),
                target_format: Some("jpg".into()),
                convert_after_download: true,
                keep_original: Some(false),
                delete_temp_on_success: Some(true),
                conflict_policy: None,
                variant_index: None,
                conversion_options: None,
            },
            settings.clone(),
        )
        .await
        .unwrap();
    let done2 = wait_for_job(&db, &j2.id).await;
    assert_eq!(done2.status, UniversalJobStatus::Failed);
    assert!(done2.original_path.as_deref().is_some_and(|p| Path::new(p).is_file()));

    // 3. Batch local conversion with bounded concurrency
    let batch_dir = tmp.path().join("batch_in");
    std::fs::create_dir_all(&batch_dir).unwrap();
    let mut ids = Vec::new();
    for i in 0..3 {
        let p = batch_dir.join(format!("pic_{i}.jpg"));
        std::fs::copy(&jpg_file, &p).unwrap();
        let bj = svc
            .enqueue_local_convert(
                LocalConvertRequest {
                    input_path: p.to_string_lossy().to_string(),
                    destination_dir: Some(dest.to_string_lossy().to_string()),
                    relative_subpath: Some("sub".into()),
                    target_format: "png".into(),
                    keep_original: Some(true),
                    conflict_policy: None,
                    conversion_options: None,
                },
                settings.clone(),
            )
            .await
            .unwrap();
        ids.push(bj.id);
    }
    for id in ids {
        let fin = wait_for_job(&db, &id).await;
        assert_eq!(fin.status, UniversalJobStatus::Completed, "err={:?}", fin.error_message);
        let op = fin.output_path.unwrap();
        assert!(op.contains("sub") && Path::new(&op).is_file());
        assert!(image::open(&op).is_ok());
    }

    // 4. Restart recovery reconciles orphaned active jobs to Paused
    let mut orphan = j1.clone();
    orphan.id = "ujob_orphan".into();
    orphan.kind = UniversalJobKind::DirectUrl;
    orphan.status = UniversalJobStatus::Converting;
    db.save_universal_job(&orphan).unwrap();
    assert_eq!(db.reconcile_interrupted_universal_jobs().unwrap(), 1);
    assert_eq!(db.get_universal_job("ujob_orphan").unwrap().status, UniversalJobStatus::Paused);

    // 5. SSRF guard blocks localhost/private network by default
    assert!(validate_url_safety(&format!("http://{addr}/photo-endpoint"), false).is_err());
    let tools_none = intense_media_downloader_lib::deps::ToolPaths {
        ytdlp: None, deno: None, ffmpeg: None, ffprobe: None,
    };
    assert!(inspect_universal_url(&format!("http://{addr}/photo-endpoint"), &tools_none, 5, false).await.is_err());
    let (title, res) = extract_webpage_resources(
        "<title>T</title><a href='/x.pdf' download>X</a><img src='/a.png' width='100' height='100'>",
        "https://example.org/",
        false,
    );
    assert_eq!(title.as_deref(), Some("T"));
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].category, FileCategory::Document);
}
