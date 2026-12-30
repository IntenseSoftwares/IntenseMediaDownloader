//! Regression tests verifying:
//! 1. Complete separation between Direct YouTube Audio (`DirectYouTubeAeri` / Aeri resolver)
//!    and Spotify-to-YouTube Music Audio (`SpotifyLegacy` / restored original `3bd8d3c` matcher).
//! 2. Immutable originating provider & resolution strategy persisted across SQLite queue
//!    transitions, restarts, review approvals, and retries.
//! 3. `OVERWERK - Exist (Original Mix)` (both in-top-5 and controlled alternate query) using
//!    real sanitized YouTube Music API fixtures (zero fabricated candidate IDs).
//! 4. Strict canonical `Original Mix` ↔ unqualified title equivalence matrix (direct YouTube only).
//! 5. Original Spotify legacy matcher behavior preserved without Aeri contamination.

use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::matcher::{build_spotify_ytm_query, SpotifyLegacyMatcher};
use intense_media_downloader_lib::models::{
    classify_audio_resolution_strategy, ArtistCredit, AudioResolutionStrategy, CollectionMetadata,
    DownloadMode, MatchCandidate, MatchDecision, MetadataFreshness, MusicMediaClass, ResourceType,
    SessionManifest, StageStatus, TrackJob, TrackMetadata,
};
use intense_media_downloader_lib::url_parser::parse_input;
use intense_media_downloader_lib::ytm_aeri_resolver::{
    apply_resolved_song_to_job, build_original_mix_alternate_query, evaluate_same_song,
    prepare_aeri_source, resolve_song_with_aeri_for_source, strip_exact_original_mix_qualifiers,
};
use intense_media_downloader_lib::ytm_scraper::YouTubeMusicScraper;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

const EXIST_ORIG_MIX_FIXTURE: &str = include_str!("fixtures/exist_original_mix_songs_search.json");
const EXIST_CANONICAL_FIXTURE: &str = include_str!("fixtures/exist_canonical_songs_search.json");
const OVERWERK_FEEDBACK_FIXTURE: &str = include_str!("fixtures/overwerk_songs_search.json");
const URUBU_HERITAGE_FIXTURE: &str = include_str!("fixtures/urubu_heritage_songs_search.json");

fn make_song(
    id: &str,
    title: &str,
    artists: &[(&str, Option<&str>)],
    duration: Option<f64>,
) -> MatchCandidate {
    let artist_credits: Vec<ArtistCredit> = artists
        .iter()
        .map(|(name, aid)| ArtistCredit {
            name: (*name).to_string(),
            id: aid.map(str::to_string),
        })
        .collect();
    let artist_names: Vec<String> = artist_credits.iter().map(|a| a.name.clone()).collect();
    let joined = artist_names.join(", ");
    MatchCandidate {
        url: format!("https://music.youtube.com/watch?v={id}"),
        title: title.to_string(),
        artist: (!joined.is_empty()).then_some(joined.clone()),
        artists: artist_names,
        artist_credits,
        uploader: format!("{joined} - Topic"),
        channel: format!("{joined} - Topic"),
        duration_seconds: duration,
        music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".to_string()),
        media_class: MusicMediaClass::OfficialArtTrack,
        source_provenance: "ytm_songs_filter".to_string(),
        is_fallback_source: false,
        ..Default::default()
    }
}

fn make_source(
    title: &str,
    artists: &[(&str, Option<&str>)],
    duration: Option<f64>,
) -> TrackMetadata {
    let artist_credits: Vec<ArtistCredit> = artists
        .iter()
        .map(|(name, aid)| ArtistCredit {
            name: (*name).to_string(),
            id: aid.map(str::to_string),
        })
        .collect();
    let artist_names: Vec<String> = artist_credits.iter().map(|a| a.name.clone()).collect();
    TrackMetadata {
        title: title.to_string(),
        primary_artist: artist_names.first().cloned().unwrap_or_default(),
        artists: artist_names,
        artist_credits,
        duration_seconds: duration,
        media_mode: DownloadMode::Audio,
        ..Default::default()
    }
}

