//! Pure-Rust public HTML, Instagram embed-page, and structured-JSON parser
//! for Instagram, Threads, and Facebook.
//!
//! Parses only standard public responses returned to normal browser-navigation
//! requests (no Googlebot/crawler impersonation, no private API evasion):
//! - Instagram public embed pages (`/p/{code}/embed/captioned/`)
//! - Canonical Open Graph (`og:*`), Twitter Card (`twitter:*`), and JSON-LD
//! - Threads `<script data-sjs>` payloads matched strictly by post `code`
//! - Facebook `<script type="application/json">` payloads isolated to `data.node_v2` (`Story`)
//! - Instagram sidecar/carousel nodes (`edge_sidecar_to_children`, `carousel_media`)
//!
//! Distinguishes poster/cover thumbnails from actual downloadable original media
//! and separates HTTP 429 rate limits, deleted posts, anti-bot challenges, and
//! parser misses from genuine authentication requirements.

use crate::social::{
    SocialContentType, SocialErrorKind, SocialMediaAsset, SocialMediaVariant, SocialPlatform,
};
use chrono::{DateTime, Utc};
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;
use std::collections::HashSet;

static ISO_DURATION_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d+)?)S)?$").unwrap());

static HANDLE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\(@([A-Za-z0-9_.]+)\)").unwrap());
static IG_DESC_USER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)(?:likes?|comments?)\s*-\s*([A-Za-z0-9_.]+)\s+on\s+"#).unwrap()
});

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
    /// True when the page confirms the post is a video/Reel, but omits direct stream URLs
    /// (signaling providers to escalate to yt-dlp rather than saving the poster image).
    pub saw_video_without_stream: bool,
    /// True when Instagram returned `"pageID":"httpErrorPage"`.
    pub is_http_error_page: bool,
    /// True when a public embed page reported `EmbedBrokenMedia` or null `contextJSON`.
    pub is_broken_embed: bool,
}

#[derive(Debug)]
pub enum EmbedParseResult {
    Found(ParsedPublicPage),
    BrokenMedia,
    Missing,
}

pub fn parse_public_social_html(
    html: &str,
    platform: SocialPlatform,
    post_id: &str,
    final_url: &str,
) -> ParsedPublicPage {
    parse_public_social_html_typed(html, platform, post_id, final_url, None)
}

