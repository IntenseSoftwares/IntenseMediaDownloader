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

## Separated Audio Resolution Strategies (v4.4.0)

Audio-mode matching uses two completely independent strategies determined **immutably at job creation** from the original submitted source (`origin_provider` + `resolution_strategy` persisted in SQLite across queue transitions, retries, restarts, and review approvals — never inferred later from mutable download URLs):

| Original input | Mode | Strategy | Resolver |
| :--- | :--- | :--- | :--- |
| Any valid single HTTP/HTTPS media URL via **Direct Download** | Audio | `DirectSourceAudio` | Metadata-only inspection (`--dump-single-json --skip-download --no-playlist`) for source title/thumbnail/duration, then queues exact submitted URL directly to `yt-dlp` (`--no-playlist`, `bestaudio/best`) with title-only filename & embedded source thumbnail; bypasses Aeri, Spotify, duplicate skipping, and saved approved-source overrides; rejects Spotify links, playlists, channels, search text, and local paths |
| YouTube artist channel / releases | Audio | `DirectYouTubeAeri` | Native YTM `navigation/resolve_url` → artist `browse` → paginated release grids → native album/playlist (`aeri_native_artist_release`) |
| YouTube Music album / single / EP (`MPRE...` or `OLAK*`) | Audio | `DirectYouTubeAeri` | Native YTM album `browse` + strict Android VR `album_queue` song replacement (`aeri_native_album`) |
| YouTube Music playlist | Audio | `DirectYouTubeAeri` | Native YTM playlist `browse` with full continuation pagination (`aeri_native_playlist`) |
| YouTube Music song | Audio | `DirectYouTubeAeri` | Native verified ATV metadata via InnerTube `next` (`aeri_native_song`) — queued directly without rematching |
| Standalone YouTube video (non-song) | Audio | `DirectYouTubeAeri` | Aeri-style English Songs-filter resolver (`ytm_aeri_resolver.rs`, `aeri_searched_song`) — **no original-video fallback** |
| Spotify track / album / playlist | Audio | `SpotifyLegacy` | Restored original `3bd8d3c` Spotify-to-YTM matcher (`matcher.rs`) |
| YouTube video / channel / playlist | Video | `VideoPipeline` | Existing `yt-dlp` + FFmpeg video pipeline |

### Strategy A: Native YouTube Music Collections & Direct Audio (`DirectYouTubeAeri`)

Intense Media Downloader uses an independent clean-room Rust implementation (`src-tauri/src/ytm_scraper.rs` + `src-tauri/src/ytm_aeri_resolver.rs`) — zero GPL-3.0-only code is copied from Aeri:

1. **URL resolution & native artist pages (`navigation/resolve_url`, `fetch_artist`, `fetch_all_artist_releases`):** Channel URLs such as `https://www.youtube.com/@ARTIST/releases` are rewritten to `https://music.youtube.com/@ARTIST` and resolved via `navigation/resolve_url` (rejecting generic destinations like `FEmusic_home`). Artist pages load native artist metadata, square avatar artwork, top songs, playlists, and **all** release pages via continuation tokens (never stopping after the first carousel or page).
2. **Native album pages & Android VR song replacement (`fetch_album`, `fetch_android_vr_album_queue`):** Official albums, singles, and EPs (`MPRE...`) load tracklists and official square album artwork directly. When an album page lists explicit music videos (`OMV`/`UGC`/`OFFICIAL_SOURCE_MUSIC`) alongside an `OLAK*` playlist ID (for example `OVERWERK` single `Move Your Body (feat. MARS)`, `MPREb_18o8kxzs0Kw`, where the web page lists video `xfV6iqmw70g`), IMD queries the anonymous `ANDROID_VR` (`1.73.21`) `next` album queue (`OLAK5uy_khIv6qg_g-u7jLo6IscBpaxP4bOtQcp6c`), verifies the title starts with `Album`, verifies exact track-count alignment, confirms positional titles match (ignoring trailing guest tags), and swaps only verified video rows to their real song IDs (`fN5y4imt2rc`) while keeping `original_video_id` as provenance. If counts differ or titles disagree, rows stay untouched and the limitation is reported.
3. **Native playlists (`fetch_music_playlist_info`):** Paginates sequentially through continuation tokens, skips greyed-out unplayable rows, preserves exact order and official playlist artwork, and excludes recommendation/suggestion shelves.
4. **Direct passthrough (zero rematching):** Any verified native Music song tagged `aeri_native_artist_release`, `aeri_native_album`, `aeri_native_playlist`, or `aeri_native_song` flows directly into the scheduler with its exact song ID, Music URL, metadata, and official artwork — never re-run through `SpotifyLegacyMatcher`, `CandidateMatcher`, or `evaluate_ytm_catalogue_upgrade()`.
5. **Standalone video search (`searched_song` equivalent):** For standalone YouTube videos that cannot be resolved as native Music songs or collections, IMD cleans video-only markings and collection suffixes (`INDEX : 12/14`, `TRACK 3 OF 14`, corroborated track-number prefixes, matching single/compound artist prefixes) while keeping recording qualifiers intact (`[Piano]`, `(Acoustic)`, `(Remix)`, `(Sia Cover)`), searches English YouTube Music Songs (`EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D`, `hl: "en"`, preserving `gl`), inspects the first five results in original order, and validates with Aeri's `same_song` predicates:
   - Genuine song (not `OMV`/`UGC`/`OFFICIAL_SOURCE_MUSIC`/`unknown`, valid ID, non-empty artist credits).
   - Matching normalized base titles (outside brackets) and 23-token recording-variant sets.
   - Compatible bracketed qualifiers (`Feedback [Piano]` ≡ `Feedback (piano)`).
   - **Order-independent artist identity** (`aeri_artists_match()` — no `primary_guest_only` rejection): every source artist must match a candidate credit via linked YouTube Music artist ID or exact normalized name (no substring matching). For example, `["Black Atlas", "OVERWERK"]` matches `["OVERWERK", "Black Atlas"]`, while `["OVERWERK"]` rejects `["MASH (EG)"]`.
   - Asymmetric duration check `s + max(30, v / 5) >= v && s <= v * 2` (and narrow 5s canonical `(Original Mix)` ↔ unqualified title equivalence with one controlled alternate query).
