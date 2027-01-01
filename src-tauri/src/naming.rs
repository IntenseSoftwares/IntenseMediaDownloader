//! Filename & folder hierarchy templates, sanitization, and collision avoidance.

use crate::constants::{DEFAULT_FILENAME_TEMPLATE, DEFAULT_VIDEO_FILENAME_TEMPLATE};
use crate::models::{CollectionMetadata, DownloadMode, ResourceType, TrackMetadata};
use crate::paths::make_unique_path;
use crate::text::{clean_topic_author, sanitize_filename_component, strip_video_noise};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

static TOKEN_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{([a-z_]+)\}").unwrap());
static LEAD_DASH_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*[-–—]\s*").unwrap());
static TRAIL_DASH_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s*[-–—]\s*$").unwrap());

fn render_template(template: &str, ctx: &HashMap<&str, String>) -> String {
    TOKEN_RE
        .replace_all(template, |caps: &regex::Captures<'_>| {
            ctx.get(caps.get(1).map(|m| m.as_str()).unwrap_or(""))
                .cloned()
                .unwrap_or_default()
        })
        .to_string()
}

pub fn render_track_filename(track: &TrackMetadata, output_format: &str, template: &str) -> String {
    let ext = output_format.trim_start_matches('.').to_lowercase();
    if track.is_direct_source_audio() {
        let raw_title = if track.title.trim().is_empty() {
            "Untitled"
        } else {
            track.title.trim()
        };
        let final_stem = sanitize_filename_component(raw_title, "Untitled", 180);
        return format!("{final_stem}.{ext}");
    }
    let clean_title = strip_video_noise(if track.title.is_empty() {
        "Untitled"
    } else {
        &track.title
    });
    let raw_artists = track.display_artists();
    let effective_artist = clean_topic_author(&track.effective_primary_artist());
    let effective_artists = if raw_artists.is_empty() {
        effective_artist.clone()
    } else {
        clean_topic_author(&raw_artists)
    };
    let channel = clean_topic_author(track.channel_name.as_deref().unwrap_or(&effective_artist));

    let mut ctx = HashMap::new();
    ctx.insert(
        "title",
        sanitize_filename_component(&clean_title, "Untitled", 110),
    );
    ctx.insert(
        "artist",
        sanitize_filename_component(&effective_artist, "Unknown Artist", 80),
    );
    ctx.insert(
        "artists",
        sanitize_filename_component(&effective_artists, "Unknown Artist", 100),
    );
    ctx.insert(
        "channel",
        sanitize_filename_component(&channel, "Channel", 80),
    );
    ctx.insert(
        "album",
        sanitize_filename_component(
            track.album.as_deref().unwrap_or("Unknown Album"),
            "Unknown Album",
            80,
        ),
    );
    ctx.insert(
        "album_artist",
        sanitize_filename_component(
            track.album_artist.as_deref().unwrap_or(&effective_artist),
            "Unknown Artist",
            80,
        ),
    );
    ctx.insert(
        "year",
        track
            .release_year
            .map(|y| y.to_string())
            .unwrap_or_default(),
    );
    ctx.insert(
        "track_number",
        track
            .track_number
            .or(track.collection_position)
            .map(|n| format!("{n:02}"))
            .unwrap_or_default(),
    );
    ctx.insert(
        "disc_number",
        track.disc_number.map(|d| d.to_string()).unwrap_or_default(),
    );
    ctx.insert(
        "position",
        track
            .collection_position
            .map(|n| format!("{n:03}"))
            .unwrap_or_default(),
    );
    ctx.insert(
        "genre",
        sanitize_filename_component(track.genre.as_deref().unwrap_or(""), "", 40),
    );
    ctx.insert(
        "isrc",
        sanitize_filename_component(track.isrc.as_deref().unwrap_or(""), "", 20),
    );

    let tpl = if template.trim().is_empty() {
        match track.media_mode {
            DownloadMode::Audio => DEFAULT_FILENAME_TEMPLATE,
            DownloadMode::Video => DEFAULT_VIDEO_FILENAME_TEMPLATE,
        }
    } else {
        template
    };

    let mut rendered = render_template(tpl, &ctx);
    rendered = TRAIL_DASH_RE.replace(&rendered, "").to_string();
    rendered = LEAD_DASH_RE.replace(&rendered, "").to_string();
    let fallback = if track.media_mode == DownloadMode::Video {
        format!("{} - {}", ctx["title"], ctx["channel"])
    } else {
        format!("{} - {}", ctx["artists"], ctx["title"])
    };
    let final_stem = sanitize_filename_component(&rendered, &fallback, 180);
    format!("{final_stem}.{ext}")
}

