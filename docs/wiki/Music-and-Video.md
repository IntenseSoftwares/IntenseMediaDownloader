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

## Separated Audio Resolution Strategies (v4.3.4)

Audio-mode matching uses two completely independent strategies determined **immutably at job creation** from the original submitted source (`origin_provider` + `resolution_strategy` persisted in SQLite across queue transitions, retries, restarts, and review approvals — never inferred later from mutable download URLs):

| Original input | Mode | Strategy | Resolver |
| :--- | :--- | :--- | :--- |
| YouTube channel / releases / playlist / video | Audio | `DirectYouTubeAeri` | Aeri-style English Songs resolver (`ytm_aeri_resolver.rs`) |
| YouTube Music song | Audio | `DirectYouTubeAeri` | Verified direct ATV shortcut via InnerTube `next`, or Aeri resolver |
| Spotify track / album / playlist | Audio | `SpotifyLegacy` | Restored original `3bd8d3c` Spotify-to-YTM matcher (`matcher.rs`) |
| YouTube video | Video | `VideoPipeline` | Existing `yt-dlp` + FFmpeg video pipeline |

### Strategy A: Direct YouTube Audio (`DirectYouTubeAeri`)

Intense Media Downloader uses an independent Rust implementation (`src-tauri/src/ytm_aeri_resolver.rs`) paired with its dynamic YouTube Music InnerTube `WEB_REMIX` and Android VR client (`src-tauri/src/ytm_scraper.rs`) — zero GPL-3.0-only code is copied from Aeri:

1. **Dynamic client context & English search:** Fetches and caches `clientVersion`, anonymous `visitorData` (`__Secure-YEC` cookie or `VISITOR_DATA`), and `INNERTUBE_CONTEXT_GL` from `https://music.youtube.com` for 24 hours (offline fallback `1.20261006.10.00`). `search_songs_in_english()` sends anonymous requests (`auth = false`, never modifying account search history) with `hl: "en"` while preserving country `gl`, `timeZone`, `utcOffsetMinutes`, desktop `WEB_REMIX` headers (`X-YouTube-Client-Name: 67`, `X-YouTube-Client-Version`, `X-Origin`, `X-Goog-Visitor-Id`), and `SOCS=CAISAiAD`. Transient errors (400/403/429/5xx) retry with jitter (`500`/`1500`/`3000` ms), refreshing client context only on HTTP 400 or the final attempt.
2. **Complete source artist metadata (including non-ATV videos):** `parse_ytm_next_track_info()` extracts both linked artist page IDs and unlinked co-artists before the first bullet separator (`OVERWERK & Pilotpriest • 213K views`). Single-video preview, playlist resolution, bulk import, and `resolve_audio_match()` preserve legitimate YouTube Music artist credits even on OMV/UGC videos — merged with structured `yt-dlp` fields (`artists`, `artist`, `creator`, `album_artist`) via `merge_artist_credits()` and `source_artist_credits()` — while keeping `channel_name` strictly separate as uploader/channel metadata and never overwriting non-ATV source titles or committing non-ATV artwork.
3. **Source title preparation & artist-prefix handling (preserves original metadata):** Before searching, `clean_video_title_markers()` and `strip_matching_artist_prefix()` remove anchored trailing collection-position annotations (`INDEX : 12/14`, `TRACK 12 OF 14`, trailing `#12`), video-only bracketed/trailing markers (`(Official Video)`, `[4K]`, `| Lyric Video`, trailing `Official Audio`), and repeated or compound leading artist prefixes (e.g. `OVERWERK, Pilotpriest - Parallel`) only when every artist segment exactly matches an identified credited artist. Real recording qualifiers (`[Piano]`, `(Acoustic)`, `(Remix)`, `(Live)`, `(2022 Remaster)`) remain intact, and the raw source title is saved in `original_metadata.source_title`.
4. **Candidate-confirmed prefix & corroborated upload markers:** When original source metadata lacks a co-artist that leads the upload title (e.g. `URUBU - Heritage (OVERWERK Remix)` uploaded by `OVERWERK`), `evaluate_same_song()` recognizes the leading `Artist - ` prefix only when it matches an actual candidate YouTube Music artist credit by exact normalized identity (preferring linked artist IDs), every known source artist is credited by the candidate, the primary source artist is not merely a featured guest, recording variants and bracketed qualifiers agree, duration passes, and valid Songs-filter provenance is present. In the same strict manner, leading `NN - ` track-number prefixes are stripped only when matching `collection_position`/`track_number`, and unbracketed `ft.`/`feat.`/`featuring` guest clauses are normalized only when every named guest is corroborated by the candidate's title or artist credits.
5. **Aeri-order query & dedicated Songs filter:** Constructs `<cleaned title> <first credited artist>` (e.g. `Feedback [Piano] OVERWERK`) and queries the verified Songs filter (`EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D`) in English.
6. **Structured list parsing:** Parses `videoId`, title, linked `ArtistCredit` entries (including YouTube Music artist page `browseId` values) and unlinked artist credits, `album`/`album_id`, duration (including `fixedColumns`), explicit badges, `musicVideoType`, and square artwork while skipping non-artist labels, durations, play counts, and podcast episodes.
7. **First-five selection via `same_song` predicates:** Preserves YouTube Music's exact returned order, inspects the first five results, and immediately selects the first candidate passing all predicates — never letting weighted `CandidateMatcher` thresholds reject or reorder an accepted match:
   - Candidate is a genuine song (`official_art_track` or validated Songs-filter `ytm_catalogue_song`, never `OMV`/`UGC`/`OFFICIAL_SOURCE_MUSIC`/`unknown`, valid ID, non-empty artist credits).
   - Normalized base titles (outside brackets) are non-empty and identical.
   - Exact 23-token recording-variant set matches across the full title (`live`, `acoustic`, `remix`, `remixed`, `cover`, `instrumental`, `karaoke`, `sped`, `slowed`, `reverb`, `nightcore`, `8d`, `demo`, `unplugged`, `orchestral`, `extended`, `version`, `mashup`, `rehearsal`, `edit`, `mix`, `rework`, `bootleg`).
   - Bracketed qualifiers agree (`Feedback [Piano]` ≡ `Feedback (piano)`), permitting unmatched qualifiers only for harmless credits (`feat`/`ft`/`featuring`/`with`/`from`/`avec`/`con`/`mit`/`com`), `remaster*` tags, or pure numeric years.
   - Artist identity prefers matching YouTube Music artist page IDs when both carry one, or exact normalized names across compound separators (` | `, ` & `, `, `, ` x `, ` × `, ` feat. `, ` ft. `, ` and `, ` with `), requiring every source artist to appear and blocking featured-only primary-artist collisions (both bracketed and unbracketed).
   - Duration satisfies `s + max(30, v / 5) >= v && s <= v * 2` with both durations present and positive.
