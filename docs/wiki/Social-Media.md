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

## How to Import Your Instagram Session

Intense Media Downloader does **not** bypass CAPTCHAs, rotate proxies, spoof crawler identities, call undocumented private endpoints, inject code into browsers, or collect Instagram passwords. When Instagram genuinely requires login or browser verification, IMD can use your existing Instagram browser session via two methods.

### Method 1 — Export cookies.txt (recommended)

This is the primary recovery method because modern Chrome on Windows (127+) restricts direct cookie decryption via Application-Bound Encryption.

1. **Open Instagram in Chrome:** Visit https://www.instagram.com/ and sign in to your own Instagram account.
2. **Open the post:** Open the exact Instagram Reel or post you want to download, confirm it is accessible, and complete any verification Instagram requests.
3. **Install the extension:** Install **`Get cookies.txt LOCALLY`** from the Chrome Web Store:
   https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc
   *(Note: This is a third-party browser extension, **not** an Intense Softwares product.)*
4. **Export the cookies:** While the Instagram tab is active:
   1. Click the extension icon.
   2. Make sure it is exporting cookies for `https://www.instagram.com/`.
   3. Find the **Export Format** dropdown.
   4. Select **Netscape**.
   5. Click **Export** and save the resulting `cookies.txt` file.
   *(Visual reference: see the interactive reference card inside **Settings → Social Media → Authentication Help** or **Social Media → How to import cookies**.)*
5. **Import into IMD:** Navigate to **Settings → Social Media → Authentication**, click **`Import Netscape cookies.txt`**, choose the exported file, and give the profile a sensible label such as `Instagram - Chrome`.
6. **Activate the session:** Select the newly imported profile under **Active Social Cookie Profile**, enable **`Enable optional authenticated fallback`**, and click **Save Settings**.
7. **Retry the post:** Return to **Social Media** and click **`Retry with Authorized Session`**. You never need to paste cookie values manually.

### Method 2 — Import directly from browser

IMD can also import supported social-site cookies directly from your local browser profile. For some browsers, you must close every browser window completely before importing.

- Detects profiles in standard locations for **Google Chrome**, **Microsoft Edge**, **Brave**, and **Firefox** (`profiles.ini` + `cookies.sqlite`).
- Displays a clear permission disclosure before reading any profile and requires an unchecked authorization checkbox.
- Only reads cookies belonging to the social platforms you select (**Instagram**, **Facebook**, **Threads**). Never reads saved passwords, autofill data, browsing history, bookmarks, or cookies from Spotify, YouTube, Google, or other unrelated websites.
- Checks whether the browser is running and asks you to close every window completely (including background tray processes) with a **Check Again** button — never terminates browsers automatically.
- **Chrome 127+ Application-Bound Encryption limitation:** Modern Chrome on Windows protects cookies with [Application-Bound Encryption](https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html). IMD never bypasses this protection, never injects code into Chrome, and never impersonates browser executables. When a profile uses unsupported encryption (`v20`), IMD reports it honestly and recommends **Method 1 (`cookies.txt`)**.
- Firefox cookie database format reference: https://support.mozilla.org/en-US/kb/profiles-where-firefox-stores-user-data.

### Session Verification

Use **Verify Session** in **Settings → Social Media → Authentication** or inside the preview recovery card. Because cookie existence alone does not prove access, IMD reports clear states without exposing cookie values: **Session available**, **Session accepted**, **Session expired**, **Login required**, **Verification still required**, **Unsupported browser encryption**, or **No matching social cookies found**.

Retry is strictly an explicit user action — IMD never enables authenticated fallback automatically, stops without looping if the authorized session is still challenged, and never guarantees that every private, audience-restricted, or CAPTCHA-protected post can be downloaded.

## Selection, Conversion & Combined Outputs

- Multi-item carousels, albums, and multi-link batches display a live **multi-select media-type filter strip** (`All`, plus only non-empty categories among **Images**, **Videos**, **Animated GIFs**, **Audio**, **Documents**, and **Other**) with exact counts (marked provisional while discovery is running), per-link group counts, **Select All / Deselect All / Select Visible / Invert Visible** (with indeterminate Select Visible checkbox state), and click-card-to-toggle selection (keeping Preview/Open/Download isolated).
- **X** supports **All Posts & Reposts**, **Media Tab Only**, and **Single Post** modes with raised safe caps (`500` default / `10,000` max items, `100` default / `500` max pages) and adaptive per-host concurrency respecting `Retry-After` without rotating cookies on HTTP 429.
- Both Android editions (**Uncensored +** and **Play Store**) include matching multi-select category filter chips with counts and `48dp` minimum touch targets.
- Choose **Original** (default — zero re-encoding) or a valid converted output format **per item** (default lossy image quality is **`100`**; lossless formats disable/ignore the lossy slider), or apply batch settings to all selected items.
- Choose an output strategy:
  - **Download separately:** Saves under `{platform}/{author}/{date}_{post_id}/` (configurable in **Settings → Social Media**).
  - **Package together (ZIP):** Bundles selected original or converted items into one ZIP archive.
  - **Combine compatible media:** Multi-page **PDF** (images), **contact sheet**, **animated GIF** (2+ images), or **FFmpeg video concatenation** (stream copy when compatible, optional re-encoding when codecs/dimensions differ).
- One failing item never halts the rest of a batch.

## Cookie Security & Privacy

- Social imports activate `active_social_cookie_profile_id` independently of YouTube's `active_cookie_profile_id`.
- Only selected social domains are retained:
  - **Instagram:** `instagram.com`, `cdninstagram.com`
  - **Facebook:** `facebook.com`, `fb.com`, `fb.watch`, `fbcdn.net`
  - **Threads:** `threads.com`, `threads.net`, `instagram.com`
- Session cookies (`expiry = 0`) are supported, expired cookies are discarded, and `#HttpOnly_`, `Secure`, `path`, and host-only vs. domain-cookie flags are preserved.
- Optional imported session cookies are encrypted at rest on Windows with **DPAPI** (`CryptProtectData`), masked in the UI, redacted from logs and error messages, decrypted only into short-lived RAII-wiped temp files during a single child-process call, and cleared immediately via **Clear Social Session Data**.
- Session data is never uploaded or sent to Intense Softwares.
- Expiring signed CDN URLs stay in RAM only and refresh automatically from the original permalink instead of being persisted in SQLite or sidecars.

## Related Pages

- [Dependencies](Dependencies)
- [Troubleshooting](Troubleshooting)
- [Conversion](Conversion)
- [Downloads and Failed](Downloads-and-Failed)
- [Settings](Settings)
- [Privacy and Security](Privacy-and-Security)
