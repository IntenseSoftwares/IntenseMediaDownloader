# Social Media

The **Social Media** view previews and downloads publicly accessible **Instagram**, **Threads**, and **Facebook** posts, Reels, videos, photos, and mixed carousels anonymously first — **no Meta login, cookies, or developer API keys are required for public posts**.

## Supported Platforms & Resolution

| Platform | Public Methods | Limitations |
| :--- | :--- | :--- |
| **Instagram** | Share-link redirect expansion, `/p/{code}/embed/captioned/` (`contextJSON`), canonical `/p/{code}/` pages with browser headers, isolated `yt-dlp` extraction (`--ignore-config`, `--no-plugin-dirs`, `--no-update`, `--no-remote-components`, `--dump-single-json`, `--skip-download`, `--ignore-no-formats-error`, without `--no-playlist` so multi-item carousels enumerate completely, DASH `+bestaudio` merging), optional user-installed `gallery-dl` CLI fallback, and Meta tokenless `instagram_oembed` strictly for preview metadata. | Profile bulk scraping, Stories, Highlights, audience-restricted/age-gated posts, and posts behind genuine anti-bot challenges cannot be downloaded anonymously. |
| **Threads** | `<script data-sjs>` matched strictly by exact post `code` (including linked, quoted, and reposted inline media), plus Meta tokenless `threads_oembed` metadata fallback. | Does not impersonate crawlers or use unofficial bypass plugins. |
| **Facebook** | Public videos, Reels, `watch/?v=`, `fb.watch`, `/share/...`, photos, and multi-image albums via `data.node_v2` (`Story`) parsing, isolated `yt-dlp` (`--no-playlist` preserved for non-Instagram providers), optional user-installed `gallery-dl` CLI fallback, and Meta tokenless `oembed_post` / `oembed_video` metadata fallback. | Private posts and group-restricted content require authentic user access. |

## Preview States

Posts display an explicit resolution state so preview metadata or thumbnails are never mistaken for downloadable media:

- **Public download-ready** — pre-flight `HEAD` / `Range: bytes=0-0` check confirmed real downloadable media.
- **Original media resolved** — direct media asset URLs or `yt-dlp` formats found.
- **Preview only** — only oEmbed / Open Graph metadata or a cover thumbnail is available (no Download button is shown).
- **Awaiting browser verification** — shown only when strong corroborating evidence indicates a genuine CAPTCHA/checkpoint interstitial (redirect path `/checkpoint` or `/challenge`, interactive CAPTCHA widget/form, visible human-verification text, or explicit JSON checkpoint payload). Incidental occurrences of `captcha` or `recaptcha` inside JavaScript bundles, CSS variables, or route tables do **not** trigger this state.
- **Awaiting authorization** — shown when genuine login, private-account, or audience-restriction evidence is returned (never for HTTP 429 rate limits or ordinary parser misses).
- **Rate limited** — HTTP 429 or explicit rate-limit response. Respects `Retry-After` (delta-seconds or HTTP-date) with a per-host cooldown and stops immediately without retry storms; unrelated providers (Threads, Facebook) are unaffected.
- **Unsupported** / **Media unavailable** — deleted, expired, or unsupported content.

## yt-dlp & gallery-dl Carousel Behaviour

- For Instagram posts and Reels, `yt-dlp` runs **without `--no-playlist`** so multi-image and mixed image/video carousels enumerate every accessible entry in original order (while preserving `--no-playlist` for Facebook, YouTube, and Spotify).
- Image-only entries returned by `--ignore-no-formats-error` resolve to their highest-resolution original image; video entries lacking playable streams are skipped with an honest warning rather than substituting a thumbnail as a video download.
- Single-item carousel downloads pass `--playlist-items <index>` so selecting item `#2` fetches item `#2`.
- When `gallery-dl` is already installed by the user (never bundled or auto-installed), IMD detects its version, parses JSONL output (including `ytdl:` video references when `yt-dlp` is available), checks the process exit code and redacted `stderr`, deduplicates entries, and reports partial results or challenge/auth errors accurately.

## Browser Verification & Authorized Session Recovery

Intense Media Downloader does **not** bypass CAPTCHAs, rotate proxies, spoof crawler identities, call undocumented private endpoints, or collect Instagram passwords. When Instagram genuinely requires verification or authorized access:

1. Click **Open in Browser** to open the original post.
2. Complete any verification personally in your browser.
3. Export your own authorized cookies (Netscape `cookies.txt` or JSON).
4. Import them via **Settings → Social Media → Import Session File** (this updates the social cookie profile independently of YouTube's profile).
5. Enable **Enable optional authenticated fallback** and confirm the selected social cookie profile.
6. Click **Save Settings**.
7. Return to **Social Media** and click **Retry with Authorized Session**.

This retry is strictly an explicit user action — IMD never turns on authenticated access automatically, stops without looping if the authorized session is still challenged, and never guarantees that every CAPTCHA-challenged post can be downloaded without valid authorization.

## Selection, Conversion & Combined Outputs

- Multi-item carousels and albums display every accessible image and video as an individual selectable tile.
- Choose **Original** (default — zero re-encoding) or a valid converted output format **per item**, or apply batch settings to all selected items.
- Choose an output strategy:
  - **Download separately:** Saves under `{platform}/{author}/{date}_{post_id}/` (configurable in **Settings → Social Media**).
  - **Package together (ZIP):** Bundles selected original or converted items into one ZIP archive.
  - **Combine compatible media:** Multi-page **PDF** (images), **contact sheet**, **animated GIF** (2+ images), or **FFmpeg video concatenation** (stream copy when compatible, optional re-encoding when codecs/dimensions differ).
- One failing item never halts the rest of a batch.

## Cookie Security & Privacy

- Optional imported session cookies are encrypted at rest on Windows with **DPAPI** (`CryptProtectData`), domain-filtered (Spotify cookies are always stripped), masked in the UI, redacted from logs and error messages, decrypted only into short-lived RAII-wiped temp files during a single child-process call, and cleared immediately via **Clear Social Session Data**.
- Session data is never uploaded or sent to Intense Softwares.
- Expiring signed CDN URLs stay in RAM only and refresh automatically from the original permalink instead of being persisted in SQLite or sidecars.

## Related Pages

- [Dependencies](Dependencies)
- [Troubleshooting](Troubleshooting)
- [Conversion](Conversion)
- [Downloads and Failed](Downloads-and-Failed)
- [Settings](Settings)
- [Privacy and Security](Privacy-and-Security)
