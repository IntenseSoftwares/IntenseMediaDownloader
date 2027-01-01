//! Unified URL/URI/path classification and strict Audio (YouTube Music) vs Video (YouTube) host routing.

use crate::constants::{
    IMPORT_FILE_EXTENSIONS, SPOTIFY_HOSTS, SPOTIFY_RESOURCE_TYPES, YOUTUBE_CHANNEL_TABS,
};
use crate::models::{DownloadMode, ParsedInput, ResourceType};
use once_cell::sync::Lazy;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;
use url::Url;

pub const DIRECT_DOWNLOAD_SPOTIFY_ERROR: &str =
    "Direct extraction is not available for Spotify links. Spotify URLs are not raw downloadable media streams — use Add to Queue for normal Spotify matching.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedDirectAudioUrl {
    /// Exact user-submitted URL with only surrounding whitespace trimmed.
    /// Never rewritten, canonicalized, or substituted.
    pub exact_url: String,
    /// Honest origin provider label derived without altering `exact_url`.
    pub origin_provider: String,
    /// Extracted YouTube video ID if the URL refers to a single YouTube/YTM video.
    pub video_id: Option<String>,
    /// Safe deterministic title requiring zero network metadata inspection.
    pub fallback_title: String,
    /// Optional non-fatal user warning (e.g. single-video `--no-playlist` note).
    pub warning: Option<String>,
}

/// Strictly validate a user-submitted line for Audio **Direct Download** without
/// making any network request, invoking any resolver, or rewriting the URL.
pub fn validate_direct_audio_url(raw_input: &str) -> Result<ValidatedDirectAudioUrl, String> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err("Empty line — enter a supported HTTP/HTTPS media URL.".to_string());
    }
    if trimmed.to_ascii_lowercase().starts_with("spotify:") {
        return Err(DIRECT_DOWNLOAD_SPOTIFY_ERROR.to_string());
    }
    if is_local_path_like(trimmed) {
        return Err(
            "Local file paths are not supported by Direct Download. Enter an HTTP/HTTPS media URL."
                .to_string(),
        );
    }

    let parsed = Url::parse(trimmed).map_err(|_| {
        "Enter a valid HTTP/HTTPS media URL. Search text, local paths, and Spotify URIs are not supported by Direct Download."
            .to_string()
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(
            "Only http:// and https:// media URLs are supported by Direct Download.".to_string(),
        );
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(
            "URLs containing embedded credentials are not supported by Direct Download."
                .to_string(),
        );
    }
    let raw_host = parsed
        .host_str()
        .map(|h| h.to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "URL must include a valid host name.".to_string())?;
    let host = raw_host
        .strip_prefix("www.")
        .or_else(|| raw_host.strip_prefix("m."))
        .unwrap_or(raw_host.as_str())
        .to_string();

    if host == "spotify.link" || host == "spotify.com" || host.ends_with(".spotify.com") {
        return Err(DIRECT_DOWNLOAD_SPOTIFY_ERROR.to_string());
    }

    let is_youtube = host == "music.youtube.com"
        || host == "youtube.com"
        || host == "youtu.be"
        || host.ends_with(".youtube.com");

    let short_hash = short_url_hash(trimmed);
    if is_youtube {
        let origin_provider = if host == "music.youtube.com" {
            "youtube_music"
        } else {
            "youtube"
        }
        .to_string();
        let video_id = extract_video_id_from_url(trimmed);
        let playlist_id = extract_playlist_id_from_url(trimmed);
        let path_low = parsed.path().to_ascii_lowercase();
        let first_seg = path_low.split('/').find(|s| !s.is_empty()).unwrap_or("");

        if path_low.starts_with("/playlist") || (playlist_id.is_some() && video_id.is_none()) {
            return Err(
                "Direct Download extracts a single media URL (--no-playlist) and does not expand playlists. Use Preview or Add to Queue for playlists."
                    .to_string(),
            );
        }
        if video_id.is_none()
            && (first_seg.starts_with('@')
                || matches!(
                    first_seg,
                    "channel" | "c" | "user" | "browse" | "results" | "feed"
                ))
        {
            return Err(
                "Direct Download requires a single video or media URL, not a channel or browse page. Use Preview or Add to Queue for channels."
                    .to_string(),
            );
        }
        let Some(vid) = video_id else {
            return Err(
                "Could not find a single video ID in this YouTube URL. Use Preview or Add to Queue for playlists or channels."
                    .to_string(),
            );
        };
        let warning = playlist_id.as_ref().map(|_| {
            "URL also contains a playlist parameter. Direct Download uses --no-playlist and extracts only this single video."
                .to_string()
        });
        let fallback_title = if origin_provider == "youtube_music" {
            format!("YouTube Music Audio ({vid})")
        } else {
            format!("YouTube Audio ({vid})")
        };
        return Ok(ValidatedDirectAudioUrl {
            exact_url: trimmed.to_string(),
            origin_provider,
            video_id: Some(vid),
            fallback_title,
            warning,
        });
    }

    let origin_provider = classify_other_host(&host).to_string();
    let last_seg = parsed
        .path_segments()
        .and_then(|mut segs| segs.rfind(|s| !s.is_empty()))
        .unwrap_or("");
    let stem = last_seg
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(last_seg)
        .replace(['%', '+', '_', '-'], " ")
        .trim()
        .to_string();
    let fallback_title = if stem.len() >= 3 && stem.chars().any(|c| c.is_alphanumeric()) {
        let clipped: String = stem.chars().take(60).collect();
        format!("{clipped} ({short_hash})")
    } else {
        format!("{host} Audio ({short_hash})")
    };

    Ok(ValidatedDirectAudioUrl {
        exact_url: trimmed.to_string(),
        origin_provider,
        video_id: None,
        fallback_title,
        warning: None,
    })
}

