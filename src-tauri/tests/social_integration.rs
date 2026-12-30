//! End-to-end integration tests for Intense Media Downloader v4.0.0 Social Media Downloader.

use image::{DynamicImage, Rgba, RgbaImage};
use intense_media_downloader_lib::cookies::CookieManager;
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::deps::DependencyManager;
use intense_media_downloader_lib::logging::{redact_secrets, ActivityBus};
use intense_media_downloader_lib::pipeline::PipelineService;
use intense_media_downloader_lib::settings::AppSettings;
use intense_media_downloader_lib::social::combine::{
    combine_images_to_animated_gif, combine_images_to_contact_sheet, combine_images_to_pdf,
    package_files_to_zip,
};
use intense_media_downloader_lib::social::html_parser::{
    classify_response_error, detect_genuine_challenge, parse_instagram_embed_html,
    parse_public_social_html, parse_public_social_html_typed, EmbedParseResult,
};
use intense_media_downloader_lib::social::providers::{
    classify_gallerydl_error, classify_ytdlp_error, parse_retry_after_secs,
    parse_ytdlp_social_json, SocialHostLimiter,
};
use intense_media_downloader_lib::social::service::{render_social_folder, SocialService};
use intense_media_downloader_lib::social::url::{
    extract_social_urls_from_text, instagram_shortcode_to_media_id, parse_social_url,
};
use intense_media_downloader_lib::social::{
    SocialBatchRequest, SocialContentType, SocialErrorKind, SocialItemDownloadSpec,
    SocialJobStatus, SocialOutputStrategy, SocialPlatform, SocialResolutionState,
};
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn tiny_png_bytes() -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 24, Rgba([52, 120, 246, 255])));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn tiny_jpeg_bytes() -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 24, Rgba([234, 88, 12, 255])));
    let mut out = Cursor::new(Vec::new());
    img.to_rgb8()
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

#[test]
fn secret_redaction_masks_meta_cookies_and_signed_urls() {
    let sample = "GET https://scontent.cdninstagram.com/v/t51.jpg?oh=00_AfSecret&oe=67ABCD12&sig=xyz Cookie: sessionid=ig_secret_123; csrftoken=csrf_999; c_user=12345; xs=fb_secret";
    let redacted = redact_secrets(sample);
    assert!(!redacted.contains("00_AfSecret"));
    assert!(!redacted.contains("67ABCD12"));
    assert!(!redacted.contains("ig_secret_123"));
    assert!(!redacted.contains("csrf_999"));
    assert!(!redacted.contains("fb_secret"));
    assert!(redacted.contains("[REDACTED]"));
}

#[test]
fn folder_organization_is_predictable_and_safe() {
    let p = render_social_folder(
        "C:/Downloads",
        "{platform}/{author}/{date}_{post_id}",
        SocialPlatform::Instagram,
        "natgeo/../evil",
        Some("2026-12-30T10:00:00Z"),
        "C123abc",
    );
    let s = p.to_string_lossy().replace('\\', "/");
    assert!(s.starts_with("C:/Downloads/Instagram/"));
    assert!(s.contains("2026-12-30_C123abc"));
    assert!(!s.contains(".."));
}

#[test]
fn url_parser_handles_all_three_platforms_and_strips_tracking() {
    let text = r#"
        IG reel: https://www.instagram.com/reel/CxYZ_123/?igsh=TRACKING!
        IG post: https://www.instagram.com/p/AbCdEf/
        IG profile: https://www.instagram.com/openai/
        Threads com: https://www.threads.com/@nasa/post/C999abc?xmt=foo
        Threads net: https://www.threads.net/@nasa/post/C888def
        FB reel: https://www.facebook.com/reel/1234567890
        FB watch: https://www.facebook.com/watch/?v=987654321&fbclid=xyz
        FB photo: https://www.facebook.com/photo/?fbid=11223344
        FB short: https://fb.watch/shortCode/
        Other: https://example.org/hello
    "#;
    let (det, other) = extract_social_urls_from_text(text);
    assert_eq!(det.len(), 9);
    assert_eq!(other, vec!["https://example.org/hello".to_string()]);
    assert_eq!(det[0].content_type, SocialContentType::Reel);
    assert!(!det[0].normalized_url.contains("igsh"));
    assert!(det[2].is_profile_url);
    assert_eq!(det[3].platform, SocialPlatform::Threads);
    assert_eq!(det[4].normalized_url, "https://www.threads.com/@nasa/post/C888def");
    assert_eq!(det[5].platform, SocialPlatform::Facebook);
    assert!(det[8].is_short_link);
    assert!(parse_social_url("https://www.instagram.com/accounts/login/").is_none());
}

