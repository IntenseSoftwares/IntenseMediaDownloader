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

## Official Art Tracks & Matching

When Audio Mode matches a YouTube video or Spotify track:

1. Queries YouTube Music Songs search (`EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D` fallback supported alongside default params) with a standard consent cookie (`SOCS=CAISAiAD`).
2. Checks **recording-variant parity** — tokens such as `live`, `acoustic`, `remix`, `cover`, `instrumental`, `karaoke`, `sped`, `slowed`, `reverb`, `nightcore`, `8d`, `demo`, `unplugged`, `orchestral`, `extended`, `mashup`, `rework`, `bootleg`, and `edit` must match so a remix or live version never silently upgrades to the studio track (or vice versa).
3. Uncertain or non-ATV candidates are placed in **Needs Review** (or **Needs Authorization**) instead of silently downloading the wrong recording.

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