fn is_local_path_like(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    if low.starts_with("file:") || s.starts_with('/') || s.starts_with('\\') {
        return true;
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    Path::new(s).exists()
}

fn short_url_hash(url: &str) -> String {
    let digest = Sha256::digest(url.as_bytes());
    let mut out = String::with_capacity(8);
    for b in &digest[..4] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Redact sensitive signed query parameters and embedded credentials from URLs before logging.
pub fn redact_url_for_log(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    let Ok(mut parsed) = Url::parse(trimmed) else {
        return trimmed.chars().take(120).collect();
    };
    if !parsed.username().is_empty() {
        let _ = parsed.set_username("redacted");
    }
    if parsed.password().is_some() {
        let _ = parsed.set_password(Some("redacted"));
    }
    if parsed.query().is_some() {
        let pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .map(|(k, v)| {
                let kl = k.to_ascii_lowercase();
                let sensitive = matches!(
                    kl.as_str(),
                    "token"
                        | "access_token"
                        | "auth"
                        | "authorization"
                        | "key"
                        | "apikey"
                        | "api_key"
                        | "sig"
                        | "signature"
                        | "x-amz-signature"
                        | "x-amz-credential"
                        | "x-amz-security-token"
                        | "se"
                        | "sp"
                        | "sv"
                        | "expires"
                        | "expire"
                        | "cookie"
                        | "password"
                        | "secret"
                        | "policy"
                        | "key-pair-id"
                ) || kl.contains("token")
                    || kl.contains("sig")
                    || kl.contains("secret")
                    || kl.contains("auth");
                if sensitive {
                    (k.into_owned(), "[redacted]".to_string())
                } else {
                    (k.into_owned(), v.into_owned())
                }
            })
            .collect();
        parsed.query_pairs_mut().clear().extend_pairs(pairs);
    }
    parsed.to_string()
}

static SPOTIFY_URI_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^spotify:(track|album|playlist|artist|episode|show):([A-Za-z0-9]{22})$")
        .unwrap()
});
static SPOTIFY_PATH_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^/(?:intl-[a-z]{2}(?:-[a-z]{2})?/)?(?:embed/)?(track|album|playlist|artist|episode|show)/([A-Za-z0-9]{22})(?:/.*)?$").unwrap()
});
static YT_ID_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z0-9_-]{11}$").unwrap());
static ID_ONLY_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z0-9]{22}$").unwrap());

pub fn is_valid_video_id(id: &str) -> bool {
    YT_ID_RE.is_match(id.trim())
}

