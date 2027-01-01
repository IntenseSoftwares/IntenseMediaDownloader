# Microsoft Store Key Visual & Asset Manifest

This directory contains evergreen, version-neutral promotional key visual artwork for **Intense Media Downloader** by **Intense Softwares**, kept separate from the genuine, unaltered desktop application screenshots stored in [`screenshots/`](screenshots/).

> **Important distinction:** Do not upload promotional poster artwork as a genuine application screenshot in Microsoft Partner Center. Genuine desktop captures live strictly in [`screenshots/`](screenshots/README.md).

## Promotional Poster Asset

| Filename | Intended Use | Concept | Dimensions | Aspect Ratio | Format | File Size | Factual Description |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `imd-store-poster-2x3-1440x2160.png` | Microsoft Store 2:3 vertical poster art | Signature Windows Desktop Key Visual | 1440 × 2160 px | 2:3 | PNG | 1,114,245 bytes (1.06 MB) | Vertical promotional key visual featuring the official Intense Media Downloader vector monogram, product title, Windows desktop app callout, layered genuine UI captures (Music & Video Direct Download, Local Batch Converter, and Unified History), concise capability chips (`Direct Audio`, `Video Downloads`, `Social & HLS`, `Local Converter`, `No Ads`), and the `Intense Softwares` publisher lockup. |

## Editable Source

- `source/render_poster.py` — reproducible HTML/CSS/Playwright rendering script that embeds the official vector mark (`src/assets/imd-icon.svg`) and genuine screenshot crops (excluding footer status bars) to regenerate the poster at exact pixel dimensions.

## Separate Genuine Screenshots

- [`screenshots/`](screenshots/) — unaltered native desktop captures of the running Windows application and their Partner Center caption manifest ([`screenshots/README.md`](screenshots/README.md)).

## Verification Notes

- Verified decodable PNG with exact `1440 × 2160` pixel dimensions and exact `2:3` aspect ratio.
- Visually inspected at full resolution for typography legibility, logo fidelity, safe margins, alignment, and crisp UI rendering.
- Free of version numbers, release dates, build numbers, watermarks, fake UI elements, third-party partner logos, and unsubstantiated marketing claims.
- Cross-channel evergreen promotional banners (16:9, 1:1, and 9:16) are stored separately in [`../promo/`](../promo/README.md).
