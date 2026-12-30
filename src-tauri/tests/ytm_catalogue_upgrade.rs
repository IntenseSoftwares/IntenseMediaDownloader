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
use intense_media_downloader_lib::text::{
    build_ytm_song_query, normalize_source_track_title, split_artist_title,
    strip_redundant_artist_prefixes,
};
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

#[test]
fn overwerk_feedback_piano_index_suffix_exact_regression() {
    let matcher = CandidateMatcher::new(0.90, 0.55);

    let source_cases = [
        "Feedback [Piano] - INDEX : 12/14",
        "OVERWERK - Feedback [Piano] - INDEX : 12/14",
        "OVERWERK - OVERWERK - Feedback [Piano] - INDEX : 12/14",
        "OVERWERK - Feedback [Piano] - INDEX: 12/14",
        "OVERWERK - Feedback [Piano] INDEX 12/14",
        "OVERWERK - Feedback [Piano] - INDEX #12",
        "OVERWERK - Feedback [Piano] - TRACK : 12/14",
        "OVERWERK - Feedback [Piano] - TRACK 12 OF 14",
    ];

    let atv_candidate = MatchCandidate {
        url: "https://music.youtube.com/watch?v=ovwFdbkPno1".into(),
        title: "Feedback (piano)".into(),
        artist: Some("OVERWERK".into()),
        artists: vec!["OVERWERK".into()],
        uploader: "OVERWERK - Topic".into(),
        channel: "OVERWERK - Topic".into(),
        duration_seconds: Some(295.0),
        thumbnail_url: Some(
            "https://yt3.googleusercontent.com/overwerk_feedback=w544-h544-l90-rj".into(),
        ),
        music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
        media_class: MusicMediaClass::OfficialArtTrack,
        source_provenance: "ytm_songs_filter".into(),
        is_fallback_source: false,
        ..Default::default()
    };

    let fallback_candidate = MatchCandidate {
        url: "https://www.youtube.com/watch?v=ytFdbkFb001".into(),
        title: "OVERWERK - Feedback [Piano] - INDEX : 12/14".into(),
        artist: Some("OVERWERK".into()),
        artists: vec!["OVERWERK".into()],
        uploader: "Some Uploader".into(),
        channel: "Some Uploader".into(),
        duration_seconds: Some(296.0),
        music_video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
        media_class: MusicMediaClass::OfficialMusicVideo,
        source_provenance: "youtube_original_upload".into(),
        is_fallback_source: true,
        ..Default::default()
    };

    for raw_title in source_cases {
        // 1. Collection index metadata removed from comparison title.
        let norm_title = normalize_source_track_title(raw_title);
        assert!(
            !norm_title.to_ascii_uppercase().contains("INDEX")
                && !norm_title.to_ascii_uppercase().contains("TRACK"),
            "collection suffix leaked for '{raw_title}' -> '{norm_title}'"
        );

        // 2. Artist prefix parsed cleanly without removing [Piano].
        let (parsed_artist, parsed_title) = split_artist_title(&norm_title, "OVERWERK");
        assert_eq!(parsed_artist, "OVERWERK", "raw='{raw_title}'");
        assert_eq!(parsed_title, "Feedback [Piano]", "raw='{raw_title}'");
        assert_eq!(
            build_ytm_song_query(&parsed_artist, &parsed_title),
            "OVERWERK Feedback [Piano]"
        );

        // 3. Bracket/paren equivalence preserved.
        assert!(qualifiers_agree(&parsed_title, &atv_candidate.title));

        // 4-7. Direct same_song_check on raw TrackMetadata passes!
        let track = TrackMetadata {
            title: raw_title.into(),
            primary_artist: "OVERWERK".into(),
            artists: vec!["OVERWERK".into()],
            album: Some("Feedback (piano)".into()),
            duration_seconds: Some(296.0),
            ..Default::default()
        };
        let check = same_song_check(&track, &atv_candidate, true);
        assert!(
            check.is_same,
            "same_song_check failed for '{raw_title}': {:?}",
            check.reasons
        );
        assert_eq!(check.diagnostics.normalized_target_base_title, "feedback");
        assert_eq!(check.diagnostics.normalized_candidate_base_title, "feedback");
        assert_eq!(check.diagnostics.duration_diff_seconds, Some(1.0));
        assert!(check.diagnostics.artist_validation_passed);
        assert!(check.diagnostics.qualifier_validation_passed);
        assert!(check.diagnostics.variant_validation_passed);
        assert!(check.diagnostics.duration_validation_passed);
        assert!(check.diagnostics.collection_suffix_stripped);

        // 8-12. evaluate_ytm_catalogue_upgrade auto-approves the ATV Art Track and keeps artwork eligible.
        let (scored, selected, dec) = matcher.evaluate_ytm_catalogue_upgrade_with_context(
            &track,
            raw_title,
            &parsed_artist,
            &parsed_title,
            vec![fallback_candidate.clone(), atv_candidate.clone()],
        );
        assert_eq!(dec, MatchDecision::AutoApproved, "raw='{raw_title}'");
        let sel = selected.expect("selected candidate must exist");
        assert!(sel.url.contains("ovwFdbkPno1"));
        assert!(!sel.url.contains("ytFdbkFb001"));
        assert!(!sel.is_fallback_source);
        assert_eq!(sel.media_class, MusicMediaClass::OfficialArtTrack);
        assert_eq!(sel.catalogue_validation_passed, Some(true));
        assert!(sel.catalogue_validation_reasons.is_empty());
        let diag = sel.validation_diagnostics.expect("diagnostics populated");
        assert_eq!(diag.original_source_title, raw_title);
        assert_eq!(diag.parsed_artist, "OVERWERK");
        assert_eq!(diag.parsed_title, "Feedback [Piano]");
        assert!(diag.validation_passed);
        assert!(diag.rejection_reason.is_none());

        let art_url = sel.thumbnail_url.as_deref().unwrap();
        let art_kind = classify_audio_artwork_url(art_url, true);
        assert_eq!(art_kind, ArtworkSourceKind::OfficialArtTrackArt);
        assert!(is_audio_artwork_source_eligible(art_url, art_kind));

        // Fallback candidate remains clearly marked as validation-rejected.
        let fb_scored = scored
            .iter()
            .find(|c| c.url.contains("ytFdbkFb001"))
            .unwrap();
        assert_eq!(fb_scored.catalogue_validation_passed, Some(false));
        assert!(!fb_scored.catalogue_validation_reasons.is_empty());
    }
}