8. **Canonical `Original Mix` equivalence & controlled alternate query (direct YouTube only):** For `Song (Original Mix)` / `[Original Mix]` ↔ unqualified `Song` (e.g., `OVERWERK - Exist (Original Mix)` → `Exist`, `GBZkNo0jfsk`, `4:57`), `evaluate_same_song()` permits the match only when normalized base titles match exactly, actual artist credits match, no other recording qualifier or variant token conflicts, the candidate is a genuine validated YouTube Music song / official Art Track, and both durations are present within `5` seconds. `Remix`, `Live`, `Club Mix`, `Extended Mix`, `Radio Mix`, `Instrumental Mix`, `[piano]`, and >5s mismatches remain strictly rejected. If the primary Aeri query returns no valid match in its first five results and the title contains an exact neutral `(Original Mix)` / `[Original Mix]` qualifier, IMD issues one controlled secondary Songs query omitting that label and validates only its first five results against the original prepared metadata.
9. **Android VR album song-list substitution (`OLAK*` only):** When an official `OLAK*` album playlist contains explicit video rows, IMD requests the album queue anonymously via the public `ANDROID_VR` (`1.73.21`) client and substitutes matching rows only when the queue title starts with `Album`, every entry parses cleanly, total track counts match exactly, and titles agree (ignoring trailing guest tags), saving `original_video_id` in `original_metadata`.
10. **Honest media classification & explicit diagnostic transparency:** Every candidate records `media_class`, `source_provenance`, supplemental display `confidence` (`Score`), and structured `CatalogueValidationDiagnostics` (`known_source_artists`, `inferred_title_prefix`, `inferred_prefix_evidence`, `title`/`artist`/`variant`/`qualifier`/`duration` outcomes, and `final_decision`) in logs and Candidate Review. Missing-MVT Songs-filter rows remain `ytm_catalogue_song` (never falsely labeled ATV). If no match exists in the first five results, items remain in **Needs Review** (unless **Allow YouTube video fallback** is explicitly enabled) without committing provisional video artwork. Direct YouTube jobs never pass accepted Aeri matches through `SpotifyLegacyMatcher` or `CandidateMatcher` for another approval decision.

### Strategy B: Spotify-to-YouTube Music (`SpotifyLegacy`)

Spotify tracks, albums, and playlists already provide structured title, artist, album, and duration metadata. `resolve_spotify_to_ytm()` restores the proven original Spotify-to-YTM matching workflow (`SpotifyLegacyMatcher` + `build_spotify_ytm_query()` from commit `3bd8d3c`):

- Builds queries directly from structured Spotify artist and title metadata (no Aeri video-title cleanup or `Original Mix` stripping).
- Evaluates the full returned Songs candidate list (no Aeri first-five cap) with the original title/artist/duration/album/qualifier/negative-term weights and decision thresholds, plus `yt-dlp` duration/album inspection on leading incomplete items and `yt-dlp` search fallback when Songs search is empty.
- Never calls `resolve_song_with_aeri()`, `same_song()`, `qualifiers_agree()`, `VARIANT_TOKENS`, or the direct-YouTube `Original Mix` rule.
- Retains post-`3bd8d3c` reliability improvements including honest `OfficialArtTrack` vs `YtmCatalogueSong` classification and preserving the original Spotify `origin_provider`, `resolution_strategy`, and `source_url` through completion and retries.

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
