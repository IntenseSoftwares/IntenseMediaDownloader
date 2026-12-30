//! Pure-Rust public HTML & structured-data parser for Instagram, Threads, and Facebook.
//!
//! Parses only standard public HTML returned to normal requests (no crawler/Googlebot impersonation):
//! - Open Graph (`og:*`)
//! - Twitter Card (`twitter:*`)
//! - JSON-LD (`<script type="application/ld+json">`)
//! - Public inline JSON payloads containing sidecar/carousel/media nodes
//!   (modeled after Instaloader's `Post` + `PostSidecarNode` structure).
//!
//! Also classifies HTTP responses and page contents honestly so rate limits (429),
//! parser errors, and deleted pages are NEVER falsely flagged as login requirements.

use crate::social::{
    SocialContentType, SocialErrorKind, SocialMediaAsset, SocialMediaVariant, SocialPlatform,
};
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;
use std::collections::HashSet;

static ISO_DURATION_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d+)?)S)?$").unwrap());

static HANDLE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\(@([A-Za-z0-9_.]+)\)").unwrap());

#[derive(Debug, Default)]
pub struct ParsedPublicPage {
    pub title: Option<String>,
    pub caption: Option<String>,
    pub author_name: Option<String>,
    pub username: Option<String>,
    pub profile_image_url: Option<String>,
    pub published_at: Option<String>,
    pub canonical_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub content_type_hint: Option<SocialContentType>,
    pub reported_media_count: Option<usize>,
    pub assets: Vec<SocialMediaAsset>,
    pub warnings: Vec<String>,
}

