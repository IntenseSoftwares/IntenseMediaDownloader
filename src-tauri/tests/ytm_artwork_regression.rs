//! Regression tests for Section 2 (YouTube Music Artwork Eligibility & Commit Safety)
//! and Section 5 (Thumbnail SHA-256 sidecar removal).

use image::ImageFormat;
use intense_media_downloader_lib::artwork::{
    classify_audio_artwork_url, is_audio_artwork_source_eligible,
    is_ordinary_video_thumbnail_url, upgrade_ytm_square_artwork_url, ArtworkManager,
    ArtworkSourceKind,
};
use intense_media_downloader_lib::folder_icon::{
    apply_folder_icon_from_bytes, cleanup_stale_thumbnail_checksum_sidecars,
    commit_folder_icon_if_absent, has_committed_folder_icon, DEFAULT_ICO_FILENAME,
};
use intense_media_downloader_lib::matcher::CandidateMatcher;
use intense_media_downloader_lib::models::{MatchCandidate, MatchDecision, TrackMetadata};
use intense_media_downloader_lib::ytm_scraper::{
    extract_best_channel_avatar, extract_best_release_artwork,
};
use serde_json::json;
use std::io::Cursor;

fn png_bytes(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).unwrap();
    buf.into_inner()
}

#[test]
fn mixed_youtube_channel_artwork_and_matching_regression() {
    let matcher = CandidateMatcher::new(0.90, 0.55);

    // 1. Official Art Track auto-matches and artwork is eligible.
    let omv_track = TrackMetadata {
        title: "Neon Lights (Official Music Video)".into(),
        primary_artist: "Synth Wave".into(),
        artists: vec!["Synth Wave".into()],
        duration_seconds: Some(210.0),
        video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
        ..Default::default()
    };
    let atv_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=atv12345678".into(),
        title: "Neon Lights".into(),
        artist: Some("Synth Wave".into()),
        uploader: "Synth Wave - Topic".into(),
        album: Some("After Midnight".into()),
        duration_seconds: Some(235.0),
        thumbnail_url: Some("https://lh3.googleusercontent.com/cover1=w544-h544-l90-rj".into()),
        music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
        ..Default::default()
    };
    let (_, sel, dec) = matcher.evaluate_ytm_catalogue_upgrade(&omv_track, vec![atv_cand.clone()]);
    assert_eq!(dec, MatchDecision::AutoApproved);
    let approved = sel.unwrap();
    let kind = classify_audio_artwork_url(approved.thumbnail_url.as_deref().unwrap(), true);
    assert_eq!(kind, ArtworkSourceKind::OfficialArtTrackArt);
    assert!(is_audio_artwork_source_eligible(
        approved.thumbnail_url.as_deref().unwrap(),
        kind
    ));

    // 2. Ordinary YouTube video thumbnail is NEVER eligible for Audio album/release artwork.
    let ytimg = "https://i.ytimg.com/vi/abc12345678/maxresdefault.jpg";
    assert!(is_ordinary_video_thumbnail_url(ytimg));
    assert_eq!(
        classify_audio_artwork_url(ytimg, false),
        ArtworkSourceKind::OrdinaryVideoThumbnail
    );
    assert_eq!(
        classify_audio_artwork_url(ytimg, true),
        ArtworkSourceKind::OrdinaryVideoThumbnail
    );
    assert!(!is_audio_artwork_source_eligible(
        ytimg,
        ArtworkSourceKind::OfficialAlbumArt
    ));

    // 3. Disguised 16:9 Google CDN video thumbnail is rejected by URL parser & decoder.
    let wide_cdn = "https://lh3.googleusercontent.com/videoframe=w320-h180-l90-rj";
    assert_eq!(upgrade_ytm_square_artwork_url(wide_cdn), wide_cdn);
    assert!(is_ordinary_video_thumbnail_url(wide_cdn));
    assert_eq!(
        classify_audio_artwork_url(wide_cdn, false),
        ArtworkSourceKind::OrdinaryVideoThumbnail
    );

    let mgr = ArtworkManager::new(1200, 10, Some(tempfile::tempdir().unwrap().keep()));
    assert!(mgr
        .validate_bytes_strict_square(&png_bytes(1280, 720, [255, 0, 0]), None)
        .is_none());

    // 4. Remix must NOT silently auto-match original studio track (goes to review).
    let remix = TrackMetadata {
        title: "Neon Lights (Club Remix) [Official Video]".into(),
        primary_artist: "Synth Wave".into(),
        artists: vec!["Synth Wave".into()],
        duration_seconds: Some(230.0),
        video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
        ..Default::default()
    };
    let (_, _, remix_dec) = matcher.evaluate_ytm_catalogue_upgrade(&remix, vec![atv_cand]);
    assert_ne!(remix_dec, MatchDecision::AutoApproved);

    // 5. Missing catalogue match: yt-dlp release JSON with only 16:9 video thumbnails returns None!
    let video_only_playlist = json!({
        "thumbnails": [
            {"url": "https://i.ytimg.com/vi/xyz/hqdefault.jpg", "width": 480, "height": 360},
            {"url": "https://i.ytimg.com/vi/xyz/maxresdefault.jpg", "width": 1280, "height": 720}
        ],
        "thumbnail": "https://i.ytimg.com/vi/xyz/maxresdefault.jpg"
    });
    assert_eq!(extract_best_release_artwork(&video_only_playlist), None);

    // 6. Channel avatar stays strictly separate from video thumbnails and wide banners.
    let ch = json!({
        "thumbnails": [
            {"url": "https://i.ytimg.com/vi/xyz/maxresdefault.jpg", "width": 1280, "height": 720},
            {"url": "https://yt3.googleusercontent.com/ban=w2560-fcrop64=1,00005a57-no-nd-rj", "width": 2560, "height": 424},
            {"url": "https://yt3.googleusercontent.com/av=s900-c-k-c0x00ffffff-no-rj", "width": 900, "height": 900}
        ]
    });
    assert_eq!(
        extract_best_channel_avatar(&ch).as_deref(),
        Some("https://yt3.googleusercontent.com/av=s1200-c-k-c0x00ffffff-no-rj")
    );

    // 7. Approved release icon is consistent and cannot be overwritten by subsequent track commits.
    let dir = tempfile::tempdir().unwrap();
    let official_cover = png_bytes(544, 544, [20, 120, 220]);
    let other_track_cover = png_bytes(544, 544, [220, 40, 20]);
    assert!(!has_committed_folder_icon(dir.path()));
    apply_folder_icon_from_bytes(dir.path(), &official_cover, "Music", true).unwrap();
    assert!(has_committed_folder_icon(dir.path()));
    let png_before = std::fs::read(dir.path().join("album_cover.png")).unwrap();
    let ico_before = std::fs::read(dir.path().join(DEFAULT_ICO_FILENAME)).unwrap();
    let res = commit_folder_icon_if_absent(dir.path(), &other_track_cover, "Music", true).unwrap();
    assert!(res.contains("reused"));
    assert_eq!(
        std::fs::read(dir.path().join("album_cover.png")).unwrap(),
        png_before
    );
    assert_eq!(
        std::fs::read(dir.path().join(DEFAULT_ICO_FILENAME)).unwrap(),
        ico_before
    );

    // 8. No thumbnail `.sha256` sidecars created; legacy ones cleaned safely while preserving app checksums.
    assert!(!dir.path().join(".imd_icon.sha256").exists());
    std::fs::write(dir.path().join(".imd_icon.sha256"), "legacy").unwrap();
    std::fs::write(dir.path().join("cover.jpg.sha256"), "legacy").unwrap();
    std::fs::write(dir.path().join("ffmpeg.exe.sha256"), "security").unwrap();
    assert_eq!(cleanup_stale_thumbnail_checksum_sidecars(dir.path()), 2);
    assert!(dir.path().join("ffmpeg.exe.sha256").is_file());
    assert!(dir.path().join(DEFAULT_ICO_FILENAME).is_file());
}
