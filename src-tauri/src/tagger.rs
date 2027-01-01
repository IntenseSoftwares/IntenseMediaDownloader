//! Native Rust audio metadata & front-cover artwork embedding + read-back verification.
//! Supports MP3, M4A, AAC, FLAC, OPUS, and WAV using `lofty`.

use crate::artwork::ArtworkAsset;
use crate::models::{TagVerificationResult, TrackMetadata};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, ItemValue, Tag, TagExt, TagItem};
use std::collections::HashMap;
use std::path::Path;

pub fn embed_metadata_and_artwork(
    file_path: &Path,
    track: &TrackMetadata,
    artwork: Option<&ArtworkAsset>,
    embed_tags: bool,
    embed_artwork: bool,
) -> TagVerificationResult {
    embed_metadata_and_artwork_with_opts(
        file_path,
        track,
        artwork,
        embed_tags,
        embed_artwork,
        false,
    )
}

pub fn embed_metadata_and_artwork_with_opts(
    file_path: &Path,
    track: &TrackMetadata,
    artwork: Option<&ArtworkAsset>,
    embed_tags: bool,
    embed_artwork: bool,
    allow_non_square_artwork: bool,
) -> TagVerificationResult {
    let mut res = TagVerificationResult {
        ok: false,
        artwork_verified: false,
        artwork_is_square: false,
        artwork_width: None,
        artwork_height: None,
        artwork_mime: String::new(),
        artwork_size_bytes: 0,
        errors: Vec::new(),
        warnings: Vec::new(),
        read_tags: HashMap::new(),
    };
    if !file_path.is_file() {
        res.errors
            .push(format!("File not found: {}", file_path.display()));
        return res;
    }

    let art = if embed_artwork { artwork } else { None };
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let write_outcome = if ext == "aac" {
        write_aac_id3v2(file_path, track, art, embed_tags)
    } else {
        write_lofty_tags(file_path, &ext, track, art, embed_tags)
    };
    if let Err(err) = write_outcome {
        res.errors.push(err);
        return res;
    }

    verify_file_metadata_with_opts(
        file_path,
        if embed_tags { Some(track) } else { None },
        art.is_some(),
        allow_non_square_artwork,
    )
}

fn write_lofty_tags(
    file_path: &Path,
    ext: &str,
    track: &TrackMetadata,
    art: Option<&ArtworkAsset>,
    embed_tags: bool,
) -> Result<(), String> {
    let mut tagged_file = Probe::open(file_path)
        .map_err(|e| format!("Failed to open audio file for tagging: {e}"))?
        .read()
        .map_err(|e| format!("Failed to parse audio file for tagging: {e}"))?;

    let preferred_type = tagged_file.primary_tag_type();
    if tagged_file.tag(preferred_type).is_none() {
        tagged_file.insert_tag(Tag::new(preferred_type));
    }

    let Some(tag) = tagged_file.tag_mut(preferred_type) else {
        return Err(format!(
            "Format .{ext} does not expose a writable tag container."
        ));
    };

    if embed_tags {
        populate_generic_tag(tag, track);
    }

    if let Some(asset) = art {
        let mime = if asset.mime_type == "image/png" {
            MimeType::Png
        } else {
            MimeType::Jpeg
        };
        let pic = Picture::new_unchecked(
            PictureType::CoverFront,
            Some(mime),
            Some("Front Cover".to_string()),
            asset.data.clone(),
        );
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(pic);
    }

    tag.save_to_path(file_path, WriteOptions::default())
        .map_err(|e| format!("Failed to save tags to {}: {e}", file_path.display()))?;
    Ok(())
}

