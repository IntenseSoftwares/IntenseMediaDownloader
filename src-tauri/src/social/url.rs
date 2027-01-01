//! URL recognition, normalization, and text extraction for Instagram, Threads, and Facebook.

use crate::social::{SocialContentType, SocialDetectedUrl, SocialPlatform};
use once_cell::sync::Lazy;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use url::Url;

static URL_EXTRACT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)https?://[^\s<>"{}|\\^`]+"#).unwrap());

static MD_LINK_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\[[^\]]*\]\((https?://[^)\s]+)\)"#).unwrap());

const TRACKING_PARAMS: &[&str] = &[
    "igshid",
    "igsh",
    "fbclid",
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "xmt",
    "slof",
    "ref",
    "ref_src",
    "rdid",
    "share_url",
];

fn hash_short_id(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    hex::encode(&h.finalize()[..8])
}

fn trim_trailing_url_punctuation(raw: &str) -> &str {
    let mut s = raw.trim();
    loop {
        let next = s
            .trim_end_matches([',', '.', ';', ':', '!', '?', '\'', '"'])
            .trim_end_matches(')');
        // Only strip ')' if parentheses are unbalanced
        if next.len() < s.len() && s.ends_with(')') {
            let open = s.chars().filter(|&c| c == '(').count();
            let close = s.chars().filter(|&c| c == ')').count();
            if close <= open {
                return s.trim_end_matches([',', '.', ';', ':', '!', '?', '\'', '"']);
            }
        }
        if next.len() == s.len() {
            break;
        }
        s = next;
    }
    s.trim_end_matches(']')
}

fn strip_tracking_params(u: &mut Url) {
    let kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| {
            let kl = k.to_lowercase();
            !TRACKING_PARAMS.contains(&kl.as_str())
        })
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if kept.is_empty() {
        u.set_query(None);
    } else {
        let mut ser = u.query_pairs_mut();
        ser.clear();
        for (k, v) in kept {
            ser.append_pair(&k, &v);
        }
    }
    u.set_fragment(None);
}

pub fn parse_social_url(raw_url: &str) -> Option<SocialDetectedUrl> {
    let cleaned = trim_trailing_url_punctuation(raw_url.trim().trim_matches('"').trim_matches('\''));
    if cleaned.is_empty() {
        return None;
    }
    let with_scheme = if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
        cleaned.to_string()
    } else if cleaned.contains("instagram.com")
        || cleaned.contains("threads.net")
        || cleaned.contains("threads.com")
        || cleaned.contains("facebook.com")
        || cleaned.contains("fb.watch")
    {
        format!("https://{}", cleaned.trim_start_matches('/'))
    } else {
        return None;
    };

    let mut parsed = Url::parse(&with_scheme).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    let host_bare = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("web.").trim_start_matches("mbasic.");

    if host_bare == "instagram.com" || host_bare == "instagr.am" {
        return parse_instagram(&mut parsed, cleaned);
    }
    if host_bare == "threads.com" || host_bare == "threads.net" {
        return parse_threads(&mut parsed, cleaned);
    }
    if host_bare == "facebook.com" || host_bare == "fb.watch" || host_bare == "fb.com" {
        return parse_facebook(&mut parsed, host_bare, cleaned);
    }
    if host_bare == "x.com"
        || host_bare == "twitter.com"
        || host_bare == "mobile.x.com"
        || host_bare == "mobile.twitter.com"
        || host_bare == "t.co"
    {
        return crate::social::x_provider::parse_x_url(cleaned);
    }
    None
}

const INSTAGRAM_SHORTCODE_ALPHABET: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn is_valid_instagram_shortcode(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 64
        && code
            .bytes()
            .all(|b| INSTAGRAM_SHORTCODE_ALPHABET.contains(&b))
}

