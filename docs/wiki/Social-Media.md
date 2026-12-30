# Social Media

The **Social Media** view previews and downloads publicly accessible **Instagram**, **Threads**, and **Facebook** posts, Reels, videos, photos, and mixed carousels anonymously first — **no Meta login, cookies, or developer API keys are required for public posts**.

## Supported Platforms & Resolution

| Platform | Public Methods | Limitations |
| :--- | :--- | :--- |
| **Instagram** | Share-link redirect expansion, `/p/{code}/embed/captioned/` (`contextJSON`), canonical `/p/{code}/` pages with browser headers, `yt-dlp` (`--ignore-no-formats-error`, DASH `+bestaudio` merging), optional user-installed `gallery-dl` on `PATH`, and Meta tokenless `instagram_oembed` strictly for preview metadata. | Profile bulk scraping, Stories, and Highlights are not fetched anonymously. |
| **Threads** | `<script data-sjs>` matched strictly by exact post `code` (including linked, quoted, and reposted inline media), plus Meta tokenless `threads_oembed` metadata fallback. | Does not impersonate crawlers or use unofficial bypass plugins. |
| **Facebook** | Public videos, Reels, `watch/?v=`, `fb.watch`, `/share/...`, photos, and multi-image albums via `data.node_v2` (`Story`) parsing, `yt-dlp`, optional user-installed `gallery-dl` on `PATH`, and Meta tokenless `oembed_post` / `oembed_video` metadata fallback. | Private posts and group-restricted content require authentic user access. |

## Preview States

Posts display an explicit resolution state so preview metadata is never mistaken for downloadable media:

- **Download-ready** — pre-flight `HEAD` / `Range: bytes=0-0` check passed.
- **Original media resolved** — direct media asset URLs found.
- **Preview only** — only oEmbed/OpenGraph metadata is available (not treated as a downloadable video file).
- **Login required** — shown **only** when genuine authentication evidence is returned (never for HTTP 429 rate limits, deleted posts, or parser failures).
- **Unsupported** / **Media unavailable** — deleted, expired, or unsupported content.

## Selection, Conversion & Combined Outputs

- Multi-item carousels and albums display every accessible image and video as an individual selectable tile.
- Choose **Original** (default — zero re-encoding) or a valid converted output format **per item**, or apply batch settings to all selected items.
- Choose an output strategy:
  - **Download separately:** Saves under `{platform}/{author}/{date}_{post_id}/` (configurable in **Settings → Social Media**).
  - **Package together (ZIP):** Bundles selected original or converted items into one ZIP archive.
  - **Combine compatible media:** Multi-page **PDF** (images), **contact sheet**, **animated GIF** (2+ images), or **FFmpeg video concatenation** (stream copy when compatible, optional re-encoding when codecs/dimensions differ).
- One failing item never halts the rest of a batch.

## Authentication & Privacy

- When a post genuinely requires login, click **Open Instagram / Threads / Facebook** to sign in via your browser and retry.
- Optional imported session cookies (configured under **Settings → Social Media**) are encrypted at rest with **Windows DPAPI** (`CryptProtectData`), masked in the UI, redacted from logs, decrypted only into RAII-wiped ephemeral temp files during a single child-process call, and cleared immediately via **Clear Social Session Data**.
- Expiring signed CDN URLs stay in RAM only and refresh automatically from the original permalink instead of being persisted in SQLite or sidecars.

## Related Pages

- [Conversion](Conversion)
- [Downloads and Failed](Downloads-and-Failed)
- [Settings](Settings)
- [Privacy and Security](Privacy-and-Security)
