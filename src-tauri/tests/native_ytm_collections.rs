//! Regression tests for v4.4.0 Native YouTube Music collection architecture,
//! order-independent Aeri artist matching, zero original-video fallback in
//! `DirectYouTubeAeri` Audio mode, paginated artist releases, native playlists,
//! Android VR album song replacement, and Examples A & B.

use intense_media_downloader_lib::matcher::{build_spotify_ytm_query, SpotifyLegacyMatcher};
use intense_media_downloader_lib::models::{
    ArtistCredit, AudioResolutionStrategy, DownloadMode, MatchCandidate, MatchDecision,
    MusicMediaClass, StageStatus, TrackJob, TrackMetadata,
};
use intense_media_downloader_lib::ytm_aeri_resolver::{
    aeri_artists_match, apply_resolved_song_to_job, evaluate_same_song,
    is_native_aeri_song_track, prepare_aeri_source, resolve_song_with_aeri_for_source,
    AeriResolutionOutcome, PROVENANCE_NATIVE_ALBUM, PROVENANCE_NATIVE_ARTIST_RELEASE,
    PROVENANCE_NATIVE_PLAYLIST, PROVENANCE_NATIVE_SONG, PROVENANCE_SEARCHED_SONG,
};
use intense_media_downloader_lib::ytm_scraper::{
    normalize_url_for_ytm_resolve, parse_ytm_resolve_url_response, YouTubeMusicScraper, YtmTarget,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

fn credits(names: &[&str]) -> Vec<ArtistCredit> {
    names
        .iter()
        .map(|n| ArtistCredit {
            name: (*n).to_string(),
            id: None,
        })
        .collect()
}

fn make_song(id: &str, title: &str, artists: &[&str], duration: Option<f64>) -> MatchCandidate {
    let artist_credits = credits(artists);
    let artist_names: Vec<String> = artists.iter().map(|s| (*s).to_string()).collect();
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

#[test]
fn artist_comparison_matches_aeri_order_independence_and_rejects_unrelated() {
    // Part 1 required regressions:
    assert!(aeri_artists_match(
        &credits(&["Black Atlas", "OVERWERK"]),
        &credits(&["OVERWERK", "Black Atlas"])
    ));
    assert!(!aeri_artists_match(
        &credits(&["OVERWERK"]),
        &credits(&["MASH (EG)"])
    ));
    assert!(!aeri_artists_match(
        &credits(&["OVERWERK", "Black Atlas"]),
        &credits(&["OVERWERK"])
    ));

    // Substring collisions must still be rejected.
    assert!(!aeri_artists_match(
        &credits(&["OVERWERK"]),
        &credits(&["OVERWERK Tribute Band"])
    ));
}

#[test]
fn example_a_moments_black_atlas_and_example_b_move_your_body() {
    // Example A: Black Atlas & OVERWERK — order-independent, accepted automatically.
    let src_a = TrackMetadata {
        title: "OVERWERK - Moments ft. Black Atlas".to_string(),
        primary_artist: "Black Atlas".to_string(),
        artists: vec!["Black Atlas".to_string(), "OVERWERK".to_string()],
        artist_credits: credits(&["Black Atlas", "OVERWERK"]),
        duration_seconds: Some(196.0),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    let prep_a = prepare_aeri_source(&src_a).unwrap();
    let cand_a = make_song(
        "ffNoxyeTUT0",
        "Moments ft. Black Atlas",
        &["OVERWERK", "Black Atlas"],
        Some(196.0),
    );
    let eval_a = evaluate_same_song(&prep_a, &cand_a, false);
    assert!(eval_a.passed, "Example A must pass: {:?}", eval_a.rejection_reason);

    // Example B: Move Your Body (Sia Cover) ft. MARS — must reject MASH (EG) and unqualified cover mismatch.
    let src_b = TrackMetadata {
        title: "OVERWERK - Move Your Body (Sia Cover) ft. MARS".to_string(),
        primary_artist: "OVERWERK".to_string(),
        artists: vec!["OVERWERK".to_string()],
        artist_credits: credits(&["OVERWERK"]),
        duration_seconds: Some(252.0),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    let prep_b = prepare_aeri_source(&src_b).unwrap();
    let unrelated_mash = make_song("mashId00001", "Move Your Body", &["MASH (EG)"], Some(252.0));
    let eval_mash = evaluate_same_song(&prep_b, &unrelated_mash, false);
    assert!(!eval_mash.passed, "MASH (EG) must be rejected for Example B");

    let unqualified = make_song(
        "fN5y4imt2rc",
        "Move Your Body (feat. MARS)",
        &["OVERWERK"],
        Some(252.0),
    );
    let eval_unqual = evaluate_same_song(&prep_b, &unqualified, false);
    assert!(
        !eval_unqual.passed,
        "Unqualified search hit must not bypass (Sia Cover) variant check"
    );
}

#[test]
fn direct_youtube_aeri_never_adds_or_activates_original_video_fallback() {
    let mut source_ids = HashMap::new();
    source_ids.insert("youtube".to_string(), "xfV6iqmw70g".to_string());
    let source = TrackMetadata {
        title: "OVERWERK - Move Your Body (Sia Cover) ft. MARS".to_string(),
        primary_artist: "OVERWERK".to_string(),
        artists: vec!["OVERWERK".to_string()],
        artist_credits: credits(&["OVERWERK"]),
        duration_seconds: Some(252.0),
        source_ids,
        source_url: Some("https://www.youtube.com/watch?v=xfV6iqmw70g".to_string()),
        media_mode: DownloadMode::Audio,
        channel_name: Some("OVERWERK".to_string()),
        ..Default::default()
    };

    let mut job = TrackJob::new("ses_no_fb".to_string(), source);
    job.set_origin_context("youtube");
    assert_eq!(
        job.effective_audio_strategy(),
        AudioResolutionStrategy::DirectYouTubeAeri
    );

    let rejected_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=mashId00001".to_string(),
        title: "Move Your Body".to_string(),
        artist: Some("MASH (EG)".to_string()),
        artists: vec!["MASH (EG)".to_string()],
        media_class: MusicMediaClass::OfficialArtTrack,
        source_provenance: "ytm_songs_filter".to_string(),
        catalogue_validation_passed: Some(false),
        catalogue_validation_reasons: vec!["Rejected: title mismatch".to_string()],
        ..Default::default()
    };
    let outcome = AeriResolutionOutcome {
        prepared: None,
        search_language: "en",
        total_parsed: 1,
        candidates: vec![rejected_cand],
        selected: None,
        selected_rank: None,
        failure_reason: Some("No valid YouTube Music song matched.".to_string()),
        logs: Vec::new(),
    };

    // Even when `allow_youtube_video_fallback = true`, DirectYouTubeAeri must refuse fallback.
    let ready = apply_resolved_song_to_job(
        &mut job,
        &outcome,
        Some("xfV6iqmw70g"),
        "MUSIC_VIDEO_TYPE_OMV",
        Some("https://i.ytimg.com/vi/xfV6iqmw70g/hqdefault.jpg".to_string()),
        "https://www.youtube.com/watch?v=xfV6iqmw70g",
        true,
    );

    assert!(!ready, "Must not mark unresolved DirectYouTubeAeri job Ready");
    assert!(job.selected_candidate.is_none(), "Must not select original video fallback");
    assert!(!job.is_fallback_source);
    assert_eq!(job.stages.matching, StageStatus::NeedsReview);
    assert_eq!(job.match_decision, MatchDecision::Ambiguous);
    assert_eq!(job.source_kind.as_deref(), Some("aeri_unresolved"));
    assert!(
        job.candidates
            .iter()
            .all(|c| !c.is_fallback_source
                && c.source_provenance != "youtube_original_upload"
                && c.authorization_basis != "fallback_youtube_video"),
        "Must never inject original YouTube video into review candidates"
    );
    assert_eq!(job.candidates.len(), 1);
    assert!(job.candidates[0].url.contains("mashId00001"));
}

#[test]
fn native_aeri_provenance_skips_rematching_only_for_valid_songs() {
    let make_track = |prov: &str, vid: &str, mvt: Option<&str>| {
        let mut source_ids = HashMap::new();
        source_ids.insert("youtube".to_string(), vid.to_string());
        let mut provenance = HashMap::new();
        provenance.insert("aeri_source".to_string(), prov.to_string());
        TrackMetadata {
            title: "Song".to_string(),
            source_ids,
            provenance,
            video_type: mvt.map(str::to_string),
            media_mode: DownloadMode::Audio,
            ..Default::default()
        }
    };

    for p in [
        PROVENANCE_NATIVE_ARTIST_RELEASE,
        PROVENANCE_NATIVE_ALBUM,
        PROVENANCE_NATIVE_PLAYLIST,
        PROVENANCE_NATIVE_SONG,
    ] {
        assert!(is_native_aeri_song_track(&make_track(p, "fN5y4imt2rc", None)));
        assert!(is_native_aeri_song_track(&make_track(
            p,
            "fN5y4imt2rc",
            Some("MUSIC_VIDEO_TYPE_ATV")
        )));
        assert!(!is_native_aeri_song_track(&make_track(
            p,
            "xfV6iqmw70g",
            Some("MUSIC_VIDEO_TYPE_OMV")
        )));
        assert!(!is_native_aeri_song_track(&make_track(
            p,
            "xfV6iqmw70g",
            Some("MUSIC_VIDEO_TYPE_UGC")
        )));
    }
    assert!(!is_native_aeri_song_track(&make_track(
        PROVENANCE_SEARCHED_SONG,
        "fN5y4imt2rc",
        None
    )));
}

#[test]
fn normalize_and_parse_resolve_url_targets() {
    assert_eq!(
        normalize_url_for_ytm_resolve("https://www.youtube.com/@OVERWERK/releases"),
        "https://music.youtube.com/@OVERWERK"
    );
    assert_eq!(
        normalize_url_for_ytm_resolve("https://youtube.com/@OVERWERK/playlists"),
        "https://music.youtube.com/@OVERWERK"
    );
    assert_eq!(
        normalize_url_for_ytm_resolve("https://www.youtube.com/playlist?list=OLAK5uy_abc"),
        "https://music.youtube.com/playlist?list=OLAK5uy_abc"
    );

    let artist_res = json!({
        "endpoint": {
            "browseEndpoint": {
                "browseId": "UCJPp8C9j1vIUWA4dSksfZ0g",
                "browseEndpointContextSupportedConfigs": {
                    "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ARTIST" }
                }
            }
        }
    });
    assert_eq!(
        parse_ytm_resolve_url_response(&artist_res),
        Some(YtmTarget::Artist("UCJPp8C9j1vIUWA4dSksfZ0g".to_string()))
    );

    let home_res = json!({
        "endpoint": { "browseEndpoint": { "browseId": "FEmusic_home" } }
    });
    assert_eq!(parse_ytm_resolve_url_response(&home_res), None);

    let album_res = json!({
        "endpoint": { "browseEndpoint": { "browseId": "MPREb_18o8kxzs0Kw" } }
    });
    assert_eq!(
        parse_ytm_resolve_url_response(&album_res),
        Some(YtmTarget::Album("MPREb_18o8kxzs0Kw".to_string()))
    );
}

#[tokio::test]
async fn native_artist_pagination_album_vr_swap_and_playlist_continuation() {
    let requests = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let req_srv = requests.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 32768];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                continue;
            }
            let raw = String::from_utf8_lossy(&buf[..n]).to_string();
            let first = raw.lines().next().unwrap_or("").to_string();
            let body_part = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            req_srv.lock().await.push((first.clone(), body_part.clone()));

            let (status, headers, body) = if first.starts_with("GET / ") {
                let html = format!(
                    "{}\"INNERTUBE_CONTEXT_GL\":\"US\",\"INNERTUBE_CLIENT_VERSION\":\"1.20261213.16.00\",\"VISITOR_DATA\":\"VIS_NAT\"",
                    "a".repeat(120)
                );
                ("200 OK", "Content-Type: text/html\r\n", html)
            } else if first.starts_with("POST /youtubei/v1/navigation/resolve_url") {
                let resp = json!({
                    "endpoint": {
                        "browseEndpoint": {
                            "browseId": "UCJPp8C9j1vIUWA4dSksfZ0g",
                            "browseEndpointContextSupportedConfigs": {
                                "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ARTIST" }
                            }
                        }
                    }
                });
                ("200 OK", "Content-Type: application/json\r\n", resp.to_string())
            } else if first.starts_with("POST /youtubei/v1/browse") {
                let req: Value = serde_json::from_str(&body_part).unwrap();
                let resp = if req["browseId"] == "UCJPp8C9j1vIUWA4dSksfZ0g" {
                    json!({
                        "header": {
                            "musicImmersiveHeaderRenderer": {
                                "title": { "runs": [{ "text": "OVERWERK" }] },
                                "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                                    { "url": "https://yt3.googleusercontent.com/artist=w544-h544-l90-rj", "width": 544, "height": 544 }
                                ]}}},
                                "subscriptionButton": { "subscribeButtonRenderer": { "channelId": "UCJPp8C9j1vIUWA4dSksfZ0g" } }
                            }
                        },
                        "contents": {
                            "singleColumnBrowseResultsRenderer": {
                                "tabs": [{
                                    "tabRenderer": {
                                        "content": {
                                            "sectionListRenderer": {
                                                "contents": [
                                                    {
                                                        "musicCarouselShelfRenderer": {
                                                            "header": { "musicCarouselShelfBasicHeaderRenderer": {
                                                                "title": { "runs": [{ "text": "Singles & EPs" }] },
                                                                "moreContentButton": { "buttonRenderer": { "navigationEndpoint": {
                                                                    "browseEndpoint": { "browseId": "MPADUCepkpteUZ89TtInb_U5nhUQ", "params": "SINGLES_PARAMS" }
                                                                }}}
                                                            }},
                                                            "contents": [{
                                                                "musicTwoRowItemRenderer": {
                                                                    "title": { "runs": [{ "text": "Move Your Body (feat. MARS)" }] },
                                                                    "subtitle": { "runs": [{ "text": "Single • 2016" }] },
                                                                    "thumbnailRenderer": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                                                                        { "url": "https://yt3.googleusercontent.com/myb=w544-h544-l90-rj", "width": 544, "height": 544 }
                                                                    ]}}},
                                                                    "navigationEndpoint": { "browseEndpoint": {
                                                                        "browseId": "MPREb_18o8kxzs0Kw",
                                                                        "browseEndpointContextSupportedConfigs": {
                                                                            "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ALBUM" }
                                                                        }
                                                                    }},
                                                                    "menu": { "menuRenderer": { "items": [{
                                                                        "menuNavigationItemRenderer": { "navigationEndpoint": {
                                                                            "watchPlaylistEndpoint": { "playlistId": "OLAK5uy_khIv6qg_g-u7jLo6IscBpaxP4bOtQcp6c" }
                                                                        }}
                                                                    }]}}
                                                                }
                                                            }]
                                                        }
                                                    },
                                                    {
                                                        "musicCarouselShelfRenderer": {
                                                            "header": { "musicCarouselShelfBasicHeaderRenderer": {
                                                                "title": { "runs": [{ "text": "Playlists by OVERWERK" }] }
                                                            }},
                                                            "contents": [{
                                                                "musicTwoRowItemRenderer": {
                                                                    "title": { "runs": [{ "text": "Essentials" }] },
                                                                    "subtitle": { "runs": [{ "text": "Playlist • 2 songs" }] },
                                                                    "thumbnailRenderer": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                                                                        { "url": "https://yt3.googleusercontent.com/plart=w544-h544-l90-rj", "width": 544, "height": 544 }
                                                                    ]}}},
                                                                    "navigationEndpoint": { "browseEndpoint": {
                                                                        "browseId": "VLPLessentials1",
                                                                        "browseEndpointContextSupportedConfigs": {
                                                                            "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_PLAYLIST" }
                                                                        }
                                                                    }}
                                                                }
                                                            }]
                                                        }
                                                    }
                                                ]
                                            }
                                        }
                                    }
                                }]
                            }
                        }
                    })
                } else if req["browseId"] == "MPADUCepkpteUZ89TtInb_U5nhUQ" && req["continuation"].is_null() {
                    json!({
                        "contents": {
                            "singleColumnBrowseResultsRenderer": {
                                "tabs": [{
                                    "tabRenderer": {
                                        "content": {
                                            "sectionListRenderer": {
                                                "contents": [{
                                                    "gridRenderer": {
                                                        "items": [
                                                            {
                                                                "musicTwoRowItemRenderer": {
                                                                    "title": { "runs": [{ "text": "Release One" }] },
                                                                    "subtitle": { "runs": [{ "text": "Single • 2026" }] },
                                                                    "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_rel1", "browseEndpointContextSupportedConfigs": { "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ALBUM" } } } }
                                                                }
                                                            },
                                                            {
                                                                "continuationItemRenderer": {
                                                                    "continuationEndpoint": { "continuationCommand": { "token": "REL_PAGE_2" } }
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
                    })
                } else if req["continuation"] == "REL_PAGE_2" {
                    json!({
                        "onResponseReceivedActions": [{
                            "appendContinuationItemsAction": {
                                "continuationItems": [{
                                    "musicTwoRowItemRenderer": {
                                        "title": { "runs": [{ "text": "Release Two" }] },
                                        "subtitle": { "runs": [{ "text": "EP • 2025" }] },
                                        "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_rel2", "browseEndpointContextSupportedConfigs": { "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ALBUM" } } } }
                                    }
                                }]
                            }
                        }]
                    })
                } else if req["browseId"] == "MPREb_18o8kxzs0Kw" {
                    json!({
                        "contents": {
                            "twoColumnBrowseResultsRenderer": {
                                "tabs": [{
                                    "tabRenderer": {
                                        "content": {
                                            "sectionListRenderer": {
                                                "contents": [{
                                                    "musicResponsiveHeaderRenderer": {
                                                        "title": { "runs": [{ "text": "Move Your Body (feat. MARS)" }] },
                                                        "subtitle": { "runs": [{ "text": "Single" }, { "text": " • " }, { "text": "2016" }] },
                                                        "straplineTextOne": { "runs": [{ "text": "OVERWERK", "navigationEndpoint": { "browseEndpoint": { "browseId": "UCepkpteUZ89TtInb_U5nhUQ" } } }] },
                                                        "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                                                            { "url": "https://yt3.googleusercontent.com/myb=w544-h544-l90-rj", "width": 544, "height": 544 }
                                                        ]}}},
                                                        "buttons": [{
                                                            "musicPlayButtonRenderer": {
                                                                "playNavigationEndpoint": {
                                                                    "watchPlaylistEndpoint": { "playlistId": "OLAK5uy_khIv6qg_g-u7jLo6IscBpaxP4bOtQcp6c" }
                                                                }
                                                            }
                                                        }]
                                                    }
                                                }]
                                            }
                                        }
                                    }
                                }],
                                "secondaryContents": {
                                    "sectionListRenderer": {
                                        "contents": [{
                                            "musicShelfRenderer": {
                                                "contents": [{
                                                    "musicResponsiveListItemRenderer": {
                                                        "playlistItemData": { "videoId": "xfV6iqmw70g" },
                                                        "overlay": { "musicItemThumbnailOverlayRenderer": { "content": { "musicPlayButtonRenderer": { "playNavigationEndpoint": {
                                                            "watchEndpoint": {
                                                                "videoId": "xfV6iqmw70g",
                                                                "watchEndpointMusicSupportedConfigs": { "watchEndpointMusicConfig": { "musicVideoType": "MUSIC_VIDEO_TYPE_OMV" } }
                                                            }
                                                        }}}}},
                                                        "flexColumns": [
                                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Move Your Body (feat. MARS)" }] } } }
                                                        ],
                                                        "fixedColumns": [
                                                            { "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [{ "text": "4:12" }] } } }
                                                        ]
                                                    }
                                                }]
                                            }
                                        }]
                                    }
                                }
                            }
                        }
                    })
                } else if req["browseId"] == "VLPLmulti" {
                    json!({
                        "contents": {
                            "twoColumnBrowseResultsRenderer": {
                                "tabs": [{
                                    "tabRenderer": {
                                        "content": {
                                            "sectionListRenderer": {
                                                "contents": [{
                                                    "musicResponsiveHeaderRenderer": {
                                                        "title": { "runs": [{ "text": "Long Playlist" }] },
                                                        "secondSubtitle": { "runs": [{ "text": "2 songs" }] },
                                                        "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                                                            { "url": "https://yt3.googleusercontent.com/longpl=w544-h544-l90-rj", "width": 544, "height": 544 }
                                                        ]}}}
                                                    }
                                                }]
                                            }
                                        }
                                    }
                                }],
                                "secondaryContents": {
                                    "sectionListRenderer": {
                                        "contents": [
                                            {
                                                "musicPlaylistShelfRenderer": {
                                                    "contents": [
                                                        {
                                                            "musicResponsiveListItemRenderer": {
                                                                "playlistItemData": { "videoId": "songPage101" },
                                                                "flexColumns": [
                                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "First Song" }] } } },
                                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Artist A" }] } } }
                                                                ]
                                                            }
                                                        },
                                                        {
                                                            "musicResponsiveListItemRenderer": {
                                                                "musicItemRendererDisplayPolicy": "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT",
                                                                "playlistItemData": { "videoId": "deadGrey001" },
                                                                "flexColumns": [
                                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Unavailable Song" }] } } }
                                                                ]
                                                            }
                                                        },
                                                        {
                                                            "continuationItemRenderer": {
                                                                "continuationEndpoint": { "continuationCommand": { "token": "PL_PAGE_2" } }
                                                            }
                                                        }
                                                    ]
                                                }
                                            },
                                            {
                                                "musicShelfRenderer": {
                                                    "title": { "runs": [{ "text": "Suggestions" }] },
                                                    "contents": [{
                                                        "musicResponsiveListItemRenderer": {
                                                            "playlistItemData": { "videoId": "suggestBad1" },
                                                            "flexColumns": [
                                                                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Unwanted Recommendation" }] } } }
                                                            ]
                                                        }
                                                    }]
                                                }
                                            }
                                        ]
                                    }
                                }
                            }
                        }
                    })
                } else if req["continuation"] == "PL_PAGE_2" {
                    json!({
                        "continuationContents": {
                            "musicPlaylistShelfContinuation": {
                                "contents": [{
                                    "musicResponsiveListItemRenderer": {
                                        "playlistItemData": { "videoId": "songPage202" },
                                        "flexColumns": [
                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Second Song" }] } } },
                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Artist B" }] } } }
                                        ]
                                    }
                                }]
                            }
                        }
                    })
                } else {
                    json!({})
                };
                ("200 OK", "Content-Type: application/json\r\n", resp.to_string())
            } else if first.starts_with("POST /youtubei/v1/next") {
                let vr = json!({
                    "contents": {
                        "singleColumnWatchNextResults": {
                            "playlist": {
                                "playlist": {
                                    "title": "Album - Move Your Body",
                                    "contents": [{
                                        "playlistPanelVideoRenderer": {
                                            "videoId": "fN5y4imt2rc",
                                            "title": { "runs": [{ "text": "Move Your Body" }] },
                                            "lengthText": { "runs": [{ "text": "4:12" }] }
                                        }
                                    }]
                                }
                            }
                        }
                    }
                });
                ("200 OK", "Content-Type: application/json\r\n", vr.to_string())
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
    let base = format!("http://{addr}");
    let scraper = YouTubeMusicScraper::with_origins_and_cache(
        8,
        base.clone(),
        base,
        dir.path().join("ytm_client.json"),
    );

    // 1. Resolve artist channel URL -> Artist browse ID.
    let target = scraper
        .resolve_url("https://www.youtube.com/@OVERWERK/releases")
        .await
        .unwrap();
    assert_eq!(
        target,
        Some(YtmTarget::Artist("UCJPp8C9j1vIUWA4dSksfZ0g".to_string()))
    );

    // 2. Fetch artist page and paginate releases beyond page 1.
    let artist = scraper
        .fetch_artist("UCJPp8C9j1vIUWA4dSksfZ0g")
        .await
        .unwrap();
    assert_eq!(artist.name, "OVERWERK");
    assert_eq!(
        artist.artwork_url.as_deref(),
        Some("https://yt3.googleusercontent.com/artist=w1200-h1200-l90-rj")
    );
    assert_eq!(artist.playlists.len(), 1);
    let paginated = scraper
        .fetch_all_artist_releases(&artist.releases[0], 5)
        .await;
    assert_eq!(paginated.len(), 2);
    assert_eq!(paginated[0].target, YtmTarget::Album("MPREb_rel1".to_string()));
    assert_eq!(paginated[1].target, YtmTarget::Album("MPREb_rel2".to_string()));

    // 3. Fetch native album with OMV row and verify Android VR swap to real song ID.
    let album = scraper.fetch_album("MPREb_18o8kxzs0Kw").await.unwrap();
    assert_eq!(album.vr_swapped_count, 1);
    assert_eq!(album.tracks.len(), 1);
    assert_eq!(album.tracks[0].id, "fN5y4imt2rc");
    assert_eq!(
        album.tracks[0].original_video_id.as_deref(),
        Some("xfV6iqmw70g")
    );
    assert_eq!(album.tracks[0].media_class, MusicMediaClass::YtmCatalogueSong);
    assert_eq!(
        album.artwork_url.as_deref(),
        Some("https://yt3.googleusercontent.com/myb=w1200-h1200-l90-rj")
    );

    // 4. Fetch multi-page native playlist: skips greyed-out row and excludes suggestions shelf.
    let pl = scraper.fetch_music_playlist_info("PLmulti").await.unwrap();
    assert_eq!(pl.pages_fetched, 2);
    assert_eq!(pl.title.as_deref(), Some("Long Playlist"));
    assert_eq!(
        pl.artwork_url.as_deref(),
        Some("https://yt3.googleusercontent.com/longpl=w1200-h1200-l90-rj")
    );
    let ids: Vec<&str> = pl.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["songPage101", "songPage202"]);

    server.abort();
}