6. **Zero original-video fallback in `DirectYouTubeAeri` Audio mode:** `apply_resolved_song_to_job()` never constructs, appends, or selects the original uploaded YouTube video as an audio fallback, regardless of `allow_youtube_video_fallback`. If no valid Music song matches, the item stays in **Needs Review** with `selected_candidate = None`, genuine Aeri search candidates and rejection explanations, and no automatic download of the ordinary video upload. **Candidate Review** also hides legacy cached fallback rows on `DirectYouTubeAeri` jobs.

### Strategy B: Spotify-to-YouTube Music (`SpotifyLegacy`)

Spotify tracks, albums, and playlists already provide structured title, artist, album, and duration metadata. `resolve_spotify_to_ytm()` restores the proven original Spotify-to-YTM matching workflow (`SpotifyLegacyMatcher` + `build_spotify_ytm_query()` from commit `3bd8d3c`):

- Builds queries directly from structured Spotify artist and title metadata (no Aeri video-title cleanup or `Original Mix` stripping).
- Evaluates the full returned Songs candidate list (no Aeri first-five cap) with the original title/artist/duration/album/qualifier/negative-term weights and decision thresholds, plus `yt-dlp` duration/album inspection on leading incomplete items and `yt-dlp` search fallback when Songs search is empty.
- Never calls `resolve_song_with_aeri()`, `same_song()`, `qualifiers_agree()`, `VARIANT_TOKENS`, or the direct-YouTube `Original Mix` rule.
- Retains post-`3bd8d3c` reliability improvements including honest `OfficialArtTrack` vs `YtmCatalogueSong` classification and preserving the original Spotify `origin_provider`, `resolution_strategy`, and `source_url` through completion and retries.

### Direct Download (`DirectSourceAudio`, v6.0.0)

Clicking **Direct Download** in **Audio Mode** (never shown in Video Mode) creates one independent job per valid submitted URL with immutable strategy `DirectSourceAudio` while preserving its honest `origin_provider` (`youtube`, `youtube_music`, `soundcloud`, `direct`, etc.). It performs **metadata-only inspection** (`--dump-single-json --skip-download --no-playlist`) strictly against the exact submitted URL to fetch the source's own `title`, best valid `thumbnail`, `duration`, and optional uploader/artist without calling Aeri, Spotify matching, search, duplicate skipping, saved approved-source overrides, or replacing the submitted URL. If metadata inspection fails or times out, the download still proceeds using a safe URL-derived fallback filename and a non-fatal warning.

For `DirectSourceAudio` only, the output filename stem is the sanitized **title only** (no `Unknown Artist`, provider, video ID, or `Direct Download` prefix), the embedded title tag matches the source title without inventing artist/album tags, and the source's own thumbnail (including ordinary 16:9 YouTube thumbnails, preserving aspect ratio without cropping) is displayed across Downloads/History/Failed UI and embedded as cover artwork when enabled (`embed_artwork`). Strict 1:1 square catalogue artwork rules for normal Audio jobs remain unchanged. The download passes `--no-playlist` and `bestaudio/best` to `yt-dlp` with no duration cap, and verifies converted output duration via FFprobe. Spotify URLs and URIs are explicitly refused because they are not raw downloadable media streams (use normal **Add to Queue** for Spotify matching).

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