pub fn parse_public_social_html(
    html: &str,
    platform: SocialPlatform,
    post_id: &str,
    final_url: &str,
) -> ParsedPublicPage {
    let mut page = ParsedPublicPage::default();
    let doc = Html::parse_document(html);

    // 1. Canonical link & title
    if let Ok(sel) = Selector::parse("link[rel='canonical'][href]") {
        if let Some(el) = doc.select(&sel).next() {
            page.canonical_url = el.value().attr("href").map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        }
    }
    if let Ok(sel) = Selector::parse("title") {
        if let Some(el) = doc.select(&sel).next() {
            let t = el.text().collect::<String>().trim().to_string();
            if !t.is_empty() {
                page.title = Some(t);
            }
        }
    }

    // 2. Open Graph & Twitter Card meta tags
    let mut og_video: Option<String> = None;
    let mut og_video_w: Option<u32> = None;
    let mut og_video_h: Option<u32> = None;
    let mut og_video_type: Option<String> = None;
    let mut og_image: Option<String> = None;
    let mut og_image_w: Option<u32> = None;
    let mut og_image_h: Option<u32> = None;
    let mut og_title: Option<String> = None;
    let mut og_desc: Option<String> = None;
    let mut og_type: Option<String> = None;
    let mut tw_image: Option<String> = None;
    let mut tw_stream: Option<String> = None;
    let mut tw_title: Option<String> = None;
    let mut tw_desc: Option<String> = None;

    if let Ok(meta_sel) = Selector::parse("meta") {
        for el in doc.select(&meta_sel) {
            let content = match el.value().attr("content").map(str::trim).filter(|s| !s.is_empty()) {
                Some(c) => c,
                None => continue,
            };
            let key = el
                .value()
                .attr("property")
                .or_else(|| el.value().attr("name"))
                .unwrap_or("")
                .to_lowercase();
            match key.as_str() {
                "og:title" => og_title = Some(content.to_string()),
                "og:description" | "description" => {
                    if og_desc.is_none() || key == "og:description" {
                        og_desc = Some(content.to_string());
                    }
                }
                "og:type" => og_type = Some(content.to_lowercase()),
                "og:url" => {
                    if page.canonical_url.is_none() {
                        page.canonical_url = Some(content.to_string());
                    }
                }
                "og:image:secure_url" | "og:image" => {
                    if is_http_url(content) && (og_image.is_none() || key == "og:image:secure_url") {
                        og_image = Some(content.to_string());
                    }
                }
                "og:image:width" => og_image_w = content.parse::<u32>().ok(),
                "og:image:height" => og_image_h = content.parse::<u32>().ok(),
                "og:video:secure_url" | "og:video:url" | "og:video" => {
                    if is_http_url(content) && (og_video.is_none() || key == "og:video:secure_url") {
                        og_video = Some(content.to_string());
                    }
                }
                "og:video:width" => og_video_w = content.parse::<u32>().ok(),
                "og:video:height" => og_video_h = content.parse::<u32>().ok(),
                "og:video:type" => og_video_type = Some(content.to_lowercase()),
                "twitter:title" => tw_title = Some(content.to_string()),
                "twitter:description" => tw_desc = Some(content.to_string()),
                "twitter:image" => {
                    if is_http_url(content) {
                        tw_image = Some(content.to_string());
                    }
                }
                "twitter:player:stream" => {
                    if is_http_url(content) {
                        tw_stream = Some(content.to_string());
                    }
                }
                _ => {}
            }
        }
    }

    page.thumbnail_url = og_image.clone().or_else(|| tw_image.clone());
    let raw_title = og_title.or(tw_title).or_else(|| page.title.clone());
    let raw_desc = og_desc.or(tw_desc);
    if let Some(ref t) = raw_title {
        if let Some(caps) = HANDLE_RE.captures(t) {
            page.username = Some(caps[1].to_string());
        }
        if page.author_name.is_none() && !is_generic_platform_title(t, platform) {
            page.author_name = clean_author_from_title(t, platform);
        }
    }
    if let Some(ref d) = raw_desc {
        if !is_generic_platform_description(d) {
            page.caption = Some(clean_social_caption(d, platform));
        }
    }
    if og_type.as_deref().is_some_and(|t| t.contains("video")) {
        page.content_type_hint = Some(SocialContentType::Video);
    }

    let mut seen_urls = HashSet::new();

    // 3. JSON-LD structured data (<script type="application/ld+json">)
    if let Ok(ld_sel) = Selector::parse("script[type='application/ld+json']") {
        for el in doc.select(&ld_sel) {
            let txt = el.text().collect::<String>();
            if let Ok(val) = serde_json::from_str::<Value>(txt.trim()) {
                extract_from_jsonld(&val, post_id, &mut page, &mut seen_urls);
            }
        }
    }

    // 4. Publicly returned inline JSON scripts (carousel/sidecar/video nodes present in normal HTML)
    if let Ok(json_sel) = Selector::parse("script[type='application/json'], script:not([src])") {
        for el in doc.select(&json_sel) {
            let txt = el.text().collect::<String>();
            let trimmed = txt.trim();
            if trimmed.len() < 40 || trimmed.len() > 6 * 1024 * 1024 {
                continue;
            }
            if !(trimmed.contains("edge_sidecar_to_children")
                || trimmed.contains("carousel_media")
                || trimmed.contains("video_versions")
                || trimmed.contains("image_versions2")
                || trimmed.contains("playable_url")
                || trimmed.contains("all_subattachments")
                || trimmed.contains("display_url"))
            {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                extract_from_public_json_tree(&val, platform, post_id, &mut page, &mut seen_urls, 0);
            } else if let Some(val) = try_extract_embedded_json_object(trimmed) {
                extract_from_public_json_tree(&val, platform, post_id, &mut page, &mut seen_urls, 0);
            }
        }
    }

    // 5. Fallback to OG / Twitter video or image ONLY if structured scripts yielded no assets
    if page.assets.is_empty() {
        if let Some(vid_url) = og_video.or(tw_stream) {
            let fmt = infer_format_from_url_or_mime(&vid_url, og_video_type.as_deref(), "mp4");
            let res_lbl = format_dims(og_video_w, og_video_h);
            page.assets.push(SocialMediaAsset {
                index: 1,
                asset_id: format!("{post_id}_1"),
                media_type: "video".to_string(),
                thumbnail_url: page.thumbnail_url.clone(),
                media_url: Some(vid_url.clone()),
                width: og_video_w,
                height: og_video_h,
                duration_seconds: None,
                resolution_label: res_lbl.clone(),
                filesize_bytes: None,
                original_format: fmt.clone(),
                filename_hint: format!("01_video.{fmt}"),
                variants: vec![SocialMediaVariant {
                    variant_id: "og_video".to_string(),
                    label: res_lbl.unwrap_or_else(|| "Original Video".to_string()),
                    url: Some(vid_url),
                    format: Some(fmt),
                    width: og_video_w,
                    height: og_video_h,
                    bitrate_kbps: None,
                    filesize_bytes: None,
                    has_audio: None,
                    video_codec: None,
                    audio_codec: None,
                    is_ytdlp_format: false,
                    ytdlp_format_id: None,
                }],
                downloadable: true,
                unavailable_reason: None,
            });
            if page.content_type_hint.is_none() {
                page.content_type_hint = Some(SocialContentType::Video);
            }
        } else if let Some(img_url) = og_image.or(tw_image) {
            // Skip obvious generic platform logo images (e.g. static.cdninstagram.com/rsrc.php)
            if !is_generic_logo_url(&img_url) {
                let fmt = infer_format_from_url_or_mime(&img_url, None, "jpg");
                let res_lbl = format_dims(og_image_w, og_image_h);
                page.assets.push(SocialMediaAsset {
                    index: 1,
                    asset_id: format!("{post_id}_1"),
                    media_type: "image".to_string(),
                    thumbnail_url: Some(img_url.clone()),
                    media_url: Some(img_url.clone()),
                    width: og_image_w,
                    height: og_image_h,
                    duration_seconds: None,
                    resolution_label: res_lbl.clone(),
                    filesize_bytes: None,
                    original_format: fmt.clone(),
                    filename_hint: format!("01_image.{fmt}"),
                    variants: vec![SocialMediaVariant {
                        variant_id: "og_image".to_string(),
                        label: res_lbl.unwrap_or_else(|| "Original Image".to_string()),
                        url: Some(img_url),
                        format: Some(fmt),
                        width: og_image_w,
                        height: og_image_h,
                        bitrate_kbps: None,
                        filesize_bytes: None,
                        has_audio: None,
                        video_codec: None,
                        audio_codec: None,
                        is_ytdlp_format: false,
                        ytdlp_format_id: None,
                    }],
                    downloadable: true,
                    unavailable_reason: None,
                });
                if page.content_type_hint.is_none() {
                    page.content_type_hint = Some(SocialContentType::Image);
                }
            }
        }
    }

    // Re-index cleanly
    for (i, a) in page.assets.iter_mut().enumerate() {
        a.index = i + 1;
        if a.filename_hint.is_empty() {
            a.filename_hint = format!("{:02}_{}.{}", i + 1, a.media_type, a.original_format);
        }
    }
    if page.assets.len() > 1 {
        page.content_type_hint = Some(if platform == SocialPlatform::Facebook {
            SocialContentType::Album
        } else {
            SocialContentType::Carousel
        });
    }
    if page.canonical_url.is_none() && is_http_url(final_url) {
        page.canonical_url = Some(final_url.to_string());
    }
    page
}

