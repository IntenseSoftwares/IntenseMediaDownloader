# User Guide — Intense Media Downloader

## Audio Mode vs. Video Mode (Music & Video)

Open **Music & Video** (formerly Dashboard) to download music and videos from Spotify, YouTube, and YouTube Music. Use the segmented **Audio / Video** toggle in the header:

- **Audio Mode**
  - Routes YouTube tracks, playlists, and channel Releases through `music.youtube.com`.
  - Prioritizes official YouTube Music **Art Tracks** (`MUSIC_VIDEO_TYPE_ATV`) with square 1:1 album artwork instead of music videos or random uploads.
  - Runs Spotify resolution, matching, metadata enrichment, square artwork validation, tagging, and FFprobe verification.
- **Video Mode**
  - Routes links back to regular `www.youtube.com`.
  - Displays actual formats returned by `yt-dlp` after clicking **Preview**.
  - Merges separate video and audio streams with FFmpeg without unnecessary re-encoding.
  - Spotify links cannot be downloaded as YouTube videos; when pasted in Video Mode, the app offers a one-click switch to Audio Mode.

### Explicit **Direct Download** (Audio Mode)

Click **Direct Download** in **Audio Mode** (Windows **Music & Video**, **Android Uncensored +**, and **Android Play Store**) when you want the complete audio from the **exact submitted URL** — for example, a long creator-uploaded mashup, DJ mix, or live recording that should not be matched to a shorter catalogue track:

- Preserves each submitted HTTP/HTTPS URL verbatim (host, path, query parameters, and video ID) and trims only surrounding whitespace.
- Performs metadata-only inspection (`--dump-single-json --skip-download --no-playlist`) strictly against the exact submitted URL to obtain the source's own title, best valid thumbnail, duration, and optional uploader/artist. Metadata failure or timeout never blocks the download — it falls back cleanly to a safe URL-derived filename with a non-fatal warning.
- Uses a sanitized **title-only** output filename (no `Unknown Artist`, provider, video ID, or `Direct Download` prefix), writes the source title tag without inventing artist/album tags, displays the source thumbnail across Downloads/History/Failed UI, and embeds that source thumbnail as cover artwork preserving its aspect ratio (respecting your artwork preference; failures record a warning without failing the audio download).
- Bypasses **Preview**, stale preview selections, catalogue metadata enrichers, saved approved-source overrides, duplicate skipping against previously resolved tracks, Aeri resolution, and Spotify matching.
- Passes `--no-playlist` and `bestaudio/best` straight to `yt-dlp` with no duration cap or trimming, then converts/tags using your selected audio format, bitrate/quality, and output folder. Converted outputs that are materially shorter than the source are rejected instead of marked completed.
- Supports multiple pasted URL lines independently, reporting exact queued counts and preserving per-item errors without silently dropping lines.
- **Spotify limitation:** Spotify URLs and URIs are not raw downloadable media streams. Direct Download does **not** route Spotify links into Spotify matching; it returns an actionable error and leaves normal **Add to Queue** / **Download** Spotify matching unchanged.
- Dedicated playlists, channels, search text, and local file paths are rejected explicitly; URLs with both a video ID and `list=` download only the single video (`--no-playlist`) with a warning.
- Hidden in Video Mode; standard **Preview** and **Add to Queue** behavior remains unchanged.

## Clipboard & Importing Links

- Automatic clipboard reading is **OFF by default**.
- Click the **Paste** button on **Music & Video** or **M3U8 & Direct** to import clipboard text using native Windows clipboard access (no browser permission prompt). Pasting never starts a download automatically.
- To opt into automatic detection of copied supported links when returning to the app, enable **Optional clipboard link monitoring** in **Settings → General**. An in-app consent dialog identifies Intense Media Downloader clearly and explains local processing. You can turn it off anytime, and a **Clipboard watch ON** indicator appears in the status bar while enabled.
- Drag and drop URLs directly onto the window, or click **Import List** for `.json`, `.csv`, `.m3u`, and `.m3u8` files.

## Download Job Lifecycle & Statuses

| Status | Meaning |
| :--- | :--- |
| **Pending** | Queued for metadata resolution or initial source matching. |
| **Needs Review** | Held because no official Art Track met auto-approval or multiple candidates are ambiguous. Open **Review** to select a source. |
| **Needs Authorization** | Candidate requires your explicit permission confirmation before downloading. |
| **Ready** | Approved and authorized; waiting for the next available concurrency slot in the scheduler. |
| **Running** | Actively resolving, downloading, converting, tagging, embedding artwork, or verifying. |
| **Paused** | Stopped with partial progress preserved (when supported) so you can resume later. |
| **Completed** | Downloaded, tagged, and verified by FFprobe. |
| **Skipped** | Existing matching file kept per your conflict policy. |
| **Failed** | Encountered an error (inspect details in **Failed** diagnostics and click **Retry**). |
| **Cancelled** | Cancelled by user. |

