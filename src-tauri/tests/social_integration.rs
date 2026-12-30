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
    classify_response_error, parse_public_social_html,
};
use intense_media_downloader_lib::social::service::{render_social_folder, SocialService};
use intense_media_downloader_lib::social::url::{extract_social_urls_from_text, parse_social_url};
use intense_media_downloader_lib::social::{
    SocialBatchRequest, SocialContentType, SocialErrorKind, SocialItemDownloadSpec,
    SocialJobStatus, SocialOutputStrategy, SocialPlatform,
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
