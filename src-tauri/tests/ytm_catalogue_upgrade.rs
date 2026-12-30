//! Regression tests for Aeri-inspired YouTube Music catalogue matching,
//! `One Last Dance` (`Marvel83'`, `Arcade Dreams`, `3:54`), missing-MVT provenance,
//! `same_song` / `qualifiers_agree` invariants, and notification volume/dedup behavior.

use intense_media_downloader_lib::artwork::{
    classify_audio_artwork_url, is_audio_artwork_source_eligible, ArtworkSourceKind,
};
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::matcher::{qualifiers_agree, same_song_check, CandidateMatcher};
use intense_media_downloader_lib::models::{
    MatchCandidate, MatchDecision, MusicMediaClass, TrackMetadata,
};
use intense_media_downloader_lib::notifications::{
    builtin_sound_data_uri, load_custom_sound_data_uri, prepare_unique_notification,
};
use intense_media_downloader_lib::settings::AppSettings;
use intense_media_downloader_lib::ytm_scraper::{
    parse_ytm_songs_page, YouTubeMusicScraper, YTM_SONGS_FILTER_PARAMS,
};
use serde_json::Value;

#[test]
fn one_last_dance_upgrade_from_omv_and_ugc_uploads() {
    let matcher = CandidateMatcher::new(0.90, 0.55);
    let omv_upload = TrackMetadata {
        title: "One Last Dance".into(),
        primary_artist: "Marvel83'".into(),
        artists: vec!["Marvel83'".into()],
        duration_seconds: Some(234.0),
        video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
        ..Default::default()
    };

    let songs_payload: Value = serde_json::from_str(
        r#"{
        "contents": {
            "tabbedSearchResultsRenderer": {
                "tabs": [{
                    "tabRenderer": {
                        "selected": true,
                        "content": {
                            "sectionListRenderer": {
                                "contents": [{
                                    "musicShelfRenderer": {
                                        "title": {"runs": [{"text": "Songs"}]},
                                        "contents": [
                                            {
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": {"videoId": "LSMxDgFSK9c"},
                                                    "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {"videoId": "LSMxDgFSK9c", "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"musicVideoType": "MUSIC_VIDEO_TYPE_ATV"}}}}}}}},
                                                    "flexColumns": [
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "One Last Dance (From \"Venom: The Last Dance\")"}]}}},
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Tom Morello, grandson & Roman Morello • 2:31"}]}}}
                                                    ]
                                                }
                                            },
                                            {
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": {"videoId": "IPqnDXZ_5eo"},
                                                    "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {"videoId": "IPqnDXZ_5eo", "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"musicVideoType": "MUSIC_VIDEO_TYPE_ATV"}}}}}}}},
                                                    "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                                                        {"url": "https://yt3.googleusercontent.com/kzGdPHu43GFCADWDWZrNX6Wtqo5kxOEWaJs4lySr-2jxs_UchnDRbaVNLLyRmfmUlWnTENK95LugW9GW=w120-h120-l90-rj", "width": 120, "height": 120}
                                                    ]}}},
                                                    "flexColumns": [
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "One Last Dance"}]}}},
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                                                            {"text": "Marvel83'", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}},
                                                            {"text": " • "},
                                                            {"text": "Arcade Dreams", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ALBUM"}}}}},
                                                            {"text": " • "},
                                                            {"text": "3:54"}
                                                        ]}}}
                                                    ]
                                                }
                                            }
                                        ]
                                    }
                                }]
                            }
                        }
                    }
                }]
            }
        }
    }"#,
    )
    .unwrap();

    let (parsed, _) = parse_ytm_songs_page(&songs_payload, "ytm_songs_filter", 0, 20);
    assert_eq!(parsed.len(), 2);
    let (_, selected, dec) = matcher.evaluate_ytm_catalogue_upgrade(&omv_upload, parsed);
    assert_eq!(dec, MatchDecision::AutoApproved);
    let sel = selected.unwrap();
    assert!(sel.url.contains("IPqnDXZ_5eo"));
    assert_eq!(sel.media_class, MusicMediaClass::OfficialArtTrack);
    assert_eq!(sel.album.as_deref(), Some("Arcade Dreams"));
    assert_eq!(sel.duration_seconds, Some(234.0));
    assert!(!sel.is_fallback_source);
    assert!(is_audio_artwork_source_eligible(
        sel.thumbnail_url.as_deref().unwrap(),
        classify_audio_artwork_url(sel.thumbnail_url.as_deref().unwrap(), true),
    ));
}