#[test]
fn catalogue_matching_negative_invariants_and_diagnostics() {
    let matcher = CandidateMatcher::new(0.90, 0.55);

    let base_track = TrackMetadata {
        title: "Feedback [Piano] - INDEX : 12/14".into(),
        primary_artist: "OVERWERK".into(),
        artists: vec!["OVERWERK".into()],
        album: Some("Feedback (piano)".into()),
        duration_seconds: Some(296.0),
        ..Default::default()
    };
    let make_atv = |id: &str, title: &str, artist: &str, dur: f64| MatchCandidate {
        url: format!("https://music.youtube.com/watch?v={id}"),
        title: title.into(),
        artist: Some(artist.into()),
        artists: vec![artist.into()],
        uploader: format!("{artist} - Topic"),
        channel: format!("{artist} - Topic"),
        duration_seconds: Some(dur),
        music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
        media_class: MusicMediaClass::OfficialArtTrack,
        source_provenance: "ytm_songs_filter".into(),
        is_fallback_source: false,
        ..Default::default()
    };

    // Piano vs non-Piano must NOT auto-approve (and must preserve actual rejection reason).
    let non_piano = make_atv("noPianoId01", "Feedback", "OVERWERK", 295.0);
    let (scored, _, dec) =
        matcher.evaluate_ytm_catalogue_upgrade(&base_track, vec![non_piano]);
    assert_ne!(dec, MatchDecision::AutoApproved);
    assert_eq!(scored[0].catalogue_validation_passed, Some(false));
    assert!(scored[0]
        .catalogue_validation_reasons
        .iter()
        .any(|r| r.to_lowercase().contains("qualifier")));
    assert!(scored[0]
        .matching_basis
        .as_deref()
        .unwrap_or("")
        .starts_with("Validation rejected:"));

    // Same title, wrong artist -> reject.
    let wrong_artist = make_atv("wrongArt001", "Feedback (piano)", "Other Artist", 295.0);
    let (scored, _, dec) =
        matcher.evaluate_ytm_catalogue_upgrade(&base_track, vec![wrong_artist]);
    assert_ne!(dec, MatchDecision::AutoApproved);
    assert_eq!(scored[0].catalogue_validation_passed, Some(false));

    // Same title, Live vs Studio -> reject.
    let studio_track = TrackMetadata {
        title: "Feedback".into(),
        primary_artist: "OVERWERK".into(),
        artists: vec!["OVERWERK".into()],
        duration_seconds: Some(296.0),
        ..Default::default()
    };
    let live_cand = make_atv("liveCand001", "Feedback (Live)", "OVERWERK", 296.0);
    let (_, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&studio_track, vec![live_cand]);
    assert_ne!(dec, MatchDecision::AutoApproved);

    // Same title, Remix vs Original -> reject.
    let remix_track = TrackMetadata {
        title: "Feedback (Remix)".into(),
        primary_artist: "OVERWERK".into(),
        artists: vec!["OVERWERK".into()],
        duration_seconds: Some(296.0),
        ..Default::default()
    };
    let orig_cand = make_atv("origCand001", "Feedback (Original)", "OVERWERK", 296.0);
    assert!(!qualifiers_agree("Feedback (Remix)", "Feedback (Original)"));
    let (_, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&remix_track, vec![orig_cand]);
    assert_ne!(dec, MatchDecision::AutoApproved);

    // Same title, Acoustic vs Original -> reject.
    let acoustic_cand = make_atv("acouCand001", "Feedback (Acoustic)", "OVERWERK", 296.0);
    assert!(!qualifiers_agree("Feedback (Acoustic)", "Feedback"));
    let (_, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&studio_track, vec![acoustic_cand]);
    assert_ne!(dec, MatchDecision::AutoApproved);

    // Duration differs substantially -> reject.
    let bad_dur = make_atv("badDurId001", "Feedback (piano)", "OVERWERK", 90.0);
    let (scored, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&base_track, vec![bad_dur]);
    assert_ne!(dec, MatchDecision::AutoApproved);
    assert_eq!(scored[0].catalogue_validation_passed, Some(false));

    // Explicit OMV candidate -> never auto-approve as ATV.
    let omv_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=omvCand0001".into(),
        title: "Feedback (piano)".into(),
        artist: Some("OVERWERK".into()),
        artists: vec!["OVERWERK".into()],
        uploader: "OVERWERK".into(),
        duration_seconds: Some(295.0),
        music_video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
        media_class: MusicMediaClass::OfficialMusicVideo,
        source_provenance: "ytm_songs_filter".into(),
        is_fallback_source: true,
        ..Default::default()
    };
    let (scored, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&base_track, vec![omv_cand]);
    assert_ne!(dec, MatchDecision::AutoApproved);
    assert_eq!(scored[0].catalogue_validation_passed, Some(false));

    // UGC candidate -> never auto-approve as ATV.
    let ugc_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=ugcCand0001".into(),
        title: "Feedback (piano)".into(),
        artist: Some("OVERWERK".into()),
        artists: vec!["OVERWERK".into()],
        uploader: "Fan Channel".into(),
        duration_seconds: Some(295.0),
        music_video_type: Some("MUSIC_VIDEO_TYPE_UGC".into()),
        media_class: MusicMediaClass::UserGeneratedVideo,
        source_provenance: "ytm_songs_filter".into(),
        is_fallback_source: true,
        ..Default::default()
    };
    let (scored, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&base_track, vec![ugc_cand]);
    assert_ne!(dec, MatchDecision::AutoApproved);
    assert_eq!(scored[0].catalogue_validation_passed, Some(false));

    // Unknown unfiltered search result -> never auto-approve as catalogue song.
    let unknown_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=unkCand0001".into(),
        title: "Feedback (piano)".into(),
        artist: Some("OVERWERK".into()),
        artists: vec!["OVERWERK".into()],
        duration_seconds: Some(295.0),
        music_video_type: None,
        media_class: MusicMediaClass::Unknown,
        source_provenance: "ytm_unfiltered_search".into(),
        is_fallback_source: false,
        ..Default::default()
    };
    let (scored, _, dec) =
        matcher.evaluate_ytm_catalogue_upgrade(&base_track, vec![unknown_cand]);
    assert_ne!(dec, MatchDecision::AutoApproved);
    assert_eq!(scored[0].catalogue_validation_passed, Some(false));

    // YtmCatalogueSong with missing/invalid provenance -> never auto-approve as catalogue song.
    let no_prov = MatchCandidate {
        url: "https://music.youtube.com/watch?v=noProvId001".into(),
        title: "Feedback (piano)".into(),
        artist: Some("OVERWERK".into()),
        artists: vec!["OVERWERK".into()],
        duration_seconds: Some(295.0),
        music_video_type: None,
        media_class: MusicMediaClass::YtmCatalogueSong,
        source_provenance: String::new(),
        is_fallback_source: false,
        ..Default::default()
    };
    let (scored, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&base_track, vec![no_prov]);
    assert_ne!(dec, MatchDecision::AutoApproved);
    assert_eq!(scored[0].catalogue_validation_passed, Some(false));
    assert!(scored[0]
        .catalogue_validation_reasons
        .iter()
        .any(|r| r.to_lowercase().contains("provenance")));
}