/// Honestly classifies an HTTP status + redirect URL + body snippet into a specific `SocialErrorKind`.
/// NEVER blames login for HTTP 429, network timeouts, or ordinary HTML parser misses!
pub fn classify_response_error(
    status_code: u16,
    final_url: &str,
    body: &str,
    platform: SocialPlatform,
) -> SocialErrorKind {
    if status_code == 429 {
        return SocialErrorKind::RateLimited;
    }
    if status_code == 404 || status_code == 410 {
        return SocialErrorKind::DeletedOrNotFound;
    }
    if status_code >= 500 {
        return SocialErrorKind::NetworkError;
    }

    let url_low = final_url.to_lowercase();
    let body_low = body.to_lowercase();

    // Anti-bot / checkpoint challenges (NEVER bypass!)
    if url_low.contains("/checkpoint")
        || url_low.contains("/challenge")
        || body_low.contains("verify you are human")
        || body_low.contains("enter the characters you see")
        || body_low.contains("captcha")
    {
        return SocialErrorKind::ChallengeOrAntiBot;
    }

    // Explicit rate limiting reported inside HTTP 200/400/403 JSON or HTML
    if body_low.contains("please wait a few minutes before you try again")
        || body_low.contains("rate limit exceeded")
        || body_low.contains("too many requests")
    {
        return SocialErrorKind::RateLimited;
    }

    // Geographic restriction
    if body_low.contains("not available in your country")
        || body_low.contains("geo-restricted")
        || body_low.contains("region restricted")
    {
        return SocialErrorKind::GeoRestricted;
    }

    // Deleted / missing content inside HTTP 200 soft-404
    if body_low.contains("sorry, this page isn't available")
        || body_low.contains("this post has been deleted")
        || body_low.contains("page not found")
        || body_low.contains("the link you followed may be broken")
    {
        return SocialErrorKind::DeletedOrNotFound;
    }

    // Explicit private content
    if body_low.contains("this account is private")
        || body_low.contains("this profile is private")
        || body_low.contains("only followers can see")
        || body_low.contains("follow this account to see")
    {
        return SocialErrorKind::PrivateContent;
    }

    // Genuine login wall redirect or explicit login-required page
    let redirected_to_login = url_low.contains("/accounts/login")
        || url_low.contains("/login.php")
        || url_low.contains("/login/")
        || url_low.ends_with("/login");
    if redirected_to_login
        || body_low.contains("\"require_login\":true")
        || body_low.contains("login • instagram")
        || body_low.contains("you must log in to continue")
        || body_low.contains("log in to facebook to see")
    {
        return SocialErrorKind::LoginRequired;
    }

    if status_code == 401 || status_code == 403 {
        return match platform {
            SocialPlatform::Instagram | SocialPlatform::Threads | SocialPlatform::Facebook => {
                SocialErrorKind::AuthorizedFollowerRequired
            }
        };
    }

    // HTTP 200 public response with no recognized media — parser/extraction limitation, NOT login!
    SocialErrorKind::ParserFailure
}