#[test]
fn missing_mvt_songs_filter_result_qualifies_without_false_atv_label() {
    let matcher = CandidateMatcher::new(0.90, 0.55);
    let target = TrackMetadata {
        title: "Sunset".into(),
        primary_artist: "The Midnight".into(),
        artists: vec!["The Midnight".into()],
        duration_seconds: Some(327.0),
        ..Default::default()
    };
    let cat_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=Qzp6Xigrts0".into(),
        title: "Sunset".into(),
        artist: Some("The Midnight".into()),
        artists: vec!["The Midnight".into()],
        album: Some("Sunset".into()),
        duration_seconds: Some(327.0),
        thumbnail_url: Some("https://yt3.googleusercontent.com/sunset=w544-h544-l90-rj".into()),
        music_video_type: None,
        media_class: MusicMediaClass::YtmCatalogueSong,
        source_provenance: "ytm_songs_filter".into(),
        ..Default::default()
    };
    assert!(same_song_check(&target, &cat_cand, true).is_same);
    let (_, sel, dec) = matcher.evaluate_ytm_catalogue_upgrade(&target, vec![cat_cand]);
    assert_eq!(dec, MatchDecision::AutoApproved);
    let approved = sel.unwrap();
    assert_eq!(approved.media_class, MusicMediaClass::YtmCatalogueSong);
    assert!(approved.music_video_type.is_none());
    let art_kind = classify_audio_artwork_url(approved.thumbnail_url.as_deref().unwrap(), false);
    assert_eq!(art_kind, ArtworkSourceKind::VerifiedCatalogueSquareArt);
    assert!(is_audio_artwork_source_eligible(
        approved.thumbnail_url.as_deref().unwrap(),
        art_kind
    ));
}

#[test]
fn qualifier_and_notification_settings_invariants() {
    assert!(qualifiers_agree("One Last Dance (2022 Remaster)", "One Last Dance"));
    assert!(!qualifiers_agree("One Last Dance (Slowed)", "One Last Dance"));
    assert!(!qualifiers_agree("One Last Dance (Clean)", "One Last Dance (Explicit)"));

    let mut cfg = AppSettings::default();
    assert_eq!(cfg.sound_volume_percent, 60);
    cfg.sound_volume_percent = 250;
    cfg.validate();
    assert_eq!(cfg.sound_volume_percent, 100);
    cfg.sound_volume_percent = 0;
    cfg.validate();
    assert_eq!(cfg.sound_volume_percent, 0);

    // Default avoids ringing on every track inside a playlist
    assert_eq!(
        cfg.notify_individual,
        intense_media_downloader_lib::models::NotificationChannel::None
    );

    assert!(builtin_sound_data_uri("soft_chime").starts_with("data:audio/wav;base64,"));
    assert!(load_custom_sound_data_uri("").is_err());

    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(Some(dir.path().join("dedup.db"))).unwrap();
    let k = format!("reg_{}", uuid::Uuid::new_v4().simple());
    assert!(prepare_unique_notification(&db, &k, "conversion", "Done", "a->b", None, None).is_some());
    assert!(prepare_unique_notification(&db, &k, "conversion", "Done", "a->b", None, None).is_none());
}

#[tokio::test]
#[ignore = "Requires live network access to music.youtube.com"]
async fn live_one_last_dance_regression_check() {
    assert_eq!(
        YTM_SONGS_FILTER_PARAMS,
        "EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D"
    );
    let scraper = YouTubeMusicScraper::new(15);
    let ctx = scraper.client_context_snapshot().await.unwrap();
    assert!(!ctx.effective_version().is_empty());

    let res = scraper
        .search_songs_with_pages("Marvel83' One Last Dance", 12, 1)
        .await
        .unwrap();
    assert!(!res.candidates.is_empty());
    let matcher = CandidateMatcher::new(0.90, 0.55);
    let target = TrackMetadata {
        title: "Marvel83' - One Last Dance [Official Video]".into(),
        primary_artist: "Marvel83'".into(),
        artists: vec!["Marvel83'".into()],
        duration_seconds: Some(234.0),
        video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
        ..Default::default()
    };
    let (_, sel, dec) = matcher.evaluate_ytm_catalogue_upgrade(&target, res.candidates);
    assert_eq!(dec, MatchDecision::AutoApproved);
    let approved = sel.unwrap();
    assert!(approved.url.contains("IPqnDXZ_5eo"));
    assert_eq!(approved.media_class, MusicMediaClass::OfficialArtTrack);

    let info = scraper.inspect_music_track("IPqnDXZ_5eo").await.unwrap();
    assert!(info.is_atv());
    assert_eq!(info.title, "One Last Dance");
    assert_eq!(info.album.as_deref(), Some("Arcade Dreams"));
    assert_eq!(info.duration_seconds, Some(234.0));

    // Confirm the OCR-misread ID `IPqnDXZ_Seo` (capital S) does not resolve to song metadata.
    assert!(scraper.inspect_music_track("IPqnDXZ_Seo").await.is_err());
}