### Approving a Track or Downloading the Exact Original URL

1. Open **Downloads** or **Failed** and click **Review** on a track marked **Needs Review** or **Needs Authorization**.
2. Choose an official Art Track, fallback video, or custom URL.
3. Alternatively, choose **Download exact original URL (no matching)** to download from the job's retained original YouTube URL verbatim via `DirectSourceAudio` — bypassing Aeri, Spotify/catalogue matching, preview candidates, duplicate reuse, and saved approved-source overrides while preserving the full original duration (`--no-playlist`, persisted across retries/restarts, without modifying saved overrides).
4. Confirm permission when prompted and click **Approve & Queue**.
5. The track immediately moves to **Ready** and wakes the centralized scheduler without restarting the rest of the playlist.

## Channel Releases & Folder Icons

Paste a channel Releases URL (for example `https://www.youtube.com/@Timecop1983/releases`) in **Audio** mode and click **Preview**. Intense Media Downloader:

1. Creates `Downloads/<Artist Name>/` with the channel avatar as its Windows folder icon.
2. Creates each `Downloads/<Artist Name>/<Release Name>/` folder with its release artwork icon.
3. **Finishes folder icon setup before starting audio downloads** when verified official artwork is available.
4. Preserves per-track metadata and enforces strict square 1:1 music artwork eligibility in **Audio** mode: official YouTube Music album/playlist/channel artwork and validated Art Track covers are preferred, ordinary YouTube video thumbnails are **never** assigned as album or release artwork, pending reviews do not commit or overwrite folder icons, and missing artwork falls back gracefully without blocking downloads.

## Social Media Downloader (Instagram, Threads, Facebook & X)

Open **Social Media** in the sidebar to resolve and download publicly accessible Instagram, Threads, Facebook, and X posts — plus X accounts and compatible public media pages — through the centralized download scheduler (`sjob_*`):

1. Paste one URL, multiple URLs, or text/Markdown containing URLs (or click **Paste** to use native Windows clipboard access).
2. For **X**, choose one of three explicit modes:
   - **All Posts & Reposts** (default for profile roots): enumerates accessible original posts and reposted posts with media, with optional **Include replies** and **Include quoted post media** toggles.
   - **Media Tab Only** (default for `/media` URLs): enumerates photos, videos, and GIFs from the account's dedicated Media tab (which may exclude replies or certain repost types according to X's UI).
   - **Single Post** (`/status/<id>`): extracts only the attachments on that post.
   Profile avatars, banners, emojis, and UI icons are never treated as downloadable media. Use **All / Images / Videos / GIFs** filtering, check the active cap (`x_max_profile_items`), click **Continue discovery** to resume saved cursor checkpoints without duplicates, or **Cancel** at any time.
3. Click **Resolve Previews**. All platforms attempt **anonymous public resolution first** where supported.
4. Inspect the unified preview card (author, username, caption, date, source relation badge such as **Original / Repost / Quote / Reply**, content type, explicit resolution state, resolution method, and warnings). Posts are classified distinctly as **Download-ready**, **Original media resolved**, **Preview only**, **Login required**, **Rate limited**, **Challenge required**, **Unsupported**, or **Media unavailable** — oEmbed preview metadata is never treated as a downloadable media file. For carousels and albums, every accessible image and video child appears as its own selectable tile with dimensions, duration, format, file size (when validated), and available variants.
5. Choose **Original** (default — zero re-encoding) or a valid converted format per item, or use **Apply settings to all selected** to apply one format to all compatible items.
6. Select an output strategy:
   - **Download separately:** Saves items under `{platform}/{author}/{date}_{post_id}/` (configurable in **Settings → Social Media**).
   - **Package together (ZIP):** Places selected original or converted files into one ZIP archive.
   - **Combine compatible media:** Builds a multi-page **PDF** from images, an image **contact sheet**, an **animated GIF** (2+ images), or concatenates **2+ videos** via FFmpeg (stream copy when codecs/dimensions match, or opt-in re-encoding when they differ).
7. Click **Download Selected**. One failed item never stops the rest of the batch, and expired signed CDN URLs refresh automatically from each item's canonical post permalink.

### Sign in to X & Cookie Profile Fallback