pub fn normalize_channel_url(channel_url: &str) -> Result<(String, Option<String>), String> {
    let raw = channel_url.trim();
    if raw.is_empty() {
        return Err("The YouTube channel URL is empty.".to_string());
    }
    let with_scheme = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else {
        format!("https://{}", raw.trim_start_matches('/'))
    };
    let parsed = Url::parse(&with_scheme).map_err(|e| format!("Invalid URL: {e}"))?;
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if !host.contains("youtube.com") {
        return Err("Please enter a youtube.com channel URL.".to_string());
    }
    let parts: Vec<&str> = parsed.path().split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("The URL does not contain a channel path.".to_string());
    }
    let base_len = if parts[0].starts_with('@') {
        1
    } else if ["channel", "c", "user"].contains(&parts[0].to_lowercase().as_str())
        && parts.len() >= 2
    {
        2
    } else {
        1
    };
    let requested_tab = if parts.len() > base_len {
        let candidate = parts[base_len].to_lowercase();
        if YOUTUBE_CHANNEL_TABS.contains(&candidate.as_str()) {
            Some(candidate)
        } else {
            None
        }
    } else {
        None
    };
    let root_path = format!("/{}", parts[..base_len].join("/"));
    let out_host = if host.contains("music.youtube.com") {
        "www.youtube.com"
    } else {
        parsed.host_str().unwrap_or("www.youtube.com")
    };
    Ok((
        format!("{}://{out_host}{root_path}", parsed.scheme()),
        requested_tab,
    ))
}

pub fn as_music_track_url(video_id: &str) -> String {
    format!("https://music.youtube.com/watch?v={}", video_id.trim())
}

pub fn as_youtube_track_url(video_id: &str) -> String {
    format!("https://www.youtube.com/watch?v={}", video_id.trim())
}

pub fn as_music_playlist_url(playlist_id: &str) -> String {
    format!(
        "https://music.youtube.com/playlist?list={}",
        playlist_id.trim()
    )
}

pub fn as_youtube_playlist_url(playlist_id: &str) -> String {
    format!(
        "https://www.youtube.com/playlist?list={}",
        playlist_id.trim()
    )
}

pub fn extract_video_id_from_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if is_valid_video_id(trimmed) {
        return Some(trimmed.to_string());
    }
    let parsed = Url::parse(trimmed).ok()?;
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    let parts: Vec<&str> = parsed.path().split('/').filter(|p| !p.is_empty()).collect();
    if host.ends_with("youtu.be") {
        if let Some(id) = parts.first() {
            if is_valid_video_id(id) {
                return Some((*id).to_string());
            }
        }
    }
    if let Some((_, v)) = parsed.query_pairs().find(|(k, _)| k == "v") {
        if is_valid_video_id(&v) {
            return Some(v.to_string());
        }
    }
    if parts.len() >= 2
        && ["shorts", "live", "embed", "v"].contains(&parts[0].to_lowercase().as_str())
        && is_valid_video_id(parts[1])
    {
        return Some(parts[1].to_string());
    }
    None
}

pub fn extract_playlist_id_from_url(raw: &str) -> Option<String> {
    let parsed = Url::parse(raw.trim()).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "list")
        .map(|(_, v)| v.to_string())
        .filter(|id| !id.is_empty())
}

