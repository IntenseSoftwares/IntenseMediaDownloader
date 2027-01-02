# Universal Downloader

**Universal Downloader** handles general HTTP/HTTPS file downloads, HTML webpage resource extraction, HLS streams, and optional download-and-convert operations. Standalone local file and folder batch conversions live in their own dedicated [**Converter**](Conversion) tab in the left sidebar (sharing the same bounded backend service and unified **Downloads** activity view).

## Download Workflow

Paste one or more `http://` or `https://` URLs (extensions are not required) and click **Inspect URL**. Each link is classified automatically:

1. **Spotify / YouTube / YouTube Music:** Recognized and offered a one-click redirect to [Music & Video](Music-and-Video) so official Art Track matching and artwork verification remain intact.
2. **Direct file:** Follows redirects safely, inspects `Content-Disposition`, MIME type, and leading magic bytes to detect the true file format even when extensionless, and supports HTTP `Range` resume for any file type.
3. **HLS / `.m3u8`:** Delegates to the FFmpeg HLS downloader with variant resolution selection and honest DRM refusal.
4. **HTML webpage & MP4/media galleries:** Parses the DOM locally (without running page scripts) to list downloadable `<a>`, `download`, `<video>`, `<audio>`, `<source>`, `og:video`/`og:audio`, JSON-LD (`VideoObject`, `AudioObject`, `ImageObject`, `MediaObject`), `<img>` resources, and `rel="next"` pagination with relative URLs resolved and tracking pixels filtered. Filter by category, extension, keyword, include/exclude patterns, album/folder, size range, width, and duration; sort by discovery order, name, size, type, duration, width, or date; click rows to toggle selection with **Select All / Deselect All / Select Visible / Invert Visible**, **Continue Pagination**, and **Cancel**. Filename conflicts default to non-destructive **rename**.
5. **Art / illustration galleries (Pixiv):** Supports single-work URLs (enumerating all pages of multi-page works with real file extensions, sanitized filenames, and optional metadata JSON sidecars) and paginated artist galleries using optional encrypted local browser or Netscape `cookies.txt` sessions (`Pixiv` scope). Session cookies are never sent to `i.pximg.net`, and raw username/password auth is never supported.
6. **Generic media extractor:** Checks `yt-dlp` when a webpage appears to host supported media; unsupported sites fail cleanly instead of looping.

### Download Modes

- **Download original:** Saves the unmodified source file.
- **Download & convert:** Downloads first, converts locally through the central capability registry, and keeps the original until the converted output verifies successfully (with an option to keep or remove the original afterward).

## Local Converter

Need to convert files or folders already on your computer? Open the dedicated **Converter** tab in the left sidebar (see [Conversion](Conversion)). Dragging local files onto either Universal Downloader or Converter routes them into **Converter** automatically.

## SSRF & Redirect Protections

- Loopback, `localhost`, and private/LAN IP URLs are blocked by default in `universal_resolver.rs` to prevent Server-Side Request Forgery.
- Enable **Allow local/private network URLs** in **Settings → Updates & Dependencies** only when intentionally downloading from your own local servers.

## Related Pages

- [Conversion](Conversion)
- [M3U8 & Direct](M3U8-and-Direct)
- [Downloads and Failed](Downloads-and-Failed)
- [Privacy and Security](Privacy-and-Security)