/// Decodes an Instagram shortcode into its numeric media PK (base64 alphabet), if valid.
pub fn instagram_shortcode_to_media_id(shortcode: &str) -> Option<u64> {
    let trimmed = shortcode.trim();
    let code = if trimmed.len() > 28 {
        &trimmed[..trimmed.len() - 28]
    } else {
        trimmed
    };
    if code.is_empty() {
        return None;
    }
    let mut value: u64 = 0;
    for b in code.bytes() {
        let digit = INSTAGRAM_SHORTCODE_ALPHABET.iter().position(|&c| c == b)? as u64;
        value = value.checked_mul(64)?.checked_add(digit)?;
    }
    Some(value)
}

fn strip_embed_suffix(raw: &str) -> &str {
    raw.trim_end_matches('/')
        .strip_suffix("/embed/captioned")
        .or_else(|| raw.trim_end_matches('/').strip_suffix("/embed"))
        .unwrap_or(raw)
        .trim_end_matches('/')
}

fn parse_instagram(u: &mut Url, raw: &str) -> Option<SocialDetectedUrl> {
    strip_tracking_params(u);
    let cleaned_path = strip_embed_suffix(u.path());
    let parts: Vec<&str> = cleaned_path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }

    let first = parts[0].to_lowercase();
    let is_short = u
        .host_str()
        .is_some_and(|h| h.to_lowercase().ends_with("instagr.am"));

    let (content_type, post_id, username, is_profile, unsupported_reason) =
        if matches!(first.as_str(), "p" | "reel" | "reels" | "tv") && parts.len() >= 2 {
            let code = parts[1];
            if !is_valid_instagram_shortcode(code) {
                return None;
            }
            let ct = match first.as_str() {
                "reel" | "reels" => SocialContentType::Reel,
                "tv" => SocialContentType::Video,
                _ => SocialContentType::Post,
            };
            (ct, code.to_string(), None, false, None)
        } else if first == "share" && parts.len() >= 2 {
            // /share/reel/{code}, /share/p/{code}, /share/tv/{code}, or /share/{code}
            let (ct, code, share_path) = if parts.len() >= 3
                && matches!(parts[1].to_lowercase().as_str(), "p" | "reel" | "reels" | "tv")
            {
                let kind = parts[1].to_lowercase();
                let ct = match kind.as_str() {
                    "reel" | "reels" => SocialContentType::Reel,
                    "tv" => SocialContentType::Video,
                    _ => SocialContentType::Post,
                };
                (ct, parts[2], format!("{kind}/{}", parts[2]))
            } else {
                (SocialContentType::Post, parts[1], parts[1].to_string())
            };
            if !is_valid_instagram_shortcode(code) {
                return None;
            }
            return Some(SocialDetectedUrl {
                raw_url: raw.to_string(),
                normalized_url: format!("https://www.instagram.com/share/{share_path}/"),
                platform: SocialPlatform::Instagram,
                content_type: ct,
                post_id: code.to_string(),
                username: None,
                is_short_link: true,
                is_profile_url: false,
                unsupported_reason: None,
            });
        } else if parts.len() >= 3
            && matches!(
                parts[1].to_lowercase().as_str(),
                "p" | "reel" | "reels" | "tv"
            )
        {
            let code = parts[2];
            if !is_valid_instagram_shortcode(code) {
                return None;
            }
            let ct = match parts[1].to_lowercase().as_str() {
                "reel" | "reels" => SocialContentType::Reel,
                "tv" => SocialContentType::Video,
                _ => SocialContentType::Post,
            };
            (ct, code.to_string(), Some(parts[0].to_string()), false, None)
        } else if first == "stories" && parts.len() >= 2 {
            if parts[1].eq_ignore_ascii_case("highlights") {
                let hid = parts
                    .get(2)
                    .map(|s| (*s).to_string())
                    .unwrap_or_else(|| hash_short_id(u.as_str()));
                (
                    SocialContentType::Highlight,
                    hid,
                    None,
                    false,
                    Some("Instagram Highlights usually require an authorized session.".into()),
                )
            } else {
                let user = Some(parts[1].to_string());
                let sid = parts
                    .get(2)
                    .map(|s| (*s).to_string())
                    .unwrap_or_else(|| hash_short_id(u.as_str()));
                (
                    SocialContentType::Story,
                    sid,
                    user,
                    false,
                    Some("Instagram Stories usually require an authorized account and expire after 24 hours.".into()),
                )
            }
        } else if first == "s" && parts.len() >= 2 {
            (
                SocialContentType::Highlight,
                parts[1].to_string(),
                None,
                false,
                Some("Instagram Highlights usually require an authorized session to view.".into()),
            )
        } else if matches!(
            first.as_str(),
            "accounts" | "explore" | "direct" | "about" | "legal" | "privacy" | "developer" | "highlights"
        ) {
            return None;
        } else {
            // Profile URL: e.g. https://www.instagram.com/username/
            let uname = parts[0].trim_start_matches('@').to_string();
            (
                SocialContentType::Profile,
                uname.clone(),
                Some(uname),
                true,
                None,
            )
        };

    let normalized = match content_type {
        SocialContentType::Reel => format!("https://www.instagram.com/reel/{post_id}/"),
        SocialContentType::Video if first == "tv" || parts.get(1).is_some_and(|p| p.eq_ignore_ascii_case("tv")) => {
            format!("https://www.instagram.com/tv/{post_id}/")
        }
        SocialContentType::Post => format!("https://www.instagram.com/p/{post_id}/"),
        SocialContentType::Profile => format!("https://www.instagram.com/{post_id}/"),
        _ => {
            let _ = u.set_host(Some("www.instagram.com"));
            u.to_string()
        }
    };

    Some(SocialDetectedUrl {
        raw_url: raw.to_string(),
        normalized_url: normalized,
        platform: SocialPlatform::Instagram,
        content_type,
        post_id,
        username,
        is_short_link: is_short,
        is_profile_url: is_profile,
        unsupported_reason,
    })
}

