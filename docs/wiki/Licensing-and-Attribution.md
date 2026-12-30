# Licensing and Attribution

## Project License

Original source code, documentation, and branding of **Intense Media Downloader** authored by **Parijat Das, Intense Softwares** are licensed under the custom **MIT Attribution License (Intense Softwares)** (`LicenseRef-IntenseSoftwares-MIT-Attribution`).

See the authoritative repository files:

- [`LICENSE`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/blob/main/LICENSE)
- [`NOTICE.md`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/blob/main/NOTICE.md)
- [`THIRD_PARTY_NOTICES.md`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/blob/main/THIRD_PARTY_NOTICES.md)

Anyone incorporating, adapting, redistributing, or reusing original code must preserve copyright notices + `NOTICE.md` and credit **Parijat Das, Intense Softwares** with a link to https://github.com/IntenseSoftwares/IntenseMediaDownloader without implying endorsement. Because of Condition 2, this is **not** represented as the unmodified standard SPDX MIT License.

## Third-Party External Tools & Optional Engines

These tools are **not** statically linked or bundled inside the source tree:

- **yt-dlp** (The Unlicense) — https://github.com/yt-dlp/yt-dlp
- **Deno** (MIT) — https://github.com/denoland/deno
- **FFmpeg / FFprobe** (LGPL 2.1+ / GPL 2+ depending on build) — https://ffmpeg.org
- **gallery-dl** (GPL-2.0-only, optional external CLI on `PATH`) — https://github.com/mikf/gallery-dl
- **libvips** (LGPL-2.1+, optional) — https://www.libvips.org/
- **Pandoc** (GPL-2.0+, optional) — https://pandoc.org/
- **LibreOffice** (MPL-2.0, optional) — https://www.libreoffice.org/
- **7-Zip** (LGPL-2.1+ with unRAR restriction, optional) — https://www.7-zip.org/

## Clean-Room Technical References (No Code Copied)

As documented in `THIRD_PARTY_NOTICES.md`, the following projects were studied strictly as architectural / API-behavior references with **zero source code copied**:

| Project | License | Role |
| :--- | :--- | :--- |
| **Arroxy** | AGPL-3.0-or-later | Ordered social fallback concepts, `yt-dlp --ignore-no-formats-error`, Facebook `data.node_v2` isolation. |
| **OmniGet** | GPL-3.0 | Preview vs. original separation, `Sec-Fetch-*` headers, Instagram embed `contextJSON`, Threads `<script data-sjs>`. |
| **instagrapi** | MIT | Shortcode-to-media-ID model and error taxonomy. |
| **Youwee** | MIT | External `gallery-dl` CLI detection/JSON invocation patterns. |
| **Instaloader** | MIT | Sidecar carousel data model concepts. |
| **Aeri** | GPL-3.0-only | Dynamic `WEB_REMIX` client context/visitorData concepts, verified Songs filter params, continuation parsing, missing-MVT Songs-filter distinction, `SOCS=CAISAiAD` consent cookie, and `same_song` / `qualifiers_agree` invariants (no code copied; no private proxy accessed). |

## Related Pages

- [Privacy and Security](Privacy-and-Security)
- [Dependencies](Dependencies)
- [Development and Building](Development-and-Building)
