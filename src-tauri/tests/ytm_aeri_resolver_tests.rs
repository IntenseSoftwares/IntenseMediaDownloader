//! End-to-end and unit regression tests for IMD's independent Aeri-style YouTube Music
//! song-discovery resolver (`ytm_aeri_resolver.rs`), real sanitized API fixtures,
//! first-five selection semantics, `same_song` predicates, and Android VR album queue swapping.

use intense_media_downloader_lib::artwork::{
    classify_audio_artwork_url, is_audio_artwork_source_eligible, ArtworkSourceKind,
};
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::models::{
    ArtistCredit, CollectionMetadata, DownloadMode, MatchCandidate, MatchDecision,
    MetadataFreshness, MusicMediaClass, ResourceType, SessionManifest, StageStatus, TrackJob,
    TrackMetadata,
};
use intense_media_downloader_lib::ytm_aeri_resolver::{
    apply_album_song_swaps, apply_resolved_song_to_job, clean_video_title_markers,
    duration_compatible, evaluate_same_song, merge_artist_credits, parse_album_queue_songs,
    prepare_aeri_source, qualifiers_agree, resolve_song_with_aeri, same_artist,
    select_from_songs_results, source_artist_credits, strip_matching_artist_prefix,
    titles_match_ignoring_guests,
};
use intense_media_downloader_lib::ytm_scraper::{
    parse_ytm_next_track_info, parse_ytm_songs_page, YouTubeMusicScraper, YTM_SONGS_FILTER_PARAMS,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

const OVERWERK_SEARCH_FIXTURE: &str = include_str!("fixtures/overwerk_songs_search.json");
const OVERWERK_NEXT_FIXTURE: &str = include_str!("fixtures/overwerk_next_atv.json");
const URUBU_SEARCH_FIXTURE: &str = include_str!("fixtures/urubu_heritage_songs_search.json");
const URUBU_NEXT_FIXTURE: &str = include_str!("fixtures/urubu_heritage_next_omv.json");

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

fn vr_album_payload(title: &str, rows: &[(&str, &str, &str)]) -> Value {
    let contents: Vec<Value> = rows
        .iter()
        .map(|(id, name, len)| {
            json!({
                "playlistPanelVideoRenderer": {
                    "videoId": id,
                    "title": { "runs": [{ "text": name }] },
                    "lengthText": { "runs": [{ "text": len }] }
                }
            })
        })
        .collect();
    json!({
        "contents": {
            "singleColumnWatchNextResults": {
                "playlist": {
                    "playlist": {
                        "title": title,
                        "contents": contents
                    }
                }
            }
        }
    })
}

#[tokio::test]
async fn overwerk_feedback_piano_full_pipeline_with_real_fixture() {
    let captured_requests = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let cap_srv = captured_requests.clone();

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
            cap_srv.lock().await.push((first.clone(), body_part));

            let (status, headers, body) = if first.starts_with("GET / ") {
                let html = format!(
                    "{}\"INNERTUBE_CONTEXT_GL\":\"IN\",\"INNERTUBE_CLIENT_VERSION\":\"1.20261213.16.00\",\"VISITOR_DATA\":\"VIS_FIXTURE\"",
                    "a".repeat(120)
                );
                ("200 OK", "Content-Type: text/html\r\n", html)
            } else if first.starts_with("POST /youtubei/v1/search") {
                (
                    "200 OK",
                    "Content-Type: application/json\r\n",
                    OVERWERK_SEARCH_FIXTURE.to_string(),
                )
            } else {
                ("404 Not Found", "Content-Type: text/plain\r\n", "not found".to_string())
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

    // Real source entry as returned by YouTube playlist/video parsing before Aeri resolution.
    let mut source_ids = HashMap::new();
    source_ids.insert("youtube".to_string(), "T2i0orGcJwo".to_string());
    let source = TrackMetadata {
        title: "OVERWERK - OVERWERK - Feedback [Piano] - INDEX : 12/14".to_string(),
        primary_artist: "OVERWERK".to_string(),
        artists: vec!["OVERWERK".to_string()],
        artist_credits: vec![ArtistCredit {
            name: "OVERWERK".to_string(),
            id: None,
        }],
        album: Some("Feedback (piano)".to_string()),
        duration_seconds: Some(296.0), // 4:56
        collection_position: Some(12),
        total_tracks: Some(14),
        source_ids,
        source_url: Some("https://www.youtube.com/watch?v=T2i0orGcJwo".to_string()),
        media_mode: DownloadMode::Audio,
        channel_name: Some("OVERWERK".to_string()),
        video_type: Some("MUSIC_VIDEO_TYPE_OMV".to_string()),
        ..Default::default()
    };

    // 1. Verify query preparation matches Aeri: title followed by first credited artist.
    let prepared = prepare_aeri_source(&source).expect("prepared query");
    assert_eq!(prepared.cleaned_title, "Feedback [Piano]");
    assert_eq!(prepared.base_title, "feedback");
    assert_eq!(prepared.query, "Feedback [Piano] OVERWERK");

    // 2. Run actual HTTP -> JSON parse -> first-five same_song resolver flow.
    let outcome = resolve_song_with_aeri(&scraper, &source, false).await;
    assert_eq!(outcome.search_language, "en");
    assert_eq!(outcome.total_parsed, 6);
    assert_eq!(outcome.selected_rank, Some(0));

    // Confirm outgoing InnerTube request carried Songs filter, English hl, preserved gl, and query.
    let reqs = captured_requests.lock().await.clone();
    let (_, search_body) = reqs
        .iter()
        .find(|(head, _)| head.starts_with("POST /youtubei/v1/search"))
        .expect("search POST recorded");
    let parsed_body: Value = serde_json::from_str(search_body).unwrap();
    assert_eq!(parsed_body["query"], "Feedback [Piano] OVERWERK");
    assert_eq!(parsed_body["params"], YTM_SONGS_FILTER_PARAMS);
    assert_eq!(parsed_body["context"]["client"]["hl"], "en");
    assert_eq!(parsed_body["context"]["client"]["gl"], "IN");
    assert_eq!(parsed_body["context"]["client"]["clientName"], "WEB_REMIX");
    assert_eq!(
        parsed_body["context"]["client"]["clientVersion"],
        "1.20261213.16.00"
    );

    // 3. Apply selection to a real TrackJob & persist through SQLite queue transition.
    let mut job = TrackJob::new("ses_overwerk".to_string(), source.clone());
    job.stages.metadata = StageStatus::Done;
    let ready = apply_resolved_song_to_job(
        &mut job,
        &outcome,
        Some("T2i0orGcJwo"),
        "MUSIC_VIDEO_TYPE_OMV",
        None,
        "https://www.youtube.com/watch?v=T2i0orGcJwo",
        false,
    );
    assert!(ready, "OVERWERK Feedback [Piano] must become Ready, not Awaiting Review");
    assert_eq!(job.overall_status(), "ready");
    assert_eq!(job.match_decision, MatchDecision::AutoApproved);
    assert_eq!(job.stages.matching, StageStatus::Done);
    assert_eq!(job.stages.downloading, StageStatus::Ready);
    assert!(!job.is_fallback_source);
    assert_eq!(job.media_class, Some(MusicMediaClass::OfficialArtTrack));
    assert_eq!(job.track.title, "Feedback (piano)");
    assert_eq!(job.track.primary_artist, "OVERWERK");
    assert_eq!(
        job.track.artist_credits[0].id.as_deref(),
        Some("UCepkpteUZ89TtInb_U5nhUQ")
    );
    assert_eq!(job.track.album.as_deref(), Some("Feedback (piano)"));
    assert_eq!(job.track.duration_seconds, Some(295.0)); // 4:55
    assert_eq!(
        job.track.source_ids.get("youtube").map(String::as_str),
        Some("bn3AfvjX8Cg")
    );
    assert_eq!(
        job.track.video_type.as_deref(),
        Some("MUSIC_VIDEO_TYPE_ATV")
    );
    assert_eq!(
        job.track
            .original_metadata
            .get("source_title")
            .and_then(|v| v.as_str()),
        Some("OVERWERK - OVERWERK - Feedback [Piano] - INDEX : 12/14")
    );

    let sel = job.selected_candidate.as_ref().expect("selected song");
    assert_eq!(sel.url, "https://music.youtube.com/watch?v=bn3AfvjX8Cg");
    assert!(!sel.is_fallback_source);
    assert_eq!(sel.media_class, MusicMediaClass::OfficialArtTrack);
    assert_eq!(sel.album_id.as_deref(), Some("MPREb_HvTQbdp8eXq"));
    let art_url = sel.thumbnail_url.as_deref().expect("square artwork URL");
    let art_kind = classify_audio_artwork_url(art_url, true);
    assert_eq!(art_kind, ArtworkSourceKind::OfficialArtTrackArt);
    assert!(is_audio_artwork_source_eligible(art_url, art_kind));

    // Persist in SQLite and verify queue reports job as ready (never needs_review).
    let db = Database::open(Some(dir.path().join("test.db"))).unwrap();
    let manifest = SessionManifest {
        session_id: "ses_overwerk".to_string(),
        collection: CollectionMetadata {
            name: "Feedback (piano)".to_string(),
            resource_type: ResourceType::Playlist,
            source_provider: "youtube_music".to_string(),
            tracks: vec![source],
            freshness: MetadataFreshness::Current,
            is_complete: true,
            media_mode: DownloadMode::Audio,
            ..Default::default()
        },
        jobs: vec![job.clone()],
        created_at: "2026-12-30T12:00:00+00:00".to_string(),
        updated_at: "2026-12-30T12:00:00+00:00".to_string(),
        status: "running".to_string(),
        output_dir: dir.path().to_string_lossy().to_string(),
        audio_format: "mp3".to_string(),
        bitrate_kbps: 320,
        quality_mode: "fixed_bitrate".to_string(),
        media_mode: DownloadMode::Audio,
    };
    db.save_session_with_queue(&manifest).unwrap();
    db.sync_job_transition(&job, None).unwrap();
    let reloaded = db.get_job(&job.job_id).unwrap();
    assert_eq!(reloaded.overall_status(), "ready");
    assert_eq!(
        reloaded.selected_candidate.unwrap().url,
        "https://music.youtube.com/watch?v=bn3AfvjX8Cg"
    );

    // Also confirm `next` fixture parses linked artist ID, album ID, ATV MVT, and 544px square art.
    let next_val: Value = serde_json::from_str(OVERWERK_NEXT_FIXTURE).unwrap();
    let next_info = parse_ytm_next_track_info(&next_val, "bn3AfvjX8Cg").unwrap();
    assert!(next_info.is_atv());
    assert_eq!(next_info.title, "Feedback (piano)");
    assert_eq!(next_info.album.as_deref(), Some("Feedback (piano)"));
    assert_eq!(next_info.duration_seconds, Some(295.0));
    assert_eq!(
        next_info.artist_credits[0].id.as_deref(),
        Some("UCepkpteUZ89TtInb_U5nhUQ")
    );

    server.abort();
}

#[test]
fn first_five_ordering_wins_without_weighted_score_override() {
    let source = make_source("Night Drive", &[("Synth Hero", None)], Some(240.0));
    let prepared = prepare_aeri_source(&source).unwrap();

    // Rank 0 is a valid Songs-filter song without explicit MVT and without album metadata
    // (lower supplemental weighted score). Rank 1 is an ATV candidate with matching album.
    let mut rank0 = make_song("rank0Song12", "Night Drive", &[("Synth Hero", None)], Some(220.0));
    rank0.music_video_type = None;
    rank0.media_class = MusicMediaClass::YtmCatalogueSong;
    rank0.album = None;

    let mut rank1 = make_song(
        "rank1Song12",
        "Night Drive (2022 Remaster)",
        &[("Synth Hero", Some("UC123"))],
        Some(240.0),
    );
    rank1.album = Some("Album".to_string());

    let outcome = select_from_songs_results(&source, &prepared, vec![rank0, rank1], false);
    assert_eq!(outcome.selected_rank, Some(0));
    assert!(outcome.selected.unwrap().url.contains("rank0Song12"));

    // Valid match at rank 5 (6th item, 0-indexed) must NOT be auto-selected.
    let filler = || make_song("wrongSong12", "Completely Different", &[("Other", None)], Some(240.0));
    let hits = vec![
        filler(),
        filler(),
        filler(),
        filler(),
        filler(),
        make_song("rank5Song12", "Night Drive", &[("Synth Hero", None)], Some(240.0)),
    ];
    let out_past_five = select_from_songs_results(&source, &prepared, hits, false);
    assert!(out_past_five.selected.is_none());
    assert!(out_past_five.failure_reason.is_some());
}

#[test]
fn positive_matching_cases_follow_aeri_semantics() {
    // 1. Curly vs straight apostrophes & Topic channel cleanup.
    let src_apos = make_source("Don't Stop", &[("Marvel83' - Topic", None)], Some(234.0));
    let prep_apos = prepare_aeri_source(&src_apos).unwrap();
    let cand_apos = make_song("aposCand001", "Don’t Stop", &[("Marvel83’", None)], Some(234.0));
    assert!(evaluate_same_song(&prep_apos, &cand_apos, false).passed);

    // 2. Multiple credited artists & unlinked compound credit separator.
    let src_multi = make_source(
        "Kisi Nazar Ko Tera Intezar",
        &[("Asha Bhosle", None)],
        Some(452.0),
    );
    let prep_multi = prepare_aeri_source(&src_multi).unwrap();
    let cand_multi = make_song(
        "multiArt001",
        "Kisi Nazar Ko Tera Intezar",
        &[("Asha Bhosle | Bhupinder", None)],
        Some(405.0),
    );
    assert!(evaluate_same_song(&prep_multi, &cand_multi, false).passed);

    // 3. Artist page ID match overrides spelling punctuation difference.
    assert!(same_artist(
        &ArtistCredit {
            name: "Ray Parker Jr.".to_string(),
            id: Some("UCray".to_string()),
        },
        &ArtistCredit {
            name: "Ray Parker, Jr.".to_string(),
            id: Some("UCray".to_string()),
        }
    ));

    // 4. Featuring credits & harmless origin/remaster/year qualifiers.
    assert!(qualifiers_agree("Song (feat. Artist)", "Song"));
    assert!(qualifiers_agree("Song (2022 Remaster)", "Song"));
    assert!(qualifiers_agree("Wake Me Up (avec Justice)", "Wake Me Up"));
    assert!(qualifiers_agree("Tití Me Preguntó (con Bad Bunny)", "Tití Me Preguntó"));
    assert!(qualifiers_agree("Feedback [Piano]", "Feedback (piano)"));

    // 5. Video intro/outro & shortened video cut asymmetric duration check.
    assert!(duration_compatible(Some(296.0), Some(295.0)));
    assert!(duration_compatible(Some(237.0), Some(471.0))); // shortened video cut (<= 2x)
    assert!(duration_compatible(Some(246.0), Some(240.0)));
    assert!(duration_compatible(Some(452.0), Some(404.0))); // video outro/intro slack

    // 6. Video title markers removed while preserving recording qualifiers.
    assert_eq!(
        clean_video_title_markers("Ghostbusters (Official HD Video) [4K]"),
        "Ghostbusters"
    );
    assert_eq!(
        clean_video_title_markers("Bad Guy | Official Lyric Video"),
        "Bad Guy"
    );
    assert_eq!(
        clean_video_title_markers("Bad Guy (Remix Official Video)"),
        "Bad Guy (Remix Official Video)"
    );
    assert_eq!(
        clean_video_title_markers("Ça Plane Pour Moi (Clip Officiel)"),
        "Ça Plane Pour Moi"
    );

    // 7. Music video paired with valid missing-MVT Songs-filter catalogue song.
    let mv_src = make_source(
        "Michael Sembello - Maniac (From \"Flashdance\") (Official Audio)",
        &[("Michael Sembello", None)],
        Some(245.0),
    );
    let mv_prep = prepare_aeri_source(&mv_src).unwrap();
    assert_eq!(mv_prep.cleaned_title, "Maniac (From \"Flashdance\")");
    let mut cat_song = make_song("maniacCat01", "Maniac", &[("Michael Sembello", None)], Some(245.0));
    cat_song.music_video_type = None;
    cat_song.media_class = MusicMediaClass::YtmCatalogueSong;
    assert!(evaluate_same_song(&mv_prep, &cat_song, false).passed);
}

#[test]
fn negative_matching_cases_reject_accurately() {
    let base = make_source("Take On Me (Official Video)", &[("a-ha", None)], Some(244.0));
    let prep = prepare_aeri_source(&base).unwrap();

    let mut no_dur = make_song("noDurSong01", "Take On Me", &[("a-ha", None)], None);
    no_dur.duration_seconds = None;

    let mut omv = make_song("omvVidId001", "Take On Me", &[("a-ha", None)], Some(244.0));
    omv.music_video_type = Some("MUSIC_VIDEO_TYPE_OMV".to_string());
    omv.media_class = MusicMediaClass::OfficialMusicVideo;

    let mut ugc = make_song("ugcVidId001", "Take On Me", &[("a-ha", None)], Some(244.0));
    ugc.music_video_type = Some("MUSIC_VIDEO_TYPE_UGC".to_string());
    ugc.media_class = MusicMediaClass::UserGeneratedVideo;

    let mut no_artist = make_song("noArtSong01", "Take On Me", &[], Some(244.0));
    no_artist.artists.clear();
    no_artist.artist = None;

    let mut unfiltered = make_song("unkSongId01", "Take On Me", &[("a-ha", None)], Some(244.0));
    unfiltered.music_video_type = None;
    unfiltered.media_class = MusicMediaClass::Unknown;
    unfiltered.source_provenance = "ytm_unfiltered_search".to_string();

    for (cand, expected_substr) in [
        (
            make_song("diffArtId01", "Take On Me", &[("Weezer", None)], Some(244.0)),
            "artist credit mismatch",
        ),
        (
            make_song("unrelId0001", "Take", &[("a-ha", None)], Some(244.0)),
            "title mismatch",
        ),
        (
            make_song("remixId0001", "Take On Me (Remix)", &[("a-ha", None)], Some(244.0)),
            "recording variant mismatch",
        ),
        (
            make_song("liveId00001", "Take On Me (Live)", &[("a-ha", None)], Some(240.0)),
            "recording variant mismatch",
        ),
        (
            make_song(
                "acouId00001",
                "Take On Me (Acoustic Version)",
                &[("a-ha", None)],
                Some(244.0),
            ),
            "recording variant mismatch",
        ),
        (
            make_song("compId00001", "Take On Me", &[("a-ha", None)], Some(500.0)),
            "duration is incompatible",
        ),
        (
            make_song("shortId0001", "Take On Me", &[("a-ha", None)], Some(190.0)),
            "duration is incompatible",
        ),
        (no_dur, "duration is incompatible"),
        (omv, "explicitly a video"),
        (ugc, "explicitly a video"),
        (no_artist, "invalid or incomplete candidate"),
        (unfiltered, "invalid or incomplete candidate"),
    ] {
        let ev = evaluate_same_song(&prep, &cand, false);
        assert!(!ev.passed, "Expected rejection for {}", cand.title);
        assert!(
            ev.summary_label.to_lowercase().contains(expected_substr),
            "Expected '{expected_substr}' in '{}'",
            ev.summary_label
        );
    }

    // Qualifier mismatches: Clean vs Explicit, Acoustic/Piano vs none, 7" Mix vs none.
    assert!(!qualifiers_agree("Song (Clean)", "Song (Explicit)"));
    assert!(!qualifiers_agree("Song (Acoustic)", "Song"));
    assert!(!qualifiers_agree("Song (7\" Mix)", "Song"));
    assert!(!qualifiers_agree("Feedback [Piano]", "Feedback"));
    assert!(!qualifiers_agree("Song (Part 1)", "Song (Part 2)"));

    // Pipe-delimited variant must still reject against studio original.
    let pipe_src = make_source("Take On Me | Radio Edit", &[("a-ha", None)], Some(225.0));
    let pipe_prep = prepare_aeri_source(&pipe_src).unwrap();
    let studio_cand = make_song("studioId001", "Take On Me", &[("a-ha", None)], Some(226.0));
    assert!(!evaluate_same_song(&pipe_prep, &studio_cand, false).passed);

    // Missing source artist cannot prepare a query.
    let no_src_artist = make_source("Take On Me", &[], Some(244.0));
    assert!(prepare_aeri_source(&no_src_artist).is_none());

    // Aeri's actual same_song() does NOT impose a primary_guest_only restriction:
    // artist ordering is irrelevant as long as every source artist is credited on the candidate.
    let feat_src = make_source("Feedback", &[("OVERWERK", None)], Some(240.0));
    let feat_prep = prepare_aeri_source(&feat_src).unwrap();
    let feat_cand = make_song(
        "featColl001",
        "Feedback (feat. OVERWERK)",
        &[("Other Lead", None), ("OVERWERK", None)],
        Some(240.0),
    );
    assert!(evaluate_same_song(&feat_prep, &feat_cand, false).passed);

    // Explicit track excluded when clean_only = true.
    let exp_src = make_source("WAP", &[("Cardi B", None)], Some(187.0));
    let exp_prep = prepare_aeri_source(&exp_src).unwrap();
    let mut exp_cand = make_song("wapExpId001", "WAP", &[("Cardi B", None)], Some(187.0));
    exp_cand.is_explicit = true;
    assert!(evaluate_same_song(&exp_prep, &exp_cand, false).passed);
    assert!(!evaluate_same_song(&exp_prep, &exp_cand, true).passed);
}

#[test]
fn parses_artist_ids_skips_non_artists_and_handles_podcast_rows() {
    let payload: Value = serde_json::from_str(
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
                                                    "playlistItemData": {"videoId": "songReal001"},
                                                    "badges": [{"musicInlineBadgeRenderer": {"icon": {"iconType": "MUSIC_EXPLICIT_BADGE"}}}],
                                                    "flexColumns": [
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Dual"}]}}},
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                                                            {"text": "Song"},
                                                            {"text": " • "},
                                                            {"text": "Alpha", "navigationEndpoint": {"browseEndpoint": {"browseId": "UC_alpha", "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}},
                                                            {"text": " and "},
                                                            {"text": "Beta", "navigationEndpoint": {"browseEndpoint": {"browseId": "UC_beta", "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}},
                                                            {"text": " • "},
                                                            {"text": "Cool Album", "navigationEndpoint": {"browseEndpoint": {"browseId": "MPREb_cool", "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ALBUM"}}}}},
                                                            {"text": " • "},
                                                            {"text": "3:21"}
                                                        ]}}}
                                                    ]
                                                }
                                            },
                                            {
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": {"videoId": "podEpId0001"},
                                                    "flexColumns": [
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Episode 1"}]}}},
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                                                            {"text": "My Show", "navigationEndpoint": {"browseEndpoint": {"browseId": "MPSP_show", "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE"}}}}}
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

    let (rows, _) = parse_ytm_songs_page(&payload, "ytm_songs_filter", 0, 20);
    assert_eq!(rows.len(), 1, "Podcast episodes must be skipped in Songs search");
    let r = &rows[0];
    assert!(r.is_explicit);
    assert_eq!(r.album.as_deref(), Some("Cool Album"));
    assert_eq!(r.album_id.as_deref(), Some("MPREb_cool"));
    assert_eq!(r.duration_seconds, Some(201.0));
    assert_eq!(
        r.artist_credits,
        vec![
            ArtistCredit {
                name: "Alpha".to_string(),
                id: Some("UC_alpha".to_string()),
            },
            ArtistCredit {
                name: "Beta".to_string(),
                id: Some("UC_beta".to_string()),
            },
        ]
    );
}

#[test]
fn android_vr_album_queue_swaps_only_matching_aligned_video_rows() {
    assert!(titles_match_ignoring_guests(
        "Levitating (feat. DaBaby)",
        "Levitating"
    ));
    assert!(!titles_match_ignoring_guests("Track A", "Track B"));

    let make_track = |vid: &str, title: &str, mvt: &str, dur: f64| {
        let mut source_ids = HashMap::new();
        source_ids.insert("youtube".to_string(), vid.to_string());
        TrackMetadata {
            title: title.to_string(),
            source_ids,
            source_url: Some(format!("https://music.youtube.com/watch?v={vid}")),
            video_type: Some(mvt.to_string()),
            duration_seconds: Some(dur),
            ..Default::default()
        }
    };

    // Positive: exact count alignment, valid ATV row untouched, matching OMV row swapped.
    let mut tracks = vec![
        make_track("atvSong0001", "Already Song", "MUSIC_VIDEO_TYPE_ATV", 200.0),
        make_track("omvVid00002", "Levitating (feat. DaBaby)", "MUSIC_VIDEO_TYPE_OMV", 210.0),
    ];
    let vr = vr_album_payload(
        "Album - Future Nostalgia",
        &[
            ("otherId0001", "Already Song", "3:20"),
            ("songReal002", "Levitating", "3:23"),
        ],
    );
    let parsed = parse_album_queue_songs(&vr).expect("valid album queue");
    let swapped = apply_album_song_swaps(&mut tracks, &[1], &parsed);
    assert_eq!(swapped, 1);
    assert_eq!(tracks[0].source_ids["youtube"], "atvSong0001"); // valid song untouched
    assert_eq!(tracks[1].source_ids["youtube"], "songReal002");
    assert_eq!(tracks[1].duration_seconds, Some(203.0));
    assert!(tracks[1].video_type.is_none()); // honest until `next` confirms ATV
    assert_eq!(
        tracks[1]
            .original_metadata
            .get("original_video_id")
            .and_then(|v| v.as_str()),
        Some("omvVid00002")
    );

    // Negative 1: mismatched track counts -> zero changes.
    let mut mismatch_tracks = vec![make_track("omvVid00002", "Levitating", "MUSIC_VIDEO_TYPE_OMV", 210.0)];
    assert_eq!(apply_album_song_swaps(&mut mismatch_tracks, &[0], &parsed), 0);
    assert_eq!(mismatch_tracks[0].source_ids["youtube"], "omvVid00002");

    // Negative 2: different title at same album position -> zero changes.
    let mut diff_title_tracks = vec![
        make_track("atvSong0001", "Already Song", "MUSIC_VIDEO_TYPE_ATV", 200.0),
        make_track("omvVid00002", "Different Track", "MUSIC_VIDEO_TYPE_OMV", 210.0),
    ];
    assert_eq!(apply_album_song_swaps(&mut diff_title_tracks, &[1], &parsed), 0);
    assert_eq!(diff_title_tracks[1].source_ids["youtube"], "omvVid00002");

    // Negative 3: non-"Album" queue title (e.g. artist Top Songs) rejected by parser.
    let top_songs = vr_album_payload("Top Songs", &[("songReal001", "Track", "3:00")]);
    assert!(parse_album_queue_songs(&top_songs).is_none());
}

#[tokio::test]
async fn overwerk_urubu_heritage_remix_artist_prefix() {
    // Verify real sanitized OMV `next` fixture parses linked user channel credit cleanly.
    let next_val: Value = serde_json::from_str(URUBU_NEXT_FIXTURE).unwrap();
    let next_info = parse_ytm_next_track_info(&next_val, "ajizugb6Yco").unwrap();
    assert_eq!(next_info.music_video_type, "MUSIC_VIDEO_TYPE_OMV");
    assert_eq!(next_info.title, "URUBU - Heritage (OVERWERK Remix)");
    assert_eq!(next_info.duration_seconds, Some(270.0));
    assert_eq!(next_info.artist_credits[0].name, "OVERWERK");
    assert_eq!(
        next_info.artist_credits[0].id.as_deref(),
        Some("UCJPp8C9j1vIUWA4dSksfZ0g")
    );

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
            let (status, headers, body) = if first.starts_with("GET / ") {
                let html = format!(
                    "{}\"INNERTUBE_CONTEXT_GL\":\"IN\",\"INNERTUBE_CLIENT_VERSION\":\"1.20261213.16.00\",\"VISITOR_DATA\":\"VIS_FIXTURE\"",
                    "a".repeat(120)
                );
                ("200 OK", "Content-Type: text/html\r\n", html)
            } else if first.starts_with("POST /youtubei/v1/search") {
                (
                    "200 OK",
                    "Content-Type: application/json\r\n",
                    URUBU_SEARCH_FIXTURE.to_string(),
                )
            } else {
                ("404 Not Found", "Content-Type: text/plain\r\n", "not found".to_string())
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

    let mut source_ids = HashMap::new();
    source_ids.insert("youtube".to_string(), "ajizugb6Yco".to_string());
    let source = TrackMetadata {
        title: "URUBU - Heritage (OVERWERK Remix)".to_string(),
        primary_artist: "OVERWERK".to_string(),
        artists: vec!["OVERWERK".to_string()],
        artist_credits: vec![ArtistCredit {
            name: "OVERWERK".to_string(),
            id: Some("UCJPp8C9j1vIUWA4dSksfZ0g".to_string()),
        }],
        album: Some("Heritage (OVERWERK Remix)".to_string()),
        duration_seconds: Some(270.0), // 4:30
        collection_position: Some(1),
        total_tracks: Some(2),
        source_ids,
        source_url: Some("https://music.youtube.com/watch?v=ajizugb6Yco".to_string()),
        media_mode: DownloadMode::Audio,
        channel_name: Some("OVERWERK".to_string()),
        video_type: Some("MUSIC_VIDEO_TYPE_OMV".to_string()),
        ..Default::default()
    };

    let prepared = prepare_aeri_source(&source).expect("prepare_aeri_source succeeds");
    assert_eq!(prepared.cleaned_title, "URUBU - Heritage (OVERWERK Remix)");
    assert_eq!(prepared.query, "URUBU - Heritage (OVERWERK Remix) OVERWERK");

    let outcome = resolve_song_with_aeri(&scraper, &source, false).await;
    assert_eq!(outcome.selected_rank, Some(0));
    let selected = outcome.selected.as_ref().expect("real ATV candidate selected");
    assert_eq!(selected.url, "https://music.youtube.com/watch?v=exNCrG3T7Y0");
    assert_eq!(selected.title, "Heritage (OVERWERK Remix)");
    assert_eq!(selected.media_class, MusicMediaClass::OfficialArtTrack);
    assert_eq!(selected.source_provenance, "ytm_songs_filter");
    assert_eq!(selected.duration_seconds, Some(269.0));
    assert_eq!(selected.artists, vec!["OVERWERK", "URUBU"]);
    assert_eq!(selected.catalogue_validation_passed, Some(true));

    let diag = selected.validation_diagnostics.as_ref().expect("diagnostics");
    assert_eq!(diag.original_source_title, "URUBU - Heritage (OVERWERK Remix)");
    assert_eq!(diag.known_source_artists, vec!["OVERWERK"]);
    assert_eq!(diag.candidate_artist, "OVERWERK, URUBU");
    assert_eq!(diag.inferred_title_prefix.as_deref(), Some("URUBU"));
    assert!(
        diag.inferred_prefix_evidence
            .as_deref()
            .is_some_and(|e| e.contains("UC1tiu6hfIX2TxEutrktU57w")),
        "expected linked URUBU artist ID evidence, got {:?}",
        diag.inferred_prefix_evidence
    );
    assert_eq!(diag.normalized_source_title, "Heritage (OVERWERK Remix)");
    assert_eq!(diag.candidate_title, "Heritage (OVERWERK Remix)");
    assert_eq!(diag.normalized_target_base_title, "heritage");
    assert_eq!(diag.normalized_candidate_base_title, "heritage");
    assert!(diag.title_validation_passed);
    assert!(diag.artist_validation_passed);
    assert!(diag.variant_validation_passed);
    assert!(diag.qualifier_validation_passed);
    assert!(diag.duration_validation_passed);
    assert_eq!(diag.duration_validation_detail, "PASSED (270s vs 269s)");
    assert_eq!(diag.final_decision, "AUTO-APPROVED");

    // Verify structured log output includes all required diagnostic details.
    let rank1_log = outcome
        .logs
        .iter()
        .find(|l| l.summary.starts_with("[#1/"))
        .expect("rank 1 log entry");
    for expected in [
        "Original source title: URUBU - Heritage (OVERWERK Remix)",
        "Known source artists: OVERWERK",
        "Candidate artists: OVERWERK, URUBU",
        "Candidate-confirmed title prefix: URUBU",
        "Normalized source title: Heritage (OVERWERK Remix)",
        "Base title: heritage",
        "Title validation: PASSED",
        "Artist validation: PASSED",
        "Recording variant validation: PASSED",
        "Qualifier validation: PASSED",
        "Duration validation: PASSED (270s vs 269s)",
        "Source classification: Official Art Track",
        "Songs provenance: ytm_songs_filter",
        "Final decision: AUTO-APPROVED",
    ] {
        assert!(
            rank1_log.detail.contains(expected),
            "Missing '{expected}' in log detail: {}",
            rank1_log.detail
        );
    }

    // Apply to TrackJob and verify AutoApproved + Ready + original metadata retained + official art.
    let mut job = TrackJob::new("ses_urubu".to_string(), source);
    job.stages.metadata = StageStatus::Done;
    let ready = apply_resolved_song_to_job(
        &mut job,
        &outcome,
        Some("ajizugb6Yco"),
        "MUSIC_VIDEO_TYPE_OMV",
        None,
        "https://music.youtube.com/watch?v=ajizugb6Yco",
        false,
    );
    assert!(ready);
    assert_eq!(job.overall_status(), "ready");
    assert_eq!(job.match_decision, MatchDecision::AutoApproved);
    assert_eq!(
        job.track.source_ids.get("youtube").map(String::as_str),
        Some("exNCrG3T7Y0")
    );
    assert_eq!(job.track.title, "Heritage (OVERWERK Remix)");
    assert_eq!(job.track.artists, vec!["OVERWERK", "URUBU"]);
    assert_eq!(
        job.track.artist_credits[0].id.as_deref(),
        Some("UCepkpteUZ89TtInb_U5nhUQ")
    );
    assert_eq!(
        job.track.artist_credits[1].id.as_deref(),
        Some("UC1tiu6hfIX2TxEutrktU57w")
    );
    assert_eq!(
        job.track
            .original_metadata
            .get("source_title")
            .and_then(|v| v.as_str()),
        Some("URUBU - Heritage (OVERWERK Remix)")
    );
    assert_eq!(
        job.track
            .original_metadata
            .get("original_video_id")
            .and_then(|v| v.as_str()),
        Some("ajizugb6Yco")
    );
    assert_eq!(
        job.track.channel_name.as_deref(),
        Some("OVERWERK")
    );
    let art_url = job
        .selected_candidate
        .as_ref()
        .and_then(|c| c.thumbnail_url.as_deref())
        .expect("official square artwork URL");
    assert_eq!(
        classify_audio_artwork_url(art_url, true),
        ArtworkSourceKind::OfficialArtTrackArt
    );

    server.abort();
}

#[test]
fn candidate_confirmed_prefix_negative_guards() {
    let source = make_source(
        "URUBU - Heritage (OVERWERK Remix)",
        &[("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ"))],
        Some(270.0),
    );
    let prep = prepare_aeri_source(&source).unwrap();

    // 1. Prefix not present among candidate artist credits.
    let missing_prefix_artist = make_song(
        "exNCrG3T7Y0",
        "Heritage (OVERWERK Remix)",
        &[("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ"))],
        Some(269.0),
    );
    assert!(!evaluate_same_song(&prep, &missing_prefix_artist, false).passed);

    // 2. Wrong channel artist.
    let wrong_channel_src = make_source(
        "URUBU - Heritage (OVERWERK Remix)",
        &[("Wrong Channel", None)],
        Some(270.0),
    );
    let wrong_channel_prep = prepare_aeri_source(&wrong_channel_src).unwrap();
    let real_cand = make_song(
        "exNCrG3T7Y0",
        "Heritage (OVERWERK Remix)",
        &[
            ("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")),
            ("URUBU", Some("UC1tiu6hfIX2TxEutrktU57w")),
        ],
        Some(269.0),
    );
    assert!(!evaluate_same_song(&wrong_channel_prep, &real_cand, false).passed);

    // 3. Candidate does not contain the known source artist.
    let missing_source_artist = make_song(
        "exNCrG3T7Y0",
        "Heritage (OVERWERK Remix)",
        &[("URUBU", Some("UC1tiu6hfIX2TxEutrktU57w"))],
        Some(269.0),
    );
    assert!(!evaluate_same_song(&prep, &missing_source_artist, false).passed);

    // 4. Candidate title does not match the remainder.
    let diff_title = make_song(
        "exNCrG3T7Y0",
        "Completely Different (OVERWERK Remix)",
        &[
            ("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")),
            ("URUBU", Some("UC1tiu6hfIX2TxEutrktU57w")),
        ],
        Some(269.0),
    );
    assert!(!evaluate_same_song(&prep, &diff_title, false).passed);

    // 5. Wrong remix or version.
    let wrong_remix = make_song(
        "exNCrG3T7Y0",
        "Heritage (Other Artist Remix)",
        &[
            ("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")),
            ("URUBU", Some("UC1tiu6hfIX2TxEutrktU57w")),
        ],
        Some(269.0),
    );
    assert!(!evaluate_same_song(&prep, &wrong_remix, false).passed);

    let orig_no_remix = make_song(
        "FXjp1zY1vTQ",
        "Heritage",
        &[
            ("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")),
            ("URUBU", Some("UC1tiu6hfIX2TxEutrktU57w")),
        ],
        Some(269.0),
    );
    assert!(!evaluate_same_song(&prep, &orig_no_remix, false).passed);

    // 6. Wrong duration.
    let wrong_dur = make_song(
        "exNCrG3T7Y0",
        "Heritage (OVERWERK Remix)",
        &[
            ("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")),
            ("URUBU", Some("UC1tiu6hfIX2TxEutrktU57w")),
        ],
        Some(161.0),
    );
    assert!(!evaluate_same_song(&prep, &wrong_dur, false).passed);

    // 7. UGC source.
    let mut ugc = real_cand.clone();
    ugc.music_video_type = Some("MUSIC_VIDEO_TYPE_UGC".to_string());
    ugc.media_class = MusicMediaClass::UserGeneratedVideo;
    assert!(!evaluate_same_song(&prep, &ugc, false).passed);

    // 8. Official music video instead of song.
    let mut omv = real_cand.clone();
    omv.music_video_type = Some("MUSIC_VIDEO_TYPE_OMV".to_string());
    omv.media_class = MusicMediaClass::OfficialMusicVideo;
    assert!(!evaluate_same_song(&prep, &omv, false).passed);

    // 9. Unknown, unverified source.
    let mut unknown = real_cand.clone();
    unknown.music_video_type = None;
    unknown.media_class = MusicMediaClass::Unknown;
    unknown.source_provenance = "ytm_unfiltered_search".to_string();
    assert!(!evaluate_same_song(&prep, &unknown, false).passed);

    // 10. Prefix that is genuinely part of the song title (not an artist credit on candidate).
    let genuine_title_src = make_source("Part One - Finale", &[("OVERWERK", None)], Some(240.0));
    let genuine_prep = prepare_aeri_source(&genuine_title_src).unwrap();
    let only_remainder = make_song("finSong0001", "Finale", &[("OVERWERK", None)], Some(240.0));
    assert!(!evaluate_same_song(&genuine_prep, &only_remainder, false).passed);

    // 11. Order-independent artists: candidate credits both URUBU and OVERWERK, so Aeri accepts it.
    let guest_cand = make_song(
        "guestSong01",
        "Heritage (feat. OVERWERK)",
        &[("URUBU", None), ("OVERWERK", None)],
        Some(270.0),
    );
    let guest_src = make_source("URUBU - Heritage", &[("OVERWERK", None)], Some(270.0));
    let guest_prep = prepare_aeri_source(&guest_src).unwrap();
    assert!(evaluate_same_song(&guest_prep, &guest_cand, false).passed);
}

