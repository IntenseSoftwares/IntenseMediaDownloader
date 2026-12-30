# Music & Video

**Music & Video** is the primary workspace for downloading tracks, albums, playlists, and channels from **Spotify**, **YouTube Music**, and **YouTube** without developer API keys or Spotify login.

## Audio Mode vs. Video Mode

Use the segmented **Audio / Video** switch in the header:

| Mode | Routing | Behavior |
| :--- | :--- | :--- |
| **Audio** | `music.youtube.com` | Resolves Spotify metadata publicly or routes YouTube URLs through YouTube Music to prioritize official label-distributed **Art Tracks** (`MUSIC_VIDEO_TYPE_ATV`). Runs strict artwork eligibility, tagging, and FFprobe verification. |
| **Video** | `www.youtube.com` | Queries actual formats via `yt-dlp`, lets you pick container/resolution/codec, and merges video + audio with FFmpeg (stream copy when compatible). Spotify links cannot download as videos and offer a one-click switch to Audio Mode. |

## Supported Inputs

- Single URLs or multiple URLs (one per line) in the theme-aware, non-resizable, scrollable textarea.
- **Spotify:** tracks, albums, playlists, and Spotify URIs (`spotify:track:...`). Note: unauthenticated public Spotify embed HTML commonly caps playlists at 100 tracks; such collections are explicitly marked **Partial** rather than fabricating entries.
- **YouTube Music:** songs, albums, playlists, artists, and browse pages.
- **YouTube:** watch URLs, `youtu.be`, Shorts, playlists, and channel URLs including `/releases`, `/playlists`, `/videos`, `/shorts`, and `/streams`.
- **Import List:** `.json`, `.csv`, `.m3u`, and `.m3u8` files (for larger mixed exports, use [Bulk Import](Bulk-Import)).
- **Paste button:** Uses native Windows clipboard access (no browser permission prompt) and never auto-starts downloads.

## Official Art Tracks, Catalogue Songs & Matching (v4.3.1)

Intense Media Downloader uses a dynamic YouTube Music InnerTube `WEB_REMIX` client (clean-room design inspired by public protocol behavior studied in Aeri, zero code copied):

1. **Dynamic client context:** Fetches and caches the current published `clientVersion` and anonymous `visitorData` (`__Secure-YEC` cookie or `VISITOR_DATA`) from `https://music.youtube.com` for 24 hours (using `1.20261006.10.00` only as an offline fallback). Sends full desktop `WEB_REMIX` headers (`X-YouTube-Client-Name: 67`, `X-YouTube-Client-Version`, `X-Origin`, `X-Goog-Visitor-Id`) and standard consent cookie (`SOCS=CAISAiAD`).
2. **Source-title normalization (v4.3.1):** Before splitting artist/title, building search queries, scoring similarity, or verifying song identity, `normalize_source_track_title()` strips anchored trailing collection-position annotations (`INDEX : 12/14`, `INDEX: 12/14`, `INDEX 12/14`, `INDEX #12`, `TRACK : 12/14`, `TRACK 12 OF 14`, trailing `#4`) and video upload noise while keeping legitimate title words (e.g., `Index`) and recording qualifiers (`[Piano]`, `[Acoustic]`, `[Instrumental]`, `[Remix]`, `[Live]`, `[Clean]`, `[Explicit]`). Repeated redundant artist prefixes are removed only when matching a known or verified artist hint; raw source titles remain preserved separately in `original_metadata.source_title`.
3. **Primary Songs-filter search with continuation:** Queries the verified Songs filter (`EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D`) first, with `EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D` as a controlled fallback. Validates shelf category (`Songs` only), deduplicates by video ID, preserves result order, and fetches a continuation page on demand when page 1 lacks a qualifying match.
4. **Honest media classification & provenance:** Every candidate records its `media_class` and `source_provenance`:
   - `official_art_track` — explicit `MUSIC_VIDEO_TYPE_ATV` from InnerTube.
   - `ytm_catalogue_song` — returned by a validated dedicated Songs-filter search (`ytm_songs_*` provenance) with missing `musicVideoType` (never falsely labeled as ATV; must still pass independent `same_song` checks).
   - `official_music_video` — explicit `MUSIC_VIDEO_TYPE_OMV` or `MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC` (fallback only).
   - `user_generated_video` — explicit `MUSIC_VIDEO_TYPE_UGC` (fallback only).
   - `unknown` — unfiltered search or upload lacking explicit MVT (never assumed to be a catalogue song).