fn parse_threads(u: &mut Url, raw: &str) -> Option<SocialDetectedUrl> {
    strip_tracking_params(u);
    let parts: Vec<&str> = u.path().split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }

    // https://www.threads.com/@username/post/POST_ID
    if parts.len() >= 3 && parts[0].starts_with('@') && parts[1].eq_ignore_ascii_case("post") {
        let user = parts[0].trim_start_matches('@').to_string();
        let post_id = parts[2].to_string();
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: format!("https://www.threads.com/@{user}/post/{post_id}"),
            platform: SocialPlatform::Threads,
            content_type: SocialContentType::Post,
            post_id,
            username: Some(user),
            is_short_link: false,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    // https://www.threads.com/t/POST_ID
    if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("t") {
        let post_id = parts[1].to_string();
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: format!("https://www.threads.com/t/{post_id}"),
            platform: SocialPlatform::Threads,
            content_type: SocialContentType::Post,
            post_id,
            username: None,
            is_short_link: true,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    // https://www.threads.com/share/CODE
    if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("share") {
        let code = parts[1].to_string();
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: format!("https://www.threads.com/share/{code}"),
            platform: SocialPlatform::Threads,
            content_type: SocialContentType::Post,
            post_id: code,
            username: None,
            is_short_link: true,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    // https://www.threads.com/@username
    if parts[0].starts_with('@') {
        let user = parts[0].trim_start_matches('@').to_string();
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: format!("https://www.threads.com/@{user}"),
            platform: SocialPlatform::Threads,
            content_type: SocialContentType::Profile,
            post_id: user.clone(),
            username: Some(user),
            is_short_link: false,
            is_profile_url: true,
            unsupported_reason: None,
        });
    }

    None
}