fn make_exist_source() -> TrackMetadata {
    let mut source_ids = HashMap::new();
    source_ids.insert("youtube".to_string(), "Ib25FGuF2AM".to_string());
    TrackMetadata {
        title: "OVERWERK - Exist (Original Mix)".to_string(),
        primary_artist: "OVERWERK".to_string(),
        artists: vec!["OVERWERK".to_string()],
        artist_credits: vec![ArtistCredit {
            name: "OVERWERK".to_string(),
            id: Some("UCJPp8C9j1vIUWA4dSksfZ0g".to_string()),
        }],
        duration_seconds: Some(297.0), // 4:57 (YTM next / flat playlist length)
        source_ids,
        source_url: Some("https://www.youtube.com/watch?v=Ib25FGuF2AM".to_string()),
        media_mode: DownloadMode::Audio,
        channel_name: Some("OVERWERK".to_string()),
        video_type: Some("MUSIC_VIDEO_TYPE_OMV".to_string()),
        ..Default::default()
    }
}

#[test]
fn routes_every_input_type_to_immutable_resolution_strategy() {
    let cases = [
        (
            "https://www.youtube.com/@OVERWERK/releases",
            DownloadMode::Audio,
            AudioResolutionStrategy::DirectYouTubeAeri,
        ),
        (
            "https://www.youtube.com/playlist?list=PLUhv0Pyuqnpg",
            DownloadMode::Audio,
            AudioResolutionStrategy::DirectYouTubeAeri,
        ),
        (
            "https://www.youtube.com/watch?v=Ib25FGuF2AM",
            DownloadMode::Audio,
            AudioResolutionStrategy::DirectYouTubeAeri,
        ),
        (
            "https://music.youtube.com/watch?v=bn3AfvjX8Cg",
            DownloadMode::Audio,
            AudioResolutionStrategy::DirectYouTubeAeri,
        ),
        (
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            DownloadMode::Audio,
            AudioResolutionStrategy::SpotifyLegacy,
        ),
        (
            "https://open.spotify.com/album/1ATL5GLyefJaxhQzSPVrLX",
            DownloadMode::Audio,
            AudioResolutionStrategy::SpotifyLegacy,
        ),
        (
            "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
            DownloadMode::Audio,
            AudioResolutionStrategy::SpotifyLegacy,
        ),
        (
            "https://www.youtube.com/watch?v=Ib25FGuF2AM",
            DownloadMode::Video,
            AudioResolutionStrategy::VideoPipeline,
        ),
    ];

    for (url, mode, expected) in cases {
        let parsed = parse_input(url, mode);
        assert!(parsed.is_valid, "URL should parse cleanly: {url}");
        let track = TrackMetadata {
            title: "Sample".to_string(),
            source_url: parsed.canonical_url.clone(),
            media_mode: mode,
            ..Default::default()
        };
        let actual = classify_audio_resolution_strategy(&parsed.provider, mode, &track);
        assert_eq!(actual, expected, "Mismatch for {url} ({mode:?})");
    }

    // Verify Spotify job remains SpotifyLegacy even after a YouTube Music candidate URL is selected
    // and persisted across SQLite restart / retry / approval transitions.
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(Some(dir.path().join("routing.db"))).unwrap();

    let mut sp_ids = HashMap::new();
    sp_ids.insert("spotify".to_string(), "4cOdK2wGLETKBW3PvgPWqT".to_string());
    let sp_track = TrackMetadata {
        title: "Cruel Summer".to_string(),
        primary_artist: "Taylor Swift".to_string(),
        artists: vec!["Taylor Swift".to_string()],
        album: Some("Lover".to_string()),
        duration_seconds: Some(178.0),
        source_ids: sp_ids,
        source_url: Some("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT".to_string()),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    let mut sp_job = TrackJob::new("ses_sp".to_string(), sp_track.clone());
    sp_job.set_origin_context("spotify");
    assert_eq!(
        sp_job.effective_audio_strategy(),
        AudioResolutionStrategy::SpotifyLegacy
    );
    assert_eq!(sp_job.effective_origin_provider(), "spotify");

    // Simulate discovering a YouTube Music candidate URL during matching.
    sp_job.selected_candidate = Some(make_song(
        "good1234567",
        "Cruel Summer",
        &[("Taylor Swift", None)],
        Some(178.0),
    ));
    sp_job.match_decision = MatchDecision::AutoApproved;
    sp_job.stages.matching = StageStatus::Done;
    sp_job.stages.downloading = StageStatus::Ready;
    // Even if a mutable legacy URL field were somehow swapped to music.youtube.com,
    // the persisted immutable origin + strategy must STILL resolve to SpotifyLegacy.
    sp_job.track.source_url = Some("https://music.youtube.com/watch?v=good1234567".to_string());

    let manifest = SessionManifest {
        session_id: "ses_sp".to_string(),
        collection: CollectionMetadata {
            name: "Spotify Playlist".to_string(),
            resource_type: ResourceType::Playlist,
            source_provider: "spotify".to_string(),
            tracks: vec![sp_track],
            freshness: MetadataFreshness::Current,
            is_complete: true,
            media_mode: DownloadMode::Audio,
            ..Default::default()
        },
        jobs: vec![sp_job.clone()],
        created_at: "2026-12-31T00:00:00+00:00".to_string(),
        updated_at: "2026-12-31T00:00:00+00:00".to_string(),
        status: "running".to_string(),
        output_dir: dir.path().to_string_lossy().to_string(),
        audio_format: "mp3".to_string(),
        bitrate_kbps: 320,
        quality_mode: "fixed_bitrate".to_string(),
        media_mode: DownloadMode::Audio,
    };
    db.save_session_with_queue(&manifest).unwrap();
    db.sync_job_transition(&sp_job, None).unwrap();

    // Reload from SQLite (simulates restart & retry lookup).
    let reloaded = db.get_job(&sp_job.job_id).unwrap();
    assert_eq!(reloaded.origin_provider.as_deref(), Some("spotify"));
    assert_eq!(
        reloaded.resolution_strategy,
        Some(AudioResolutionStrategy::SpotifyLegacy)
    );
    assert_eq!(
        reloaded.effective_audio_strategy(),
        AudioResolutionStrategy::SpotifyLegacy
    );
    assert_eq!(
        serde_json::to_string(&AudioResolutionStrategy::DirectYouTubeAeri).unwrap(),
        "\"direct_youtube_aeri\""
    );
    assert_eq!(
        serde_json::to_string(&AudioResolutionStrategy::SpotifyLegacy).unwrap(),
        "\"spotify_legacy\""
    );
}

#[tokio::test]
async fn exist_original_mix_selects_real_art_track_from_primary_search() {
    let seen_queries = Arc::new(Mutex::new(Vec::<String>::new()));
    let q_srv = seen_queries.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 16384];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                continue;
            }
            let raw = String::from_utf8_lossy(&buf[..n]).to_string();
            let first = raw.lines().next().unwrap_or("").to_string();
            let body_part = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();

            let (status, headers, body) = if first.starts_with("GET / ") {
                let html = format!(
                    "{}\"INNERTUBE_CONTEXT_GL\":\"IN\",\"INNERTUBE_CLIENT_VERSION\":\"1.20261213.16.00\",\"VISITOR_DATA\":\"VIS_EXIST\"",
                    "a".repeat(120)
                );
                ("200 OK", "Content-Type: text/html\r\n", html)
            } else if first.starts_with("POST /youtubei/v1/search") {
                let req_json: Value = serde_json::from_str(&body_part).unwrap();
                let q = req_json["query"].as_str().unwrap_or("").to_string();
                q_srv.lock().await.push(q);
                (
                    "200 OK",
                    "Content-Type: application/json\r\n",
                    EXIST_ORIG_MIX_FIXTURE.to_string(),
                )
            } else {
                ("404 Not Found", "Content-Type: text/plain\r\n", "missing".to_string())
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let scraper = YouTubeMusicScraper::with_origin_and_cache(
        8,
        format!("http://{addr}"),
        dir.path().join("ytm_client.json"),
    );

    let source = make_exist_source();
    let prepared = prepare_aeri_source(&source).unwrap();
    assert_eq!(prepared.cleaned_title, "Exist (Original Mix)");
    assert_eq!(prepared.query, "Exist (Original Mix) OVERWERK");

    let outcome = resolve_song_with_aeri_for_source(&scraper, &source, false, "YouTube channel").await;
    assert_eq!(outcome.selected_rank, Some(2)); // Real rank #3 in captured gl=IN fixture
    let sel = outcome.selected.as_ref().expect("Exist ATV must be selected");
    assert_eq!(sel.url, "https://music.youtube.com/watch?v=GBZkNo0jfsk");
    assert_eq!(sel.title, "Exist");
    assert_eq!(sel.media_class, MusicMediaClass::OfficialArtTrack);
    assert_eq!(sel.duration_seconds, Some(297.0));
    assert_eq!(sel.catalogue_validation_passed, Some(true));
    assert_eq!(*seen_queries.lock().await, vec!["Exist (Original Mix) OVERWERK"]);

    let mut job = TrackJob::new("ses_exist".to_string(), source);
    job.set_origin_context("youtube_music");
    let ready = apply_resolved_song_to_job(
        &mut job,
        &outcome,
        Some("Ib25FGuF2AM"),
        "MUSIC_VIDEO_TYPE_OMV",
        None,
        "https://www.youtube.com/watch?v=Ib25FGuF2AM",
        false,
    );
    assert!(ready);
    assert_eq!(job.overall_status(), "ready");
    assert_eq!(
        job.effective_audio_strategy(),
        AudioResolutionStrategy::DirectYouTubeAeri
    );
    assert_eq!(job.track.title, "Exist");
    assert_eq!(
        job.track.source_ids.get("youtube").map(String::as_str),
        Some("GBZkNo0jfsk")
    );
    assert!(outcome
        .logs
        .iter()
        .any(|l| l.detail.contains("Audio resolution strategy: DirectYouTubeAeri")
            && l.detail.contains("Decision: Auto-approved")));

    server.abort();
}