pub fn parse_input(raw_input: &str, mode: DownloadMode) -> ParsedInput {
    let text = raw_input.trim().trim_matches('"').trim_matches('\'');
    if text.is_empty() {
        return ParsedInput {
            raw_input: raw_input.to_string(),
            provider: "unknown".to_string(),
            error: Some("Empty input".to_string()),
            ..Default::default()
        };
    }

    // 1. Local file or directory path
    let local = Path::new(text);
    if local.exists() {
        let ext = local
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let is_import = local.is_file() && IMPORT_FILE_EXTENSIONS.contains(&ext.as_str());
        let name = local
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string);
        let canonical = local
            .canonicalize()
            .unwrap_or_else(|_| local.to_path_buf())
            .to_string_lossy()
            .to_string();
        return ParsedInput {
            raw_input: text.to_string(),
            provider: "local_file".to_string(),
            resource_type: ResourceType::LocalFile,
            resource_id: name,
            canonical_url: Some(canonical),
            intended_mode: Some(DownloadMode::Audio),
            is_valid: is_import || local.is_dir() || local.is_file(),
            ..Default::default()
        };
    }

    // 2. Spotify URI (spotify:playlist:<22 chars>)
    if let Some(cap) = SPOTIFY_URI_RE.captures(text) {
        let rtype_str = cap.get(1).unwrap().as_str().to_lowercase();
        let rid = cap.get(2).unwrap().as_str().to_string();
        let mut warnings = Vec::new();
        if mode == DownloadMode::Video {
            warnings.push(
                "Spotify links are audio-source workflows. Switch to Audio Mode to resolve and download this Spotify item.".to_string(),
            );
        }
        return ParsedInput {
            raw_input: text.to_string(),
            provider: "spotify".to_string(),
            resource_type: spotify_rtype(&rtype_str),
            resource_id: Some(rid.clone()),
            canonical_url: Some(format!("https://open.spotify.com/{rtype_str}/{rid}")),
            audio_mode_url: Some(format!("https://open.spotify.com/{rtype_str}/{rid}")),
            video_mode_url: None,
            spotify_uri: Some(format!("spotify:{rtype_str}:{rid}")),
            intended_mode: Some(DownloadMode::Audio),
            is_valid: true,
            warnings,
            ..Default::default()
        };
    }

    // 3. HTTP(S) URLs
    let normalized_url_str = if !text.contains("://")
        && (text.starts_with("youtube.com/")
            || text.starts_with("www.youtube.com/")
            || text.starts_with("music.youtube.com/")
            || text.starts_with("youtu.be/")
            || text.starts_with("open.spotify.com/")
            || text.starts_with("spotify.link/"))
    {
        format!("https://{text}")
    } else {
        text.to_string()
    };

    if let Ok(parsed) = Url::parse(&normalized_url_str) {
        if matches!(parsed.scheme(), "http" | "https") {
            let mut host = parsed.host_str().unwrap_or("").to_lowercase();
            if let Some(stripped) = host.strip_prefix("www.") {
                host = stripped.to_string();
            }
            if let Some(stripped) = host.strip_prefix("m.") {
                host = stripped.to_string();
            }

            // 3a. Spotify URLs
            if SPOTIFY_HOSTS.contains(&host.as_str()) {
                let mut warnings = Vec::new();
                if mode == DownloadMode::Video {
                    warnings.push(
                        "Spotify links are audio-source workflows and cannot be downloaded as YouTube videos. Switch to Audio Mode.".to_string(),
                    );
                }
                if host == "spotify.link" {
                    return ParsedInput {
                        raw_input: text.to_string(),
                        provider: "spotify".to_string(),
                        resource_type: ResourceType::Unknown,
                        canonical_url: Some(normalized_url_str.clone()),
                        audio_mode_url: Some(normalized_url_str),
                        intended_mode: Some(DownloadMode::Audio),
                        is_valid: true,
                        error: Some(
                            "Short spotify.link URLs require a single public redirect check to determine type/ID."
                                .to_string(),
                        ),
                        warnings,
                        ..Default::default()
                    };
                }
                if let Some(cap) = SPOTIFY_PATH_RE.captures(parsed.path()) {
                    let rtype_str = cap.get(1).unwrap().as_str().to_lowercase();
                    let rid = cap.get(2).unwrap().as_str().to_string();
                    if SPOTIFY_RESOURCE_TYPES.contains(&rtype_str.as_str()) {
                        let canonical = format!("https://open.spotify.com/{rtype_str}/{rid}");
                        return ParsedInput {
                            raw_input: text.to_string(),
                            provider: "spotify".to_string(),
                            resource_type: spotify_rtype(&rtype_str),
                            resource_id: Some(rid.clone()),
                            canonical_url: Some(canonical.clone()),
                            audio_mode_url: Some(canonical),
                            video_mode_url: None,
                            spotify_uri: Some(format!("spotify:{rtype_str}:{rid}")),
                            intended_mode: Some(DownloadMode::Audio),
                            is_valid: true,
                            warnings,
                            ..Default::default()
                        };
                    }
                }
                return ParsedInput {
                    raw_input: text.to_string(),
                    provider: "spotify".to_string(),
                    resource_type: ResourceType::Unknown,
                    canonical_url: Some(normalized_url_str),
                    is_valid: false,
                    error: Some(
                        "Unrecognized Spotify URL format. Expected track, album, playlist, or artist URL."
                            .to_string(),
                    ),
                    warnings,
                    ..Default::default()
                };
            }

            // 3b. YouTube & YouTube Music URLs
            if host == "music.youtube.com" || host == "youtube.com" || host == "youtu.be" {
                return parse_youtube_url(&normalized_url_str, &parsed, &host, mode);
            }

            // 3c. Direct / other supported media URLs
            return ParsedInput {
                raw_input: text.to_string(),
                provider: classify_other_host(&host).to_string(),
                resource_type: ResourceType::DirectUrl,
                canonical_url: Some(normalized_url_str.clone()),
                audio_mode_url: Some(normalized_url_str.clone()),
                video_mode_url: Some(normalized_url_str),
                intended_mode: Some(mode),
                is_valid: true,
                ..Default::default()
            };
        }
    }

    // 4. Bare search query ("Artist - Title")
    if text.chars().count() >= 2 && !ID_ONLY_RE.is_match(text) {
        return ParsedInput {
            raw_input: text.to_string(),
            provider: "search".to_string(),
            resource_type: ResourceType::Search,
            canonical_url: Some(text.to_string()),
            intended_mode: Some(mode),
            is_valid: true,
            ..Default::default()
        };
    }

    ParsedInput {
        raw_input: text.to_string(),
        provider: "unknown".to_string(),
        resource_type: ResourceType::Unknown,
        is_valid: false,
        error: Some(
            "Input is neither a recognized Spotify/YouTube URL, URI, local file, nor search query."
                .to_string(),
        ),
        ..Default::default()
    }
}