fn extract_from_jsonld(
    val: &Value,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    match val {
        Value::Array(items) => {
            for item in items {
                extract_from_jsonld(item, post_id, page, seen_urls);
            }
        }
        Value::Object(map) => {
            if let Some(graph) = map.get("@graph") {
                extract_from_jsonld(graph, post_id, page, seen_urls);
            }
            let typ = map
                .get("@type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();

            if let Some(author) = map.get("author") {
                if let Some(obj) = author.as_object() {
                    if page.author_name.is_none() {
                        page.author_name = obj
                            .get("name")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                    }
                    if page.username.is_none() {
                        page.username = obj
                            .get("alternateName")
                            .and_then(|v| v.as_str())
                            .map(|s| s.trim_start_matches('@').to_string());
                    }
                    if page.profile_image_url.is_none() {
                        page.profile_image_url = obj
                            .get("image")
                            .and_then(|v| v.as_str().or_else(|| v.get("url").and_then(|u| u.as_str())))
                            .filter(|u| is_http_url(u))
                            .map(str::to_string);
                    }
                }
            }
            if page.caption.is_none() {
                page.caption = ["articleBody", "caption", "description", "headline"]
                    .iter()
                    .find_map(|k| map.get(*k).and_then(|v| v.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
            }
            if page.published_at.is_none() {
                page.published_at = ["uploadDate", "datePublished", "dateCreated"]
                    .iter()
                    .find_map(|k| map.get(*k).and_then(|v| v.as_str()))
                    .map(str::to_string);
            }
            if page.thumbnail_url.is_none() {
                page.thumbnail_url = map
                    .get("thumbnailUrl")
                    .and_then(|v| v.as_str().or_else(|| v.as_array().and_then(|a| a.first()?.as_str())))
                    .filter(|u| is_http_url(u))
                    .map(str::to_string);
            }

            if typ.contains("videoobject") {
                if let Some(cu) = map.get("contentUrl").and_then(|v| v.as_str()).filter(|u| is_http_url(u)) {
                    if seen_urls.insert(cu.to_string()) {
                        let w = map.get("width").and_then(parse_dim);
                        let h = map.get("height").and_then(parse_dim);
                        let dur = map.get("duration").and_then(|v| v.as_str()).and_then(parse_iso_duration);
                        let fmt = infer_format_from_url_or_mime(cu, map.get("encodingFormat").and_then(|v| v.as_str()), "mp4");
                        let idx = page.assets.len() + 1;
                        let res_lbl = format_dims(w, h);
                        page.assets.push(SocialMediaAsset {
                            index: idx,
                            asset_id: format!("{post_id}_{idx}"),
                            media_type: "video".to_string(),
                            thumbnail_url: map
                                .get("thumbnailUrl")
                                .and_then(|v| v.as_str().or_else(|| v.as_array().and_then(|a| a.first()?.as_str())))
                                .map(str::to_string)
                                .or_else(|| page.thumbnail_url.clone()),
                            media_url: Some(cu.to_string()),
                            width: w,
                            height: h,
                            duration_seconds: dur,
                            resolution_label: res_lbl.clone(),
                            filesize_bytes: None,
                            original_format: fmt.clone(),
                            filename_hint: format!("{idx:02}_video.{fmt}"),
                            variants: vec![SocialMediaVariant {
                                variant_id: format!("ld_v{idx}"),
                                label: res_lbl.unwrap_or_else(|| "Video".to_string()),
                                url: Some(cu.to_string()),
                                format: Some(fmt),
                                width: w,
                                height: h,
                                bitrate_kbps: None,
                                filesize_bytes: None,
                                has_audio: None,
                                video_codec: None,
                                audio_codec: None,
                                is_ytdlp_format: false,
                                ytdlp_format_id: None,
                            }],
                            downloadable: true,
                            unavailable_reason: None,
                        });
                    }
                }
            } else if typ.contains("imageobject") {
                if let Some(cu) = map
                    .get("contentUrl")
                    .or_else(|| map.get("url"))
                    .and_then(|v| v.as_str())
                    .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
                {
                    if seen_urls.insert(cu.to_string()) {
                        let w = map.get("width").and_then(parse_dim);
                        let h = map.get("height").and_then(parse_dim);
                        let fmt = infer_format_from_url_or_mime(cu, map.get("encodingFormat").and_then(|v| v.as_str()), "jpg");
                        let idx = page.assets.len() + 1;
                        let res_lbl = format_dims(w, h);
                        page.assets.push(SocialMediaAsset {
                            index: idx,
                            asset_id: format!("{post_id}_{idx}"),
                            media_type: "image".to_string(),
                            thumbnail_url: Some(cu.to_string()),
                            media_url: Some(cu.to_string()),
                            width: w,
                            height: h,
                            duration_seconds: None,
                            resolution_label: res_lbl.clone(),
                            filesize_bytes: None,
                            original_format: fmt.clone(),
                            filename_hint: format!("{idx:02}_image.{fmt}"),
                            variants: vec![SocialMediaVariant {
                                variant_id: format!("ld_i{idx}"),
                                label: res_lbl.unwrap_or_else(|| "Image".to_string()),
                                url: Some(cu.to_string()),
                                format: Some(fmt),
                                width: w,
                                height: h,
                                bitrate_kbps: None,
                                filesize_bytes: None,
                                has_audio: None,
                                video_codec: None,
                                audio_codec: None,
                                is_ytdlp_format: false,
                                ytdlp_format_id: None,
                            }],
                            downloadable: true,
                            unavailable_reason: None,
                        });
                    }
                }
            }

            // Recurse into image, video, associatedMedia
            for k in ["image", "video", "associatedMedia"] {
                if let Some(sub) = map.get(k) {
                    if let Some(arr) = sub.as_array() {
                        for item in arr {
                            if let Some(s) = item.as_str().filter(|u| is_http_url(u) && !is_generic_logo_url(u)) {
                                if k == "image" && seen_urls.insert(s.to_string()) {
                                    let idx = page.assets.len() + 1;
                                    let fmt = infer_format_from_url_or_mime(s, None, "jpg");
                                    page.assets.push(SocialMediaAsset {
                                        index: idx,
                                        asset_id: format!("{post_id}_{idx}"),
                                        media_type: "image".to_string(),
                                        thumbnail_url: Some(s.to_string()),
                                        media_url: Some(s.to_string()),
                                        width: None,
                                        height: None,
                                        duration_seconds: None,
                                        resolution_label: None,
                                        filesize_bytes: None,
                                        original_format: fmt.clone(),
                                        filename_hint: format!("{idx:02}_image.{fmt}"),
                                        variants: vec![SocialMediaVariant {
                                            variant_id: format!("ld_img{idx}"),
                                            label: "Image".to_string(),
                                            url: Some(s.to_string()),
                                            format: Some(fmt),
                                            width: None,
                                            height: None,
                                            bitrate_kbps: None,
                                            filesize_bytes: None,
                                            has_audio: None,
                                            video_codec: None,
                                            audio_codec: None,
                                            is_ytdlp_format: false,
                                            ytdlp_format_id: None,
                                        }],
                                        downloadable: true,
                                        unavailable_reason: None,
                                    });
                                }
                            } else {
                                extract_from_jsonld(item, post_id, page, seen_urls);
                            }
                        }
                    } else if sub.is_object() {
                        extract_from_jsonld(sub, post_id, page, seen_urls);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Inspects publicly returned `<script type="application/json">` structures inside normal webpage HTML
/// for sidecar / carousel children (`edge_sidecar_to_children`, `carousel_media`, `all_subattachments`).
fn extract_from_public_json_tree(
    val: &Value,
    platform: SocialPlatform,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
    depth: usize,
) {
    if depth > 28 || page.assets.len() >= 100 {
        return;
    }
    match val {
        Value::Array(arr) => {
            for item in arr {
                extract_from_public_json_tree(item, platform, post_id, page, seen_urls, depth + 1);
            }
        }
        Value::Object(map) => {
            // Optional metadata extraction from matching post object
            let matches_shortcode = map
                .get("shortcode")
                .or_else(|| map.get("code"))
                .and_then(|v| v.as_str())
                .is_some_and(|c| c == post_id);

            if matches_shortcode {
                if let Some(cnt) = map
                    .get("carousel_media_count")
                    .or_else(|| map.get("media_count"))
                    .and_then(|v| v.as_u64())
                {
                    page.reported_media_count = Some(cnt as usize);
                }
                if page.caption.is_none() {
                    page.caption = map
                        .get("caption")
                        .and_then(|c| {
                            c.as_str()
                                .or_else(|| c.get("text").and_then(|t| t.as_str()))
                        })
                        .map(str::to_string);
                }
                if let Some(owner) = map.get("owner").or_else(|| map.get("user")).and_then(|v| v.as_object()) {
                    if page.username.is_none() {
                        page.username = owner.get("username").and_then(|v| v.as_str()).map(str::to_string);
                    }
                    if page.author_name.is_none() {
                        page.author_name = owner.get("full_name").and_then(|v| v.as_str()).map(str::to_string);
                    }
                    if page.profile_image_url.is_none() {
                        page.profile_image_url = owner
                            .get("profile_pic_url")
                            .and_then(|v| v.as_str())
                            .filter(|u| is_http_url(u))
                            .map(str::to_string);
                    }
                }
            }

            // 1. Instaloader-compatible GraphSidecar: `edge_sidecar_to_children.edges[].node`
            if let Some(edges) = map
                .get("edge_sidecar_to_children")
                .and_then(|s| s.get("edges"))
                .and_then(|e| e.as_array())
            {
                if matches_shortcode || page.assets.is_empty() {
                    page.reported_media_count = Some(page.reported_media_count.unwrap_or(0).max(edges.len()));
                    for edge in edges {
                        if let Some(node) = edge.get("node") {
                            extract_media_node(node, post_id, page, seen_urls);
                        }
                    }
                    return;
                }
            }

            // 2. Carousel array (`carousel_media`) used in public Threads / Instagram post payloads
            if let Some(items) = map.get("carousel_media").and_then(|v| v.as_array()) {
                if !items.is_empty() && (matches_shortcode || page.assets.is_empty()) {
                    page.reported_media_count = Some(page.reported_media_count.unwrap_or(0).max(items.len()));
                    for item in items {
                        extract_media_node(item, post_id, page, seen_urls);
                    }
                    return;
                }
            }

            // 3. Facebook multi-image / album `all_subattachments.nodes[]`
            if platform == SocialPlatform::Facebook {
                if let Some(nodes) = map
                    .get("all_subattachments")
                    .and_then(|a| a.get("nodes"))
                    .and_then(|n| n.as_array())
                {
                    if !nodes.is_empty() && page.assets.is_empty() {
                        page.reported_media_count = Some(page.reported_media_count.unwrap_or(0).max(nodes.len()));
                        for node in nodes {
                            extract_fb_subattachment(node, post_id, page, seen_urls);
                        }
                        return;
                    }
                }
            }

            // 4. Single post matching shortcode
            if matches_shortcode && (map.contains_key("video_versions") || map.contains_key("image_versions2") || map.contains_key("display_url") || map.contains_key("video_url")) {
                extract_media_node(val, post_id, page, seen_urls);
                return;
            }

            // 5. Facebook direct playable_url video node
            if platform == SocialPlatform::Facebook && page.assets.is_empty() {
                let hd = map.get("playable_url_quality_hd").and_then(|v| v.as_str()).filter(|u| is_http_url(u));
                let sd = map.get("playable_url").and_then(|v| v.as_str()).filter(|u| is_http_url(u));
                if hd.is_some() || sd.is_some() {
                    let mut variants = Vec::new();
                    if let Some(u) = hd {
                        variants.push(SocialMediaVariant {
                            variant_id: "fb_hd".into(),
                            label: "HD (Public)".into(),
                            url: Some(u.to_string()),
                            format: Some("mp4".into()),
                            width: None,
                            height: None,
                            bitrate_kbps: None,
                            filesize_bytes: None,
                            has_audio: Some(true),
                            video_codec: None,
                            audio_codec: None,
                            is_ytdlp_format: false,
                            ytdlp_format_id: None,
                        });
                    }
                    if let Some(u) = sd {
                        variants.push(SocialMediaVariant {
                            variant_id: "fb_sd".into(),
                            label: "SD (Public)".into(),
                            url: Some(u.to_string()),
                            format: Some("mp4".into()),
                            width: None,
                            height: None,
                            bitrate_kbps: None,
                            filesize_bytes: None,
                            has_audio: Some(true),
                            video_codec: None,
                            audio_codec: None,
                            is_ytdlp_format: false,
                            ytdlp_format_id: None,
                        });
                    }
                    let primary = hd.or(sd).unwrap();
                    if seen_urls.insert(primary.to_string()) {
                        let idx = page.assets.len() + 1;
                        page.assets.push(SocialMediaAsset {
                            index: idx,
                            asset_id: format!("{post_id}_{idx}"),
                            media_type: "video".into(),
                            thumbnail_url: page.thumbnail_url.clone(),
                            media_url: Some(primary.to_string()),
                            width: None,
                            height: None,
                            duration_seconds: None,
                            resolution_label: Some(if hd.is_some() { "HD".into() } else { "SD".into() }),
                            filesize_bytes: None,
                            original_format: "mp4".into(),
                            filename_hint: format!("{idx:02}_video.mp4"),
                            variants,
                            downloadable: true,
                            unavailable_reason: None,
                        });
                    }
                }
            }

            for v in map.values() {
                extract_from_public_json_tree(v, platform, post_id, page, seen_urls, depth + 1);
            }
        }
        _ => {}
    }
}

fn extract_media_node(
    node: &Value,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let Some(obj) = node.as_object() else {
        return;
    };
    let node_id = obj
        .get("id")
        .or_else(|| obj.get("pk"))
        .and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_u64().map(|n| n.to_string())))
        .unwrap_or_else(|| format!("{post_id}_{}", page.assets.len() + 1));

    let mut video_variants = Vec::new();
    if let Some(vv) = obj.get("video_versions").and_then(|v| v.as_array()) {
        for (vi, item) in vv.iter().enumerate() {
            if let Some(u) = item.get("url").and_then(|x| x.as_str()).filter(|u| is_http_url(u)) {
                let w = item.get("width").and_then(parse_dim);
                let h = item.get("height").and_then(parse_dim);
                let fmt = infer_format_from_url_or_mime(u, None, "mp4");
                video_variants.push(SocialMediaVariant {
                    variant_id: format!("v_{vi}"),
                    label: format_dims(w, h).unwrap_or_else(|| format!("Video variant {}", vi + 1)),
                    url: Some(u.to_string()),
                    format: Some(fmt),
                    width: w,
                    height: h,
                    bitrate_kbps: None,
                    filesize_bytes: None,
                    has_audio: None,
                    video_codec: None,
                    audio_codec: None,
                    is_ytdlp_format: false,
                    ytdlp_format_id: None,
                });
            }
        }
    }
    if let Some(vu) = obj.get("video_url").and_then(|v| v.as_str()).filter(|u| is_http_url(u)) {
        let fmt = infer_format_from_url_or_mime(vu, None, "mp4");
        video_variants.push(SocialMediaVariant {
            variant_id: "video_url".into(),
            label: "Original Video".into(),
            url: Some(vu.to_string()),
            format: Some(fmt),
            width: obj.get("dimensions").and_then(|d| d.get("width")).and_then(parse_dim),
            height: obj.get("dimensions").and_then(|d| d.get("height")).and_then(parse_dim),
            bitrate_kbps: None,
            filesize_bytes: None,
            has_audio: None,
            video_codec: None,
            audio_codec: None,
            is_ytdlp_format: false,
            ytdlp_format_id: None,
        });
    }

    let mut image_variants = Vec::new();
    if let Some(cands) = obj
        .get("image_versions2")
        .and_then(|iv| iv.get("candidates"))
        .and_then(|c| c.as_array())
    {
        for (ii, item) in cands.iter().enumerate() {
            if let Some(u) = item.get("url").and_then(|x| x.as_str()).filter(|u| is_http_url(u)) {
                let w = item.get("width").and_then(parse_dim);
                let h = item.get("height").and_then(parse_dim);
                let fmt = infer_format_from_url_or_mime(u, None, "jpg");
                image_variants.push(SocialMediaVariant {
                    variant_id: format!("img_{ii}"),
                    label: format_dims(w, h).unwrap_or_else(|| format!("Image variant {}", ii + 1)),
                    url: Some(u.to_string()),
                    format: Some(fmt),
                    width: w,
                    height: h,
                    bitrate_kbps: None,
                    filesize_bytes: None,
                    has_audio: None,
                    video_codec: None,
                    audio_codec: None,
                    is_ytdlp_format: false,
                    ytdlp_format_id: None,
                });
            }
        }
        // Sort largest area first
        image_variants.sort_by(|a, b| {
            let aa = a.width.unwrap_or(0) as u64 * a.height.unwrap_or(0) as u64;
            let ba = b.width.unwrap_or(0) as u64 * b.height.unwrap_or(0) as u64;
            ba.cmp(&aa)
        });
    }
    if let Some(du) = obj.get("display_url").and_then(|v| v.as_str()).filter(|u| is_http_url(u)) {
        let w = obj.get("dimensions").and_then(|d| d.get("width")).and_then(parse_dim);
        let h = obj.get("dimensions").and_then(|d| d.get("height")).and_then(parse_dim);
        let fmt = infer_format_from_url_or_mime(du, None, "jpg");
        image_variants.insert(
            0,
            SocialMediaVariant {
                variant_id: "display_url".into(),
                label: format_dims(w, h).unwrap_or_else(|| "Original Image".into()),
                url: Some(du.to_string()),
                format: Some(fmt),
                width: w,
                height: h,
                bitrate_kbps: None,
                filesize_bytes: None,
                has_audio: None,
                video_codec: None,
                audio_codec: None,
                is_ytdlp_format: false,
                ytdlp_format_id: None,
            },
        );
    }

    let is_video = obj.get("is_video").and_then(|v| v.as_bool()).unwrap_or(false)
        || !video_variants.is_empty();

    if is_video {
        video_variants.sort_by(|a, b| {
            let aa = a.width.unwrap_or(0) as u64 * a.height.unwrap_or(0) as u64;
            let ba = b.width.unwrap_or(0) as u64 * b.height.unwrap_or(0) as u64;
            ba.cmp(&aa)
        });
        let Some(best) = video_variants.first().cloned() else {
            return;
        };
        let Some(ref primary_url) = best.url else {
            return;
        };
        if !seen_urls.insert(primary_url.clone()) {
            return;
        }
        let thumb = image_variants
            .first()
            .and_then(|v| v.url.clone())
            .or_else(|| page.thumbnail_url.clone());
        let fmt = best.format.clone().unwrap_or_else(|| "mp4".into());
        let idx = page.assets.len() + 1;
        page.assets.push(SocialMediaAsset {
            index: idx,
            asset_id: node_id,
            media_type: "video".into(),
            thumbnail_url: thumb,
            media_url: Some(primary_url.clone()),
            width: best.width,
            height: best.height,
            duration_seconds: obj.get("video_duration").and_then(|v| v.as_f64()),
            resolution_label: format_dims(best.width, best.height),
            filesize_bytes: None,
            original_format: fmt.clone(),
            filename_hint: format!("{idx:02}_video.{fmt}"),
            variants: video_variants,
            downloadable: true,
            unavailable_reason: None,
        });
    } else if let Some(best) = image_variants.first().cloned() {
        let Some(ref primary_url) = best.url else {
            return;
        };
        if !seen_urls.insert(primary_url.clone()) {
            return;
        }
        let fmt = best.format.clone().unwrap_or_else(|| "jpg".into());
        let idx = page.assets.len() + 1;
        page.assets.push(SocialMediaAsset {
            index: idx,
            asset_id: node_id,
            media_type: "image".into(),
            thumbnail_url: Some(primary_url.clone()),
            media_url: Some(primary_url.clone()),
            width: best.width,
            height: best.height,
            duration_seconds: None,
            resolution_label: format_dims(best.width, best.height),
            filesize_bytes: None,
            original_format: fmt.clone(),
            filename_hint: format!("{idx:02}_image.{fmt}"),
            variants: image_variants,
            downloadable: true,
            unavailable_reason: None,
        });
    }
}

fn extract_fb_subattachment(
    node: &Value,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let media = node.get("media").unwrap_or(node);
    let img_obj = media.get("image").or_else(|| media.get("viewer_image"));
    if let Some(u) = img_obj
        .and_then(|i| i.get("uri"))
        .and_then(|v| v.as_str())
        .filter(|u| is_http_url(u))
    {
        if seen_urls.insert(u.to_string()) {
            let w = img_obj.and_then(|i| i.get("width")).and_then(parse_dim);
            let h = img_obj.and_then(|i| i.get("height")).and_then(parse_dim);
            let fmt = infer_format_from_url_or_mime(u, None, "jpg");
            let idx = page.assets.len() + 1;
            let res_lbl = format_dims(w, h);
            page.assets.push(SocialMediaAsset {
                index: idx,
                asset_id: media
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{post_id}_{idx}")),
                media_type: "image".into(),
                thumbnail_url: Some(u.to_string()),
                media_url: Some(u.to_string()),
                width: w,
                height: h,
                duration_seconds: None,
                resolution_label: res_lbl.clone(),
                filesize_bytes: None,
                original_format: fmt.clone(),
                filename_hint: format!("{idx:02}_image.{fmt}"),
                variants: vec![SocialMediaVariant {
                    variant_id: format!("fb_img_{idx}"),
                    label: res_lbl.unwrap_or_else(|| "Image".into()),
                    url: Some(u.to_string()),
                    format: Some(fmt),
                    width: w,
                    height: h,
                    bitrate_kbps: None,
                    filesize_bytes: None,
                    has_audio: None,
                    video_codec: None,
                    audio_codec: None,
                    is_ytdlp_format: false,
                    ytdlp_format_id: None,
                }],
                downloadable: true,
                unavailable_reason: None,
            });
        }
    }
}

fn try_extract_embedded_json_object(script: &str) -> Option<Value> {
    let start = script.find('{')?;
    let end = script.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<Value>(&script[start..=end]).ok()
}

fn is_http_url(u: &str) -> bool {
    let low = u.trim().to_lowercase();
    low.starts_with("https://") || low.starts_with("http://")
}

fn is_generic_logo_url(u: &str) -> bool {
    let low = u.to_lowercase();
    low.contains("/rsrc.php/") || low.contains("fb_icon_") || low.contains("ig-logo")
}

fn is_generic_platform_title(t: &str, platform: SocialPlatform) -> bool {
    let low = t.trim().to_lowercase();
    low == platform.display_name().to_lowercase()
        || low.contains("login • instagram")
        || low.contains("log in to facebook")
        || low == "threads"
}

fn is_generic_platform_description(d: &str) -> bool {
    let low = d.trim().to_lowercase();
    low.starts_with("create an account or log in to instagram")
        || low.starts_with("log into facebook to start sharing")
        || low.starts_with("say more with threads")
}

fn clean_author_from_title(t: &str, platform: SocialPlatform) -> Option<String> {
    let cleaned = t
        .split(" on Instagram")
        .next()
        .unwrap_or(t)
        .split(" on Threads")
        .next()
        .unwrap_or(t)
        .split(" | Facebook")
        .next()
        .unwrap_or(t)
        .split(" - Facebook")
        .next()
        .unwrap_or(t)
        .trim();
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case(platform.display_name()) {
        None
    } else {
        Some(cleaned.chars().take(100).collect())
    }
}

fn clean_social_caption(d: &str, _platform: SocialPlatform) -> String {
    let s = d.trim();
    if let Some(pos) = s.find(": \"") {
        let after = &s[pos + 3..];
        return after.trim_end_matches('"').trim_end_matches(".”").to_string();
    }
    s.to_string()
}

fn parse_dim(v: &Value) -> Option<u32> {
    v.as_u64()
        .map(|n| n as u32)
        .or_else(|| v.as_str().and_then(|s| s.parse::<u32>().ok()))
        .filter(|&n| n > 0)
}

fn parse_iso_duration(s: &str) -> Option<f64> {
    let caps = ISO_DURATION_RE.captures(s.trim())?;
    let h = caps.get(1).and_then(|m| m.as_str().parse::<f64>().ok()).unwrap_or(0.0);
    let m = caps.get(2).and_then(|m| m.as_str().parse::<f64>().ok()).unwrap_or(0.0);
    let sec = caps.get(3).and_then(|m| m.as_str().parse::<f64>().ok()).unwrap_or(0.0);
    let total = h * 3600.0 + m * 60.0 + sec;
    (total > 0.0).then_some(total)
}

fn format_dims(w: Option<u32>, h: Option<u32>) -> Option<String> {
    match (w, h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some(format!("{w}×{h}")),
        _ => None,
    }
}

pub fn infer_format_from_url_or_mime(url: &str, mime: Option<&str>, fallback: &str) -> String {
    if let Some(m) = mime {
        if let Some(fmt) = crate::file_detect::mime_to_format(m) {
            return fmt;
        }
    }
    if let Ok(parsed) = url::Url::parse(url) {
        if let Some(last) = parsed.path_segments().and_then(|mut s| s.next_back()) {
            if let Some((_, ext)) = last.rsplit_once('.') {
                let e = ext.to_lowercase();
                if ["jpg", "jpeg", "png", "webp", "avif", "heic", "gif", "mp4", "webm", "mov", "m4a", "mp3"].contains(&e.as_str()) {
                    return if e == "jpeg" { "jpg".to_string() } else { e };
                }
            }
        }
    }
    fallback.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_graph_and_jsonld_mixed_page() {
        let html = r#"<!doctype html><html><head>
        <title>Alex (@alexphoto) on Instagram</title>
        <meta property="og:title" content="Alex (@alexphoto) on Instagram" />
        <meta property="og:description" content='1,200 likes - alexphoto: "Coastal sunrise!"' />
        <meta property="og:image" content="https://cdn.example.com/photo.jpg" />
        <meta property="og:image:width" content="1080" />
        <meta property="og:image:height" content="1350" />
        <script type="application/ld+json">
        {"@context":"https://schema.org","@type":"VideoObject","uploadDate":"2026-12-01","duration":"PT1M15S","contentUrl":"https://cdn.example.com/clip.mp4","width":1080,"height":1920,"author":{"@type":"Person","name":"Alex","alternateName":"@alexphoto"}}
        </script>
        </head><body></body></html>"#;
        let parsed = parse_public_social_html(html, SocialPlatform::Instagram, "ABC", "https://www.instagram.com/reel/ABC/");
        assert_eq!(parsed.username.as_deref(), Some("alexphoto"));
        assert_eq!(parsed.caption.as_deref(), Some("Coastal sunrise!"));
        assert_eq!(parsed.published_at.as_deref(), Some("2026-12-01"));
        assert_eq!(parsed.assets.len(), 1);
        assert_eq!(parsed.assets[0].media_type, "video");
        assert_eq!(parsed.assets[0].duration_seconds, Some(75.0));
        assert_eq!(parsed.assets[0].resolution_label.as_deref(), Some("1080×1920"));
    }

    #[test]
    fn parses_instaloader_sidecar_carousel_with_mixed_image_and_video() {
        let html = r#"<!doctype html><html><body>
        <script type="application/json">
        {"shortcode":"SIDE1","edge_sidecar_to_children":{"edges":[
            {"node":{"id":"n1","is_video":false,"display_url":"https://cdn.example.com/1.jpg","dimensions":{"width":1080,"height":1080}}},
            {"node":{"id":"n2","is_video":true,"video_url":"https://cdn.example.com/2.mp4","display_url":"https://cdn.example.com/2_thumb.jpg","dimensions":{"width":720,"height":1280}}},
            {"node":{"id":"n3","is_video":false,"display_url":"https://cdn.example.com/3.webp","dimensions":{"width":1080,"height":1350}}}
        ]}}
        </script></body></html>"#;
        let parsed = parse_public_social_html(html, SocialPlatform::Instagram, "SIDE1", "https://www.instagram.com/p/SIDE1/");
        assert_eq!(parsed.reported_media_count, Some(3));
        assert_eq!(parsed.assets.len(), 3);
        assert_eq!(parsed.assets[0].media_type, "image");
        assert_eq!(parsed.assets[1].media_type, "video");
        assert_eq!(parsed.assets[2].media_type, "image");
        assert_eq!(parsed.assets[2].original_format, "webp");
    }

    #[test]
    fn distinguishes_rate_limit_and_parser_failure_from_login_wall() {
        assert_eq!(
            classify_response_error(429, "https://www.instagram.com/p/ABC/", "", SocialPlatform::Instagram),
            SocialErrorKind::RateLimited
        );
        assert_eq!(
            classify_response_error(404, "https://www.facebook.com/reel/1", "", SocialPlatform::Facebook),
            SocialErrorKind::DeletedOrNotFound
        );
        assert_eq!(
            classify_response_error(200, "https://www.threads.com/@a/post/1", "<html><body>Hello</body></html>", SocialPlatform::Threads),
            SocialErrorKind::ParserFailure
        );
        assert_eq!(
            classify_response_error(200, "https://www.instagram.com/accounts/login/?next=/p/1/", "Login • Instagram", SocialPlatform::Instagram),
            SocialErrorKind::LoginRequired
        );
        assert_eq!(
            classify_response_error(200, "https://www.instagram.com/p/1/", "This account is private", SocialPlatform::Instagram),
            SocialErrorKind::PrivateContent
        );
        assert_eq!(
            classify_response_error(200, "https://www.facebook.com/checkpoint/123", "verify you are human", SocialPlatform::Facebook),
            SocialErrorKind::ChallengeOrAntiBot
        );
    }
}