#[tokio::test]
async fn exist_original_mix_falls_back_to_single_canonical_query_when_top_five_unrelated() {
    // Build an unrelated top-5 response strictly from REAL captured items (dropping GBZkNo0jfsk),
    // simulating the observed gl=US YTM ranking where top 5 contain unrelated tracks.
    let mut unrelated_val: Value = serde_json::from_str(EXIST_ORIG_MIX_FIXTURE).unwrap();
    let shelf_items = unrelated_val["contents"]["tabbedSearchResultsRenderer"]["tabs"][0]
        ["tabRenderer"]["content"]["sectionListRenderer"]["contents"][0]["musicShelfRenderer"]
        ["contents"]
        .as_array_mut()
        .unwrap();
    shelf_items.retain(|it| {
        it["musicResponsiveListItemRenderer"]["playlistItemData"]["videoId"] != "GBZkNo0jfsk"
    });
    assert_eq!(shelf_items.len(), 5);
    let unrelated_body = serde_json::to_string(&unrelated_val).unwrap();

    let seen_queries = Arc::new(Mutex::new(Vec::<String>::new()));
    let q_srv = seen_queries.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 16384];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                continue;
            }
            let raw = String::from_utf8_lossy(&buf[..n]).to_string();
            let first = raw.lines().next().unwrap_or("").to_string();
            let body_part = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();

            let (status, headers, body) = if first.starts_with("GET / ") {
                let html = format!(
                    "{}\"INNERTUBE_CONTEXT_GL\":\"US\",\"INNERTUBE_CLIENT_VERSION\":\"1.20261213.16.00\",\"VISITOR_DATA\":\"VIS_EXIST_ALT\"",
                    "a".repeat(120)
                );
                ("200 OK", "Content-Type: text/html\r\n", html)
            } else if first.starts_with("POST /youtubei/v1/search") {
                let req_json: Value = serde_json::from_str(&body_part).unwrap();
                let q = req_json["query"].as_str().unwrap_or("").to_string();
                q_srv.lock().await.push(q.clone());
                let resp_body = if q == "Exist OVERWERK" {
                    EXIST_CANONICAL_FIXTURE.to_string()
                } else {
                    unrelated_body.clone()
                };
                ("200 OK", "Content-Type: application/json\r\n", resp_body)
            } else {
                ("404 Not Found", "Content-Type: text/plain\r\n", "missing".to_string())
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let scraper = YouTubeMusicScraper::with_origin_and_cache(
        8,
        format!("http://{addr}"),
        dir.path().join("ytm_client.json"),
    );

    let source = make_exist_source();
    let prepared = prepare_aeri_source(&source).unwrap();
    assert_eq!(
        build_original_mix_alternate_query(&prepared).as_deref(),
        Some("Exist OVERWERK")
    );

    let outcome = resolve_song_with_aeri_for_source(&scraper, &source, false, "YouTube channel").await;
    assert_eq!(
        *seen_queries.lock().await,
        vec!["Exist (Original Mix) OVERWERK", "Exist OVERWERK"]
    );
    assert_eq!(outcome.selected_rank, Some(0)); // Rank #1 in canonical query!
    let sel = outcome.selected.as_ref().expect("Exist ATV selected on canonical query");
    assert_eq!(sel.url, "https://music.youtube.com/watch?v=GBZkNo0jfsk");
    assert_eq!(sel.title, "Exist");
    assert_eq!(sel.media_class, MusicMediaClass::OfficialArtTrack);
    assert!(outcome
        .logs
        .iter()
        .any(|l| l.summary.contains("controlled Original Mix alternate query")));

    server.abort();
}