pub fn parse_public_social_html_typed(
    html: &str,
    platform: SocialPlatform,
    post_id: &str,
    final_url: &str,
    expected_content_type: Option<SocialContentType>,
) -> ParsedPublicPage {
    let mut page = ParsedPublicPage::default();
    let doc = Html::parse_document(html);

    if platform == SocialPlatform::Instagram
        && html.contains("\"pageID\":\"httpErrorPage\"")
        && !html.contains("property=\"og:")
    {
        page.is_http_error_page = true;
    }

    // 1. Canonical link & title
    if let Ok(sel) = Selector::parse("link[rel='canonical'][href]") {
        if let Some(el) = doc.select(&sel).next() {
            page.canonical_url = el
                .value()
                .attr("href")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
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

    // 2. Open Graph & Twitter Card meta tags (scraper decodes HTML entities like &amp;)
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
            let content = match el
                .value()
                .attr("content")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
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
                    if is_http_url(content) && (og_image.is_none() || key == "og:image:secure_url")
                    {
                        og_image = Some(content.to_string());
                    }
                }
                "og:image:width" => og_image_w = content.parse::<u32>().ok(),
                "og:image:height" => og_image_h = content.parse::<u32>().ok(),
                "og:video:secure_url" | "og:video:url" | "og:video" => {
                    if is_http_url(content) && (og_video.is_none() || key == "og:video:secure_url")
                    {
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

    page.thumbnail_url = og_image
        .clone()
        .filter(|u| !is_generic_logo_url(u))
        .or_else(|| tw_image.clone().filter(|u| !is_generic_logo_url(u)));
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
        if page.username.is_none() && platform == SocialPlatform::Instagram {
            if let Some(caps) = IG_DESC_USER_RE.captures(d) {
                page.username = Some(caps[1].to_string());
            }
        }
        if !is_generic_platform_description(d) {
            page.caption = Some(clean_social_caption(d, platform));
        }
    }
    if page.username.is_none() {
        if let Some(ref canon) = page.canonical_url {
            if let Some(parsed_canon) = crate::social::url::parse_social_url(canon) {
                page.username = parsed_canon.username;
            }
        }
    }

    let og_signals_video = og_type.as_deref().is_some_and(|t| t.contains("video"))
        || page
            .canonical_url
            .as_deref()
            .is_some_and(|c| c.contains("/reel/") || c.contains("/tv/"))
        || matches!(
            expected_content_type,
            Some(SocialContentType::Reel | SocialContentType::Video)
        );
    if og_signals_video {
        page.content_type_hint = Some(
            if expected_content_type == Some(SocialContentType::Reel)
                || page
                    .canonical_url
                    .as_deref()
                    .is_some_and(|c| c.contains("/reel/"))
            {
                SocialContentType::Reel
            } else {
                SocialContentType::Video
            },
        );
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

    // 4. Platform-specific structured inline JSON extraction
    match platform {
        SocialPlatform::Threads => {
            extract_threads_sjs_scripts(&doc, post_id, &mut page, &mut seen_urls);
        }
        SocialPlatform::Facebook => {
            extract_facebook_story_scripts(&doc, post_id, &mut page, &mut seen_urls);
        }
        SocialPlatform::Instagram => {
            extract_instagram_inline_scripts(&doc, post_id, &mut page, &mut seen_urls);
        }
        SocialPlatform::X | SocialPlatform::GenericWeb => {}
    }

    // 5. Fallback to OG / Twitter media ONLY when structured extraction produced no assets.
    //    Crucial: never treat a cropped og:image poster thumbnail as downloadable media
    //    for a video/Reel post or when og:type signals video.
    if page.assets.is_empty() {
        if let Some(vid_url) = og_video.or(tw_stream) {
            if !is_generic_logo_url(&vid_url) {
                let fmt = infer_format_from_url_or_mime(&vid_url, og_video_type.as_deref(), "mp4");
                let res_lbl = format_dims(og_video_w, og_video_h);
                page.assets.push(make_asset(
                    1,
                    format!("{post_id}_1"),
                    "video",
                    page.thumbnail_url.clone(),
                    vid_url.clone(),
                    og_video_w,
                    og_video_h,
                    None,
                    fmt.clone(),
                    vec![SocialMediaVariant {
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
                ));
                page.saw_video_without_stream = false;
                if page.content_type_hint.is_none() {
                    page.content_type_hint = Some(SocialContentType::Video);
                }
            }
        } else if og_signals_video || page.saw_video_without_stream {
            page.saw_video_without_stream = true;
        } else if let Some(img_url) = og_image.or(tw_image) {
            let generic_title = raw_title
                .as_deref()
                .is_some_and(|t| is_generic_platform_title(t, platform));
            if !is_generic_logo_url(&img_url) && !generic_title && !page.is_http_error_page {
                let fmt = infer_format_from_url_or_mime(&img_url, None, "jpg");
                let res_lbl = format_dims(og_image_w, og_image_h);
                page.assets.push(make_asset(
                    1,
                    format!("{post_id}_1"),
                    "image",
                    Some(img_url.clone()),
                    img_url.clone(),
                    og_image_w,
                    og_image_h,
                    None,
                    fmt.clone(),
                    vec![SocialMediaVariant {
                        variant_id: "og_image".to_string(),
                        label: res_lbl.unwrap_or_else(|| "Image".to_string()),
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
                ));
                if page.content_type_hint.is_none() {
                    page.content_type_hint = Some(SocialContentType::Image);
                }
            }
        }
    }

    finalize_page(&mut page, platform, final_url);
    page
}

/// Parses Instagram's public `/p/{code}/embed/captioned/` HTML document.
/// Returns `BrokenMedia` when Instagram explicitly emits an empty `contextJSON: null`
/// or `EmbedBrokenMedia` card (post is deleted, private, or embedding is disabled).
pub fn parse_instagram_embed_html(html: &str, post_id: &str) -> EmbedParseResult {
    let payload_opt = extract_serverjs_init_object(html)
        .or_else(|| extract_additional_data_extra(html));

    if let Some(payload) = payload_opt {
        if let Some(context_val) = payload.get("contextJSON") {
            match context_val {
                Value::String(context_str) => {
                    if let Ok(ctx) = serde_json::from_str::<Value>(context_str) {
                        let page = extract_instagram_embed_context(&ctx, post_id);
                        if !page.assets.is_empty()
                            || page.saw_video_without_stream
                            || page.caption.is_some()
                            || page.thumbnail_url.is_some()
                        {
                            return EmbedParseResult::Found(page);
                        }
                    }
                }
                Value::Null => return EmbedParseResult::BrokenMedia,
                _ => {}
            }
        } else {
            let page = extract_instagram_embed_context(&payload, post_id);
            if !page.assets.is_empty() || page.saw_video_without_stream {
                return EmbedParseResult::Found(page);
            }
        }
    }

    if html.contains("EmbedBrokenMedia") {
        return EmbedParseResult::BrokenMedia;
    }
    EmbedParseResult::Missing
}

fn extract_serverjs_init_object(html: &str) -> Option<Value> {
    let marker = "\"init\",[],[";
    let mut offset = 0usize;
    while let Some(rel) = html[offset..].find(marker) {
        let start = offset + rel + marker.len();
        if let Some(json_slice) = slice_balanced_json_object(&html[start..]) {
            if let Ok(val) = serde_json::from_str::<Value>(json_slice) {
                if val.get("contextJSON").is_some() {
                    return Some(val);
                }
            }
        }
        offset = start;
    }
    None
}

fn extract_additional_data_extra(html: &str) -> Option<Value> {
    let marker = "__additionalDataLoaded('extra',";
    let pos = html.find(marker)?;
    let after = html[pos + marker.len()..].trim_start();
    let json_slice = slice_balanced_json_object(after)?;
    serde_json::from_str::<Value>(json_slice).ok()
}

fn slice_balanced_json_object(input: &str) -> Option<&str> {
    let bytes = input.as_bytes();
    let start = bytes.iter().position(|&b| b == b'{')?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    for (idx, &b) in bytes[start..].iter().enumerate() {
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&input[start..=start + idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_instagram_embed_context(ctx: &Value, post_id: &str) -> ParsedPublicPage {
    let mut page = ParsedPublicPage::default();
    let mut seen_urls = HashSet::new();

    // Unwrap the primary media object from `gql_data.shortcode_media`, `gql_data.xdt_shortcode_media`, `media`, or root.
    let media_node = ctx
        .pointer("/gql_data/shortcode_media")
        .or_else(|| ctx.pointer("/gql_data/xdt_shortcode_media"))
        .or_else(|| ctx.get("media"))
        .unwrap_or(ctx);

    if let Some(obj) = media_node.as_object() {
        populate_ig_metadata_from_obj(obj, &mut page);
        let is_video_post = obj.get("is_video").and_then(|v| v.as_bool()).unwrap_or(false)
            || obj
                .get("product_type")
                .and_then(|v| v.as_str())
                .is_some_and(|p| p == "clips" || p == "igtv");
        if obj
            .get("product_type")
            .and_then(|v| v.as_str())
            .is_some_and(|p| p == "clips")
        {
            page.content_type_hint = Some(SocialContentType::Reel);
        } else if is_video_post {
            page.content_type_hint = Some(SocialContentType::Video);
        }

        // 1. Sidecar carousel (`edge_sidecar_to_children`)
        if let Some(sidecar) = obj.get("edge_sidecar_to_children") {
            if let Some(edges) = sidecar.get("edges").and_then(|e| e.as_array()) {
                let reported = sidecar
                    .get("count")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .unwrap_or(edges.len());
                page.reported_media_count = Some(reported.max(edges.len()));
                for edge in edges {
                    if let Some(node) = edge.get("node") {
                        extract_media_node(node, post_id, &mut page, &mut seen_urls);
                    }
                }
                if !page.assets.is_empty() {
                    page.content_type_hint = Some(SocialContentType::Carousel);
                }
            }
        } else if let Some(carousel) = obj.get("carousel_media").and_then(|v| v.as_array()) {
            let reported = obj
                .get("carousel_media_count")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(carousel.len());
            page.reported_media_count = Some(reported.max(carousel.len()));
            for item in carousel {
                extract_media_node(item, post_id, &mut page, &mut seen_urls);
            }
            if !page.assets.is_empty() {
                page.content_type_hint = Some(SocialContentType::Carousel);
            }
        } else {
            // 2. Single video or single image
            extract_media_node(media_node, post_id, &mut page, &mut seen_urls);
            if is_video_post && page.assets.is_empty() {
                // Embed page confirmed this is a video/Reel but omitted video_url
                // (common on modern Reels — e.g. DASH-only delivery). Keep cover ONLY as thumbnail!
                page.saw_video_without_stream = true;
            }
        }
    }

    finalize_page(&mut page, SocialPlatform::Instagram, "");
    page
}

fn populate_ig_metadata_from_obj(obj: &serde_json::Map<String, Value>, page: &mut ParsedPublicPage) {
    if page.caption.is_none() {
        page.caption = obj
            .get("edge_media_to_caption")
            .and_then(|c| c.get("edges"))
            .and_then(|e| e.as_array())
            .and_then(|a| a.first())
            .and_then(|e| e.pointer("/node/text"))
            .and_then(|v| v.as_str())
            .or_else(|| {
                obj.get("caption").and_then(|c| {
                    c.as_str()
                        .or_else(|| c.get("text").and_then(|t| t.as_str()))
                })
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    if let Some(owner) = obj
        .get("owner")
        .or_else(|| obj.get("user"))
        .and_then(|v| v.as_object())
    {
        if page.username.is_none() {
            page.username = owner
                .get("username")
                .and_then(|v| v.as_str())
                .map(str::to_string);
        }
        if page.author_name.is_none() {
            page.author_name = owner
                .get("full_name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
        }
        if page.profile_image_url.is_none() {
            page.profile_image_url = owner
                .get("profile_pic_url")
                .and_then(|v| v.as_str())
                .filter(|u| is_http_url(u))
                .map(str::to_string);
        }
    }
    if page.published_at.is_none() {
        page.published_at = obj
            .get("taken_at_timestamp")
            .or_else(|| obj.get("taken_at"))
            .and_then(|v| v.as_i64())
            .and_then(unix_ts_to_iso);
    }
    if page.thumbnail_url.is_none() {
        page.thumbnail_url = best_ig_image_candidate_url(obj);
    }
}

fn best_ig_image_candidate_url(obj: &serde_json::Map<String, Value>) -> Option<String> {
    if let Some(arr) = obj
        .get("image_versions2")
        .and_then(|iv| iv.get("candidates"))
        .and_then(|c| c.as_array())
    {
        if let Some(u) = arr
            .iter()
            .max_by_key(|c| {
                c.get("width").and_then(parse_dim).unwrap_or(0) as u64
                    * c.get("height").and_then(parse_dim).unwrap_or(0) as u64
            })
            .and_then(|c| c.get("url"))
            .and_then(|v| v.as_str())
            .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
        {
            return Some(u.to_string());
        }
    }
    if let Some(arr) = obj.get("display_resources").and_then(|d| d.as_array()) {
        if let Some(u) = arr
            .iter()
            .max_by_key(|c| {
                c.get("config_width").and_then(parse_dim).unwrap_or(0) as u64
                    * c.get("config_height").and_then(parse_dim).unwrap_or(0) as u64
            })
            .and_then(|c| c.get("src"))
            .and_then(|v| v.as_str())
            .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
        {
            return Some(u.to_string());
        }
    }
    obj.get("display_url")
        .or_else(|| obj.get("thumbnail_src"))
        .and_then(|v| v.as_str())
        .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
        .map(str::to_string)
}

fn extract_threads_sjs_scripts(
    doc: &Html,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let selectors = ["script[data-sjs]", "script[type='application/json']"];
    for sel_str in selectors {
        let Ok(sel) = Selector::parse(sel_str) else {
            continue;
        };
        for el in doc.select(&sel) {
            let txt = el.text().collect::<String>();
            let trimmed = txt.trim();
            if trimmed.len() < 40 || trimmed.len() > 6 * 1024 * 1024 || !trimmed.contains(post_id) {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if let Some(post_val) = find_threads_post_by_code(&val, post_id, 0) {
                if let Some(obj) = post_val.as_object() {
                    populate_ig_metadata_from_obj(obj, page);
                }
                let media_container = resolve_threads_media_container(post_val);
                if let Some(items) = media_container
                    .get("carousel_media")
                    .and_then(|v| v.as_array())
                {
                    if !items.is_empty() {
                        page.reported_media_count = Some(items.len());
                        for item in items {
                            extract_media_node(item, post_id, page, seen_urls);
                        }
                        if !page.assets.is_empty() {
                            page.content_type_hint = Some(SocialContentType::Carousel);
                            return;
                        }
                    }
                }
                extract_media_node(media_container, post_id, page, seen_urls);
                if !page.assets.is_empty() {
                    return;
                }
                // Check whether the Threads post itself is a video without direct URLs
                if media_container
                    .get("media_type")
                    .and_then(|v| v.as_u64())
                    == Some(2)
                {
                    page.saw_video_without_stream = true;
                    page.content_type_hint = Some(SocialContentType::Video);
                }
            }
        }
        if !page.assets.is_empty() {
            return;
        }
    }
}

fn find_threads_post_by_code<'a>(val: &'a Value, post_id: &str, depth: usize) -> Option<&'a Value> {
    if depth > 30 {
        return None;
    }
    match val {
        Value::Object(map) => {
            let matches_code = map
                .get("code")
                .and_then(|v| v.as_str())
                .is_some_and(|c| c == post_id);
            let has_media_fields = map.contains_key("video_versions")
                || map.contains_key("image_versions2")
                || map.contains_key("carousel_media")
                || map.contains_key("text_post_app_info");
            if matches_code && has_media_fields {
                return Some(val);
            }
            for v in map.values() {
                if let Some(found) = find_threads_post_by_code(v, post_id, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => {
            for item in items {
                if let Some(found) = find_threads_post_by_code(item, post_id, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn threads_node_has_usable_media(node: &Value) -> bool {
    let has_video = node
        .get("video_versions")
        .and_then(|v| v.as_array())
        .is_some_and(|a| !a.is_empty());
    let has_carousel = node
        .get("carousel_media")
        .and_then(|v| v.as_array())
        .is_some_and(|a| !a.is_empty());
    let has_image = node
        .pointer("/image_versions2/candidates")
        .and_then(|v| v.as_array())
        .is_some_and(|a| !a.is_empty());
    has_video || has_carousel || has_image
}

fn resolve_threads_media_container(post: &Value) -> &Value {
    if threads_node_has_usable_media(post) {
        return post;
    }
    if let Some(linked) = post.pointer("/text_post_app_info/linked_inline_media") {
        if threads_node_has_usable_media(linked) {
            return linked;
        }
    }
    for key in ["quoted_post", "reposted_post"] {
        let ptr = format!("/text_post_app_info/share_info/{key}");
        if let Some(nested) = post.pointer(&ptr) {
            if !nested.is_null() && threads_node_has_usable_media(nested) {
                return nested;
            }
        }
    }
    post
}

fn extract_facebook_story_scripts(
    doc: &Html,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let Ok(sel) = Selector::parse("script[type='application/json'], script:not([src])") else {
        return;
    };

    for el in doc.select(&sel) {
        let txt = el.text().collect::<String>();
        let trimmed = txt.trim();
        if trimmed.len() < 40 || trimmed.len() > 6 * 1024 * 1024 {
            continue;
        }
        let has_story = trimmed.contains("\"node_v2\"");
        let has_playable = trimmed.contains("playable_url") || trimmed.contains("all_subattachments");
        if !has_story && !has_playable {
            continue;
        }
        let parsed = serde_json::from_str::<Value>(trimmed)
            .ok()
            .or_else(|| try_extract_embedded_json_object(trimmed));
        let Some(val) = parsed else {
            continue;
        };

        // Primary path: isolate the post's own `data.node_v2` Story object
        if let Some(data_obj) = find_facebook_story_data(&val, 0) {
            if let Some(story) = data_obj.get("node_v2").and_then(|v| v.as_object()) {
                extract_facebook_story_object(story, post_id, page, seen_urls);
                if !page.assets.is_empty() || page.saw_video_without_stream {
                    return;
                }
            }
        }

        // Secondary path: direct playable_url video object matching video page
        if page.assets.is_empty() && has_playable {
            extract_fb_playable_recursive(&val, post_id, page, seen_urls, 0);
            if !page.assets.is_empty() {
                return;
            }
        }
    }
}

fn find_facebook_story_data<'a>(val: &'a Value, depth: usize) -> Option<&'a serde_json::Map<String, Value>> {
    if depth > 28 {
        return None;
    }
    match val {
        Value::Object(map) => {
            if let Some(data) = map.get("data").and_then(|d| d.as_object()) {
                if let Some(node) = data.get("node_v2").and_then(|n| n.as_object()) {
                    let is_story = node
                        .get("__typename")
                        .and_then(|t| t.as_str())
                        .is_some_and(|t| t == "Story");
                    let has_post_id = node
                        .get("post_id")
                        .and_then(|p| p.as_str())
                        .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
                    if is_story && has_post_id {
                        return Some(data);
                    }
                }
            }
            for v in map.values() {
                if let Some(found) = find_facebook_story_data(v, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = find_facebook_story_data(item, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_facebook_story_object(
    story: &serde_json::Map<String, Value>,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let content_story = story
        .get("comet_sections")
        .and_then(|cs| cs.pointer("/content/story"));
    if let Some(cs) = content_story {
        if page.author_name.is_none() {
            page.author_name = cs
                .pointer("/actors/0/name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
        }
        if page.caption.is_none() {
            page.caption = cs
                .pointer("/message/text")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
        }
    }
    if page.published_at.is_none() {
        page.published_at = story
            .get("creation_time")
            .and_then(|v| v.as_i64())
            .and_then(unix_ts_to_iso);
    }

    let before = page.assets.len();
    extract_facebook_attachments(story, post_id, page, seen_urls);
    if page.assets.len() == before && !page.saw_video_without_stream {
        if let Some(shared) = story.get("attached_story").and_then(|v| v.as_object()) {
            extract_facebook_attachments(shared, post_id, page, seen_urls);
        }
    }
}

fn extract_facebook_attachments(
    story: &serde_json::Map<String, Value>,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let Some(attachment) = story
        .get("attachments")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
    else {
        return;
    };

    if let Some(styled) = attachment.pointer("/styles/attachment") {
        if let Some(sub) = styled.get("all_subattachments") {
            let reported = sub
                .get("count")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            if let Some(nodes) = sub.get("nodes").and_then(|n| n.as_array()) {
                if !nodes.is_empty() {
                    page.reported_media_count = Some(reported.unwrap_or(nodes.len()).max(nodes.len()));
                    for node in nodes {
                        extract_fb_subattachment(node, post_id, page, seen_urls);
                    }
                    if !page.assets.is_empty() {
                        page.content_type_hint = Some(SocialContentType::Album);
                        return;
                    }
                }
            }
        }
    }

    if let Some(media) = attachment.get("media").and_then(|m| m.as_object()) {
        let kind = media
            .get("__typename")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if kind == "Video" {
            let hd = media
                .get("playable_url_quality_hd")
                .or_else(|| media.get("browser_native_hd_url"))
                .and_then(|v| v.as_str())
                .filter(|u| is_http_url(u));
            let sd = media
                .get("playable_url")
                .or_else(|| media.get("browser_native_sd_url"))
                .and_then(|v| v.as_str())
                .filter(|u| is_http_url(u));
            if let Some(primary) = hd.or(sd) {
                push_fb_video_variants(hd, sd, primary, post_id, page, seen_urls);
            } else {
                // Confirmed Facebook video without inline playable URL — let yt-dlp resolve it.
                page.saw_video_without_stream = true;
                page.content_type_hint = Some(SocialContentType::Video);
            }
        } else if kind == "Photo" {
            let img_obj = media
                .get("photo_image")
                .or_else(|| media.get("image"))
                .or_else(|| media.get("viewer_image"));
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
                    let aid = media
                        .get("id")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("{post_id}_{idx}"));
                    page.assets.push(make_asset(
                        idx,
                        aid,
                        "image",
                        Some(u.to_string()),
                        u.to_string(),
                        w,
                        h,
                        None,
                        fmt.clone(),
                        vec![SocialMediaVariant {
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
                    ));
                    page.content_type_hint = Some(SocialContentType::Image);
                }
            }
        }
    }
}

fn extract_fb_playable_recursive(
    val: &Value,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
    depth: usize,
) {
    if depth > 24 || !page.assets.is_empty() {
        return;
    }
    match val {
        Value::Object(map) => {
            let hd = map
                .get("playable_url_quality_hd")
                .or_else(|| map.get("browser_native_hd_url"))
                .and_then(|v| v.as_str())
                .filter(|u| is_http_url(u));
            let sd = map
                .get("playable_url")
                .or_else(|| map.get("browser_native_sd_url"))
                .and_then(|v| v.as_str())
                .filter(|u| is_http_url(u));
            if let Some(primary) = hd.or(sd) {
                push_fb_video_variants(hd, sd, primary, post_id, page, seen_urls);
                return;
            }
            for v in map.values() {
                extract_fb_playable_recursive(v, post_id, page, seen_urls, depth + 1);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                extract_fb_playable_recursive(item, post_id, page, seen_urls, depth + 1);
            }
        }
        _ => {}
    }
}

fn push_fb_video_variants(
    hd: Option<&str>,
    sd: Option<&str>,
    primary: &str,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    if !seen_urls.insert(primary.to_string()) {
        return;
    }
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
    let idx = page.assets.len() + 1;
    let mut asset = make_asset(
        idx,
        format!("{post_id}_{idx}"),
        "video",
        page.thumbnail_url.clone(),
        primary.to_string(),
        None,
        None,
        None,
        "mp4".into(),
        variants,
    );
    asset.resolution_label = Some(if hd.is_some() { "HD".into() } else { "SD".into() });
    page.assets.push(asset);
    page.content_type_hint = Some(SocialContentType::Video);
}

fn extract_instagram_inline_scripts(
    doc: &Html,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let Ok(json_sel) = Selector::parse("script[type='application/json'], script:not([src])") else {
        return;
    };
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
            || trimmed.contains("xdt_shortcode_media")
            || trimmed.contains("xdt_api__v1__media__shortcode__web_info")
            || trimmed.contains("display_url"))
        {
            continue;
        }
        let parsed = serde_json::from_str::<Value>(trimmed)
            .ok()
            .or_else(|| try_extract_embedded_json_object(trimmed));
        if let Some(val) = parsed {
            extract_from_ig_json_tree(&val, post_id, page, seen_urls, 0);
            if !page.assets.is_empty() {
                return;
            }
        }
    }
}

fn extract_from_ig_json_tree(
    val: &Value,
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
                extract_from_ig_json_tree(item, post_id, page, seen_urls, depth + 1);
            }
        }
        Value::Object(map) => {
            if let Some(items) = val
                .pointer("/xdt_api__v1__media__shortcode__web_info/items")
                .and_then(|v| v.as_array())
            {
                for item in items {
                    if let Some(iobj) = item.as_object() {
                        let code_ok = iobj
                            .get("code")
                            .or_else(|| iobj.get("shortcode"))
                            .and_then(|v| v.as_str())
                            .is_none_or(|c| c == post_id);
                        if code_ok {
                            populate_ig_metadata_from_obj(iobj, page);
                            if let Some(cm) = iobj.get("carousel_media").and_then(|v| v.as_array())
                            {
                                page.reported_media_count = Some(cm.len());
                                for child in cm {
                                    extract_media_node(child, post_id, page, seen_urls);
                                }
                                return;
                            }
                            extract_media_node(item, post_id, page, seen_urls);
                            return;
                        }
                    }
                }
            }

            let matches_shortcode = map
                .get("shortcode")
                .or_else(|| map.get("code"))
                .and_then(|v| v.as_str())
                .is_some_and(|c| c == post_id);

            if matches_shortcode {
                populate_ig_metadata_from_obj(map, page);
                if let Some(cnt) = map
                    .get("carousel_media_count")
                    .or_else(|| map.get("media_count"))
                    .and_then(|v| v.as_u64())
                {
                    page.reported_media_count = Some(cnt as usize);
                }
            }

            if let Some(edges) = map
                .get("edge_sidecar_to_children")
                .and_then(|s| s.get("edges"))
                .and_then(|e| e.as_array())
            {
                if matches_shortcode || page.assets.is_empty() {
                    let reported = val
                        .pointer("/edge_sidecar_to_children/count")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as usize)
                        .unwrap_or(edges.len());
                    page.reported_media_count =
                        Some(page.reported_media_count.unwrap_or(0).max(reported.max(edges.len())));
                    for edge in edges {
                        if let Some(node) = edge.get("node") {
                            extract_media_node(node, post_id, page, seen_urls);
                        }
                    }
                    return;
                }
            }

            if let Some(items) = map.get("carousel_media").and_then(|v| v.as_array()) {
                if !items.is_empty() && matches_shortcode {
                    page.reported_media_count =
                        Some(page.reported_media_count.unwrap_or(0).max(items.len()));
                    for item in items {
                        extract_media_node(item, post_id, page, seen_urls);
                    }
                    return;
                }
            }

            if matches_shortcode
                && (map.contains_key("video_versions")
                    || map.contains_key("image_versions2")
                    || map.contains_key("display_url")
                    || map.contains_key("display_resources")
                    || map.contains_key("video_url"))
            {
                let is_video = map.get("is_video").and_then(|v| v.as_bool()).unwrap_or(false);
                extract_media_node(val, post_id, page, seen_urls);
                if is_video && page.assets.is_empty() {
                    page.saw_video_without_stream = true;
                }
                return;
            }

            for v in map.values() {
                extract_from_ig_json_tree(v, post_id, page, seen_urls, depth + 1);
            }
        }
        _ => {}
    }
}

/// Returns true when the URL path explicitly routes to a checkpoint/challenge/captcha endpoint.
/// Query parameters and HTML body strings are intentionally ignored to avoid false positives.
fn url_has_challenge_path(raw_url: &str) -> bool {
    let path = url::Url::parse(raw_url)
        .map(|u| u.path().to_lowercase())
        .unwrap_or_else(|_| {
            raw_url
                .split(['?', '#'])
                .next()
                .unwrap_or(raw_url)
                .to_lowercase()
        });
    ["/checkpoint", "/challenge", "/captcha"]
        .iter()
        .any(|seg| {
            path == *seg
                || path.starts_with(&format!("{seg}/"))
                || path.contains(&format!("{seg}/"))
                || path.ends_with(seg)
        })
}

/// Extracts visible text from an HTML body excluding `<script>`, `<style>`, `<noscript>`, `<template>`, and `<svg>`.
fn extract_visible_body_text(doc: &Html) -> String {
    let mut out = String::new();
    let Ok(body_sel) = Selector::parse("body") else {
        return out;
    };
    let Some(body) = doc.select(&body_sel).next() else {
        return out;
    };
    for node in body.descendants() {
        if let Some(text) = node.value().as_text() {
            let inside_non_visible = node.ancestors().any(|anc| {
                anc.value().as_element().is_some_and(|el| {
                    matches!(
                        el.name(),
                        "script" | "style" | "noscript" | "template" | "svg"
                    )
                })
            });
            if !inside_non_visible {
                let t = text.trim();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(t);
                    if out.len() >= 16_384 {
                        break;
                    }
                }
            }
        }
    }
    out.to_lowercase()
}

/// Detects genuine human-verification / CAPTCHA / checkpoint challenges using strong,
/// corroborating evidence (redirect path, interactive challenge DOM widgets, visible challenge
/// text, or explicit structured JSON checkpoint payloads). Incidental occurrences of `captcha`,
/// `recaptcha`, or `checkpoint` inside `<script>` bundles, CSS variables, or route tables are
/// never treated as challenges.
pub fn detect_genuine_challenge(status_code: u16, final_url: &str, body: &str) -> bool {
    if url_has_challenge_path(final_url) {
        return true;
    }

    let trimmed = body.trim();
    if trimmed.is_empty() {
        return false;
    }

    // Explicit structured JSON checkpoint response (not an HTML page bundle).
    if trimmed.starts_with('{') {
        let low = trimmed.to_lowercase();
        if let Ok(json) = serde_json::from_str::<Value>(trimmed) {
            let msg = json
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let err_type = json
                .get("error_type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let has_checkpoint_url = json
                .get("checkpoint_url")
                .and_then(|v| v.as_str())
                .is_some_and(|u| !u.trim().is_empty());
            if has_checkpoint_url
                || msg == "challenge_required"
                || msg == "checkpoint_required"
                || err_type.contains("checkpoint")
                || err_type.contains("challenge")
                || json.get("challenge").is_some_and(|v| v.is_object())
            {
                return true;
            }
        } else if (status_code == 400 || status_code == 401 || status_code == 403)
            && (low.contains("\"checkpoint_required\"")
                || low.contains("\"challenge_required\"")
                || low.contains("\"checkpoint_url\""))
        {
            return true;
        }
        return false;
    }

    let doc = Html::parse_document(body);

    // Check <title> for explicit challenge/verification pages.
    if let Ok(title_sel) = Selector::parse("title") {
        if let Some(title_el) = doc.select(&title_sel).next() {
            let title_low = title_el.text().collect::<String>().trim().to_lowercase();
            if [
                "security check",
                "verify you are human",
                "verify you're human",
                "verify you\u{2019}re human",
                "confirm you're human",
                "confirm you\u{2019}re human",
                "confirm it's you",
                "confirm it\u{2019}s you",
                "attention required",
                "just a moment...",
                "challenge required",
            ]
            .iter()
            .any(|p| title_low.contains(p))
            {
                return true;
            }
        }
    }

    // Check actual interactive challenge forms / CAPTCHA widgets in the DOM (never inside <script>).
    const CHALLENGE_SELECTORS: &[&str] = &[
        "form[action*='/checkpoint']",
        "form[action*='/challenge']",
        "form[action*='/captcha']",
        ".g-recaptcha",
        ".h-captcha",
        ".cf-turnstile",
        "div[data-sitekey]",
        "iframe[src*='recaptcha']",
        "iframe[src*='hcaptcha']",
        "iframe[src*='challenges.cloudflare.com']",
        "iframe[src*='arkoselabs']",
        "input[name='captcha']",
        "input[name='challenge']",
        "input[name='captcha_response']",
    ];
    for sel_str in CHALLENGE_SELECTORS {
        if let Ok(sel) = Selector::parse(sel_str) {
            if doc.select(&sel).next().is_some() {
                return true;
            }
        }
    }

    // Check visible rendered text (excluding <script>, <style>, <noscript>, <template>, <svg>).
    let visible = extract_visible_body_text(&doc);
    if visible.is_empty() {
        return false;
    }
    const STRONG_VISIBLE_PHRASES: &[&str] = &[
        "verify you are human",
        "verify you're human",
        "verify you\u{2019}re human",
        "confirm you are human",
        "confirm you're human",
        "confirm you\u{2019}re human",
        "confirm it's you",
        "confirm it\u{2019}s you",
        "help us confirm you own this account",
        "help us confirm you're human",
        "help us confirm it's you",
        "enter the characters you see",
        "enter the text from the image",
        "type the characters you see",
        "complete the security check",
        "security check required",
        "we detected unusual activity",
        "suspicious activity detected",
        "check the box to verify",
    ];
    if STRONG_VISIBLE_PHRASES.iter().any(|p| visible.contains(p)) {
        return true;
    }

    // Corroborate `captcha` in visible text with explicit human-verification intent words.
    if visible.contains("captcha")
        && [
            "verify",
            "confirm",
            "complete",
            "security check",
            "enter",
            "robot",
            "human",
            "solve",
        ]
        .iter()
        .any(|w| visible.contains(w))
    {
        return true;
    }

    false
}

/// Classifies an HTTP status + redirect URL + body snippet into a specific `SocialErrorKind`.
/// Never blames login for HTTP 429, network errors, deleted pages, or ordinary parser misses.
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

    // Genuine anti-bot / CAPTCHA / checkpoint challenges (never bypass!)
    if detect_genuine_challenge(status_code, final_url, body) {
        return SocialErrorKind::ChallengeOrAntiBot;
    }

    // Explicit rate limiting reported inside HTTP 200/400/401/403 JSON payloads or visible text
    let trimmed = body.trim();
    if trimmed.starts_with('{')
        && (body_low.contains("please wait a few minutes before you try again")
            || body_low.contains("rate limit exceeded")
            || body_low.contains("too many requests"))
    {
        return SocialErrorKind::RateLimited;
    }
    if !trimmed.starts_with('{')
        && (body_low.contains("please wait a few minutes before you try again")
            || body_low.contains("rate limit exceeded")
            || body_low.contains("too many requests"))
    {
        let doc = Html::parse_document(body);
        let vis = extract_visible_body_text(&doc);
        if vis.contains("please wait a few minutes before you try again")
            || vis.contains("rate limit exceeded")
            || vis.contains("too many requests")
        {
            return SocialErrorKind::RateLimited;
        }
    }

    // Geographic restriction
    if body_low.contains("not available in your country")
        || body_low.contains("geo-restricted")
        || body_low.contains("region restricted")
    {
        return SocialErrorKind::GeoRestricted;
    }

    // Explicit deleted / unavailable post pages
    if body_low.contains("sorry, this page isn't available")
        || body_low.contains("this post has been deleted")
        || body_low.contains("page not found")
        || body_low.contains("the link you followed may be broken")
        || body_low.contains("this content isn't available right now")
        || body_low.contains("this content isn\\u2019t available right now")
        || body_low.contains("this content isn’t available right now")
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

    // Genuine login wall redirect or explicit login form
    let redirected_to_login = url_low.contains("/accounts/login")
        || url_low.contains("/login.php")
        || url_low.contains("/login/")
        || url_low.ends_with("/login");
    let has_public_ig_tokens =
        body.contains("\"PolarisSiteData\"") || body.contains("[\"LSD\"");
    if redirected_to_login
        || body_low.contains("id=\"login_form\"")
        || body_low.contains("login • instagram")
        || body_low.contains("you must log in to continue")
        || body_low.contains("log in to facebook to see")
        || (!has_public_ig_tokens
            && (body_low.contains("\"require_login\":true")
                || body_low.contains("\"loginpage\"")))
    {
        return SocialErrorKind::LoginRequired;
    }

    // Instagram returns `"pageID":"httpErrorPage"` with no og:* tags for deleted OR restricted posts.
    if platform == SocialPlatform::Instagram
        && body.contains("\"pageID\":\"httpErrorPage\"")
        && !body.contains("property=\"og:")
    {
        return SocialErrorKind::MediaUnavailable;
    }

    if status_code == 401 || status_code == 403 {
        return SocialErrorKind::AuthorizedFollowerRequired;
    }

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

            if let Some(author) = map.get("author").and_then(|v| v.as_object()) {
                if page.author_name.is_none() {
                    page.author_name = author
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                }
                if page.username.is_none() {
                    page.username = author
                        .get("alternateName")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim_start_matches('@').to_string());
                }
                if page.profile_image_url.is_none() {
                    page.profile_image_url = author
                        .get("image")
                        .and_then(|v| {
                            v.as_str()
                                .or_else(|| v.get("url").and_then(|u| u.as_str()))
                        })
                        .filter(|u| is_http_url(u))
                        .map(str::to_string);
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
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.as_array().and_then(|a| a.first()?.as_str()))
                    })
                    .filter(|u| is_http_url(u))
                    .map(str::to_string);
            }

            if typ.contains("videoobject") {
                if let Some(cu) = map
                    .get("contentUrl")
                    .and_then(|v| v.as_str())
                    .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
                {
                    if seen_urls.insert(cu.to_string()) {
                        let w = map.get("width").and_then(parse_dim);
                        let h = map.get("height").and_then(parse_dim);
                        let dur = map
                            .get("duration")
                            .and_then(|v| v.as_str())
                            .and_then(parse_iso_duration);
                        let fmt = infer_format_from_url_or_mime(
                            cu,
                            map.get("encodingFormat").and_then(|v| v.as_str()),
                            "mp4",
                        );
                        let idx = page.assets.len() + 1;
                        let res_lbl = format_dims(w, h);
                        let thumb = map
                            .get("thumbnailUrl")
                            .and_then(|v| {
                                v.as_str()
                                    .or_else(|| v.as_array().and_then(|a| a.first()?.as_str()))
                            })
                            .map(str::to_string)
                            .or_else(|| page.thumbnail_url.clone());
                        page.assets.push(make_asset(
                            idx,
                            format!("{post_id}_{idx}"),
                            "video",
                            thumb,
                            cu.to_string(),
                            w,
                            h,
                            dur,
                            fmt.clone(),
                            vec![SocialMediaVariant {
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
                        ));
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
                        let fmt = infer_format_from_url_or_mime(
                            cu,
                            map.get("encodingFormat").and_then(|v| v.as_str()),
                            "jpg",
                        );
                        let idx = page.assets.len() + 1;
                        let res_lbl = format_dims(w, h);
                        page.assets.push(make_asset(
                            idx,
                            format!("{post_id}_{idx}"),
                            "image",
                            Some(cu.to_string()),
                            cu.to_string(),
                            w,
                            h,
                            None,
                            fmt.clone(),
                            vec![SocialMediaVariant {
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
                        ));
                    }
                }
            }

            for k in ["image", "video", "associatedMedia"] {
                if let Some(sub) = map.get(k) {
                    if let Some(arr) = sub.as_array() {
                        for item in arr {
                            if let Some(s) = item
                                .as_str()
                                .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
                            {
                                if k == "image" && seen_urls.insert(s.to_string()) {
                                    let idx = page.assets.len() + 1;
                                    let fmt = infer_format_from_url_or_mime(s, None, "jpg");
                                    page.assets.push(make_asset(
                                        idx,
                                        format!("{post_id}_{idx}"),
                                        "image",
                                        Some(s.to_string()),
                                        s.to_string(),
                                        None,
                                        None,
                                        None,
                                        fmt.clone(),
                                        vec![SocialMediaVariant {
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
                                    ));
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
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| format!("{post_id}_{}", page.assets.len() + 1));

    let orig_w = obj
        .get("original_width")
        .or_else(|| node.pointer("/dimensions/width"))
        .and_then(parse_dim);
    let orig_h = obj
        .get("original_height")
        .or_else(|| node.pointer("/dimensions/height"))
        .and_then(parse_dim);

    let mut video_variants = Vec::new();
    if let Some(vv) = obj.get("video_versions").and_then(|v| v.as_array()) {
        // Keep highest quality first (largest area; tie-break by lowest Threads `type` enum like 101).
        let mut ranked: Vec<(u64, u64, usize, &Value)> = vv
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let w = item.get("width").and_then(parse_dim).or(orig_w).unwrap_or(0) as u64;
                let h = item.get("height").and_then(parse_dim).or(orig_h).unwrap_or(0) as u64;
                let type_rank = item.get("type").and_then(|t| t.as_u64()).unwrap_or(u64::MAX);
                (w * h, type_rank, i, item)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for (_, _, vi, item) in ranked {
            if let Some(u) = item
                .get("url")
                .and_then(|x| x.as_str())
                .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
            {
                let w = item.get("width").and_then(parse_dim).or(orig_w);
                let h = item.get("height").and_then(parse_dim).or(orig_h);
                let fmt = infer_format_from_url_or_mime(u, None, "mp4");
                video_variants.push(SocialMediaVariant {
                    variant_id: format!("v_{vi}"),
                    label: format_dims(w, h)
                        .unwrap_or_else(|| format!("Video variant {}", vi + 1)),
                    url: Some(u.to_string()),
                    format: Some(fmt),
                    width: w,
                    height: h,
                    bitrate_kbps: None,
                    filesize_bytes: None,
                    has_audio: obj.get("has_audio").and_then(|v| v.as_bool()),
                    video_codec: None,
                    audio_codec: None,
                    is_ytdlp_format: false,
                    ytdlp_format_id: None,
                });
            }
        }
    }
    if let Some(vu) = obj
        .get("video_url")
        .and_then(|v| v.as_str())
        .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
    {
        let fmt = infer_format_from_url_or_mime(vu, None, "mp4");
        video_variants.push(SocialMediaVariant {
            variant_id: "video_url".into(),
            label: format_dims(orig_w, orig_h).unwrap_or_else(|| "Original Video".into()),
            url: Some(vu.to_string()),
            format: Some(fmt),
            width: orig_w,
            height: orig_h,
            bitrate_kbps: None,
            filesize_bytes: None,
            has_audio: obj.get("has_audio").and_then(|v| v.as_bool()),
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
            if let Some(u) = item
                .get("url")
                .and_then(|x| x.as_str())
                .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
            {
                let w = item.get("width").and_then(parse_dim);
                let h = item.get("height").and_then(parse_dim);
                let fmt = infer_format_from_url_or_mime(u, None, "jpg");
                image_variants.push(SocialMediaVariant {
                    variant_id: format!("img_{ii}"),
                    label: format_dims(w, h)
                        .unwrap_or_else(|| format!("Image variant {}", ii + 1)),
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
    if let Some(dr) = obj.get("display_resources").and_then(|d| d.as_array()) {
        for (di, item) in dr.iter().enumerate() {
            if let Some(u) = item
                .get("src")
                .and_then(|x| x.as_str())
                .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
            {
                let w = item.get("config_width").and_then(parse_dim);
                let h = item.get("config_height").and_then(parse_dim);
                let fmt = infer_format_from_url_or_mime(u, None, "jpg");
                image_variants.push(SocialMediaVariant {
                    variant_id: format!("dr_{di}"),
                    label: format_dims(w, h).unwrap_or_else(|| format!("Image {}", di + 1)),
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
    if let Some(du) = obj
        .get("display_url")
        .and_then(|v| v.as_str())
        .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
    {
        let fmt = infer_format_from_url_or_mime(du, None, "jpg");
        image_variants.push(SocialMediaVariant {
            variant_id: "display_url".into(),
            label: format_dims(orig_w, orig_h).unwrap_or_else(|| "Original Image".into()),
            url: Some(du.to_string()),
            format: Some(fmt),
            width: orig_w,
            height: orig_h,
            bitrate_kbps: None,
            filesize_bytes: None,
            has_audio: None,
            video_codec: None,
            audio_codec: None,
            is_ytdlp_format: false,
            ytdlp_format_id: None,
        });
    }

    // Sort images largest pixel area first and deduplicate identical URLs.
    image_variants.sort_by(|a, b| {
        let aa = a.width.unwrap_or(0) as u64 * a.height.unwrap_or(0) as u64;
        let ba = b.width.unwrap_or(0) as u64 * b.height.unwrap_or(0) as u64;
        ba.cmp(&aa)
    });
    dedup_variants_by_url(&mut image_variants);
    dedup_variants_by_url(&mut video_variants);

    let is_video = obj.get("is_video").and_then(|v| v.as_bool()).unwrap_or(false)
        || !video_variants.is_empty();

    if is_video {
        let Some(best) = video_variants.first().cloned() else {
            // Preserve the thumbnail for preview ONLY — do not emit cover as downloadable media.
            if page.thumbnail_url.is_none() {
                page.thumbnail_url = image_variants.first().and_then(|v| v.url.clone());
            }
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
        page.assets.push(make_asset(
            idx,
            node_id,
            "video",
            thumb,
            primary_url.clone(),
            best.width,
            best.height,
            obj.get("video_duration").and_then(|v| v.as_f64()),
            fmt,
            video_variants,
        ));
    } else if let Some(best) = image_variants.first().cloned() {
        let Some(ref primary_url) = best.url else {
            return;
        };
        if !seen_urls.insert(primary_url.clone()) {
            return;
        }
        let fmt = best.format.clone().unwrap_or_else(|| "jpg".into());
        let idx = page.assets.len() + 1;
        page.assets.push(make_asset(
            idx,
            node_id,
            "image",
            Some(primary_url.clone()),
            primary_url.clone(),
            best.width,
            best.height,
            None,
            fmt,
            image_variants,
        ));
    }
}

fn extract_fb_subattachment(
    node: &Value,
    post_id: &str,
    page: &mut ParsedPublicPage,
    seen_urls: &mut HashSet<String>,
) {
    let media = node.get("media").unwrap_or(node);
    let typ = media
        .get("__typename")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if typ == "Video" {
        let hd = media
            .get("playable_url_quality_hd")
            .and_then(|v| v.as_str())
            .filter(|u| is_http_url(u));
        let sd = media
            .get("playable_url")
            .and_then(|v| v.as_str())
            .filter(|u| is_http_url(u));
        if let Some(primary) = hd.or(sd) {
            push_fb_video_variants(hd, sd, primary, post_id, page, seen_urls);
            return;
        }
    }
    let img_obj = media
        .get("photo_image")
        .or_else(|| media.get("image"))
        .or_else(|| media.get("viewer_image"));
    if let Some(u) = img_obj
        .and_then(|i| i.get("uri"))
        .and_then(|v| v.as_str())
        .filter(|u| is_http_url(u) && !is_generic_logo_url(u))
    {
        if seen_urls.insert(u.to_string()) {
            let w = img_obj.and_then(|i| i.get("width")).and_then(parse_dim);
            let h = img_obj.and_then(|i| i.get("height")).and_then(parse_dim);
            let fmt = infer_format_from_url_or_mime(u, None, "jpg");
            let idx = page.assets.len() + 1;
            let res_lbl = format_dims(w, h);
            let aid = media
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{post_id}_{idx}"));
            page.assets.push(make_asset(
                idx,
                aid,
                "image",
                Some(u.to_string()),
                u.to_string(),
                w,
                h,
                None,
                fmt.clone(),
                vec![SocialMediaVariant {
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
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn make_asset(
    index: usize,
    asset_id: String,
    media_type: &str,
    thumbnail_url: Option<String>,
    media_url: String,
    width: Option<u32>,
    height: Option<u32>,
    duration_seconds: Option<f64>,
    original_format: String,
    variants: Vec<SocialMediaVariant>,
) -> SocialMediaAsset {
    SocialMediaAsset {
        index,
        asset_id,
        media_type: media_type.to_string(),
        thumbnail_url,
        media_url: Some(media_url),
        width,
        height,
        duration_seconds,
        resolution_label: format_dims(width, height),
        filesize_bytes: None,
        filename_hint: format!("{index:02}_{media_type}.{original_format}"),
        original_format,
        variants,
        downloadable: true,
        validated: false,
        content_type_header: None,
        is_poster_only: false,
        unavailable_reason: None,
        media_kind: Some(media_type.to_string()),
        source_relation: None,
        status_id: None,
        post_permalink: None,
        author_handle: None,
        published_at: None,
    }
}

fn finalize_page(page: &mut ParsedPublicPage, platform: SocialPlatform, final_url: &str) {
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
}

fn dedup_variants_by_url(variants: &mut Vec<SocialMediaVariant>) {
    let mut seen = HashSet::new();
    variants.retain(|v| match v.url.as_deref() {
        Some(u) => seen.insert(u.to_string()),
        None => true,
    });
}

fn try_extract_embedded_json_object(script: &str) -> Option<Value> {
    let start = script.find('{')?;
    let end = script.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<Value>(&script[start..=end]).ok()
}

fn unix_ts_to_iso(ts: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(ts, 0).map(|dt| dt.to_rfc3339())
}

fn is_http_url(u: &str) -> bool {
    let low = u.trim().to_lowercase();
    low.starts_with("https://") || low.starts_with("http://")
}

pub fn is_generic_logo_url(u: &str) -> bool {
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
        let trimmed = after.trim_end();
        let trimmed = trimmed
            .strip_suffix("\".")
            .or_else(|| trimmed.strip_suffix("”."))
            .or_else(|| trimmed.strip_suffix('”'))
            .or_else(|| trimmed.strip_suffix('"'))
            .unwrap_or(trimmed);
        return trimmed.trim().to_string();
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
    let h = caps
        .get(1)
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .unwrap_or(0.0);
    let m = caps
        .get(2)
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .unwrap_or(0.0);
    let sec = caps
        .get(3)
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .unwrap_or(0.0);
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
            return if fmt == "jpeg" { "jpg".to_string() } else { fmt };
        }
    }
    if let Ok(parsed) = url::Url::parse(url) {
        if let Some(last) = parsed.path_segments().and_then(|mut s| s.next_back()) {
            if let Some((_, ext)) = last.rsplit_once('.') {
                let e = ext.to_lowercase();
                if [
                    "jpg", "jpeg", "png", "webp", "avif", "heic", "gif", "mp4", "webm", "mov",
                    "m4a", "mp3",
                ]
                .contains(&e.as_str())
                {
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
        let parsed = parse_public_social_html(
            html,
            SocialPlatform::Instagram,
            "ABC",
            "https://www.instagram.com/reel/ABC/",
        );
        assert_eq!(parsed.username.as_deref(), Some("alexphoto"));
        assert_eq!(parsed.caption.as_deref(), Some("Coastal sunrise!"));
        assert_eq!(parsed.published_at.as_deref(), Some("2026-12-01"));
        assert_eq!(parsed.assets.len(), 1);
        assert_eq!(parsed.assets[0].media_type, "video");
        assert_eq!(parsed.assets[0].duration_seconds, Some(75.0));
        assert_eq!(
            parsed.assets[0].resolution_label.as_deref(),
            Some("1080×1920")
        );
    }

    #[test]
    fn parses_instagram_embed_reel_and_cover_only_and_broken_fixture() {
        // Broken embed fixture using exact regression shortcode casing
        let broken = r#"<script>s.handle({"define":[["init",[],[ {"isRichEmbed":false,"isSidecar":false,"contextJSON":null} ],0]]});</script><div class="EmbedBrokenMedia"></div>"#;
        assert!(matches!(
            parse_instagram_embed_html(broken, "DhjwQ4o0zKk"),
            EmbedParseResult::BrokenMedia
        ));

        // Cover-only video embed (common on modern Reels): MUST NOT expose cover as downloadable image
        let cover_only_payload = serde_json::json!({
            "gql_data": {
                "shortcode_media": {
                    "id": "4063303555376951972",
                    "shortcode": "DhjwQ4o0zKk",
                    "is_video": true,
                    "product_type": "clips",
                    "dimensions": { "width": 1080, "height": 1920 },
                    "video_duration": 14.2,
                    "display_url": "https://cdn.example.com/poster.jpg",
                    "owner": { "username": "creator_demo" },
                    "edge_media_to_caption": { "edges": [{ "node": { "text": "Demo Reel" } }] }
                }
            }
        });
        let init_json = serde_json::json!({ "contextJSON": cover_only_payload.to_string() });
        let cover_html = format!(r#"<script>x.handle("init",[],["placeholder"]);"init",[],[{init_json}],0</script>"#);
        let EmbedParseResult::Found(cover_page) =
            parse_instagram_embed_html(&cover_html, "DhjwQ4o0zKk")
        else {
            panic!("expected Found");
        };
        assert!(cover_page.saw_video_without_stream);
        assert!(cover_page.assets.is_empty(), "cover image must not become downloadable asset");
        assert_eq!(cover_page.thumbnail_url.as_deref(), Some("https://cdn.example.com/poster.jpg"));
        assert_eq!(cover_page.username.as_deref(), Some("creator_demo"));
        assert_eq!(cover_page.caption.as_deref(), Some("Demo Reel"));

        // Direct video_url Reel embed
        let video_payload = serde_json::json!({
            "gql_data": {
                "shortcode_media": {
                    "id": "4063303555376951972",
                    "shortcode": "DhjwQ4o0zKk",
                    "is_video": true,
                    "product_type": "clips",
                    "dimensions": { "width": 1080, "height": 1920 },
                    "video_duration": 9.5,
                    "video_url": "https://cdn.example.com/reel.mp4",
                    "display_url": "https://cdn.example.com/poster.jpg",
                    "owner": { "username": "creator_demo" }
                }
            }
        });
        let init_vid = serde_json::json!({ "contextJSON": video_payload.to_string() });
        let vid_html = format!(r#"<script>"init",[],[{init_vid}],0</script>"#);
        let EmbedParseResult::Found(vid_page) =
            parse_instagram_embed_html(&vid_html, "DhjwQ4o0zKk")
        else {
            panic!("expected Found");
        };
        assert_eq!(vid_page.assets.len(), 1);
        assert_eq!(vid_page.assets[0].media_type, "video");
        assert_eq!(vid_page.assets[0].media_url.as_deref(), Some("https://cdn.example.com/reel.mp4"));
        assert_eq!(vid_page.content_type_hint, Some(SocialContentType::Reel));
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
        let parsed = parse_public_social_html(
            html,
            SocialPlatform::Instagram,
            "SIDE1",
            "https://www.instagram.com/p/SIDE1/",
        );
        assert_eq!(parsed.reported_media_count, Some(3));
        assert_eq!(parsed.assets.len(), 3);
        assert_eq!(parsed.assets[0].media_type, "image");
        assert_eq!(parsed.assets[1].media_type, "video");
        assert_eq!(parsed.assets[2].media_type, "image");
        assert_eq!(parsed.assets[2].original_format, "webp");
    }

    #[test]
    fn never_turns_og_image_into_downloadable_asset_for_reels() {
        let html = r#"<html><head>
        <meta property="og:title" content="User (@user) on Instagram" />
        <meta property="og:image" content="https://cdn.example.com/thumb.jpg" />
        </head></html>"#;
        let parsed = parse_public_social_html_typed(
            html,
            SocialPlatform::Instagram,
            "REEL1",
            "https://www.instagram.com/reel/REEL1/",
            Some(SocialContentType::Reel),
        );
        assert!(parsed.assets.is_empty());
        assert!(parsed.saw_video_without_stream);
        assert_eq!(parsed.thumbnail_url.as_deref(), Some("https://cdn.example.com/thumb.jpg"));
    }

    #[test]
    fn threads_sjs_matches_exact_code_and_follows_linked_media() {
        let html = r#"<html><body>
        <script data-sjs>
        {"require":[["Server",null,[{"other":{"code":"WRONG","video_versions":[{"type":101,"url":"https://cdn.example.com/wrong.mp4"}]}},{"media":{"code":"TARGET1","taken_at":1742305717,"user":{"username":"alice"},"caption":{"text":"Reposted clip"},"video_versions":[],"text_post_app_info":{"linked_inline_media":{"original_width":1080,"original_height":1920,"video_versions":[{"type":102,"url":"https://cdn.example.com/low.mp4"},{"type":101,"url":"https://cdn.example.com/best.mp4"}]}}}}]]]}
        </script></body></html>"#;
        let parsed = parse_public_social_html(
            html,
            SocialPlatform::Threads,
            "TARGET1",
            "https://www.threads.com/@alice/post/TARGET1",
        );
        assert_eq!(parsed.username.as_deref(), Some("alice"));
        assert_eq!(parsed.caption.as_deref(), Some("Reposted clip"));
        assert_eq!(parsed.assets.len(), 1);
        assert_eq!(parsed.assets[0].media_url.as_deref(), Some("https://cdn.example.com/best.mp4"));
    }

    #[test]
    fn facebook_isolates_node_v2_story_and_ignores_recent_posts() {
        let html = r#"<html><body>
        <script type="application/json">
        {"recent_posts":[{"attachments":[{"media":{"__typename":"Photo","id":"999","image":{"uri":"https://cdn.example.com/wrong.jpg"}}}]}],"data":{"node_v2":{"__typename":"Story","post_id":"12345","creation_time":1750000000,"comet_sections":{"content":{"story":{"actors":[{"name":"Page Name"}],"message":{"text":"Album post"}}}},"attachments":[{"styles":{"attachment":{"all_subattachments":{"count":2,"nodes":[{"media":{"__typename":"Photo","id":"1","image":{"uri":"https://cdn.example.com/fb1.jpg","width":1200,"height":900}}},{"media":{"__typename":"Photo","id":"2","image":{"uri":"https://cdn.example.com/fb2.jpg","width":1080,"height":1080}}}]}}}}]}}}
        </script></body></html>"#;
        let parsed = parse_public_social_html(
            html,
            SocialPlatform::Facebook,
            "12345",
            "https://www.facebook.com/page/posts/12345",
        );
        assert_eq!(parsed.author_name.as_deref(), Some("Page Name"));
        assert_eq!(parsed.caption.as_deref(), Some("Album post"));
        assert_eq!(parsed.assets.len(), 2);
        assert_eq!(parsed.assets[0].media_url.as_deref(), Some("https://cdn.example.com/fb1.jpg"));
        assert_eq!(parsed.assets[1].media_url.as_deref(), Some("https://cdn.example.com/fb2.jpg"));
    }

    #[test]
    fn distinguishes_rate_limit_http_error_page_and_parser_failure_from_login_wall() {
        assert_eq!(
            classify_response_error(
                429,
                "https://www.instagram.com/p/ABC/",
                "",
                SocialPlatform::Instagram
            ),
            SocialErrorKind::RateLimited
        );
        assert_eq!(
            classify_response_error(
                404,
                "https://www.facebook.com/reel/1",
                "",
                SocialPlatform::Facebook
            ),
            SocialErrorKind::DeletedOrNotFound
        );
        assert_eq!(
            classify_response_error(
                200,
                "https://www.instagram.com/p/DhjwQ4o0zKk/",
                r#"{"pageID":"httpErrorPage"}"#,
                SocialPlatform::Instagram
            ),
            SocialErrorKind::MediaUnavailable
        );
        assert_eq!(
            classify_response_error(
                200,
                "https://www.facebook.com/post/1",
                r#"{"title":"This content isn\u2019t available right now"}"#,
                SocialPlatform::Facebook
            ),
            SocialErrorKind::DeletedOrNotFound
        );
        assert_eq!(
            classify_response_error(
                200,
                "https://www.facebook.com/post/1",
                r#"<form id="login_form"></form>"#,
                SocialPlatform::Facebook
            ),
            SocialErrorKind::LoginRequired
        );
        assert_eq!(
            classify_response_error(
                200,
                "https://www.threads.com/@a/post/1",
                "<html><body>Hello</body></html>",
                SocialPlatform::Threads
            ),
            SocialErrorKind::ParserFailure
        );
        assert_eq!(
            classify_response_error(
                200,
                "https://www.instagram.com/accounts/login/?next=/p/1/",
                "Login • Instagram",
                SocialPlatform::Instagram
            ),
            SocialErrorKind::LoginRequired
        );
        assert_eq!(
            classify_response_error(
                200,
                "https://www.instagram.com/p/1/",
                "This account is private",
                SocialPlatform::Instagram
            ),
            SocialErrorKind::PrivateContent
        );
        assert_eq!(
            classify_response_error(
                200,
                "https://www.facebook.com/checkpoint/123",
                "verify you are human",
                SocialPlatform::Facebook
            ),
            SocialErrorKind::ChallengeOrAntiBot
        );
    }

    #[test]
    fn incidental_captcha_script_and_config_references_are_not_challenges() {
        // Mirrors real Instagram HTTP 200 HTML containing benign allowlists, telemetry names,
        // route tables, and CSS variables with `captcha` / `recaptcha` / `checkpoint` / `challenge`.
        let normal_ig_html = r##"<!doctype html><html><head>
        <title>Instagram</title>
        <meta property="og:title" content='Madison on Instagram: "#singing"' />
        <meta property="og:description" content='104K likes, 2,189 comments - evehaven4ever on December 23, 2026: "#singing".' />
        <meta property="og:url" content="https://www.instagram.com/evehaven4ever/reel/DhT4mBCRdhe/" />
        <meta property="og:image" content="https://cdn.example.com/poster.jpg" />
        <meta property="og:video" content="https://cdn.example.com/clip.mp4" />
        <style>:root { --challenge-width: 460px; --polaris-challenge-width: 460px; }</style>
        <script src="https://static.cdn.example.com/arkose_captcha_loader.js"></script>
        <script type="application/json">
        {"PolarisSiteData":{},"thirdParty":["arkose_captcha","google_recaptcha","whatsapp_arkose_captcha"],"modules":["553648129.polaris.AuthPlatformReCaptcha","CAAReCaptchaDialog.react"],"routes":["\/checkpoint\/block\/","\/checkpoint\/"],"fragBlacklist":["checkpoint_data"]}
        </script>
        </head><body><div id="mount"></div></body></html>"##;

        assert!(!detect_genuine_challenge(
            200,
            "https://www.instagram.com/p/DhT4mBCRdhe/",
            normal_ig_html
        ));
        assert_ne!(
            classify_response_error(
                200,
                "https://www.instagram.com/p/DhT4mBCRdhe/",
                normal_ig_html,
                SocialPlatform::Instagram
            ),
            SocialErrorKind::ChallengeOrAntiBot
        );

        let parsed = parse_public_social_html_typed(
            normal_ig_html,
            SocialPlatform::Instagram,
            "DhT4mBCRdhe",
            "https://www.instagram.com/p/DhT4mBCRdhe/",
            Some(SocialContentType::Reel),
        );
        assert_eq!(parsed.username.as_deref(), Some("evehaven4ever"));
        assert_eq!(parsed.caption.as_deref(), Some("#singing"));
        assert_eq!(parsed.assets.len(), 1);
        assert_eq!(
            parsed.assets[0].media_url.as_deref(),
            Some("https://cdn.example.com/clip.mp4")
        );
    }

    #[test]
    fn detects_genuine_challenge_interstitials_and_checkpoint_json() {
        // 1. Visible human verification page
        let visible_challenge = r#"<html><head><title>Security Check</title></head><body><h1>Verify you are human</h1><p>Please complete the security check to continue.</p></body></html>"#;
        assert_eq!(
            classify_response_error(
                200,
                "https://www.instagram.com/p/ABC/",
                visible_challenge,
                SocialPlatform::Instagram
            ),
            SocialErrorKind::ChallengeOrAntiBot
        );

        // 2. Interactive reCAPTCHA widget + form
        let form_challenge = r#"<html><body><form action="/checkpoint/verify/" method="post"><div class="g-recaptcha" data-sitekey="abc123"></div></form></body></html>"#;
        assert_eq!(
            classify_response_error(
                403,
                "https://www.instagram.com/p/ABC/",
                form_challenge,
                SocialPlatform::Instagram
            ),
            SocialErrorKind::ChallengeOrAntiBot
        );

        // 3. Explicit Instagram JSON challenge_required response
        let json_challenge = r#"{"message":"challenge_required","challenge":{"url":"https://www.instagram.com/challenge/"},"status":"fail"}"#;
        assert_eq!(
            classify_response_error(
                400,
                "https://www.instagram.com/p/ABC/",
                json_challenge,
                SocialPlatform::Instagram
            ),
            SocialErrorKind::ChallengeOrAntiBot
        );

        // 4. Redirect to /challenge/ path
        assert_eq!(
            classify_response_error(
                200,
                "https://www.instagram.com/challenge/?next=/p/ABC/",
                "<html><body></body></html>",
                SocialPlatform::Instagram
            ),
            SocialErrorKind::ChallengeOrAntiBot
        );
    }
}