fn populate_generic_tag(tag: &mut Tag, track: &TrackMetadata) {
    if !track.title.trim().is_empty() {
        tag.set_title(track.title.trim().to_string());
    }
    let artists = track.display_artists();
    if !artists.is_empty() {
        tag.set_artist(artists);
    }
    if let Some(ref album) = track.album {
        if !album.trim().is_empty() {
            tag.set_album(album.trim().to_string());
        }
    }
    if let Some(ref aa) = track.album_artist {
        if !aa.trim().is_empty() {
            tag.insert(TagItem::new(
                ItemKey::AlbumArtist,
                ItemValue::Text(aa.trim().to_string()),
            ));
        }
    }
    if let Some(tn) = track.track_number {
        tag.set_track(tn);
    }
    if let Some(tt) = track.total_tracks {
        tag.set_track_total(tt);
    }
    if let Some(dn) = track.disc_number {
        tag.set_disk(dn);
    }
    if let Some(dt) = track.total_discs {
        tag.set_disk_total(dt);
    }
    if let Some(ref date) = track.release_date {
        if !date.trim().is_empty() {
            tag.insert(TagItem::new(
                ItemKey::RecordingDate,
                ItemValue::Text(date.trim().to_string()),
            ));
        }
    } else if let Some(y) = track.release_year {
        if y > 0 {
            tag.set_year(y as u32);
        }
    }
    if let Some(ref g) = track.genre {
        if !g.trim().is_empty() {
            tag.set_genre(g.trim().to_string());
        }
    }
    if let Some(ref comp) = track.composer {
        if !comp.trim().is_empty() {
            tag.insert(TagItem::new(
                ItemKey::Composer,
                ItemValue::Text(comp.trim().to_string()),
            ));
        }
    }
    if let Some(pub_val) = track.publisher.as_deref().or(track.record_label.as_deref()) {
        if !pub_val.trim().is_empty() {
            tag.insert(TagItem::new(
                ItemKey::Publisher,
                ItemValue::Text(pub_val.trim().to_string()),
            ));
        }
    }
    if let Some(ref lbl) = track.record_label {
        if !lbl.trim().is_empty() {
            tag.insert(TagItem::new(
                ItemKey::Label,
                ItemValue::Text(lbl.trim().to_string()),
            ));
        }
    }
    if let Some(ref cop) = track.copyright {
        if !cop.trim().is_empty() {
            tag.insert(TagItem::new(
                ItemKey::CopyrightMessage,
                ItemValue::Text(cop.trim().to_string()),
            ));
        }
    }
    if let Some(ref isrc) = track.isrc {
        if !isrc.trim().is_empty() {
            tag.insert(TagItem::new(
                ItemKey::Isrc,
                ItemValue::Text(isrc.trim().to_string()),
            ));
        }
    }
}

/// Write an ID3v2 header directly onto raw ADTS `.aac` streams without triggering ADTS probe errors.
fn write_aac_id3v2(
    file_path: &Path,
    track: &TrackMetadata,
    art: Option<&ArtworkAsset>,
    embed_tags: bool,
) -> Result<(), String> {
    let raw = std::fs::read(file_path).map_err(|e| format!("Failed reading AAC file: {e}"))?;
    let body_offset = id3v2_header_total_len(&raw).unwrap_or(0);
    let audio_body = &raw[body_offset.min(raw.len())..];

    let mut tag = Tag::new(lofty::tag::TagType::Id3v2);
    if embed_tags {
        populate_generic_tag(&mut tag, track);
    }
    if let Some(asset) = art {
        let mime = if asset.mime_type == "image/png" {
            MimeType::Png
        } else {
            MimeType::Jpeg
        };
        let pic = Picture::new_unchecked(
            PictureType::CoverFront,
            Some(mime),
            Some("Front Cover".to_string()),
            asset.data.clone(),
        );
        tag.push_picture(pic);
    }
    let id3: lofty::id3::v2::Id3v2Tag = tag.into();
    let mut header_bytes = Vec::new();
    id3.dump_to(&mut header_bytes, WriteOptions::default())
        .map_err(|e| format!("Failed serializing ID3v2 tag for AAC: {e}"))?;

    let tmp_path = file_path.with_extension("aac.tmp");
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("Failed creating temp AAC file: {e}"))?;
        f.write_all(&header_bytes).map_err(|e| e.to_string())?;
        f.write_all(audio_body).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp_path, file_path)
        .or_else(|_| {
            std::fs::copy(&tmp_path, file_path)?;
            let _ = std::fs::remove_file(&tmp_path);
            Ok::<(), std::io::Error>(())
        })
        .map_err(|e| format!("Failed replacing AAC file: {e}"))?;
    Ok(())
}

fn id3v2_header_total_len(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 10 || &bytes[0..3] != b"ID3" {
        return None;
    }
    let syncsafe = ((bytes[6] as usize & 0x7f) << 21)
        | ((bytes[7] as usize & 0x7f) << 14)
        | ((bytes[8] as usize & 0x7f) << 7)
        | (bytes[9] as usize & 0x7f);
    Some(10 + syncsafe)
}

fn decode_id3_text(payload: &[u8]) -> String {
    if payload.is_empty() {
        return String::new();
    }
    let enc = payload[0];
    let data = &payload[1..];
    let text = match enc {
        0 => data.iter().map(|&b| b as char).collect::<String>(),
        1 => {
            if data.len() >= 2 && data[0] == 0xff && data[1] == 0xfe {
                let u16s: Vec<u16> = data[2..]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&u16s)
            } else if data.len() >= 2 && data[0] == 0xfe && data[1] == 0xff {
                let u16s: Vec<u16> = data[2..]
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&u16s)
            } else {
                let u16s: Vec<u16> = data
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&u16s)
            }
        }
        2 => {
            let u16s: Vec<u16> = data
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&u16s)
        }
        _ => String::from_utf8_lossy(data).into_owned(),
    };
    text.trim_end_matches('\0').trim().to_string()
}

