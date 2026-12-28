//! Music Library scanner, search/filter, duplicate detection, and confirmation-gated editor/repairer.

use crate::artwork::ArtworkManager;
use crate::constants::ALL_AUDIO_EXTENSIONS;
use crate::db::Database;
use crate::enrichers::MetadataEnrichers;
use crate::ffmpeg::FFmpegTools;
use crate::models::{
    utc_now_iso, DuplicateGroup, LibraryEntry, TagVerificationResult, TrackMetadata,
};
use crate::naming::render_track_filename;
use crate::paths::make_unique_path;
use crate::tagger::{embed_metadata_and_artwork, read_tags};
use crate::text::normalize_for_compare;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn compute_sha256_prefix(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path) else {
        return String::new();
    };
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let mut hasher = Sha256::new();
    hasher.update(meta.len().to_string().as_bytes());
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    while total < 1024 * 1024 {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
                total += n;
            }
            Err(_) => break,
        }
    }
    hex::encode(hasher.finalize())[..24].to_string()
}

pub struct MusicLibraryManager {
    db: Database,
    ffmpeg: FFmpegTools,
    artwork_mgr: ArtworkManager,
}

impl MusicLibraryManager {
    pub fn new(db: Database, ffmpeg: FFmpegTools, artwork_mgr: ArtworkManager) -> Self {
        Self {
            db,
            ffmpeg,
            artwork_mgr,
        }
    }