- Clicking **Sign in to X** opens a modal with **Open X in default browser**, **Import session**, **Import from browser**, **Verify session**, and **Close** (no blank embedded WebView2 popup).
- In **Settings → Social Media** / **YouTube & Cookies**, every DPAPI-encrypted cookie profile supports **Rename**, an **Enabled** toggle, **Up / Down** priority ordering, domain/source summary, and **Verify**.
- There is no single global "active profile" requirement: requests automatically try enabled profiles matching the target domain/provider in deterministic priority order, rotating **only** on confirmed expired/rejected/unauthorized sessions — never on HTTP 429 rate limits, verification challenges, MFA, network errors, or generic HTTP 403s. X cookies are never sent to `pbs.twimg.com` or `video.twimg.com` media CDNs.

### Login-Gated or Private Content

- IMD shows **"This content requires a platform login."** only when genuine authentication evidence is returned (never for HTTP 429 rate limits, deleted posts, or parser failures).
- Click **Open Instagram / Threads / Facebook** to sign in using your default browser, then return and click **Retry**.
- Optional session cookie files imported under **Settings → Social Media** are encrypted locally with Windows DPAPI, masked in the UI, never logged, never sent to Intense Softwares, and can be removed immediately with **Clear Social Session Data**.

### Platform Limitations

- **Instagram:** Supports public posts, Reels, TV/videos, and carousels using share-link redirect expansion, `/p/{code}/embed/captioned/` (`contextJSON`), canonical `/p/{code}/` pages with browser navigation headers, `yt-dlp` (`--ignore-no-formats-error`, DASH `+bestaudio` merging), optional user-installed `gallery-dl` on `PATH`, and Meta tokenless oEmbed strictly for preview metadata. Profile bulk scraping and Stories/Highlights are not fetched anonymously.
- **Threads:** Parses `<script data-sjs>` matched strictly by post `code` (including linked, quoted, and reposted inline media) with standard browser headers, plus Meta tokenless `threads_oembed` metadata fallback. Does not impersonate crawlers or use unofficial plugins.
- **Facebook:** Supports public videos, Reels, `watch/?v=`, `fb.watch`, `/share/...`, photos, shared posts, and multi-image albums via `data.node_v2` (`Story`) parsing, `yt-dlp`, optional user-installed `gallery-dl` on `PATH`, and Meta tokenless oEmbed metadata fallback.

## Universal Downloader & Converter

Open **Universal** in the sidebar for general-purpose file downloads and local format conversions. It uses two tabs (**Download** and **Convert**) above a shared **Universal Queue** with separate bounded concurrency controls for downloads and CPU-heavy conversions.

### 1. Download Tab (Direct URLs, Extensionless Files, Webpages, HLS & Generic Media)

1. Paste one or more `http://` or `https://` URLs (no file extension required).
2. Click **Inspect URL** to classify the link:
   - **Spotify / YouTube / YouTube Music:** Automatically recognized and offered a one-click jump to **Music & Video** so Art Tracks, playlists, metadata, and square artwork matching stay intact.
   - **Direct File:** Uses HTTP headers, `Content-Disposition`, MIME type, and leading magic bytes to identify the real file type even without an extension. Supports resumable downloads (`Range`) and any file type (including `.exe`, `.iso`, `.json`, `.csv`, fonts, binaries).
   - **HLS / `.m3u8`:** Reuses the FFmpeg HLS downloader with variant resolution selection and honest DRM refusal.
   - **Ordinary HTML Webpage & MP4/Media Galleries:** Parses the DOM locally (`<a>`, `download`, `<video>`, `<audio>`, `<source>`, `og:video`/`og:audio`, JSON-LD media objects, `<img>`, and `rel="next"` pagination; relative links and redirects resolved, scripts and tracking pixels ignored). Use the filter/sort toolbar (category, extension, keyword, include/exclude, album, size, width, duration, sort order, indeterminate Select Visible, Continue Pagination, Cancel) and click **Download Selected**. Filename conflicts default to non-destructive **rename**.
   - **Art / Illustration Galleries (Pixiv):** Supports single-work URLs (every page of multi-page works at original quality with genuine file extensions, sanitized filenames, and optional metadata JSON sidecars) and paginated artist galleries using optional encrypted local browser or Netscape `cookies.txt` sessions (`Pixiv` scope — never raw username/password auth, cookies never sent to `i.pximg.net`).
   - **Generic Media Extractor:** Checks `yt-dlp` when a webpage appears to host supported media; reports unsupported sites clearly rather than retrying indefinitely.