#[tokio::test]
#[ignore = "Requires live network access to music.youtube.com"]
async fn live_native_overwerk_channel_vr_swap_and_spotify_check() {
    let scraper = YouTubeMusicScraper::new(15);

    // 1. Live channel resolve_url -> artist -> paginated releases -> album VR swap!
    let target = scraper
        .resolve_url("https://www.youtube.com/@OVERWERK/releases")
        .await
        .unwrap();
    assert_eq!(
        target,
        Some(YtmTarget::Artist("UCJPp8C9j1vIUWA4dSksfZ0g".to_string()))
    );
    let artist = scraper
        .fetch_artist("UCJPp8C9j1vIUWA4dSksfZ0g")
        .await
        .unwrap();
    assert_eq!(artist.name, "OVERWERK");
    assert!(!artist.releases.is_empty());

    let mut all_albums = Vec::new();
    for shelf in &artist.releases {
        all_albums.extend(scraper.fetch_all_artist_releases(shelf, 10).await);
    }
    assert!(all_albums.len() > 20, "Expected full paginated releases, got {}", all_albums.len());
    assert!(all_albums.iter().any(|c| c.target == YtmTarget::Album("MPREb_18o8kxzs0Kw".to_string())));

    let myb = scraper.fetch_album("MPREb_18o8kxzs0Kw").await.unwrap();
    assert_eq!(myb.vr_swapped_count, 1, "Expected Move Your Body OMV -> song swap");
    assert_eq!(myb.tracks[0].id, "fN5y4imt2rc");
    assert_eq!(myb.tracks[0].original_video_id.as_deref(), Some("xfV6iqmw70g"));

    // 2. Live Example A with real YTM artist spelling (Black Atlass, reversed order).
    let ex_a = TrackMetadata {
        title: "OVERWERK - Moments ft. Black Atlass".to_string(),
        primary_artist: "Black Atlass".to_string(),
        artists: vec!["Black Atlass".to_string(), "OVERWERK".to_string()],
        artist_credits: credits(&["Black Atlass", "OVERWERK"]),
        duration_seconds: Some(196.0),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    let out_a = resolve_song_with_aeri_for_source(&scraper, &ex_a, false, "YouTube video").await;
    assert_eq!(
        out_a.selected.as_ref().map(|c| c.url.as_str()),
        Some("https://music.youtube.com/watch?v=ffNoxyeTUT0")
    );

    // 3. Live SpotifyLegacy regression sample.
    let sp = SpotifyLegacyMatcher::default();
    let trk = TrackMetadata {
        title: "Blinding Lights".to_string(),
        primary_artist: "The Weeknd".to_string(),
        artists: vec!["The Weeknd".to_string()],
        album: Some("After Hours".to_string()),
        duration_seconds: Some(200.0),
        ..Default::default()
    };
    let res = scraper
        .search_songs_with_pages(&build_spotify_ytm_query("The Weeknd", "Blinding Lights"), 12, 2)
        .await
        .unwrap();
    let (_, sel, dec) = sp.evaluate_candidates(&trk, res.candidates);
    assert_eq!(dec, MatchDecision::AutoApproved);
    assert!(sel.is_some());
}
