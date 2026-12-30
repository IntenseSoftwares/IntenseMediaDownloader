# Conversion

Local file and folder batch conversion lives in its own dedicated **Converter** tab in the left sidebar (also accessible from the **Converter** button inside [Universal Downloader](Universal-Downloader)). All format conversions run **100% locally** with zero cloud uploads. The central capability registry (`src-tauri/src/converter/registry.rs`) declares every valid `(input, output)` pair, its required engine, support level (`full` vs. `best_effort`), lossless/lossy indicators, and hides pairs whose optional engine is not installed.

## Supported Categories

| Category | Built-in / Core Tools | Optional Engines |
| :--- | :--- | :--- |
| **Images** | `JPG`, `PNG`, `WebP` (lossless built-in), `GIF`, `BMP`, `TIFF`, `ICO` (`image`, `ico` crates) | **libvips** (`AVIF`, `HEIC/HEIF`, `JPEG XL`, custom lossy WebP) |
| **SVG** | `SVG → PNG / WebP / JPG / BMP / TIFF / ICO` (`resvg`), `SVG → PDF` vector (`svg2pdf`) | — |
| **Audio** | **FFmpeg / FFprobe** (`MP3`, `M4A`, `AAC`, `FLAC`, `WAV`, `OPUS`, `OGG`, `WMA`, `AIFF`, `ALAC`) | — |
| **Video** | **FFmpeg / FFprobe** (`MP4`, `MKV`, `MOV`, `WebM`, `AVI`, `M4V`, `MPG`, `TS`, `FLV`, `3GP`, `WMV`, `OGV`, Video → Audio, Video → GIF) | — |
| **Documents** | Built-in **Markdown → sanitized HTML** (`pulldown-cmark`) | **LibreOffice** (`DOCX/DOC/ODT/RTF/HTML/TXT → PDF/DOCX/ODT/RTF/TXT`) & **Pandoc** (`EPUB/MD/LaTeX/HTML/DOCX/ODT/RTF/TXT`) |
| **Archives** | Built-in safe repacking (`ZIP`, `TAR`, `TAR.GZ`, `GZ`, `TAR.BZ2`, `BZ2`, `TAR.XZ`, `XZ`) | **7-Zip** (`7Z` creation, `7Z`/`RAR` extraction, optional password protection) |

## Quality Options

Only controls relevant to the selected pair appear:

- **Images:** quality (`1–100`), width/height with aspect ratio lock, upscale guard, background fill color, transparency preservation, lossless toggle, animation warning.
- **Video:** codec (`copy`, `h264`, `h265`, `vp9`, `av1`), audio codec (`copy`, `aac`, `opus`, `mp3`, `flac`, `none`), CRF (`0–51`), bitrate, resolution (`original`, `2160`, `1440`, `1080`, `720`, `480`), FPS, remux-if-compatible, subtitles, chapters, track selection.
- **Audio:** bitrate, sample rate, channel count, metadata preservation.
- **Documents:** PDF page size (`A4` / `Letter`), standalone HTML toggle, HTML sanitization (enabled by default).
- **Archives:** compression level (`0–9`), directory structure preservation, optional `7Z` password.

## Honesty & Safety Notes

- Impossible pairs (e.g., `EXE → PNG`, `ZIP → MP3`) are never offered.
- Converting animated GIFs to static image formats keeps only the first frame (explicitly warned).
- SVG embedded `<script>` blocks and external resource links are blocked; Markdown raw HTML is escaped by default.
- Archive repacking prevents path traversal and zip bombs, never executes extracted files, and never bypasses passwords.
- Complex office/document conversions via LibreOffice or Pandoc are marked **best-effort** where layout or pagination may differ.
- On Windows, LibreOffice detection reads `bootstrap.ini` / `version.ini` without launching `soffice.exe`; conversions run headless via sibling `soffice.com` with `CREATE_NO_WINDOW` and isolated temp profiles.

## Related Pages

- [Universal Downloader](Universal-Downloader)
- [Social Media](Social-Media)
- [Dependencies](Dependencies)
- [Licensing and Attribution](Licensing-and-Attribution)