3. Choose **Download original** or **Download & convert**, optionally pick a valid output format (filtered strictly by installed tools), toggle **Keep original** if desired, and click **Download**. Originals are never removed until converted outputs pass verification.

### 2. Convert Tab (Local Files & Folder Batch Conversion)

1. Click **Add Files**, **Add Folder**, or drag and drop files directly onto the Universal window.
2. Each file's **real format** is detected using file signatures and container probes (flagging mismatches such as a PNG renamed `.jpg`).
3. Pick a **Quick Preset** (only presets whose required engine is installed are shown) or choose a valid output format per file or in bulk.

## Unified Downloads & Failed

- **Downloads** is the single unified activity manager for **every** job in the app: Spotify, YouTube, YouTube Music, Instagram, Threads, Facebook, Direct HTTP, HLS (`.m3u8`), Universal Downloader, and local conversions. It combines **Active**, **Completed**, and **All** views in one page (plus **Sessions & Batches** for grouped collections and imports) — there is no separate History sidebar page, while all existing SQLite history records are preserved intact.
- Filter by lifecycle view, provider, media category (`Music`, `Video`, `Image`, `Document`, `Archive`, `Other`), operation, status, or date. Removing activity records never deletes files on disk.
- **Footer System Metrics:** Displays whole-app CPU% (process tree normalized to logical processors, or `—` with a tooltip diagnostic reason if unavailable), RAM (working set + private bytes), and aggregate app-managed download RX/TX speed across all active subsystems (YouTube, Spotify, Social, Direct/HLS, Universal, Dependencies, Updater) regardless of which job is selected. Click the footer metrics strip to open **Metrics details**.
- **Consistent Rounded Menus:** All dropdown/select menus use themed, rounded, portal-positioned controls across Light, Dark, Liquid Glass, all accent palettes, and Windows High Contrast (`forced-colors`).
- **Failed** aggregates errors across every subsystem, separates ordinary failures from **Needs Review / Auth**, and dispatches retries directly back to each job's original backend engine (plus **Download exact original URL (no matching)** for failed YouTube music matches).

## Appearance & Liquid Glass Theme

Open **Settings → Appearance** on Windows (or **Settings** on Android) to switch between:

- **System**, **Light**, and **Dark** themes.
- **Liquid Glass** — layered translucent surfaces with specular hairline borders, restrained `backdrop-filter` blur on structural chrome/panels/modals/toasts on Windows (with automatic `@supports` and `prefers-reduced-transparency` high-contrast fallbacks), and a radial `Canvas` backdrop with higher-opacity fallback below Android 12.
- On Windows, all three accents (**Intense Indigo**, **Neutral Slate**, **Emerald**) work across every theme mode.

## Device Connect (Local Wi-Fi Pairing & Transfers)

Device Connect (`IMD-DC-v1`) lets you pair Windows and Android installations over your local Wi-Fi network with no cloud server or account required:

1. Device Connect is **OFF by default** with zero open sockets or broadcasts while disabled.
2. Open **Settings → Device Connect** (Windows), **Devices** (`Intense Media Downloader +`), or **Connect** (Play Store edition).
3. Enable Device Connect, set a 6–12 digit PIN (hashed with Argon2id), discover or enter your peer's local IP, and verify the matching **6-digit SAS code** on both screens.
4. Send supported links or batches from Music & Video, Social Media, Universal Downloader, M3U8 & Direct, or Bulk Import. Receivers always re-classify URLs locally before queuing.
5. Both **Automatically accept incoming pairing requests** and per-device **Automatically accept incoming download requests** default to **OFF** and require explicit opt-in while keeping all cryptographic, replay, rate-limit, and local-network safeguards enforced.

See [docs/device-connect-protocol.md](docs/device-connect-protocol.md) and the [Device Connect Wiki](https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki/Device-Connect) for details.

## Android Editions

- **Intense Media Downloader + (`Android/Uncensored/`):** Full-featured native Jetpack Compose app (`com.intensesoftwares.intensemediadownloader.uncensored`) saving to public `Internal Storage/Download/IMD/`, CI-built and published on GitHub Releases.
- **Intense Media Downloader (`Android/PlayStore/`):** Google Play compliant edition (`com.intensesoftwares.intensemediadownloader`) for direct publicly accessible HTTPS files, finite non-DRM HLS playlists, and local Wi-Fi link forwarding to Windows. Not yet published on Google Play; never compiled by GitHub Actions.

## Guided Tutorials & Help