    pub async fn scan_directory(&self, root_dir: &Path) -> Vec<LibraryEntry> {
        if !root_dir.is_dir() {
            return Vec::new();
        }
        let mut files: Vec<PathBuf> = walkdir::WalkDir::new(root_dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().to_path_buf())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ALL_AUDIO_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
            })
            .collect();
        files.sort();

        let mut entries = Vec::with_capacity(files.len());
        for p in files {
            entries.push(self.inspect_file(&p).await);
        }
        let _ = self.db.replace_library_entries(&entries);
        entries
    }

    pub async fn inspect_file(&self, path: &Path) -> LibraryEntry {
        let meta = std::fs::metadata(path).ok();
        let file_size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let file_mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);

        let probe = self.ffmpeg.probe_file(path).await;
        let tags_res = read_tags(path);
        let tags = &tags_res.read_tags;
        let mut issues = Vec::new();
        if let Some(ref e) = probe.error {
            issues.push(format!("Corrupt/unreadable stream: {e}"));
        }
        if !tags.contains_key("title") {
            issues.push("Missing title tag".to_string());
        }
        if !tags.contains_key("artist") {
            issues.push("Missing artist tag".to_string());
        }
        if !tags.contains_key("album") {
            issues.push("Missing album tag".to_string());
        }
        if !tags_res.artwork_verified {
            issues.push("Missing album artwork".to_string());
        }

        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        LibraryEntry {
            file_path: canonical.to_string_lossy().to_string(),
            file_name: path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string(),
            file_size_bytes,
            file_mtime,
            sha256_prefix: compute_sha256_prefix(path),
            format: path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase(),
            codec: probe.codec_name,
            bitrate_kbps: probe.bitrate_kbps,
            sample_rate: probe.sample_rate,
            duration_seconds: probe.duration_seconds,
            is_lossless: probe.is_lossless,
            title: tags.get("title").cloned().unwrap_or_default(),
            artist: tags.get("artist").cloned().unwrap_or_default(),
            album: tags.get("album").cloned().unwrap_or_default(),
            album_artist: tags.get("album_artist").cloned().unwrap_or_default(),
            track_number: tags.get("track_number").and_then(|s| s.parse().ok()),
            disc_number: tags.get("disc_number").and_then(|s| s.parse().ok()),
            release_date: tags.get("release_date").cloned().unwrap_or_default(),
            genre: tags.get("genre").cloned().unwrap_or_default(),
            composer: tags.get("composer").cloned().unwrap_or_default(),
            publisher: tags.get("publisher").cloned().unwrap_or_default(),
            isrc: tags.get("isrc").cloned().unwrap_or_default(),
            has_artwork: tags_res.artwork_verified,
            artwork_mime: tags_res.artwork_mime,
            artwork_size_bytes: tags_res.artwork_size_bytes,
            metadata_issues: issues,
            scanned_at: utc_now_iso(),
            ..Default::default()
        }
    }

    pub fn detect_duplicates(entries: &[LibraryEntry]) -> Vec<DuplicateGroup> {
        let mut by_hash: HashMap<String, Vec<LibraryEntry>> = HashMap::new();
        let mut by_meta: HashMap<String, Vec<LibraryEntry>> = HashMap::new();
        let mut seen_sigs: HashSet<Vec<String>> = HashSet::new();
        let mut groups = Vec::new();

        for e in entries {
            if !e.sha256_prefix.is_empty() {
                by_hash
                    .entry(e.sha256_prefix.clone())
                    .or_default()
                    .push(e.clone());
            }
            if !e.title.is_empty() && !e.artist.is_empty() {
                let key = format!(
                    "{}|{}",
                    normalize_for_compare(&e.artist),
                    normalize_for_compare(&e.title)
                );
                by_meta.entry(key).or_default().push(e.clone());
            }
        }
        for (digest, items) in by_hash {
            if items.len() > 1 {
                let mut sig: Vec<String> = items.iter().map(|i| i.file_path.clone()).collect();
                sig.sort();
                seen_sigs.insert(sig);
                groups.push(DuplicateGroup {
                    reason: format!(
                        "Exact file fingerprint ({}…)",
                        &digest[..digest.len().min(10)]
                    ),
                    entries: items,
                });
            }
        }
        for (meta_key, items) in by_meta {
            if items.len() > 1 {
                let mut sig: Vec<String> = items.iter().map(|i| i.file_path.clone()).collect();
                sig.sort();
                if seen_sigs.insert(sig) {
                    let (a, t) = meta_key.split_once('|').unwrap_or(("", &meta_key));
                    groups.push(DuplicateGroup {
                        reason: format!("Same track metadata ({a} - {t})"),
                        entries: items,
                    });
                }
            }
        }
        groups
    }

    pub async fn update_tags(
        &self,
        file_path: &Path,
        track: &TrackMetadata,
        artwork_source: Option<&str>,
        confirmed: bool,
    ) -> Result<TagVerificationResult, String> {
        if !confirmed {
            return Err(
                "Refusing to modify existing audio file without user confirmation.".to_string(),
            );
        }
        let art = if let Some(src) = artwork_source.filter(|s| !s.trim().is_empty()) {
            self.artwork_mgr.fetch_and_validate(src).await
        } else {
            None
        };
        let res = embed_metadata_and_artwork(file_path, track, art.as_ref(), true, art.is_some());
        if res.ok {
            let updated = self.inspect_file(file_path).await;
            let _ = self.db.upsert_library_entry(&updated);
        }
        Ok(res)
    }

    pub async fn rename_from_tags(
        &self,
        entry: &LibraryEntry,
        template: &str,
        confirmed: bool,
    ) -> Result<PathBuf, String> {
        if !confirmed {
            return Err(
                "Refusing to rename existing audio file without user confirmation.".to_string(),
            );
        }
        let src = PathBuf::from(&entry.file_path);
        if !src.is_file() {
            return Err(format!("File not found: {}", src.display()));
        }
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
        let artists: Vec<String> = entry
            .artist
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let track = TrackMetadata {
            title: if entry.title.is_empty() {
                stem.to_string()
            } else {
                entry.title.clone()
            },
            primary_artist: artists
                .first()
                .cloned()
                .unwrap_or_else(|| "Unknown Artist".into()),
            artists,
            album: (!entry.album.is_empty()).then_some(entry.album.clone()),
            album_artist: (!entry.album_artist.is_empty()).then_some(entry.album_artist.clone()),
            track_number: entry.track_number,
            disc_number: entry.disc_number,
            genre: (!entry.genre.is_empty()).then_some(entry.genre.clone()),
            isrc: (!entry.isrc.is_empty()).then_some(entry.isrc.clone()),
            ..Default::default()
        };
        let new_name = render_track_filename(&track, &entry.format, template);
        let parent = src.parent().unwrap_or_else(|| Path::new("."));
        let mut target = parent.join(new_name);
        if target == src {
            return Ok(src);
        }
        if target.exists() {
            target = make_unique_path(&target);
        }
        std::fs::rename(&src, &target).map_err(|e| format!("Failed to rename file: {e}"))?;
        self.db.delete_library_entry(&entry.file_path);
        let updated = self.inspect_file(&target).await;
        let _ = self.db.upsert_library_entry(&updated);
        Ok(target)
    }

    pub async fn repair_metadata(
        &self,
        entry: &LibraryEntry,
        enrichers: &MetadataEnrichers,
        confirmed: bool,
    ) -> Result<TagVerificationResult, String> {
        if !confirmed {
            return Err(
                "Refusing to modify existing audio file without user confirmation.".to_string(),
            );
        }
        let src = PathBuf::from(&entry.file_path);
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
        let mut artist = entry.artist.clone();
        let mut title = entry.title.clone();
        if (title.is_empty() || artist.is_empty()) && stem.contains(" - ") {
            if let Some((l, r)) = stem.split_once(" - ") {
                if artist.is_empty() {
                    artist = l.trim().to_string();
                }
                if title.is_empty() {
                    title = r.trim().to_string();
                }
            }
        }
        let mut track = TrackMetadata {
            title: if title.is_empty() {
                stem.to_string()
            } else {
                title
            },
            primary_artist: if artist.is_empty() {
                "Unknown Artist".into()
            } else {
                artist.clone()
            },
            artists: if artist.is_empty() {
                Vec::new()
            } else {
                vec![artist]
            },
            album: (!entry.album.is_empty()).then_some(entry.album.clone()),
            album_artist: (!entry.album_artist.is_empty()).then_some(entry.album_artist.clone()),
            duration_seconds: entry.duration_seconds,
            track_number: entry.track_number,
            disc_number: entry.disc_number,
            release_date: (!entry.release_date.is_empty()).then_some(entry.release_date.clone()),
            genre: (!entry.genre.is_empty()).then_some(entry.genre.clone()),
            composer: (!entry.composer.is_empty()).then_some(entry.composer.clone()),
            publisher: (!entry.publisher.is_empty()).then_some(entry.publisher.clone()),
            isrc: (!entry.isrc.is_empty()).then_some(entry.isrc.clone()),
            ..Default::default()
        };
        enrichers.enrich_track(&mut track).await;
        let art = if !entry.has_artwork {
            if let Some(ref url) = track.artwork_url {
                self.artwork_mgr.fetch_and_validate(url).await
            } else {
                None
            }
        } else {
            None
        };
        let res = embed_metadata_and_artwork(&src, &track, art.as_ref(), true, art.is_some());
        if res.ok {
            let updated = self.inspect_file(&src).await;
            let _ = self.db.upsert_library_entry(&updated);
        }
        Ok(res)
    }
}