fn parse_youtube_url(raw_url: &str, parsed: &Url, host: &str, mode: DownloadMode) -> ParsedInput {
    let is_music_host = host == "music.youtube.com";
    let base_provider = if is_music_host {
        "youtube_music".to_string()
    } else {
        "youtube".to_string()
    };
    let parts: Vec<&str> = parsed.path().split('/').filter(|p| !p.is_empty()).collect();
    let video_id = extract_video_id_from_url(raw_url);
    let playlist_id = extract_playlist_id_from_url(raw_url);
    let path_low = parsed.path().to_lowercase();

    // Case 1: Dedicated playlist URL (/playlist?list=...) or browse/VL...
    if path_low.starts_with("/playlist") || (playlist_id.is_some() && video_id.is_none()) {
        if let Some(pid) = playlist_id {
            let music_url = as_music_playlist_url(&pid);
            let yt_url = as_youtube_playlist_url(&pid);
            let canonical = match mode {
                DownloadMode::Audio => music_url.clone(),
                DownloadMode::Video => yt_url.clone(),
            };
            return ParsedInput {
                raw_input: raw_url.to_string(),
                provider: if mode == DownloadMode::Audio {
                    "youtube_music".to_string()
                } else {
                    "youtube".to_string()
                },
                resource_type: ResourceType::Playlist,
                resource_id: Some(pid.clone()),
                playlist_id: Some(pid),
                canonical_url: Some(canonical),
                audio_mode_url: Some(music_url),
                video_mode_url: Some(yt_url),
                intended_mode: Some(mode),
                is_valid: true,
                ..Default::default()
            };
        }
    }

    // Case 2: Individual watch / song / short / youtu.be video
    if let Some(vid) = video_id {
        let music_url = as_music_track_url(&vid);
        let yt_url = as_youtube_track_url(&vid);
        let mut warnings = Vec::new();
        if let Some(ref pid) = playlist_id {
            warnings.push(format!(
                "URL also references playlist '{pid}'. Treating as an individual track; use the playlist URL to download the whole list."
            ));
        }
        let canonical = match mode {
            DownloadMode::Audio => music_url.clone(),
            DownloadMode::Video => yt_url.clone(),
        };
        let rtype = ResourceType::Track;
        return ParsedInput {
            raw_input: raw_url.to_string(),
            provider: if mode == DownloadMode::Audio {
                "youtube_music".to_string()
            } else {
                "youtube".to_string()
            },
            resource_type: rtype,
            resource_id: Some(vid.clone()),
            video_id: Some(vid),
            playlist_id,
            canonical_url: Some(canonical),
            audio_mode_url: Some(music_url),
            video_mode_url: Some(yt_url),
            intended_mode: Some(mode),
            is_valid: true,
            warnings,
            ..Default::default()
        };
    }

    // Case 3: YouTube Music browse album/playlist shortcut (/browse/MPREb_... or /browse/VL...)
    if is_music_host && parts.len() >= 2 && parts[0].eq_ignore_ascii_case("browse") {
        let bid = parts[1].to_string();
        let maybe_pl = bid.strip_prefix("VL").map(str::to_string);
        return ParsedInput {
            raw_input: raw_url.to_string(),
            provider: "youtube_music".to_string(),
            resource_type: if bid.starts_with("MPREb_") {
                ResourceType::Album
            } else if maybe_pl.is_some() {
                ResourceType::Playlist
            } else if bid.starts_with("UC") {
                ResourceType::Channel
            } else {
                ResourceType::Playlist
            },
            resource_id: Some(bid.clone()),
            playlist_id: maybe_pl,
            canonical_url: Some(raw_url.to_string()),
            audio_mode_url: Some(raw_url.to_string()),
            video_mode_url: Some(raw_url.replace("music.youtube.com", "www.youtube.com")),
            intended_mode: Some(mode),
            is_valid: true,
            ..Default::default()
        };
    }

    // Case 4: YouTube Channel & tabs (/@handle, /@handle/releases, /channel/UC.../playlists, /c/..., /user/...)
    if !parts.is_empty()
        && !["watch", "results", "feed", "shorts", "live"]
            .contains(&parts[0].to_lowercase().as_str())
    {
        if let Ok((root_url, tab)) = normalize_channel_url(raw_url) {
            let rtype = match tab.as_deref() {
                Some("releases") => ResourceType::ChannelReleases,
                Some("playlists") => ResourceType::ChannelPlaylists,
                Some("videos") => ResourceType::ChannelVideos,
                Some("shorts") => ResourceType::ChannelShorts,
                Some("streams") | Some("live") => ResourceType::ChannelStreams,
                _ => ResourceType::Channel,
            };
            let handle = root_url.rsplit('/').next().map(str::to_string);
            let tab_url = match &tab {
                Some(t) => format!("{root_url}/{t}"),
                None => root_url.clone(),
            };
            let audio_tab_url = match tab.as_deref() {
                Some("releases") => format!("{root_url}/releases"),
                Some("playlists") => format!("{root_url}/playlists"),
                _ => format!("{root_url}/releases"),
            };
            let video_tab_url = match tab.as_deref() {
                Some(t) => format!("{root_url}/{t}"),
                None => format!("{root_url}/videos"),
            };
            return ParsedInput {
                raw_input: raw_url.to_string(),
                provider: base_provider,
                resource_type: rtype,
                resource_id: handle,
                channel_tab: tab,
                canonical_url: Some(tab_url),
                audio_mode_url: Some(audio_tab_url),
                video_mode_url: Some(video_tab_url),
                intended_mode: Some(mode),
                is_valid: true,
                ..Default::default()
            };
        }
    }

    ParsedInput {
        raw_input: raw_url.to_string(),
        provider: base_provider,
        resource_type: ResourceType::Unknown,
        canonical_url: Some(raw_url.to_string()),
        is_valid: false,
        error: Some(
            "Unrecognized YouTube URL. Expected a video, song, playlist, or channel URL."
                .to_string(),
        ),
        ..Default::default()
    }
}