fn parse_aac_id3v2_metadata(file_path: &Path, res: &mut TagVerificationResult) {
    let Ok(bytes) = std::fs::read(file_path) else {
        res.errors
            .push("Failed to reopen AAC file for verification.".into());
        return;
    };
    let Some(total) = id3v2_header_total_len(&bytes) else {
        return;
    };
    let ver_major = bytes[3];
    let end = total.min(bytes.len());
    let mut pos = 10usize;
    while pos + 10 <= end {
        let fid = &bytes[pos..pos + 4];
        if fid == [0, 0, 0, 0]
            || !fid
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            break;
        }
        let size = if ver_major == 4 {
            ((bytes[pos + 4] as usize & 0x7f) << 21)
                | ((bytes[pos + 5] as usize & 0x7f) << 14)
                | ((bytes[pos + 6] as usize & 0x7f) << 7)
                | (bytes[pos + 7] as usize & 0x7f)
        } else {
            u32::from_be_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]) as usize
        };
        pos += 10;
        if pos + size > end {
            break;
        }
        let payload = &bytes[pos..pos + size];
        pos += size;
        match fid {
            b"TIT2" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("title".into(), v);
                }
            }
            b"TPE1" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("artist".into(), v);
                }
            }
            b"TALB" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("album".into(), v);
                }
            }
            b"TPE2" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("album_artist".into(), v);
                }
            }
            b"TCON" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("genre".into(), v);
                }
            }
            b"TCOM" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("composer".into(), v);
                }
            }
            b"TPUB" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("publisher".into(), v);
                }
            }
            b"TCOP" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("copyright".into(), v);
                }
            }
            b"TSRC" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.insert("isrc".into(), v);
                }
            }
            b"TDRC" | b"TYER" => {
                let v = decode_id3_text(payload);
                if !v.is_empty() {
                    res.read_tags.entry("release_date".into()).or_insert(v);
                }
            }
            b"TRCK" => {
                let v = decode_id3_text(payload);
                let mut parts = v.split('/');
                if let Some(t) = parts.next().filter(|s| !s.is_empty()) {
                    res.read_tags.insert("track_number".into(), t.to_string());
                }
                if let Some(tt) = parts.next().filter(|s| !s.is_empty()) {
                    res.read_tags.insert("total_tracks".into(), tt.to_string());
                }
            }
            b"TPOS" => {
                let v = decode_id3_text(payload);
                if let Some(d) = v.split('/').next().filter(|s| !s.is_empty()) {
                    res.read_tags.insert("disc_number".into(), d.to_string());
                }
            }
            b"APIC" if payload.len() > 4 => {
                let mime_end = payload[1..]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|i| 1 + i)
                    .unwrap_or(1);
                let mime = String::from_utf8_lossy(&payload[1..mime_end]).to_string();
                let desc_start = (mime_end + 2).min(payload.len());
                // Skip null-terminated description (UTF-16 uses double-null, UTF-8/Latin1 single-null)
                let pic_data = if payload[0] == 1 || payload[0] == 2 {
                    let rest = &payload[desc_start..];
                    let mut off = 0;
                    while off + 1 < rest.len() {
                        if rest[off] == 0 && rest[off + 1] == 0 {
                            off += 2;
                            break;
                        }
                        off += 2;
                    }
                    &rest[off.min(rest.len())..]
                } else {
                    let rest = &payload[desc_start..];
                    let off = rest
                        .iter()
                        .position(|&b| b == 0)
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    &rest[off.min(rest.len())..]
                };
                res.artwork_verified = !pic_data.is_empty();
                res.artwork_mime = mime;
                res.artwork_size_bytes = pic_data.len();
                if let Ok(img) = image::load_from_memory(pic_data) {
                    res.artwork_width = Some(img.width());
                    res.artwork_height = Some(img.height());
                    res.artwork_is_square = img.width() == img.height();
                }
            }
            _ => {}
        }
    }
}

pub fn verify_file_metadata(
    file_path: &Path,
    expected: Option<&TrackMetadata>,
    expect_artwork: bool,
) -> TagVerificationResult {
    verify_file_metadata_with_opts(file_path, expected, expect_artwork, false)
}

