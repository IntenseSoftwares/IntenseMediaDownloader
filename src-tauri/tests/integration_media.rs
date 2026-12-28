//! Real FFmpeg/FFprobe, 6-format tagging, artwork, quality-comparison, folder-icon, and DB tests.

use image::{ImageFormat, Rgb, RgbImage};
use intense_media_downloader_lib::artwork::ArtworkManager;
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::deps::find_tool;
use intense_media_downloader_lib::ffmpeg::FFmpegTools;
use intense_media_downloader_lib::folder_icon::{apply_windows_folder_icon, write_multi_size_ico};
use intense_media_downloader_lib::library::MusicLibraryManager;
use intense_media_downloader_lib::models::{QualityMode, TrackMetadata};
use intense_media_downloader_lib::tagger::{embed_metadata_and_artwork, verify_file_metadata};
use std::io::Cursor;
use std::process::Command;

#[tokio::test]
async fn converts_tags_and_verifies_all_six_audio_formats_with_real_ffmpeg() {
    let Some((ff, _)) = find_tool("ffmpeg", None) else {
        eprintln!("Skipping FFmpeg test: ffmpeg not found");
        return;
    };
    let Some((fp, _)) = find_tool("ffprobe", None) else {
        eprintln!("Skipping FFmpeg test: ffprobe not found");
        return;
    };

    let tmp = tempfile::tempdir().unwrap();
    let src_wav = tmp.path().join("source.wav");
    let status = Command::new(&ff)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-ar",
            "44100",
            "-ac",
            "2",
        ])
        .arg(&src_wav)
        .status()
        .unwrap();
    assert!(status.success(), "Failed generating synthetic source WAV");

    let tools = FFmpegTools::new(Some(ff), Some(fp));
    let art_mgr = ArtworkManager::new(1200, 10, Some(tmp.path().join("art_cache")));
    let mut img_buf = Cursor::new(Vec::new());
    RgbImage::from_pixel(256, 256, Rgb([104, 108, 255]))
        .write_to(&mut img_buf, ImageFormat::Png)
        .unwrap();
    let art_bytes = img_buf.into_inner();
    let art_asset = art_mgr.validate_bytes(&art_bytes, None).unwrap();

    let track = TrackMetadata {
        title: "Test Anthem (Taylor's Version)".into(),
        primary_artist: "Intense Artist".into(),
        artists: vec!["Intense Artist".into(), "Co Artist".into()],
        album: Some("Test Album".into()),
        album_artist: Some("Intense Artist".into()),
        track_number: Some(3),
        total_tracks: Some(12),
        disc_number: Some(1),
        release_date: Some("2026-12-28".into()),
        release_year: Some(2026),
        genre: Some("Electronic".into()),
        composer: Some("Test Composer".into()),
        publisher: Some("Intense Records".into()),
        copyright: Some("© 2026 Intense Softwares".into()),
        isrc: Some("USXYZ2600001".into()),
        ..Default::default()
    };

    for fmt in ["mp3", "m4a", "aac", "opus", "flac", "wav"] {
        let out = tmp.path().join(format!("out.{fmt}"));
        let (probe, cmp) = tools
            .convert_audio(&src_wav, &out, fmt, 192, QualityMode::FixedBitrate)
            .await
            .unwrap_or_else(|e| panic!("Conversion failed for {fmt}: {e}"));
        assert!(
            probe.error.is_none(),
            "FFprobe error for {fmt}: {:?}",
            probe.error
        );
        assert!(
            probe.duration_seconds.unwrap_or(0.0) > 1.5,
            "Bad duration for {fmt}"
        );
        assert!(!cmp.honest_note.is_empty());

        let tag_res = embed_metadata_and_artwork(&out, &track, Some(&art_asset), true, true);
        assert!(
            tag_res.ok,
            "Tagging failed for {fmt}: errors={:?}, warnings={:?}",
            tag_res.errors, tag_res.warnings
        );
        let readback = verify_file_metadata(&out, Some(&track), true);
        assert_eq!(
            readback.read_tags.get("title").map(String::as_str),
            Some("Test Anthem (Taylor's Version)"),
            "Title mismatch in {fmt}"
        );
        assert!(
            readback.read_tags.contains_key("artist"),
            "Artist missing in {fmt}"
        );
        if readback.artwork_verified {
            assert!(
                readback.artwork_is_square,
                "Embedded artwork in {fmt} must be square 1:1, got {:?}x{:?}",
                readback.artwork_width, readback.artwork_height
            );
        }
        println!(
            "Format {fmt}: OK (artwork_verified={}, square={}, {}x{}, tags={})",
            readback.artwork_verified,
            readback.artwork_is_square,
            readback.artwork_width.unwrap_or(0),
            readback.artwork_height.unwrap_or(0),
            readback.read_tags.len()
        );
    }

    // Verify 16:9 artwork is center-cropped to square 1:1 before embedding in MP3!
    let mut rect_buf = Cursor::new(Vec::new());
    RgbImage::from_pixel(320, 180, Rgb([20, 140, 220]))
        .write_to(&mut rect_buf, ImageFormat::Jpeg)
        .unwrap();
    let cropped_asset = art_mgr
        .validate_bytes(&rect_buf.into_inner(), None)
        .unwrap();
    assert_eq!(cropped_asset.width, 180);
    assert_eq!(cropped_asset.height, 180);
    let mp3_rect_out = tmp.path().join("rect_crop.mp3");
    tools
        .convert_audio(
            &src_wav,
            &mp3_rect_out,
            "mp3",
            192,
            QualityMode::FixedBitrate,
        )
        .await
        .unwrap();
    let rect_tag =
        embed_metadata_and_artwork(&mp3_rect_out, &track, Some(&cropped_asset), true, true);
    assert!(rect_tag.artwork_verified && rect_tag.artwork_is_square);
    assert_eq!(rect_tag.artwork_width, Some(180));
    assert_eq!(rect_tag.artwork_height, Some(180));

    // Verify honest lossy-to-lossless warning!
    let mp3_file = tmp.path().join("out.mp3");
    let fake_flac = tmp.path().join("upscaled.flac");
    let (_, cmp_lossy_to_flac) = tools
        .convert_audio(
            &mp3_file,
            &fake_flac,
            "flac",
            320,
            QualityMode::BestAvailable,
        )
        .await
        .unwrap();
    assert!(
        cmp_lossy_to_flac.is_transcoded_lossy_to_lossless,
        "Must flag lossy MP3 -> FLAC honestly!"
    );

    // Verify library scan & confirmation guard!
    let db = Database::open(Some(tmp.path().join("lib.db"))).unwrap();
    let lib = MusicLibraryManager::new(db, tools.clone(), art_mgr);
    let scanned = lib.scan_directory(tmp.path()).await;
    assert!(
        scanned.len() >= 6,
        "Expected >= 6 scanned audio files, got {}",
        scanned.len()
    );
    assert!(
        lib.update_tags(&mp3_file, &track, None, false)
            .await
            .is_err(),
        "Library must refuse modifying files without confirmation!"
    );

    // Verify real ICO + desktop.ini folder icon creation
    let rel_dir = tmp.path().join("Channel").join("Release");
    std::fs::create_dir_all(&rel_dir).unwrap();
    write_multi_size_ico(&art_bytes, &rel_dir.join("album_cover.ico")).unwrap();
    apply_windows_folder_icon(&rel_dir, "album_cover.ico", "Music").unwrap();
    assert!(rel_dir.join("album_cover.ico").is_file());
    assert!(rel_dir.join("desktop.ini").is_file());
}

#[test]
fn validates_dependency_binary_detection_on_windows() {
    let yt = find_tool("yt-dlp", None);
    let dn = find_tool("deno", None);
    let ff = find_tool("ffmpeg", None);
    let fp = find_tool("ffprobe", None);
    println!("Detected tools: yt-dlp={yt:?}, deno={dn:?}, ffmpeg={ff:?}, ffprobe={fp:?}");
    assert!(yt.is_some(), "yt-dlp should be detected on this machine");
    assert!(dn.is_some(), "deno should be detected on this machine");
    assert!(ff.is_some(), "ffmpeg should be detected on this machine");
    assert!(fp.is_some(), "ffprobe should be detected on this machine");
}