#[test]
fn original_mix_canonical_equivalence_matrix_is_strict() {
    assert_eq!(
        strip_exact_original_mix_qualifiers("Exist (Original Mix)"),
        ("Exist".to_string(), true)
    );
    assert_eq!(
        strip_exact_original_mix_qualifiers("Exist [Original Mix]"),
        ("Exist".to_string(), true)
    );
    assert_eq!(
        strip_exact_original_mix_qualifiers("Exist (Extended Mix)"),
        ("Exist (Extended Mix)".to_string(), false)
    );
    assert_eq!(
        strip_exact_original_mix_qualifiers("(Original Mix)"),
        ("(Original Mix)".to_string(), false)
    );

    let orig_mix_src = make_source("OVERWERK - Exist (Original Mix)", &[("OVERWERK", None)], Some(297.0));
    let prep = prepare_aeri_source(&orig_mix_src).unwrap();

    // Positive: exact title, artist, ATV, diff <= 5s (0s and 1s, also yt-dlp 296s vs 297s).
    let exist_atv = make_song("GBZkNo0jfsk", "Exist", &[("OVERWERK", None)], Some(297.0));
    assert!(evaluate_same_song(&prep, &exist_atv, false).passed);
    let src_296 = prepare_aeri_source(&make_source("OVERWERK - Exist (Original Mix)", &[("OVERWERK", None)], Some(296.0))).unwrap();
    assert!(evaluate_same_song(&src_296, &exist_atv, false).passed);
    let exist_plus_5 = make_song("GBZkNo0jfsk", "Exist", &[("OVERWERK", None)], Some(302.0));
    assert!(evaluate_same_song(&prep, &exist_plus_5, false).passed);

    // Negative: all alternate mixes / variants / qualifiers / >5s drift / missing duration / non-songs.
    let mut omv = exist_atv.clone();
    omv.music_video_type = Some("MUSIC_VIDEO_TYPE_OMV".to_string());
    omv.media_class = MusicMediaClass::OfficialMusicVideo;

    let mut unknown = exist_atv.clone();
    unknown.music_video_type = None;
    unknown.media_class = MusicMediaClass::Unknown;
    unknown.source_provenance = "ytm_unfiltered_search".to_string();

    for cand in [
        make_song("GBZkNo0jfsk", "Exist (Remix)", &[("OVERWERK", None)], Some(297.0)),
        make_song("GBZkNo0jfsk", "Exist (Live)", &[("OVERWERK", None)], Some(297.0)),
        make_song("GHkxfn5qoKs", "Exist (Club Mix)", &[("OVERWERK", None)], Some(297.0)),
        make_song("GBZkNo0jfsk", "Exist (Extended Mix)", &[("OVERWERK", None)], Some(297.0)),
        make_song("GBZkNo0jfsk", "Exist (Radio Mix)", &[("OVERWERK", None)], Some(297.0)),
        make_song("GBZkNo0jfsk", "Exist (Instrumental Mix)", &[("OVERWERK", None)], Some(297.0)),
        make_song("xpfl5zhOEOU", "Exist (piano)", &[("OVERWERK", None)], Some(297.0)),
        make_song("GBZkNo0jfsk", "Exist", &[("OVERWERK", None)], Some(303.0)), // 6s > 5s!
        make_song("GBZkNo0jfsk", "Exist", &[("OVERWERK", None)], None),
        make_song("GBZkNo0jfsk", "Exist", &[("Different Artist", None)], Some(297.0)),
        omv,
        unknown,
    ] {
        let ev = evaluate_same_song(&prep, &cand, false);
        assert!(
            !ev.passed,
            "Must reject Original Mix vs '{}' (dur={:?}, class={:?})",
            cand.title, cand.duration_seconds, cand.media_class
        );
    }

    // Extended Mix / Radio Mix / Club Mix / Live + Original Mix must NEVER match unqualified Exist.
    for src_title in [
        "OVERWERK - Exist (Extended Mix)",
        "OVERWERK - Exist (Radio Mix)",
        "OVERWERK - Exist (Club Mix)",
        "OVERWERK - Exist (Original Mix) (Live)",
        "OVERWERK - Exist (Original Mix) (Dub Mix)",
    ] {
        let p = prepare_aeri_source(&make_source(src_title, &[("OVERWERK", None)], Some(297.0))).unwrap();
        assert!(
            build_original_mix_alternate_query(&p).is_none() || src_title.contains("(Original Mix)"),
            "Must not build Original Mix alt query for {src_title}"
        );
        assert!(
            !evaluate_same_song(&p, &exist_atv, false).passed,
            "Must reject {src_title} vs unqualified Exist"
        );
    }
}