pub fn verify_file_metadata_with_opts(
    file_path: &Path,
    expected: Option<&TrackMetadata>,
    expect_artwork: bool,
    allow_non_square_artwork: bool,
) -> TagVerificationResult {
    let mut res = TagVerificationResult {
        ok: false,
        artwork_verified: false,
        artwork_is_square: false,
        artwork_width: None,
        artwork_height: None,
        artwork_mime: String::new(),
        artwork_size_bytes: 0,
        errors: Vec::new(),
        warnings: Vec::new(),
        read_tags: HashMap::new(),
    };

    let is_aac = file_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("aac"));
    if is_aac {
        parse_aac_id3v2_metadata(file_path, &mut res);
        if !res.errors.is_empty() {
            return res;
        }
    } else {
        let tagged = match Probe::open(file_path).and_then(|p| p.read()) {
            Ok(t) => t,
            Err(e) => {
                res.errors
                    .push(format!("Failed to reopen file for verification: {e}"));
                return res;
            }
        };

        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            let put = |map: &mut HashMap<String, String>, k: &str, v: Option<String>| {
                if let Some(val) = v.filter(|s| !s.trim().is_empty()) {
                    map.insert(k.to_string(), val);
                }
            };
            put(
                &mut res.read_tags,
                "title",
                tag.title().map(|s| s.into_owned()),
            );
            put(
                &mut res.read_tags,
                "artist",
                tag.artist().map(|s| s.into_owned()),
            );
            put(
                &mut res.read_tags,
                "album",
                tag.album().map(|s| s.into_owned()),
            );
            put(
                &mut res.read_tags,
                "album_artist",
                tag.get_string(&ItemKey::AlbumArtist).map(str::to_string),
            );
            put(
                &mut res.read_tags,
                "genre",
                tag.genre().map(|s| s.into_owned()),
            );
            put(
                &mut res.read_tags,
                "composer",
                tag.get_string(&ItemKey::Composer).map(str::to_string),
            );
            put(
                &mut res.read_tags,
                "publisher",
                tag.get_string(&ItemKey::Publisher).map(str::to_string),
            );
            put(
                &mut res.read_tags,
                "copyright",
                tag.get_string(&ItemKey::CopyrightMessage)
                    .map(str::to_string),
            );
            put(
                &mut res.read_tags,
                "isrc",
                tag.get_string(&ItemKey::Isrc).map(str::to_string),
            );
            put(
                &mut res.read_tags,
                "release_date",
                tag.get_string(&ItemKey::RecordingDate)
                    .map(str::to_string)
                    .or_else(|| tag.year().map(|y| y.to_string())),
            );
            if let Some(tn) = tag.track() {
                res.read_tags.insert("track_number".into(), tn.to_string());
            }
            if let Some(tt) = tag.track_total() {
                res.read_tags.insert("total_tracks".into(), tt.to_string());
            }
            if let Some(dn) = tag.disk() {
                res.read_tags.insert("disc_number".into(), dn.to_string());
            }
            if let Some(pic) = tag.pictures().first() {
                res.artwork_verified = !pic.data().is_empty();
                res.artwork_mime = pic
                    .mime_type()
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_else(|| "image/jpeg".to_string());
                res.artwork_size_bytes = pic.data().len();
                if let Ok(img) = image::load_from_memory(pic.data()) {
                    res.artwork_width = Some(img.width());
                    res.artwork_height = Some(img.height());
                    res.artwork_is_square = img.width() == img.height();
                }
            }
        }
    }

    if let Some(exp) = expected {
        if !exp.title.trim().is_empty() && !res.read_tags.contains_key("title") {
            res.errors
                .push("Expected title tag missing after write.".to_string());
        }
        if !exp.display_artists().trim().is_empty() && !res.read_tags.contains_key("artist") {
            res.errors
                .push("Expected artist tag missing after write.".to_string());
        }
        if exp.album.as_deref().is_some_and(|a| !a.trim().is_empty())
            && !res.read_tags.contains_key("album")
        {
            res.warnings
                .push("Album tag missing after verification.".to_string());
        }
    }
    if expect_artwork && !res.artwork_verified {
        res.warnings
            .push("Embedded artwork was not verified on read-back.".to_string());
    }
    if !allow_non_square_artwork && res.artwork_verified && !res.artwork_is_square {
        res.warnings.push(format!(
            "Embedded artwork is not square ({}x{}).",
            res.artwork_width.unwrap_or(0),
            res.artwork_height.unwrap_or(0)
        ));
    }

    res.ok = res.errors.is_empty();
    res
}

pub fn read_tags(file_path: &Path) -> TagVerificationResult {
    verify_file_metadata(file_path, None, false)
}