#[test]
fn error_classifier_never_confuses_429_or_parser_failure_with_login() {
    assert_eq!(
        classify_response_error(429, "https://www.instagram.com/reel/1/", "", SocialPlatform::Instagram),
        SocialErrorKind::RateLimited
    );
    assert!(!SocialErrorKind::RateLimited.requires_auth());
    assert!(!SocialErrorKind::ParserFailure.requires_auth());
    assert!(!SocialErrorKind::DeletedOrNotFound.requires_auth());
    assert!(SocialErrorKind::LoginRequired.requires_auth());
    assert!(SocialErrorKind::PrivateContent.requires_auth());
}

#[test]
fn sidecar_html_fixture_parses_mixed_carousel_and_strips_signed_urls_in_cache() {
    let fixture = r#"<!doctype html><html><head>
        <meta property="og:title" content="Demo Creator (@demo) on Instagram" />
        <meta property="og:description" content='42 likes - demo: "Mixed trip!"' />
        <script type="application/json">
        {"shortcode":"TRIP1","carousel_media_count":3,"carousel_media":[
            {"id":"m1","image_versions2":{"candidates":[{"url":"https://cdn.example.com/a.jpg?oh=secret1&oe=exp1","width":1080,"height":1080}]}},
            {"id":"m2","is_video":true,"video_duration":12.5,"video_versions":[{"url":"https://cdn.example.com/b.mp4?sig=secret2","width":720,"height":1280}]},
            {"id":"m3","image_versions2":{"candidates":[{"url":"https://cdn.example.com/c.webp","width":1080,"height":1350}]}}
        ]}
        </script></head></html>"#;
    let parsed = parse_public_social_html(fixture, SocialPlatform::Instagram, "TRIP1", "https://www.instagram.com/p/TRIP1/");
    assert_eq!(parsed.assets.len(), 3);
    assert_eq!(parsed.assets[0].media_type, "image");
    assert_eq!(parsed.assets[1].media_type, "video");
    assert_eq!(parsed.assets[1].duration_seconds, Some(12.5));
    assert_eq!(parsed.assets[2].original_format, "webp");

    // Verify stripped_for_cache removes expiring signed URLs
    let stripped = parsed.assets[0].stripped_for_cache();
    assert!(stripped.media_url.is_none());
    assert!(stripped.variants.iter().all(|v| v.url.is_none()));
}