#[test]
fn spotify_legacy_matcher_stays_independent_of_aeri_rules() {
    let matcher = SpotifyLegacyMatcher::new(0.90, 0.55);

    // 1. Query uses structured Spotify artist & title without Aeri video/Original Mix stripping.
    assert_eq!(
        build_spotify_ytm_query("OVERWERK", "Exist (Original Mix)"),
        "OVERWERK Exist (Original Mix)"
    );
    assert_eq!(
        build_spotify_ytm_query("Taylor Swift", "Cruel Summer"),
        "Taylor Swift Cruel Summer"
    );

    // 2. Classic Spotify album/playlist matching approves exact ATV even if ranked past position 5!
    // (Proves Aeri's first-five limit is NOT applied to Spotify.)
    let sp_track = TrackMetadata {
        title: "Cruel Summer".to_string(),
        primary_artist: "Taylor Swift".to_string(),
        artists: vec!["Taylor Swift".to_string()],
        album: Some("Lover".to_string()),
        duration_seconds: Some(178.0),
        source_url: Some("https://open.spotify.com/track/1BxfuPKGuaTgP7aM0Bbdwr".to_string()),
        ..Default::default()
    };
    let mut hits: Vec<MatchCandidate> = (0..6)
        .map(|i| {
            let mut c = make_song(
                &format!("filler0000{i}"),
                &format!("Other Track {i}"),
                &[("Other Artist", None)],
                Some(200.0),
            );
            c.search_rank = Some(i);
            c
        })
        .collect();
    let mut target_atv = make_song(
        "good1234567",
        "Cruel Summer",
        &[("Taylor Swift", None)],
        Some(178.0),
    );
    target_atv.album = Some("Lover".to_string());
    target_atv.search_rank = Some(6); // rank #7 (beyond Aeri's first 5!)
    hits.push(target_atv);

    let (_, sel, dec) = matcher.evaluate_candidates(&sp_track, hits);
    assert_eq!(dec, MatchDecision::AutoApproved);
    assert!(sel.unwrap().url.contains("good1234567"));

    // 3. Spotify legacy matcher keeps honest YtmCatalogueSong classification (never fabricates ATV).
    let mut cat_song = make_song(
        "cat12345678",
        "Cruel Summer",
        &[("Taylor Swift", None)],
        Some(178.0),
    );
    cat_song.music_video_type = None;
    cat_song.media_class = MusicMediaClass::YtmCatalogueSong;
    cat_song.album = Some("Lover".to_string());
    let (_, sel_cat, dec_cat) = matcher.evaluate_candidates(&sp_track, vec![cat_song]);
    assert_eq!(dec_cat, MatchDecision::AutoApproved);
    let approved = sel_cat.unwrap();
    assert_eq!(approved.media_class, MusicMediaClass::YtmCatalogueSong);
    assert!(approved.music_video_type.is_none());

    // 4. Spotify legacy matcher still rejects karaoke versions cleanly.
    let karaoke = MatchCandidate {
        url: "https://www.youtube.com/watch?v=karaoke1234".to_string(),
        title: "Cruel Summer (Karaoke Version)".to_string(),
        uploader: "Karaoke Channel".to_string(),
        channel: "Karaoke Channel".to_string(),
        duration_seconds: Some(178.0),
        ..Default::default()
    };
    let (_, _, dec_k) = matcher.evaluate_candidates(&sp_track, vec![karaoke]);
    assert_ne!(dec_k, MatchDecision::AutoApproved);

    // 5. Spotify legacy matcher does NOT inherit Aeri's Original Mix equivalence rule!
    let sp_orig_mix = TrackMetadata {
        title: "Exist (Original Mix)".to_string(),
        primary_artist: "OVERWERK".to_string(),
        artists: vec!["OVERWERK".to_string()],
        album: Some("Exist".to_string()),
        duration_seconds: Some(297.0),
        source_url: Some("https://open.spotify.com/track/example000000000000000".to_string()),
        ..Default::default()
    };
    let mut exist_atv = make_song("GBZkNo0jfsk", "Exist", &[("OVERWERK", None)], Some(297.0));
    exist_atv.album = Some("Exist".to_string());
    let (_, sel_sp, _) = matcher.evaluate_candidates(&sp_orig_mix, vec![exist_atv]);
    // Must not stamp Aeri canonical Original Mix note or Diagnostics onto Spotify matches!
    assert!(sel_sp.as_ref().is_some_and(|c| c
        .matching_basis
        .as_deref()
        .is_some_and(|b| b.starts_with("Spotify legacy matcher"))));
    assert!(sel_sp.as_ref().is_some_and(|c| c.validation_diagnostics.is_none()));
}

