# Evergreen Promotional Banner Asset Manifest

This directory contains evergreen, version-neutral promotional banners for **Intense Media Downloader** by **Intense Softwares**, suitable for social media, the product website, video promotion, and general marketing placements.

Three distinct campaign concepts are provided. Every concept is separately art-directed and laid out for all three standard aspect ratios (**16:9** landscape, **1:1** square, and **9:16** vertical) — nine final PNG assets in total — using the official vector monogram (`src/assets/imd-icon.svg`) and genuine Windows application UI crops (with footer status bars excluded so no version or release strings appear).

## Campaign Concepts & Asset Inventory

### Concept 1 — All-in-One Media Hub (`all-in-one-media`)
- **Theme:** Deep Indigo / Cobalt architectural glass (matches the app's default Intense Indigo accent).
- **Headline:** *"One app for media and conversions."*
- **Supporting Line:** *"Download music, video, and direct links, then convert files locally with zero ads or accounts."*
- **UI Shown:** Genuine `Music & Video` Audio workspace (with Direct Download and Recent Downloads) paired with the `Converter` preset panel.

| Filename | Intended Use | Concept | Dimensions | Aspect Ratio | Format | File Size | Factual Description |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `all-in-one-media-16x9-1920x1080.png` | Website hero, YouTube/video thumbnails, widescreen social | All-in-One Media Hub | 1920 × 1080 px | 16:9 | PNG | 791,552 bytes (773.0 KB) | Left-aligned editorial copy, official logo lockup, feature pills (`Music & Video`, `Local Converter`, `Direct & HLS`), and right-side layered `Music & Video` + `Converter` UI frames. |
| `all-in-one-media-1x1-1080x1080.png` | Square social feeds (Instagram, LinkedIn, X, communities) | All-in-One Media Hub | 1080 × 1080 px | 1:1 | PNG | 577,821 bytes (564.3 KB) | Top header bar with logo and desktop badge, headline, capability pills, and centered dual-panel `Music & Video` + `Converter` UI showcase above the `Intense Softwares` footer pill. |
| `all-in-one-media-9x16-1080x1920.png` | Vertical social stories, Reels/Shorts covers, mobile promos | All-in-One Media Hub | 1080 × 1920 px | 9:16 | PNG | 900,629 bytes (879.5 KB) | Mobile-first centered vertical composition with generous top/bottom safe margins, stacked monogram and headline, layered `Music & Video` + `Converter` panels, pills, and publisher footer. |

### Concept 2 — Direct Source Audio & Flexible Video (`audio-video-direct`)
- **Theme:** Nocturnal slate & electric sky with understated concentric arcs and acoustic bar motif.
- **Headline:** *"Your exact link. Full audio & video."*
- **Supporting Line:** *"Keep original titles and artwork with Direct Download, or choose MP3 and 1080p MP4 outputs."*
- **UI Shown:** Genuine `Music & Video` Audio mode (`MP3` / `320 kbps` / `Direct Download`) paired with Video mode (`1080p (Full HD)` / `MP4 (recommended)`).

| Filename | Intended Use | Concept | Dimensions | Aspect Ratio | Format | File Size | Factual Description |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `audio-video-direct-16x9-1920x1080.png` | Video intros, website feature bands, widescreen social | Direct Source Audio & Flexible Video | 1920 × 1080 px | 16:9 | PNG | 820,198 bytes (801.0 KB) | Editorial left copy column with acoustic waveform motif and dual right-side Audio/Video control panels showing exact-link Direct Download and 1080p MP4 controls. |
| `audio-video-direct-1x1-1080x1080.png` | Square social feeds and product carousels | Direct Source Audio & Flexible Video | 1080 × 1080 px | 1:1 | PNG | 508,584 bytes (496.7 KB) | Stacked headline, subhead, feature pills (`Source Title & Artwork`, `MP3 Audio`, `1080p MP4`), dual Audio/Video panels, and bottom-balanced footer pill with subtle waveform bars. |
| `audio-video-direct-9x16-1080x1920.png` | Vertical video covers, stories, and mobile placements | Direct Source Audio & Flexible Video | 1080 × 1920 px | 9:16 | PNG | 870,838 bytes (850.4 KB) | Centered vertical layout with acoustic rings behind the display headline, separated Audio and Video UI frames, capability chips, waveform accent, and publisher footer. |

### Concept 3 — Social Posts, Direct Links & HLS Streams (`social-universal-workflow`)
- **Theme:** Emerald botanical dark (matches the app's built-in Emerald accent) with subtle dot grid texture.
- **Headline:** *"Social posts, links & HLS streams."*
- **Supporting Line:** *"Save public Instagram, Threads, and Facebook posts alongside HTTP transfers and local conversion."*
- **UI Shown:** Genuine `Social Media` queue (public Instagram/Threads demo entries) paired with the `Universal Downloader` input panel (`Download original` / `Download & convert`, `Inspect URL`, `Download`).

| Filename | Intended Use | Concept | Dimensions | Aspect Ratio | Format | File Size | Factual Description |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `social-universal-workflow-16x9-1920x1080.png` | Website feature showcase, widescreen social, video cards | Social Posts, Direct Links & HLS Streams | 1920 × 1080 px | 16:9 | PNG | 761,760 bytes (743.9 KB) | Emerald-accent split layout pairing concise headline/copy and pills (`Instagram · Threads · Facebook`, `HTTP & HLS`, `Local Files`) with stacked `Social Media` and `Universal Downloader` UI frames. |
| `social-universal-workflow-1x1-1080x1080.png` | Square social feeds and cross-channel campaigns | Social Posts, Direct Links & HLS Streams | 1080 × 1080 px | 1:1 | PNG | 520,403 bytes (508.2 KB) | Balanced square layout with top header bar, emerald headline highlight, three capability pills, stacked `Social Media` and `Universal Downloader` panels, and publisher badge. |
| `social-universal-workflow-9x16-1080x1920.png` | Vertical social stories, Reels/Shorts covers, mobile ads | Social Posts, Direct Links & HLS Streams | 1080 × 1920 px | 9:16 | PNG | 843,644 bytes (823.9 KB) | Vertical story layout with safe top/bottom margins, official monogram, bold headline, crisp stacked `Social Media` and `Universal Downloader` panels, pills, and publisher lockup. |

## Editable Source

- `source/render_promos.py` — reproducible HTML/CSS/Playwright rendering script generating all nine individually composed banners directly from `src/assets/imd-icon.svg` and genuine screenshots in `store-assets/microsoft-store/screenshots/`.

## Verification Notes

- All nine images verified decodable PNG with exact pixel dimensions and exact aspect ratios (`16:9`, `1:1`, `9:16`).
- Every file visually inspected at full resolution for typography legibility, contrast, logo accuracy, overlap clearance, safe margins, and authentic UI rendering.
- Strictly evergreen: no version numbers, release dates, build numbers, third-party partner logos, or unsubstantiated marketing claims appear in any filename, artwork, or manifest entry.
- For the Microsoft Store 2:3 poster and genuine unaltered screenshots, see [`../microsoft-store/`](../microsoft-store/README.md).