fn spotify_rtype(s: &str) -> ResourceType {
    match s {
        "track" => ResourceType::Track,
        "album" => ResourceType::Album,
        "playlist" => ResourceType::Playlist,
        "artist" => ResourceType::Artist,
        "episode" => ResourceType::Episode,
        "show" => ResourceType::Show,
        _ => ResourceType::Unknown,
    }
}

fn classify_other_host(host: &str) -> &'static str {
    if host.contains("soundcloud.com") {
        "soundcloud"
    } else if host.contains("archive.org") {
        "internet_archive"
    } else if host.contains("bandcamp.com") {
        "bandcamp"
    } else if host.contains("jamendo.com") {
        "jamendo"
    } else {
        "direct_url"
    }
}

pub fn parse_multiple_inputs(raw_text: &str, mode: DownloadMode) -> Vec<ParsedInput> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    for line in raw_text.lines() {
        let stripped = line.trim();
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let parsed = parse_input(stripped, mode);
        let key = parsed
            .spotify_uri
            .clone()
            .or_else(|| parsed.canonical_url.clone())
            .unwrap_or_else(|| parsed.raw_input.clone());
        if seen.insert(key) {
            results.push(parsed);
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_spotify_urls_and_uris() {
        let p = parse_input(
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abc",
            DownloadMode::Audio,
        );
        assert!(p.is_valid);
        assert_eq!(p.provider, "spotify");
        assert_eq!(p.resource_type, ResourceType::Track);
        assert_eq!(p.resource_id.as_deref(), Some("4cOdK2wGLETKBW3PvgPWqT"));

        let u = parse_input(
            "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M",
            DownloadMode::Audio,
        );
        assert_eq!(u.resource_type, ResourceType::Playlist);
        assert_eq!(
            u.canonical_url.as_deref(),
            Some("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M")
        );

        let v = parse_input(
            "https://open.spotify.com/album/1ATL5GLyefJaxhQzSPVrLX",
            DownloadMode::Video,
        );
        assert!(
            !v.warnings.is_empty(),
            "Spotify in Video mode must warn clearly!"
        );
    }

    #[test]
    fn routes_youtube_hosts_by_mode() {
        let audio = parse_input(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadMode::Audio,
        );
        assert_eq!(audio.provider, "youtube_music");
        assert_eq!(
            audio.canonical_url.as_deref(),
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(
            audio.video_mode_url.as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );

        let video = parse_input(
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadMode::Video,
        );
        assert_eq!(video.provider, "youtube");
        assert_eq!(
            video.canonical_url.as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );

        let pl_audio = parse_input(
            "https://www.youtube.com/playlist?list=OLAK5uy_test123",
            DownloadMode::Audio,
        );
        assert_eq!(pl_audio.resource_type, ResourceType::Playlist);
        assert_eq!(
            pl_audio.canonical_url.as_deref(),
            Some("https://music.youtube.com/playlist?list=OLAK5uy_test123")
        );

        let pl_video = parse_input(
            "https://music.youtube.com/playlist?list=OLAK5uy_test123",
            DownloadMode::Video,
        );
        assert_eq!(
            pl_video.canonical_url.as_deref(),
            Some("https://www.youtube.com/playlist?list=OLAK5uy_test123")
        );

        let short = parse_input("https://youtu.be/dQw4w9WgXcQ", DownloadMode::Audio);
        assert_eq!(
            short.canonical_url.as_deref(),
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        );
    }

    #[test]
    fn parses_channel_urls_and_tabs() {
        let root = parse_input("https://www.youtube.com/@Crywolf", DownloadMode::Audio);
        assert_eq!(root.resource_type, ResourceType::Channel);
        assert_eq!(root.channel_tab, None);

        let rel = parse_input(
            "https://www.youtube.com/@Crywolf/releases",
            DownloadMode::Audio,
        );
        assert_eq!(rel.resource_type, ResourceType::ChannelReleases);
        assert_eq!(rel.channel_tab.as_deref(), Some("releases"));

        let pls = parse_input(
            "https://www.youtube.com/channel/UC1234567890/playlists",
            DownloadMode::Audio,
        );
        assert_eq!(pls.resource_type, ResourceType::ChannelPlaylists);
        assert_eq!(pls.channel_tab.as_deref(), Some("playlists"));

        let vids = parse_input(
            "https://www.youtube.com/@Crywolf/videos",
            DownloadMode::Video,
        );
        assert_eq!(vids.resource_type, ResourceType::ChannelVideos);
    }
}