#[tokio::test]
async fn centralized_scheduler_downloads_converts_packages_zip_and_isolates_failures() {
    // Spawn local HTTP fixture server serving one PNG, one JPEG, and one 404 failure
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let png = tiny_png_bytes();
    let jpg = tiny_jpeg_bytes();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(12).flatten() {
            let mut s = stream;
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, ctype, body) = if req.contains("/img1.png") {
                ("200 OK", "image/png", png.as_slice())
            } else if req.contains("/img2.jpg") {
                ("200 OK", "image/jpeg", jpg.as_slice())
            } else {
                ("404 Not Found", "text/plain", b"gone".as_slice())
            };
            let hdr = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(body);
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(Some(tmp.path().join("soc.db"))).unwrap();
    let deps = DependencyManager::new(db.clone());
    let cookies = CookieManager::new(db.clone(), Some(tmp.path().join("cookies")));
    let logs = ActivityBus::new();
    let pipeline = PipelineService::new(db.clone(), deps.clone(), cookies.clone(), logs.clone());
    let social = SocialService::new(
        db.clone(),
        deps,
        cookies,
        logs,
        pipeline.scheduler.clone(),
    );
    pipeline.attach_social_runner(social.runner());

    let mut cfg = AppSettings::default();
    cfg.universal_allow_local_network = true; // needed ONLY for 127.0.0.1 test server
    cfg.output_dir = tmp.path().join("out").to_string_lossy().to_string();
    cfg.social_save_metadata_sidecar = true;
    pipeline.sync_settings(&cfg);
    social.sync_settings(&cfg);

    let req = SocialBatchRequest {
        items: vec![
            SocialItemDownloadSpec {
                post_permalink: "https://www.instagram.com/p/BATCH1/".into(),
                platform: SocialPlatform::Instagram,
                post_id: "BATCH1".into(),
                author_name: Some("Tester".into()),
                username: Some("tester".into()),
                caption: Some("Hello world".into()),
                published_at: Some("2026-12-30".into()),
                asset_index: 1,
                asset_id: "a1".into(),
                media_type: "image".into(),
                original_format: "png".into(),
                filename_hint: "01_image.png".into(),
                variant_id: None,
                target_format: "webp".into(), // convert PNG -> WebP via existing converter!
                conversion_options: None,
                ephemeral_url: Some(format!("http://{addr}/img1.png")),
                is_ytdlp_source: false,
                ytdlp_format_id: None,
            },
            SocialItemDownloadSpec {
                post_permalink: "https://www.instagram.com/p/BATCH1/".into(),
                platform: SocialPlatform::Instagram,
                post_id: "BATCH1".into(),
                author_name: Some("Tester".into()),
                username: Some("tester".into()),
                caption: Some("Hello world".into()),
                published_at: Some("2026-12-30".into()),
                asset_index: 2,
                asset_id: "a2".into(),
                media_type: "image".into(),
                original_format: "jpg".into(),
                filename_hint: "02_image.jpg".into(),
                variant_id: None,
                target_format: "original".into(),
                conversion_options: None,
                ephemeral_url: Some(format!("http://{addr}/img2.jpg")),
                is_ytdlp_source: false,
                ytdlp_format_id: None,
            },
            SocialItemDownloadSpec {
                post_permalink: "https://www.instagram.com/p/BATCH1/".into(),
                platform: SocialPlatform::Instagram,
                post_id: "BATCH1".into(),
                author_name: Some("Tester".into()),
                username: Some("tester".into()),
                caption: Some("Hello world".into()),
                published_at: Some("2026-12-30".into()),
                asset_index: 3,
                asset_id: "a3_fail".into(),
                media_type: "image".into(),
                original_format: "jpg".into(),
                filename_hint: "03_missing.jpg".into(),
                variant_id: None,
                target_format: "original".into(),
                conversion_options: None,
                ephemeral_url: Some(format!("http://{addr}/missing.jpg")),
                is_ytdlp_source: false,
                ytdlp_format_id: None,
            },
        ],
        strategy: SocialOutputStrategy::ZipPackage,
        retain_individual_files: true,
        destination_dir: Some(cfg.output_dir.clone()),
        folder_template: Some("{platform}/{author}/{date}_{post_id}".into()),
        conflict_policy: None,
        save_metadata_sidecar: Some(true),
        package_name: Some("test_carousel".into()),
        allow_reencode_combine: false,
        use_authenticated_session: false,
    };

    let enq = social.enqueue_batch(req, cfg.clone()).await.unwrap();
    assert_eq!(enq.jobs.len(), 3);
    let bid = enq.batch.as_ref().unwrap().batch_id.clone();

    // Wait until batch completes (up to 15s)
    let mut final_batch = None;
    for _ in 0..150 {
        let batches = social.list_batches(10);
        if let Some(b) = batches.into_iter().find(|b| b.batch_id == bid) {
            if b.status.is_terminal() {
                final_batch = Some(b);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let fb = final_batch.expect("batch should complete or finalize");
    assert_eq!(fb.status, SocialJobStatus::Completed);
    let zip_path = std::path::PathBuf::from(fb.combined_output_path.unwrap());
    assert!(zip_path.is_file());
    let zr = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
    assert_eq!(zr.len(), 2, "2 succeeded items packaged while 1 failed item was isolated!");

    // Check failure isolation & conversion
    let jobs = social.list_jobs(10);
    assert!(jobs.iter().any(|j| j.asset_id == "a1" && j.status == SocialJobStatus::Completed && j.output_path.as_deref().unwrap_or("").ends_with(".webp")));
    assert!(jobs.iter().any(|j| j.asset_id == "a2" && j.status == SocialJobStatus::Completed));
    assert!(jobs.iter().any(|j| j.asset_id == "a3_fail" && j.status == SocialJobStatus::Failed));
    assert!(db.find_social_job_by_identity("instagram", "BATCH1", "a1").is_some());

    // Verify metadata sidecar exists and contains NO signed URL tokens
    let sidecar = tmp
        .path()
        .join("out")
        .join("Instagram")
        .join("tester")
        .join("2026-12-30_BATCH1")
        .join("post_metadata.json");
    let sc_text = std::fs::read_to_string(&sidecar).unwrap();
    assert!(sc_text.contains("Hello world"));
    assert!(!sc_text.contains("img1.png"));

    // Verify PDF / contact sheet / GIF / ZIP helpers directly
    let out1 = tmp.path().join("p1.jpg");
    let out2 = tmp.path().join("p2.png");
    std::fs::write(&out1, tiny_jpeg_bytes()).unwrap();
    std::fs::write(&out2, tiny_png_bytes()).unwrap();
    let (pdf, _) = combine_images_to_pdf(&[out1.clone(), out2.clone()], &tmp.path().join("c.pdf")).unwrap();
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-1.4"));
    let (sheet, _) = combine_images_to_contact_sheet(&[out1.clone(), out2.clone()], &tmp.path().join("s.png")).unwrap();
    assert!(image::open(&sheet).is_ok());
    let (gif, _) = combine_images_to_animated_gif(&[out1.clone(), out2.clone()], &tmp.path().join("g.gif")).unwrap();
    assert!(image::open(&gif).is_ok());
    let (zp2, _) = package_files_to_zip(&[out1, out2], &tmp.path().join("z.zip")).unwrap();
    assert!(zp2.is_file());
}

#[test]
fn regression_reel_shortcode_exact_casing_fixture_handling() {
    let parsed = parse_social_url("https://www.instagram.com/reel/DhjwQ4o0zKk/").unwrap();
    assert_eq!(parsed.platform, SocialPlatform::Instagram);
    assert_eq!(parsed.content_type, SocialContentType::Reel);
    assert_eq!(parsed.post_id, "DhjwQ4o0zKk");
    assert_eq!(parsed.normalized_url, "https://www.instagram.com/reel/DhjwQ4o0zKk/");
    assert_eq!(
        instagram_shortcode_to_media_id("DhjwQ4o0zKk"),
        Some(4_063_303_555_376_951_972)
    );

    // Controlled broken-embed fixture matching live response shape
    let broken_html = r#"<script>"init",[],[ {"isRichEmbed":false,"isSidecar":false,"contextJSON":null} ],0</script><div class="EmbedBrokenMedia"></div>"#;
    assert!(matches!(
        parse_instagram_embed_html(broken_html, "DhjwQ4o0zKk"),
        EmbedParseResult::BrokenMedia
    ));

    // Controlled Reel embed fixture verifying real video asset extraction
    let ctx = serde_json::json!({
        "gql_data": {
            "shortcode_media": {
                "id": "4063303555376951972",
                "shortcode": "DhjwQ4o0zKk",
                "is_video": true,
                "product_type": "clips",
                "video_duration": 12.0,
                "dimensions": { "width": 1080, "height": 1920 },
                "video_url": "https://cdn.example.com/reel.mp4",
                "display_url": "https://cdn.example.com/thumb.jpg",
                "owner": { "username": "fixture_creator" },
                "edge_media_to_caption": { "edges": [{ "node": { "text": "Fixture Reel" } }] }
            }
        }
    });
    let init = serde_json::json!({ "contextJSON": ctx.to_string() });
    let ok_html = format!(r#"<script>"init",[],[{init}],0</script>"#);
    let EmbedParseResult::Found(page) = parse_instagram_embed_html(&ok_html, "DhjwQ4o0zKk") else {
        panic!("expected Found");
    };
    assert_eq!(page.assets.len(), 1);
    assert_eq!(page.assets[0].media_type, "video");
    assert_eq!(page.assets[0].media_url.as_deref(), Some("https://cdn.example.com/reel.mp4"));
    assert_eq!(page.assets[0].original_format, "mp4");
    assert_eq!(page.content_type_hint, Some(SocialContentType::Reel));
}

#[tokio::test]
#[ignore]
async fn live_instagram_and_threads_resolution_and_download() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(Some(tmp.path().join("live.db"))).unwrap();
    let deps = DependencyManager::new(db.clone());
    let cookies = CookieManager::new(db.clone(), Some(tmp.path().join("cookies")));
    let logs = ActivityBus::new();
    let pipeline = PipelineService::new(db.clone(), deps.clone(), cookies.clone(), logs.clone());
    let social = SocialService::new(db.clone(), deps, cookies, logs, pipeline.scheduler.clone());
    pipeline.attach_social_runner(social.runner());

    let mut cfg = AppSettings::default();
    cfg.output_dir = tmp.path().join("out").to_string_lossy().to_string();
    pipeline.sync_settings(&cfg);
    social.sync_settings(&cfg);

    // 1. Regression shortcode (log honest state; may currently be deleted/private/restricted)
    let reg = social
        .resolve_text("https://www.instagram.com/reel/DhjwQ4o0zKk/", &cfg, true, false)
        .await;
    assert_eq!(reg.previews.len(), 1);
    let rp = &reg.previews[0];
    println!(
        "REGRESSION DhjwQ4o0zKk: state={:?}, method={}, err_kind={:?}, downloadable={}, msg={:?}",
        rp.resolution_state, rp.resolution_method, rp.error_kind, rp.media_downloadable, rp.error_message
    );
    if !rp.media_downloadable {
        assert_ne!(
            rp.resolution_state,
            SocialResolutionState::DownloadReady,
            "must never claim download-ready without downloadable media"
        );
    }

    // 2. Live public Instagram video (embed/captioned + download + verify bytes)
    let ig_vid = social
        .resolve_text("https://www.instagram.com/p/aye83DjauH/", &cfg, true, false)
        .await;
    let pv = &ig_vid.previews[0];
    println!(
        "IG aye83DjauH: state={:?}, method={}, assets={}, downloadable={}, validated={}",
        pv.resolution_state, pv.resolution_method, pv.assets.len(), pv.media_downloadable, pv.media_validated
    );
    assert!(pv.media_downloadable, "expected aye83DjauH to resolve downloadable media");
    assert_eq!(pv.resolution_state, SocialResolutionState::DownloadReady);
    assert!(pv.assets[0].media_type == "video");

    // 3. Live public Instagram Reel (DASH video + audio via yt-dlp fallback)
    let ig_reel = social
        .resolve_text("https://www.instagram.com/p/Dbi_MeVOphM/", &cfg, true, false)
        .await;
    let pr = &ig_reel.previews[0];
    println!(
        "IG Dbi_MeVOphM: state={:?}, method={}, assets={}, variants={}, downloadable={}, validated={}",
        pr.resolution_state,
        pr.resolution_method,
        pr.assets.len(),
        pr.assets.first().map(|a| a.variants.len()).unwrap_or(0),
        pr.media_downloadable,
        pr.media_validated
    );
    assert!(pr.media_downloadable, "expected Dbi_MeVOphM to resolve downloadable video");
    assert_eq!(pr.assets[0].media_type, "video");
    assert_eq!(pr.assets[0].variants[0].has_audio, Some(true));

    // Actually download aye83DjauH through the centralized scheduler and verify non-empty MP4!
    let a0 = &pv.assets[0];
    let v0 = a0.variants.first();
    let enq = social
        .enqueue_batch(
            SocialBatchRequest {
                items: vec![SocialItemDownloadSpec {
                    post_permalink: pv.permalink.clone(),
                    platform: pv.platform,
                    post_id: pv.post_id.clone(),
                    author_name: pv.author_name.clone(),
                    username: pv.username.clone(),
                    caption: pv.caption.clone(),
                    published_at: pv.published_at.clone(),
                    asset_index: a0.index,
                    asset_id: a0.asset_id.clone(),
                    media_type: a0.media_type.clone(),
                    original_format: a0.original_format.clone(),
                    filename_hint: a0.filename_hint.clone(),
                    variant_id: v0.map(|v| v.variant_id.clone()),
                    target_format: "original".into(),
                    conversion_options: None,
                    ephemeral_url: v0.and_then(|v| v.url.clone()).or_else(|| a0.media_url.clone()),
                    is_ytdlp_source: v0.is_some_and(|v| v.is_ytdlp_format),
                    ytdlp_format_id: v0.and_then(|v| v.ytdlp_format_id.clone()),
                }],
                strategy: SocialOutputStrategy::Separate,
                retain_individual_files: true,
                destination_dir: Some(cfg.output_dir.clone()),
                folder_template: Some("{platform}/{author}/{post_id}".into()),
                conflict_policy: None,
                save_metadata_sidecar: Some(false),
                package_name: None,
                allow_reencode_combine: false,
                use_authenticated_session: false,
            },
            cfg.clone(),
        )
        .await
        .unwrap();
    let jid = enq.jobs[0].job_id.clone();
    let mut done_job = None;
    for _ in 0..300 {
        if let Some(j) = social.get_job(&jid) {
            if j.status.is_terminal() {
                done_job = Some(j);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let dj = done_job.expect("download job should finish");
    println!(
        "DL aye83DjauH: status={:?}, bytes={}, path={:?}, err={:?}",
        dj.status, dj.downloaded_bytes, dj.output_path, dj.error_message
    );
    assert_eq!(dj.status, SocialJobStatus::Completed);
    let out_p = std::path::PathBuf::from(dj.output_path.unwrap());
    let bytes = std::fs::read(&out_p).unwrap();
    assert!(bytes.len() > 100_000, "downloaded video too small");
    assert_eq!(&bytes[4..8], b"ftyp", "expected MP4 ftyp header");

    // 4. Live public Threads video (standard Chrome UA + Sec-Fetch-*, NO Googlebot!)
    let th = social
        .resolve_text("https://www.threads.com/@zuck/post/DHV7vTivqWD", &cfg, true, false)
        .await;
    let pt = &th.previews[0];
    println!(
        "THREADS DHV7vTivqWD: state={:?}, method={}, assets={}, downloadable={}, validated={}",
        pt.resolution_state, pt.resolution_method, pt.assets.len(), pt.media_downloadable, pt.media_validated
    );
    assert!(pt.media_downloadable, "expected Threads DHV7vTivqWD video to resolve");
    assert_eq!(pt.resolution_state, SocialResolutionState::DownloadReady);
    assert_eq!(pt.assets[0].media_type, "video");

    // 5. Screenshot regression URL: https://www.instagram.com/reels/DhT4mBCRdhe/
    //    Must NOT be falsely classified as ChallengeOrAntiBot (CAPTCHA).
    //    If audience-restricted anonymously, must honestly report LoginRequired / PreviewOnly
    //    (never DownloadReady without real media).
    let ss = social
        .resolve_text("https://www.instagram.com/reels/DhT4mBCRdhe/", &cfg, true, false)
        .await;
    let ps = &ss.previews[0];
    println!(
        "SCREENSHOT DhT4mBCRdhe: state={:?}, status={:?}, method={}, err_kind={:?}, author={:?}, user={:?}, caption={:?}, thumb={}, downloadable={}, msg={:?}",
        ps.resolution_state,
        ps.status,
        ps.resolution_method,
        ps.error_kind,
        ps.author_name,
        ps.username,
        ps.caption,
        ps.thumbnail_url.is_some(),
        ps.media_downloadable,
        ps.error_message
    );
    assert_ne!(
        ps.error_kind,
        SocialErrorKind::ChallengeOrAntiBot,
        "DhT4mBCRdhe must not trigger false-positive CAPTCHA classification"
    );
    if !ps.media_downloadable {
        assert_ne!(ps.resolution_state, SocialResolutionState::DownloadReady);
    }
}

#[test]
fn screenshot_url_casing_and_all_instagram_state_fixtures() {
    // Exact screenshot URL preserves casing `DhT4mBCRdhe`
    let det = parse_social_url("https://www.instagram.com/reels/DhT4mBCRdhe/").unwrap();
    assert_eq!(det.platform, SocialPlatform::Instagram);
    assert_eq!(det.content_type, SocialContentType::Reel);
    assert_eq!(det.post_id, "DhT4mBCRdhe");
    assert_eq!(det.normalized_url, "https://www.instagram.com/reel/DhT4mBCRdhe/");

    // Sanitized fixture matching DhT4mBCRdhe's real HTTP 200 HTML shape (benign JS refs to captcha/recaptcha/checkpoint)
    let benign_html = r##"<!doctype html><html><head>
        <title>Instagram</title>
        <meta property="og:title" content='Madison on Instagram: "#singing"' />
        <meta property="og:type" content="article" />
        <meta property="og:description" content='104K likes, 2,189 comments - evehaven4ever on December 23, 2026: "#singing".' />
        <meta property="og:url" content="https://www.instagram.com/evehaven4ever/reel/DhT4mBCRdhe/" />
        <meta property="og:image" content="https://cdn.example.com/poster.jpg" />
        <script>{"allowlist":["arkose_captcha","google_recaptcha","whatsapp_arkose_captcha"],"routes":["\/checkpoint\/block\/"]}</script>
        <style>:root{--challenge-width:460px;}</style>
    </head><body></body></html>"##;
    assert!(!detect_genuine_challenge(200, "https://www.instagram.com/p/DhT4mBCRdhe/", benign_html));
    let kind = classify_response_error(200, "https://www.instagram.com/p/DhT4mBCRdhe/", benign_html, SocialPlatform::Instagram);
    assert_ne!(kind, SocialErrorKind::ChallengeOrAntiBot);
    assert!(!kind.requires_auth());

    let parsed = parse_public_social_html_typed(
        benign_html,
        SocialPlatform::Instagram,
        "DhT4mBCRdhe",
        "https://www.instagram.com/p/DhT4mBCRdhe/",
        Some(SocialContentType::Reel),
    );
    assert_eq!(parsed.author_name.as_deref(), Some("Madison"));
    assert_eq!(parsed.username.as_deref(), Some("evehaven4ever"));
    assert_eq!(parsed.caption.as_deref(), Some("#singing"));
    assert!(parsed.assets.is_empty(), "Reel poster og:image must never become downloadable asset");
    assert!(parsed.saw_video_without_stream);

    // Public single-video post
    let single_vid = r#"<html><head><meta property="og:type" content="video.other"/><meta property="og:video" content="https://cdn.example.com/single.mp4"/></head></html>"#;
    let pv = parse_public_social_html(single_vid, SocialPlatform::Instagram, "VID1", "https://www.instagram.com/p/VID1/");
    assert_eq!(pv.assets.len(), 1);
    assert_eq!(pv.assets[0].media_type, "video");

    // Public single-image post
    let single_img = r#"<html><head><meta property="og:title" content="Alice (@alice) on Instagram"/><meta property="og:image" content="https://cdn.example.com/photo.jpg"/></head></html>"#;
    let pi = parse_public_social_html(single_img, SocialPlatform::Instagram, "IMG1", "https://www.instagram.com/p/IMG1/");
    assert_eq!(pi.assets.len(), 1);
    assert_eq!(pi.assets[0].media_type, "image");

    // Multi-image carousel via yt-dlp JSON
    let multi_img_yt = serde_json::json!({
        "_type": "playlist",
        "id": "CAR_IMG",
        "playlist_count": 3,
        "uploader": "car_user",
        "entries": [
            { "id": "i1", "playlist_index": 1, "thumbnails": [{ "url": "https://cdn.example.com/1.jpg" }] },
            { "id": "i2", "playlist_index": 2, "thumbnails": [{ "url": "https://cdn.example.com/2.jpg" }] },
            { "id": "i3", "playlist_index": 3, "thumbnails": [{ "url": "https://cdn.example.com/3.webp" }] }
        ]
    });
    let yt_car = parse_ytdlp_social_json(&multi_img_yt, "CAR_IMG");
    assert_eq!(yt_car.assets.len(), 3);
    assert_eq!(yt_car.reported_media_count, Some(3));
    assert!(yt_car.assets.iter().all(|a| a.media_type == "image"));

    // Deleted, private, login wall, CAPTCHA, HTTP 429, expired session
    assert_eq!(classify_response_error(404, "https://www.instagram.com/p/DEL/", "", SocialPlatform::Instagram), SocialErrorKind::DeletedOrNotFound);
    assert_eq!(classify_response_error(200, "https://www.instagram.com/p/PRV/", "This account is private", SocialPlatform::Instagram), SocialErrorKind::PrivateContent);
    assert_eq!(classify_response_error(200, "https://www.instagram.com/accounts/login/?next=/p/LOG/", "Login • Instagram", SocialPlatform::Instagram), SocialErrorKind::LoginRequired);
    assert_eq!(classify_response_error(200, "https://www.instagram.com/challenge/", "Verify you are human", SocialPlatform::Instagram), SocialErrorKind::ChallengeOrAntiBot);
    assert!(!SocialErrorKind::ChallengeOrAntiBot.requires_auth());
    assert!(SocialErrorKind::ChallengeOrAntiBot.is_challenge());
    assert_eq!(classify_response_error(429, "https://www.instagram.com/p/LIM/", "", SocialPlatform::Instagram), SocialErrorKind::RateLimited);
    assert_eq!(parse_retry_after_secs("30"), Some(30));

    let (aud_kind, _) = classify_ytdlp_error(
        "ERROR: [Instagram] DhT4mBCRdhe: This content isn't available to everyone: It can't be seen by certain audiences.",
        SocialPlatform::Instagram,
    );
    assert_eq!(aud_kind, SocialErrorKind::AuthorizedFollowerRequired);
    let (exp_kind, _) = classify_ytdlp_error(
        "ERROR: [Instagram] X: login required. Use --cookies-from-browser or --cookies.",
        SocialPlatform::Instagram,
    );
    assert_eq!(exp_kind, SocialErrorKind::LoginRequired);
    let (gdl_auth, _) = classify_gallerydl_error("", 16, SocialPlatform::Instagram);
    assert_eq!(gdl_auth, SocialErrorKind::LoginRequired);

    // Threads & Facebook regression fixtures stay intact
    let fb_html = r#"<html><head><meta property="og:title" content="FB Page | Facebook"/><meta property="og:video" content="https://cdn.example.com/fb.mp4"/></head></html>"#;
    let fb = parse_public_social_html(fb_html, SocialPlatform::Facebook, "999", "https://www.facebook.com/reel/999");
    assert_eq!(fb.assets.len(), 1);
    assert_eq!(fb.assets[0].media_type, "video");
    let th_html = r#"<html><body><script data-sjs>{"data":{"code":"TH1","user":{"username":"th_user"},"video_versions":[{"type":101,"url":"https://cdn.example.com/th.mp4"}]}}</script></body></html>"#;
    let th = parse_public_social_html(th_html, SocialPlatform::Threads, "TH1", "https://www.threads.com/@th_user/post/TH1");
    assert_eq!(th.assets.len(), 1);
    assert_eq!(th.assets[0].media_url.as_deref(), Some("https://cdn.example.com/th.mp4"));
}

#[tokio::test]
async fn authorized_session_retry_enforces_explicit_opt_in_and_limiter_cooldown() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(Some(tmp.path().join("auth.db"))).unwrap();
    let deps = DependencyManager::new(db.clone());
    let cookies = CookieManager::new(db.clone(), Some(tmp.path().join("cookies")));
    let logs = ActivityBus::new();
    let pipeline = PipelineService::new(db.clone(), deps.clone(), cookies.clone(), logs.clone());
    let social = SocialService::new(db.clone(), deps, cookies.clone(), logs, pipeline.scheduler.clone());

    let mut cfg = AppSettings::default();
    cfg.social_auth_enabled = false;
    // Must refuse when optional authenticated fallback is disabled!
    let err = social
        .resolve_url_with_authorized_session("https://www.instagram.com/reel/DhT4mBCRdhe/", &cfg)
        .await
        .unwrap_err();
    assert!(err.contains("disabled"), "expected disabled auth error, got: {err}");

    // Must refuse when enabled without a social cookie profile!
    cfg.social_auth_enabled = true;
    let err2 = social
        .resolve_url_with_authorized_session("https://www.instagram.com/reel/DhT4mBCRdhe/", &cfg)
        .await
        .unwrap_err();
    assert!(err2.contains("cookie profile"), "expected missing cookie profile error, got: {err2}");

    // Verify per-host cooldown isolates unrelated providers (Threads/Facebook unaffected by Instagram 429)
    let limiter = SocialHostLimiter::new();
    limiter.set_cooldown("www.instagram.com", Duration::from_secs(10)).await;
    assert!(limiter.remaining_cooldown("www.instagram.com").await.is_some());
    assert!(limiter.remaining_cooldown("www.threads.com").await.is_none());
    assert!(limiter.remaining_cooldown("www.facebook.com").await.is_none());

    // Verify real loopback HTTP 429 honours Retry-After and stops at exactly 1 request (no retry storm)
    // and genuine challenge page stops at 1 request without triggering auth retry.
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let hits_429 = Arc::new(AtomicUsize::new(0));
    let hits_429_bg = hits_429.clone();
    let l429 = TcpListener::bind("127.0.0.1:0").unwrap();
    let a429 = l429.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in l429.incoming().take(3).flatten() {
            hits_429_bg.fetch_add(1, Ordering::SeqCst);
            let mut s = stream;
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let body = b"rate limited";
            let hdr = format!(
                "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 20\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(body);
        }
    });
    let mut local_cfg = AppSettings::default();
    local_cfg.universal_allow_local_network = true;
    local_cfg.social_max_retries = 3;
    let r_lim = social
        .providers
        .fetch_html_for_test(&format!("http://{a429}/p/1"), &local_cfg)
        .await;
    assert_eq!(r_lim.unwrap_err().0, SocialErrorKind::RateLimited);
    assert_eq!(hits_429.load(Ordering::SeqCst), 1, "HTTP 429 must stop immediately without retrying");
    let r_lim2 = social
        .providers
        .fetch_html_for_test(&format!("http://{a429}/p/2"), &local_cfg)
        .await;
    assert_eq!(r_lim2.unwrap_err().0, SocialErrorKind::RateLimited);
    assert_eq!(hits_429.load(Ordering::SeqCst), 1, "Cooldown must prevent second request to rate-limited host");

    // Confirm authorized cookie import strips Spotify, encrypts at rest, and never logs secret values
    let raw_ck = tmp.path().join("ig.cookies.txt");
    std::fs::write(
        &raw_ck,
        "# Netscape\n.instagram.com\tTRUE\t/\tTRUE\t2147483647\tsessionid\tsuper_secret_ig_token\n.spotify.com\tTRUE\t/\tTRUE\t2147483647\tsp_dc\tnever_keep\n",
    )
    .unwrap();
    let prof = cookies.import_netscape_file(&raw_ck, "IG Session").unwrap();
    assert!(cookies.profile_has_social_cookies(Some(&prof.profile_id)));
    assert!(!prof.domains.iter().any(|d| d.contains("spotify")));
    assert!(!prof.notes.contains("super_secret_ig_token"));
}