#[test]
fn parses_unlinked_coartists_and_merges_source_credits() {
    // 1. Unlinked co-artist in `next` longBylineText (matches OxwtNq1YsPI: OVERWERK & Pilotpriest).
    let next_unlinked = json!({
        "contents": {
            "singleColumnMusicWatchNextResultsRenderer": {
                "tabbedRenderer": {
                    "watchNextTabbedResultsRenderer": {
                        "tabs": [{
                            "tabRenderer": {
                                "content": {
                                    "musicQueueRenderer": {
                                        "content": {
                                            "playlistPanelRenderer": {
                                                "contents": [{
                                                    "playlistPanelVideoRenderer": {
                                                        "videoId": "OxwtNq1YsPI",
                                                        "title": { "runs": [{ "text": "Parallel" }] },
                                                        "longBylineText": { "runs": [
                                                            {
                                                                "text": "OVERWERK",
                                                                "navigationEndpoint": {
                                                                    "browseEndpoint": {
                                                                        "browseId": "UCepkpteUZ89TtInb_U5nhUQ",
                                                                        "browseEndpointContextSupportedConfigs": {
                                                                            "browseEndpointContextMusicConfig": {
                                                                                "pageType": "MUSIC_PAGE_TYPE_ARTIST"
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            },
                                                            { "text": " & " },
                                                            { "text": "Pilotpriest" },
                                                            { "text": " • " },
                                                            { "text": "213K views" },
                                                            { "text": " • " },
                                                            { "text": "4.2K likes" }
                                                        ]},
                                                        "lengthText": { "runs": [{ "text": "4:00" }] },
                                                        "navigationEndpoint": {
                                                            "watchEndpoint": {
                                                                "watchEndpointMusicSupportedConfigs": {
                                                                    "watchEndpointMusicConfig": {
                                                                        "musicVideoType": "MUSIC_VIDEO_TYPE_OMV"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }]
                                            }
                                        }
                                    }
                                }
                            }
                        }]
                    }
                }
            }
        }
    });
    let info = parse_ytm_next_track_info(&next_unlinked, "OxwtNq1YsPI").unwrap();
    assert_eq!(info.music_video_type, "MUSIC_VIDEO_TYPE_OMV");
    assert_eq!(
        info.artist_credits,
        vec![
            ArtistCredit {
                name: "OVERWERK".to_string(),
                id: Some("UCepkpteUZ89TtInb_U5nhUQ".to_string()),
            },
            ArtistCredit {
                name: "Pilotpriest".to_string(),
                id: None,
            },
        ]
    );

    // 2. `source_artist_credits` merges compatible credits instead of returning early.
    let src = TrackMetadata {
        title: "OVERWERK, Pilotpriest - Parallel (Official Video)".to_string(),
        primary_artist: "OVERWERK".to_string(),
        artists: vec!["OVERWERK".to_string(), "Pilotpriest".to_string()],
        artist_credits: vec![ArtistCredit {
            name: "OVERWERK".to_string(),
            id: Some("UCepkpteUZ89TtInb_U5nhUQ".to_string()),
        }],
        channel_name: Some("OVERWERK".to_string()),
        ..Default::default()
    };
    let merged = source_artist_credits(&src);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].id.as_deref(), Some("UCepkpteUZ89TtInb_U5nhUQ"));
    assert_eq!(merged[1].name, "Pilotpriest");
    assert_eq!(
        strip_matching_artist_prefix("OVERWERK, Pilotpriest - Parallel", &merged),
        "Parallel"
    );
    // Must not strip when one artist in compound prefix is unknown.
    assert_eq!(
        strip_matching_artist_prefix("OVERWERK, Stranger - Parallel", &merged),
        "OVERWERK, Stranger - Parallel"
    );
    // Merge helper upgrades None -> Some(id) and never downgrades Some(id) -> None.
    let upgraded = merge_artist_credits(
        &[ArtistCredit {
            name: "URUBU".to_string(),
            id: None,
        }],
        &[ArtistCredit {
            name: "URUBU".to_string(),
            id: Some("UC1tiu6hfIX2TxEutrktU57w".to_string()),
        }],
    );
    assert_eq!(upgraded[0].id.as_deref(), Some("UC1tiu6hfIX2TxEutrktU57w"));
}

#[test]
fn real_overwerk_batch_patterns_compound_feat_and_track_numbers() {
    // Compound multi-artist prefixes (Parallel, US, Ascend).
    for (title, src_artists, cand_id, cand_title, cand_artists, sd, cd) in [
        (
            "OVERWERK, Pilotpriest - Parallel (Official Video)",
            vec![("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")), ("Pilotpriest", None)],
            "cGPGBLNuhbQ",
            "Parallel",
            vec![("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")), ("Pilotpriest", None)],
            240.0,
            241.0,
        ),
        (
            "OVERWERK, Ego Son - US",
            vec![("Ego Son", Some("UCeny99ncjLFTW-cfFn55YPg")), ("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ"))],
            "k4PRirPmuCc",
            "US",
            vec![("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")), ("Ego Son", None)],
            255.0,
            255.0,
        ),
        (
            "OVERWERK, CODEUNIT - Ascend",
            vec![("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")), ("CODEUNIT", None)],
            "qOsB85D_BkI",
            "Ascend",
            vec![("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ")), ("CODEUNIT", None)],
            243.0,
            243.0,
        ),
    ] {
        let src = make_source(title, &src_artists, Some(sd));
        let prep = prepare_aeri_source(&src).unwrap();
        let cand = make_song(cand_id, cand_title, &cand_artists, Some(cd));
        assert!(evaluate_same_song(&prep, &cand, false).passed, "expected match for {title}");
    }

    // Corroborated unbracketed `ft. <guest>` (Control, 2 Die 4, 2 Die 4 [Stripped], Feedback, Extended Mix).
    for (title, cand_id, cand_title, sd, cd) in [
        ("OVERWERK - Control ft. Nick Nikon", "zWGGGXjA7HI", "Control (feat. Nick Nikon)", 302.0, 302.0),
        ("OVERWERK - 2 Die 4 ft. Black Atlass (Music Video)", "AG6u8RXfIig", "2 Die 4 (feat. Black Atlass)", 294.0, 291.0),
        ("OVERWERK - 2 Die 4 ft. Black Atlass [Stripped]", "mklQo7gKFVI", "2 Die 4 (Stripped) (feat. Black Atlass)", 291.0, 291.0),
        ("OVERWERK - Feedback ft. Jordan Macdonald", "NgKK-V9bk7w", "Feedback (feat. Jordan Macdonald)", 181.0, 176.0),
        ("OVERWERK - Feedback ft. Jordan Macdonald (Extended Mix)", "HI0BxuJzywE", "Feedback (Extended Mix) (feat. Jordan Macdonald)", 356.0, 351.0),
    ] {
        let src = make_source(title, &[("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ"))], Some(sd));
        let prep = prepare_aeri_source(&src).unwrap();
        let cand = make_song(cand_id, cand_title, &[("OVERWERK", Some("UCepkpteUZ89TtInb_U5nhUQ"))], Some(cd));
        assert!(evaluate_same_song(&prep, &cand, false).passed, "expected match for {title}");
    }

    // Uncorroborated `ft. FakeGuest` must NOT strip.
    let uncorrob_src = make_source("OVERWERK - Control ft. FakeGuest", &[("OVERWERK", None)], Some(302.0));
    let uncorrob_prep = prepare_aeri_source(&uncorrob_src).unwrap();
    let ctrl_cand = make_song("zWGGGXjA7HI", "Control (feat. Nick Nikon)", &[("OVERWERK", None)], Some(302.0));
    assert!(!evaluate_same_song(&uncorrob_prep, &ctrl_cand, false).passed);

    // Position-corroborated leading track-number prefix (`01 - ` .. `06 - `).
    let mut nth_src = make_source("OVERWERK - 01 - The Nth º", &[("OVERWERK", None)], Some(293.0));
    nth_src.collection_position = Some(1);
    nth_src.track_number = Some(1);
    let nth_prep = prepare_aeri_source(&nth_src).unwrap();
    let nth_cand = make_song("pYdHxnj5ZDs", "The Nth º", &[("OVERWERK", None)], Some(293.0));
    assert!(evaluate_same_song(&nth_prep, &nth_cand, false).passed);

    // Combined track-number prefix + corroborated unbracketed `ft.` (Paradigm).
    let mut para_src = make_source("OVERWERK - 05 - Paradigm ft. Nick Nikon", &[("OVERWERK", None)], Some(229.0));
    para_src.collection_position = Some(5);
    para_src.track_number = Some(5);
    let para_prep = prepare_aeri_source(&para_src).unwrap();
    let para_cand = make_song(
        "Z6K_iFMetx0",
        "Paradigm ft. Nick Nikon (feat. Nick Nikon)",
        &[("OVERWERK", None)],
        Some(229.0),
    );
    assert!(evaluate_same_song(&para_prep, &para_cand, false).passed);

    // Wrong position must NOT strip `01 - `.
    let mut wrong_pos_src = nth_src.clone();
    wrong_pos_src.collection_position = Some(4);
    wrong_pos_src.track_number = Some(4);
    assert!(!evaluate_same_song(&prepare_aeri_source(&wrong_pos_src).unwrap(), &nth_cand, false).passed);

    // Variant & qualifier protection must stay strict on genuine review items.
    for (title, cand_id, cand_title, dur) in [
        ("OVERWERK - Move Your Body (Sia Cover) ft. MARS", "fN5y4imt2rc", "Move Your Body (feat. MARS)", 252.0),
        ("OVERWERK - Reflect (Interlude)", "TZarBGwc558", "Reflect", 120.0),
        ("OVERWERK - Waves (Outro)", "vjtndFOX_jM", "Waves", 133.0),
        ("OVERWERK - Anthology (Daft Punk Tribute)", "KZzpX5__2zg", "Anthology", 378.0),
        ("OVERWERK - Moments (alt)", "7jHreOPRvRc", "Moments alt", 319.0),
    ] {
        let src = make_source(title, &[("OVERWERK", None)], Some(dur));
        let prep = prepare_aeri_source(&src).unwrap();
        let cand = make_song(cand_id, cand_title, &[("OVERWERK", None)], Some(dur));
        assert!(
            !evaluate_same_song(&prep, &cand, false).passed,
            "expected honest review/rejection for {title} vs {cand_title}"
        );
    }
}

#[tokio::test]
#[ignore = "Requires live network access to music.youtube.com"]
async fn live_overwerk_feedback_piano_aeri_discovery() {
    let scraper = YouTubeMusicScraper::new(15);
    let source = make_source(
        "OVERWERK - OVERWERK - Feedback [Piano] - INDEX : 12/14",
        &[("OVERWERK", None)],
        Some(296.0),
    );
    let outcome = resolve_song_with_aeri(&scraper, &source, false).await;
    let selected = outcome.selected.expect("live OVERWERK song should match");
    assert_eq!(selected.url, "https://music.youtube.com/watch?v=bn3AfvjX8Cg");
    assert_eq!(selected.media_class, MusicMediaClass::OfficialArtTrack);
    assert_eq!(outcome.selected_rank, Some(0));

    let info = scraper.inspect_music_track("bn3AfvjX8Cg").await.unwrap();
    assert!(info.is_atv());
    assert_eq!(info.title, "Feedback (piano)");
}