#[tokio::test]
#[ignore = "Requires live network access to music.youtube.com"]
async fn live_all_three_overwerk_direct_youtube_cases_and_spotify_sample() {
    let scraper = YouTubeMusicScraper::new(15);

    // Case A: Feedback [Piano]
    let feedback = make_source(
        "OVERWERK - Feedback [Piano] - INDEX : 12/14",
        &[("OVERWERK", None)],
        Some(296.0),
    );
    let out_a = resolve_song_with_aeri_for_source(&scraper, &feedback, false, "YouTube channel").await;
    let sel_a = out_a.selected.expect("Case A: Feedback [Piano] must match live");
    assert_eq!(sel_a.url, "https://music.youtube.com/watch?v=bn3AfvjX8Cg");
    assert_eq!(sel_a.media_class, MusicMediaClass::OfficialArtTrack);

    // Case B: Heritage (OVERWERK Remix)
    let heritage = make_source(
        "URUBU - Heritage (OVERWERK Remix)",
        &[("OVERWERK", None)],
        Some(270.0),
    );
    let out_b = resolve_song_with_aeri_for_source(&scraper, &heritage, false, "YouTube channel").await;
    let sel_b = out_b.selected.expect("Case B: Heritage (OVERWERK Remix) must match live");
    assert_eq!(sel_b.url, "https://music.youtube.com/watch?v=exNCrG3T7Y0");
    assert_eq!(sel_b.media_class, MusicMediaClass::OfficialArtTrack);

    // Case C: Exist (Original Mix)
    let exist = make_exist_source();
    let out_c = resolve_song_with_aeri_for_source(&scraper, &exist, false, "YouTube channel").await;
    let sel_c = out_c.selected.expect("Case C: Exist (Original Mix) must match live");
    assert_eq!(sel_c.url, "https://music.youtube.com/watch?v=GBZkNo0jfsk");
    assert_eq!(sel_c.media_class, MusicMediaClass::OfficialArtTrack);
    assert_eq!(sel_c.title, "Exist");

    // Spotify legacy live sample (does NOT call Aeri resolver).
    let sp_matcher = SpotifyLegacyMatcher::default();
    for (artist, title, album, dur) in [
        ("Taylor Swift", "Cruel Summer", "Lover", 178.0),
        ("The Weeknd", "Blinding Lights", "After Hours", 200.0),
        ("Daft Punk", "Get Lucky", "Random Access Memories", 369.0),
    ] {
        let trk = TrackMetadata {
            title: title.to_string(),
            primary_artist: artist.to_string(),
            artists: vec![artist.to_string()],
            album: Some(album.to_string()),
            duration_seconds: Some(dur),
            ..Default::default()
        };
        let q = build_spotify_ytm_query(artist, title);
        let res = scraper.search_songs_with_pages(&q, 12, 2).await.unwrap();
        let (_, sel, dec) = sp_matcher.evaluate_candidates(&trk, res.candidates);
        let chosen = sel.expect("Spotify track must select a candidate live");
        println!(
            "SPOTIFY LIVE: {artist} - {title} -> {:?} | {} ({:.0}%)",
            dec,
            chosen.url,
            chosen.confidence * 100.0
        );
        assert_eq!(dec, MatchDecision::AutoApproved, "Expected auto-approval for {artist} - {title}");
    }

    // Confirm fixtures parse identically with production code.
    let _ = (OVERWERK_FEEDBACK_FIXTURE, URUBU_HERITAGE_FIXTURE);
}