- On first launch, choose **Start Tutorial** for a complete 9-section top-to-bottom guided tour or **Skip for Now** (remembered persistently in SQLite).
- Every main page has a **Tutorial** button in its header for its dedicated, top-to-bottom walkthrough with automatic smooth scrolling clear of fixed headers.
- Open **Settings → Tutorials & Help** to replay the full tour, launch any page tutorial, restart tutorial completion flags, or reset the first-launch welcome prompt.

### Universal Convert Tab Quality & Security

4. Expand **Quality Options** to adjust only settings relevant to that category (image dimensions/quality/background/transparency, video remux-vs-transcode/codec/CRF/resolution/subtitles/chapters, audio bitrate/sample rate/metadata, Markdown HTML sanitization, archive compression level/structure/optional 7Z password).
5. All conversions run **100% locally** with zero cloud uploads.

### 3. Supported Conversion Categories & Optional Engines

| Category | Built-in / Core Tools | Optional Engines (Settings → Updates & Dependencies) |
| :--- | :--- | :--- |
| **Images** | `JPG`, `PNG`, `WebP`, `GIF`, `BMP`, `TIFF`, `ICO`, `SVG → PNG/WebP/JPG/BMP/TIFF/ICO` (`resvg`), `SVG → PDF` vector (`svg2pdf`) | **libvips** for `AVIF`, `HEIC/HEIF`, `JPEG XL`, and custom lossy WebP |
| **Video** | **FFmpeg / FFprobe** (`MP4`, `MKV`, `MOV`, `WebM`, `AVI`, `M4V`, `MPG`, `TS`, `FLV`, `3GP`, `WMV`, `OGV`, Video → Audio, Video → GIF) | — |
| **Audio** | **FFmpeg / FFprobe** (`MP3`, `M4A`, `AAC`, `FLAC`, `WAV`, `OPUS`, `OGG`, `WMA`, `AIFF`, `ALAC`) | — |
| **Documents** | Built-in **Markdown → sanitized HTML** | **LibreOffice** (`DOCX/DOC/ODT/RTF/HTML/TXT → PDF/DOCX/ODT/RTF/TXT`) & **Pandoc** (`EPUB/MD/LaTeX/HTML/DOCX/ODT/RTF/TXT`) |
| **Archives** | Built-in safe repacking (`ZIP`, `TAR`, `TAR.GZ`, `GZ`, `TAR.BZ2`, `BZ2`, `TAR.XZ`, `XZ`) | **7-Zip** (`7Z` creation, `7Z`/`RAR` extraction, optional password protection) |

### 4. Limitations & Security

- Impossible pairs (e.g., `EXE → PNG`, `ZIP → MP3`) and unavailable optional conversions are never offered as valid choices.
- Built-in WebP encodes lossless WebP; install **libvips** or use JPG for lossy compression.
- Animated GIFs converted to static formats keep only the first frame (clearly warned).
- SVG external links and embedded `<script>` blocks are blocked; Markdown raw HTML is escaped by default.
- Local/private-network URLs (`localhost`, `127.0.0.1`, LAN IPs) are blocked by default for SSRF protection; enable **Allow local/private network URLs** in **Settings → Updates & Dependencies** only when accessing your own local servers.
- Archive conversion repacks containers safely without changing inner file formats, blocks path traversal/zip bombs, never executes extracted files, and never bypasses passwords.
- **Note:** Conversions with **LibreOffice** or **Pandoc** across complex layouts are marked **best-effort** where visual pagination or styles may differ.

## M3U8 & Direct Downloads

Open **M3U8 & Direct** in the sidebar for streamed HTTP files (redirects, HTTP Range resume) and HLS `.m3u8` playlists (master/media detection, resolution selector, live recording stop, honest DRM refusal). Direct downloads are tracked with separate IDs and combined accurately with track jobs in the window title count.

## Managing Activity, Failed & Restart Recovery

- **Downloads:** Switch between **Active**, **Completed**, and **All** (or **Sessions & Batches**); filter by provider, media category, operation, status (including **Resolving**, **Verifying**, and **Ready**), or date; pause/cancel active or queued items; retry; copy source URL; remove records without deleting disk files; or clear inactive/completed/cancelled records.
- **Failed:** Retry one, selected, or all failed/paused/cancelled entries; use **Review** for items needing approval; expand **Diagnostics** to inspect stage statuses and errors.
- **Restart recovery:** On launch, orphaned running jobs are reconciled to **Paused** (keeping valid `.part` files), jobs awaiting approval remain held, completed jobs are never restarted, and an interrupted-queue banner lets you resume eligible items.
- Removing database records **never** deletes files on disk. Use **Downloads → Info → Delete File from Disk…** to delete a media file explicitly.
