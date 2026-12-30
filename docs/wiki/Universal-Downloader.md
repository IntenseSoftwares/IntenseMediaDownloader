# Universal Downloader

**Universal Downloader** handles general HTTP/HTTPS file downloads, HTML webpage resource extraction, combined download-and-convert operations, and batch local file conversions through two tabs (**Download** and **Convert**) above a shared queue.

## Download Tab

Paste one or more `http://` or `https://` URLs (extensions are not required) and click **Inspect URL**. Each link is classified automatically:

1. **Spotify / YouTube / YouTube Music:** Recognized and offered a one-click redirect to [Music & Video](Music-and-Video) so official Art Track matching and artwork verification remain intact.
2. **Direct file:** Follows redirects safely, inspects `Content-Disposition`, MIME type, and leading magic bytes to detect the true file format even when extensionless, and supports HTTP `Range` resume for any file type.
3. **HLS / `.m3u8`:** Delegates to the FFmpeg HLS downloader with variant resolution selection and honest DRM refusal.
4. **HTML webpage:** Parses the DOM locally (without running page scripts) to list downloadable `<a>`, `download`, `<video>`, `<audio>`, `<source>`, and `<img>` resources with relative URLs resolved and tracking pixels filtered. Filter by category (`video`, `audio`, `image`, `document`, `archive`, `other`), select items, and queue them.
5. **Generic media extractor:** Checks `yt-dlp` when a webpage appears to host supported media; unsupported sites fail cleanly instead of looping.

### Download Modes

- **Download original:** Saves the unmodified source file.
- **Download & convert:** Downloads first, converts locally through the central capability registry, and keeps the original until the converted output verifies successfully (with an option to keep or remove the original afterward).

## Convert Tab

Add local files, add a folder, or drag and drop files directly onto the view:

- Detects the **real file format** using signatures and container probes (flagging mismatches such as a PNG renamed `.jpg`).
- Only offers genuinely valid output formats and presets backed by currently installed tools (see [Conversion](Conversion)).
- Runs 100% locally with zero cloud uploads.

## SSRF & Redirect Protections

- Loopback, `localhost`, and private/LAN IP URLs are blocked by default in `universal_resolver.rs` to prevent Server-Side Request Forgery.
- Enable **Allow local/private network URLs** in **Settings → Updates & Dependencies** only when intentionally downloading from your own local servers.

## Related Pages

- [Conversion](Conversion)
- [M3U8 & Direct](M3U8-and-Direct)
- [Downloads and Failed](Downloads-and-Failed)
- [Privacy and Security](Privacy-and-Security)