5. **Clean-room `same_song` & `qualifiers_agree` verification:** Normalizes punctuation, whitespace, accents, and curly/trailing apostrophes; treats equivalent bracket/parenthesis qualifiers consistently (`Feedback [Piano]` ≡ `Feedback (Piano)` ≡ `Feedback (piano)`) while rejecting unmatched arrangement qualifiers (`[Piano]` vs none, `(Acoustic)` vs none, `(Remix)` vs `(Original)`); checks full-title recording variants (`live`, `acoustic`, `remix`, `cover`, `instrumental`, `karaoke`, `clean`, `explicit`, `slowed`, `sped up`, `nightcore`, `extended`, `demo`, `edit`, etc.); verifies primary artist and all credited target artists (preventing guest-only collisions); and applies asymmetric duration tolerance for edited music videos vs. studio tracks.
6. **Score vs. validation separation & diagnostics (v4.3.1):** Candidate metadata match **Score** (`0–100%`) is tracked separately from strict catalogue validation eligibility (`catalogue_validation_passed`, `catalogue_validation_reasons`, and structured `validation_diagnostics`). Candidate Review renames `Conf.` to `Score` and displays the real validation outcome and rejection reason (never leaving only `Official Art Track` on a rejected candidate).
7. **Explicit fallback policy:** If no verified `official_art_track` or validated `ytm_catalogue_song` passes validation, ordinary YouTube videos are **not** silently promoted unless **Allow YouTube video fallback** is explicitly enabled; otherwise items wait cleanly in **Needs Review** with exact diagnostics explaining whether no candidates were discovered, a catalogue candidate failed identity validation, or only ineligible uploads were returned.

### Limitations

- **Counterpart pairs (`paired_song`):** YouTube Music only includes direct `counterpart` links between music videos and songs for signed-in Premium accounts. IMD operates anonymously and uses dedicated Songs-filter matching instead.
- **No bypasses:** Consent gates, CAPTCHAs, regional unavailability pages, and HTTP 401/403/429 responses are respected and never bypassed.
- **Unfiltered searches:** Unfiltered HTML/yt-dlp fallback results without verified Songs-filter context always remain `unknown`.

## Strict Audio Artwork Eligibility (v4.2.0)

Matching and artwork selection are **strictly separated**. In Audio Mode, an ordinary YouTube video thumbnail (`i.ytimg.com`, `img.youtube.com`, `i1–i4/i9.ytimg.com`, `fcrop64` banners, or non-square `=wW-hH` Google CDN thumbnails) is **never** eligible to become album, release, playlist, channel, or track artwork.

### Preferred Artwork Order (Audio Mode)

1. Official YouTube Music **album artwork**
2. Official YouTube Music **playlist artwork**
3. Official **artist / channel artwork** (used for channel folders, kept separate from release folders)
4. Artwork from a **successfully validated official Art Track**
5. Square artwork sourced from another **verified official music catalogue entry** (MusicBrainz / Cover Art Archive / iTunes Search)

If no eligible square artwork (`width / height <= 1.12`) exists:
- Existing folder icons are preserved (never overwritten).
- A neutral fallback state is recorded (`unavailable (no official square music artwork)`).
- Audio downloads still succeed without blocking.

### Pending Reviews & Transactional Commit

- Candidates held for manual review **never** commit or overwrite release/album folder icons.
- Rejected candidates discard their provisional artwork completely.
- Artwork is staged to a temporary file inside the work directory, decoded/validated strictly as square, converted to a multi-size `.ico`, and committed only if the folder does not already hold a committed icon (`commit_folder_icon_if_absent`).
- Thumbnail `.sha256` sidecar files (`.imd_icon.sha256`, `*.img.sha256`, etc.) are no longer created; legacy sidecars are safely removed during cleanup without touching real images.

## Audio & Video Output Options

- **Audio formats:** `MP3`, `M4A`, `AAC`, `OPUS`, `FLAC`, `WAV` with preset bitrates (`64`, `96`, `128`, `192`, `256`, `320 kbps`) or custom (`32–512 kbps`). Note: re-encoding lossy sources to lossless FLAC/WAV or higher bitrates cannot restore lost audio fidelity; FFprobe reports this honestly.
- **Video containers & codecs:** `MP4`, `MKV`, `WebM` (`H.264`, `VP9`, `AV1`, or `Auto`), resolution selector (`Best` to `360p`).
- **Folder templates:** Customizable in **Settings → Folder Organization** (defaults include `{playlist_title}`, `{channel_name}`, `{channel_name}/{release_title}`, and `{artists} - {title}`).

## Channel Releases Workflow

When pasting a channel `/releases` URL in Audio Mode:

1. Channel folder receives verified channel/artist avatar icon (separate from release covers).
2. Each release folder receives its official release/playlist cover (or the first validated official Art Track cover in that release).
3. Tracks await review cleanly if uncertain without poisoning the release folder's icon.

## Related Pages

- [Downloads and Failed](Downloads-and-Failed)
- [Bulk Import](Bulk-Import)
- [Music Library](Music-Library)
- [Settings](Settings)
- [Troubleshooting](Troubleshooting)