fn parse_facebook(u: &mut Url, host_bare: &str, raw: &str) -> Option<SocialDetectedUrl> {
    strip_tracking_params(u);
    let parts: Vec<&str> = u.path().split('/').filter(|p| !p.is_empty()).collect();

    // fb.watch/CODE/
    if host_bare == "fb.watch" {
        let code = parts.first()?.to_string();
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: format!("https://fb.watch/{code}/"),
            platform: SocialPlatform::Facebook,
            content_type: SocialContentType::Video,
            post_id: code,
            username: None,
            is_short_link: true,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    if parts.is_empty() {
        return None;
    }

    let first = parts[0].to_lowercase();
    let qp = |name: &str| -> Option<String> {
        u.query_pairs()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.to_string())
            .filter(|v| !v.is_empty())
    };

    // /reel/VIDEO_ID
    if first == "reel" && parts.len() >= 2 {
        let id = parts[1].to_string();
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: format!("https://www.facebook.com/reel/{id}"),
            platform: SocialPlatform::Facebook,
            content_type: SocialContentType::Reel,
            post_id: id,
            username: None,
            is_short_link: false,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    // /watch/?v=VIDEO_ID or /watch/live/?v=VIDEO_ID
    if first == "watch" {
        if let Some(vid) = qp("v") {
            return Some(SocialDetectedUrl {
                raw_url: raw.to_string(),
                normalized_url: format!("https://www.facebook.com/watch/?v={vid}"),
                platform: SocialPlatform::Facebook,
                content_type: SocialContentType::Video,
                post_id: vid,
                username: None,
                is_short_link: false,
                is_profile_url: false,
                unsupported_reason: None,
            });
        }
    }

    // /share/{r,v,p}/...
    if first == "share" && parts.len() >= 2 {
        let kind = parts[1].to_lowercase();
        let (ct, idx) = match kind.as_str() {
            "r" if parts.len() >= 3 => (SocialContentType::Reel, 2),
            "v" if parts.len() >= 3 => (SocialContentType::Video, 2),
            "p" if parts.len() >= 3 => (SocialContentType::Post, 2),
            _ => (SocialContentType::Post, 1),
        };
        let code = parts[idx].to_string();
        let _ = u.set_host(Some("www.facebook.com"));
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: u.to_string(),
            platform: SocialPlatform::Facebook,
            content_type: ct,
            post_id: code,
            username: None,
            is_short_link: true,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    // /permalink.php?story_fbid=...&id=... or /story.php?story_fbid=...
    if matches!(first.as_str(), "permalink.php" | "story.php") {
        if let Some(fbid) = qp("story_fbid") {
            let page_id = qp("id");
            let mut norm = format!("https://www.facebook.com/{first}?story_fbid={fbid}");
            if let Some(ref id) = page_id {
                norm.push_str(&format!("&id={id}"));
            }
            return Some(SocialDetectedUrl {
                raw_url: raw.to_string(),
                normalized_url: norm,
                platform: SocialPlatform::Facebook,
                content_type: SocialContentType::Post,
                post_id: fbid,
                username: page_id,
                is_short_link: false,
                is_profile_url: false,
                unsupported_reason: None,
            });
        }
    }

    // /photo/?fbid=... or /photo.php?fbid=...
    if matches!(first.as_str(), "photo" | "photo.php") {
        if let Some(fbid) = qp("fbid") {
            let set = qp("set");
            let mut norm = format!("https://www.facebook.com/photo/?fbid={fbid}");
            if let Some(ref s) = set {
                norm.push_str(&format!("&set={s}"));
            }
            return Some(SocialDetectedUrl {
                raw_url: raw.to_string(),
                normalized_url: norm,
                platform: SocialPlatform::Facebook,
                content_type: SocialContentType::Image,
                post_id: fbid,
                username: None,
                is_short_link: false,
                is_profile_url: false,
                unsupported_reason: None,
            });
        }
    }

    // /media/set/?set=... (albums)
    if first == "media" && parts.get(1).is_some_and(|s| s.eq_ignore_ascii_case("set")) {
        let set_id = qp("set").unwrap_or_else(|| hash_short_id(u.as_str()));
        let _ = u.set_host(Some("www.facebook.com"));
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: u.to_string(),
            platform: SocialPlatform::Facebook,
            content_type: SocialContentType::Album,
            post_id: set_id,
            username: None,
            is_short_link: false,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    // /username/videos/[title/]VIDEO_ID
    if let Some(vpos) = parts.iter().position(|p| p.eq_ignore_ascii_case("videos")) {
        if let Some(vid) = parts.last().filter(|p| p.chars().all(|c| c.is_ascii_digit())) {
            let user = (vpos > 0).then(|| parts[0].to_string());
            let norm = if let Some(ref usr) = user {
                format!("https://www.facebook.com/{usr}/videos/{vid}")
            } else {
                format!("https://www.facebook.com/watch/?v={vid}")
            };
            return Some(SocialDetectedUrl {
                raw_url: raw.to_string(),
                normalized_url: norm,
                platform: SocialPlatform::Facebook,
                content_type: SocialContentType::Video,
                post_id: (*vid).to_string(),
                username: user,
                is_short_link: false,
                is_profile_url: false,
                unsupported_reason: None,
            });
        }
    }

    // /username/posts/POST_ID
    if let Some(ppos) = parts.iter().position(|p| p.eq_ignore_ascii_case("posts")) {
        if let Some(pid) = parts.get(ppos + 1) {
            let pid_str = (*pid).to_string();
            let user = (ppos > 0).then(|| parts[0].to_string());
            let _ = u.set_host(Some("www.facebook.com"));
            return Some(SocialDetectedUrl {
                raw_url: raw.to_string(),
                normalized_url: u.to_string(),
                platform: SocialPlatform::Facebook,
                content_type: SocialContentType::Post,
                post_id: pid_str,
                username: user,
                is_short_link: false,
                is_profile_url: false,
                unsupported_reason: None,
            });
        }
    }

    // Fallback for /videos/VIDEO_ID or /login /help exclusion
    if matches!(first.as_str(), "login" | "login.php" | "help" | "policies" | "privacy") {
        return None;
    }

    let first_owned = parts[0].to_string();
    let is_single_segment = parts.len() == 1;
    let _ = u.set_host(Some("www.facebook.com"));
    if is_single_segment && !first.contains('.') {
        return Some(SocialDetectedUrl {
            raw_url: raw.to_string(),
            normalized_url: format!("https://www.facebook.com/{first_owned}"),
            platform: SocialPlatform::Facebook,
            content_type: SocialContentType::Profile,
            post_id: first_owned.clone(),
            username: Some(first_owned),
            is_short_link: false,
            is_profile_url: true,
            unsupported_reason: None,
        });
    }

    Some(SocialDetectedUrl {
        raw_url: raw.to_string(),
        normalized_url: u.to_string(),
        platform: SocialPlatform::Facebook,
        content_type: SocialContentType::Post,
        post_id: hash_short_id(u.as_str()),
        username: None,
        is_short_link: false,
        is_profile_url: false,
        unsupported_reason: None,
    })
}

/// Extract all unique Instagram, Threads, and Facebook URLs from arbitrary text/paragraphs/Markdown.
/// Returns `(detected_social_urls, unsupported_other_urls)`.
pub fn extract_social_urls_from_text(text: &str) -> (Vec<SocialDetectedUrl>, Vec<String>) {
    let mut raw_candidates = Vec::new();
    for cap in MD_LINK_RE.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            raw_candidates.push(m.as_str().to_string());
        }
    }
    for m in URL_EXTRACT_RE.find_iter(text) {
        raw_candidates.push(m.as_str().to_string());
    }

    let mut seen_norm = HashSet::new();
    let mut seen_other = HashSet::new();
    let mut detected = Vec::new();
    let mut unsupported = Vec::new();

    for cand in raw_candidates {
        let cleaned = trim_trailing_url_punctuation(&cand);
        if cleaned.is_empty() {
            continue;
        }
        if let Some(parsed) = parse_social_url(cleaned) {
            let key = format!(
                "{}:{}:{}",
                parsed.platform.as_str(),
                parsed.post_id,
                parsed.content_type.display_name()
            );
            if seen_norm.insert(key) {
                detected.push(parsed);
            }
        } else if seen_other.insert(cleaned.to_string()) {
            unsupported.push(cleaned.to_string());
        }
    }

    (detected, unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_instagram_threads_and_facebook_variants() {
        let ig_post = parse_social_url("https://www.instagram.com/p/C123abc_XYZ/?igsh=foo").unwrap();
        assert_eq!(ig_post.platform, SocialPlatform::Instagram);
        assert_eq!(ig_post.content_type, SocialContentType::Post);
        assert_eq!(ig_post.post_id, "C123abc_XYZ");
        assert_eq!(ig_post.normalized_url, "https://www.instagram.com/p/C123abc_XYZ/");

        let ig_reel = parse_social_url("https://instagram.com/reels/D987xyz/").unwrap();
        assert_eq!(ig_reel.content_type, SocialContentType::Reel);
        assert_eq!(ig_reel.post_id, "D987xyz");

        let ig_prof = parse_social_url("https://www.instagram.com/natgeo/").unwrap();
        assert!(ig_prof.is_profile_url);
        assert_eq!(ig_prof.username.as_deref(), Some("natgeo"));

        let th_com = parse_social_url("https://www.threads.com/@zuck/post/C999aaa?xmt=1").unwrap();
        assert_eq!(th_com.platform, SocialPlatform::Threads);
        assert_eq!(th_com.username.as_deref(), Some("zuck"));
        assert_eq!(th_com.post_id, "C999aaa");

        let th_net = parse_social_url("https://www.threads.net/@meta/post/C888bbb").unwrap();
        assert_eq!(th_net.normalized_url, "https://www.threads.com/@meta/post/C888bbb");

        let fb_reel = parse_social_url("https://www.facebook.com/reel/1234567890?mibextid=x").unwrap();
        assert_eq!(fb_reel.platform, SocialPlatform::Facebook);
        assert_eq!(fb_reel.content_type, SocialContentType::Reel);
        assert_eq!(fb_reel.post_id, "1234567890");

        let fb_watch = parse_social_url("https://fb.watch/abcDEF123/").unwrap();
        assert!(fb_watch.is_short_link);
        assert_eq!(fb_watch.content_type, SocialContentType::Video);

        let fb_photo = parse_social_url("https://m.facebook.com/photo/?fbid=555666777&set=a.123").unwrap();
        assert_eq!(fb_photo.content_type, SocialContentType::Image);
        assert_eq!(fb_photo.post_id, "555666777");

        // Preserve exact shortcode casing and strip /embed/captioned suffix
        let reg = parse_social_url("https://www.instagram.com/reel/DhjwQ4o0zKk/").unwrap();
        assert_eq!(reg.post_id, "DhjwQ4o0zKk");
        assert_eq!(reg.content_type, SocialContentType::Reel);
        assert_eq!(reg.normalized_url, "https://www.instagram.com/reel/DhjwQ4o0zKk/");
        assert_eq!(
            instagram_shortcode_to_media_id("DhjwQ4o0zKk"),
            Some(4_063_303_555_376_951_972)
        );

        let emb = parse_social_url("https://www.instagram.com/p/DhjwQ4o0zKk/embed/captioned/").unwrap();
        assert_eq!(emb.post_id, "DhjwQ4o0zKk");
        assert_eq!(emb.normalized_url, "https://www.instagram.com/p/DhjwQ4o0zKk/");

        let share_reel = parse_social_url("https://www.instagram.com/share/reel/AbC_9-/?igsh=foo").unwrap();
        assert!(share_reel.is_short_link);
        assert_eq!(share_reel.content_type, SocialContentType::Reel);
        assert_eq!(share_reel.normalized_url, "https://www.instagram.com/share/reel/AbC_9-/");

        let user_reel = parse_social_url("https://www.instagram.com/example.user/reel/Dbi_MeVOphM/").unwrap();
        assert_eq!(user_reel.username.as_deref(), Some("example.user"));
        assert_eq!(user_reel.post_id, "Dbi_MeVOphM");
        assert_eq!(user_reel.content_type, SocialContentType::Reel);
    }

    #[test]
    fn extracts_multiple_urls_from_paragraphs_and_markdown() {
        let txt = "Check this [reel](https://www.instagram.com/reel/ABC123/?igsh=1), and https://www.threads.net/@alice/post/XYZ999. Also https://www.facebook.com/watch/?v=424242; and unrelated https://example.com/page";
        let (found, other) = extract_social_urls_from_text(txt);
        assert_eq!(found.len(), 3);
        assert_eq!(other, vec!["https://example.com/page".to_string()]);
    }
}