pub fn build_collection_folder(
    output_dir: &Path,
    collection: &CollectionMetadata,
    folder_structure: &str,
    playlist_template: &str,
    release_template: &str,
    video_channel_template: &str,
) -> PathBuf {
    let channel = clean_topic_author(
        collection
            .channel_name
            .as_deref()
            .or(collection.owner.as_deref())
            .or_else(|| {
                collection
                    .tracks
                    .first()
                    .and_then(|t| t.album_artist.as_deref())
            })
            .or_else(|| {
                collection
                    .tracks
                    .first()
                    .map(|t| t.primary_artist.as_str())
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or("Channel"),
    );
    let safe_channel = sanitize_filename_component(&channel, "Channel", 80);
    let title_clean = collection.name.replace("Album - ", "");
    let safe_title = sanitize_filename_component(&title_clean, "Untitled Collection", 90);

    let mut ctx = HashMap::new();
    ctx.insert("channel_name", safe_channel.clone());
    ctx.insert("uploader", safe_channel.clone());
    ctx.insert("playlist_title", safe_title.clone());
    ctx.insert("release_title", safe_title.clone());
    ctx.insert("album", safe_title.clone());

    let tpl = match collection.source_provider.as_str() {
        "spotify" => {
            if !folder_structure.trim().is_empty() {
                folder_structure
            } else if collection.resource_type == ResourceType::Album {
                "{channel_name}/{album}"
            } else if collection.resource_type == ResourceType::Playlist {
                playlist_template
            } else {
                ""
            }
        }
        _ => match collection.resource_type {
            ResourceType::Channel
            | ResourceType::ChannelVideos
            | ResourceType::ChannelShorts
            | ResourceType::ChannelStreams => video_channel_template,
            ResourceType::ChannelReleases | ResourceType::ChannelPlaylists => {
                if collection.media_mode == DownloadMode::Audio {
                    release_template
                } else {
                    playlist_template
                }
            }
            ResourceType::Playlist | ResourceType::Album => {
                if collection.channel_name.is_some() && collection.media_mode == DownloadMode::Audio
                {
                    release_template
                } else {
                    playlist_template
                }
            }
            _ => "",
        },
    };

    let mut dest = output_dir.to_path_buf();
    if !tpl.trim().is_empty() {
        for seg in tpl.split(['/', '\\']) {
            let s = render_template(seg, &ctx);
            let s = s.trim();
            if !s.is_empty() {
                dest.push(sanitize_filename_component(s, "Collection", 90));
            }
        }
    }
    dest
}

pub fn build_output_path(
    base_dir: &Path,
    track: &TrackMetadata,
    output_format: &str,
    filename_template: &str,
    folder_structure: &str,
    avoid_collision: bool,
) -> PathBuf {
    let mut dest = base_dir.to_path_buf();
    if !folder_structure.trim().is_empty() {
        let effective_artist = clean_topic_author(&track.effective_primary_artist());
        let mut ctx = HashMap::new();
        ctx.insert(
            "artist",
            sanitize_filename_component(&effective_artist, "Unknown Artist", 70),
        );
        ctx.insert(
            "artists",
            sanitize_filename_component(&track.display_artists(), "Unknown Artist", 80),
        );
        ctx.insert(
            "album",
            sanitize_filename_component(
                track.album.as_deref().unwrap_or("Unknown Album"),
                "Unknown Album",
                70,
            ),
        );
        ctx.insert(
            "album_artist",
            sanitize_filename_component(
                track.album_artist.as_deref().unwrap_or(&effective_artist),
                "Unknown Artist",
                70,
            ),
        );
        ctx.insert(
            "year",
            track
                .release_year
                .map(|y| y.to_string())
                .unwrap_or_else(|| "Unknown Year".to_string()),
        );
        ctx.insert(
            "genre",
            sanitize_filename_component(
                track.genre.as_deref().unwrap_or("Unknown Genre"),
                "Unknown Genre",
                50,
            ),
        );
        for seg in folder_structure.split(['/', '\\']) {
            let r = render_template(seg, &ctx);
            let trimmed = r.trim();
            if !trimmed.is_empty() {
                dest.push(sanitize_filename_component(trimmed, "Misc", 80));
            }
        }
    }
    let filename = render_track_filename(track, output_format, filename_template);
    let target = dest.join(filename);
    if avoid_collision {
        make_unique_path(&target)
    } else {
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_audio_and_release_paths_cleanly() {
        let trk = TrackMetadata {
            title: "End Game (Official Video)".into(),
            primary_artist: "Taylor Swift".into(),
            artists: vec!["Taylor Swift".into(), "Ed Sheeran".into()],
            collection_position: Some(1),
            track_number: Some(1),
            ..Default::default()
        };
        assert_eq!(
            render_track_filename(&trk, "mp3", "Track {track_number} - {title}"),
            "Track 01 - End Game.mp3"
        );
        assert_eq!(
            render_track_filename(&trk, "mp3", "{artists} - {title}"),
            "Taylor Swift, Ed Sheeran - End Game.mp3"
        );

        let col = CollectionMetadata {
            name: "Album - Angels".into(),
            channel_name: Some("Crywolf - Topic".into()),
            resource_type: ResourceType::ChannelReleases,
            source_provider: "youtube_music".into(),
            media_mode: DownloadMode::Audio,
            ..Default::default()
        };
        let p = build_collection_folder(
            Path::new("C:/Downloads"),
            &col,
            "",
            "{playlist_title}",
            "{channel_name}/{release_title}",
            "{channel_name}",
        );
        assert_eq!(p, Path::new("C:/Downloads").join("Crywolf").join("Angels"));
    }
}