#[test]
fn channel_generated_naming_formats_and_legitimate_index_titles() {
    // Supported channel-generated source titles
    assert_eq!(
        split_artist_title("ARTIST - SONG - INDEX : 3/18", "ARTIST"),
        ("ARTIST".into(), "SONG".into())
    );
    assert_eq!(
        split_artist_title("ARTIST - SONG (Official Audio)", "ARTIST"),
        ("ARTIST".into(), "SONG".into())
    );
    assert_eq!(
        split_artist_title(
            "ARTIST - ARTIST - SONG [Version] - INDEX : 5/12",
            "ARTIST"
        ),
        ("ARTIST".into(), "SONG [Version]".into())
    );
    assert_eq!(
        split_artist_title("ARTIST - SONG - INDEX : 5/12", "Label Channel"),
        ("ARTIST".into(), "SONG".into())
    );
    assert_eq!(
        split_artist_title(
            "ARTIST - ARTIST - SONG [Version] - INDEX : 5/12",
            "Label Channel"
        ),
        ("ARTIST".into(), "SONG [Version]".into())
    );
    assert_eq!(
        split_artist_title("ARTIST - SONG #4", "ARTIST"),
        ("ARTIST".into(), "SONG".into())
    );
    assert_eq!(
        split_artist_title("ARTIST - SONG - TRACK 8 OF 20", "ARTIST"),
        ("ARTIST".into(), "SONG".into())
    );

    // Do NOT strip legitimate song titles containing "Index"
    assert_eq!(normalize_source_track_title("Index"), "Index");
    assert_eq!(normalize_source_track_title("The Index"), "The Index");
    assert_eq!(
        normalize_source_track_title("Index of Silence"),
        "Index of Silence"
    );
    assert_eq!(
        normalize_source_track_title("Index (Remix)"),
        "Index (Remix)"
    );
    assert_eq!(
        normalize_source_track_title("Index - INDEX : 1/10"),
        "Index"
    );
    assert_eq!(normalize_source_track_title("Index 12"), "Index 12");

    // Preserve bracketed qualifiers that are 8-16 ASCII letters (not YouTube video IDs!)
    for kept in [
        "Song [Piano]",
        "Song [Acoustic]",
        "Song [Instrumental]",
        "Song [Extended]",
        "Song [Explicit]",
        "Song [Clean]",
        "Song [Remix]",
        "Song [Live]",
        "Song [Remastered]",
        "Song [Unplugged]",
    ] {
        assert_eq!(normalize_source_track_title(kept), kept);
    }

    // Do NOT strip non-artist hyphenated prefixes when artist hint does not match
    assert_eq!(
        strip_redundant_artist_prefixes("Part 1 - Real Song", &["OVERWERK".into()]),
        "Part 1 - Real Song"
    );
    assert_eq!(
        split_artist_title("Feedback - Piano", "OVERWERK"),
        ("OVERWERK".into(), "Feedback - Piano".into())
    );
}
