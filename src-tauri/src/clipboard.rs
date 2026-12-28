//! Native OS clipboard integration for Intense Media Downloader.
//! Avoids WebView `navigator.clipboard.readText()` browser-origin permission prompts.
//! Never stores clipboard history, never logs clipboard contents, and enforces
//! backend-side opt-in consent before any monitoring read occurs.

use once_cell::sync::Lazy;
use regex::Regex;

/// Cap clipboard reads to 64 KB so huge images/blobs are never copied into memory.
const MAX_CLIPBOARD_BYTES: usize = 64 * 1024;

static SUPPORTED_HTTP_URL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)^https?://(open\.spotify\.com|spotify\.link|(www\.|m\.|music\.)?youtube\.com|youtu\.be)/\S+$",
    )
    .unwrap()
});
static SPOTIFY_URI_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^spotify:(track|album|playlist|artist):[A-Za-z0-9]{22}$").unwrap()
});
static DIRECT_MEDIA_URL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)^https?://\S+\.(m3u8|m3u|mp4|mkv|webm|mp3|m4a|aac|opus|flac|wav|zip|7z|rar|pdf)(\?[^\s]*)?$",
    )
    .unwrap()
});

/// Return the trimmed input only if it is a single supported Spotify, YouTube, or direct/HLS URL.
pub fn extract_supported_url(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty()
        || trimmed.len() > 500
        || trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.contains(' ')
    {
        return None;
    }
    if SUPPORTED_HTTP_URL_RE.is_match(trimmed)
        || SPOTIFY_URI_RE.is_match(trimmed)
        || DIRECT_MEDIA_URL_RE.is_match(trimmed)
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Read plain text directly from the native OS clipboard (explicit user Paste action only).
#[cfg(target_os = "windows")]
pub fn read_text_native() -> Result<Option<String>, String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    const CF_UNICODETEXT: u32 = 13;

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return Ok(None);
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Clipboard is currently busy in another application.".to_string());
        }
        let _guard = ClipboardGuard;

        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            return Ok(None);
        }
        let byte_size = GlobalSize(handle);
        if byte_size == 0 || byte_size > MAX_CLIPBOARD_BYTES * 2 {
            // Avoid copying excessively large blobs into memory.
            return Ok(None);
        }
        let ptr = GlobalLock(handle) as *const u16;
        if ptr.is_null() {
            return Ok(None);
        }
        let max_u16 = byte_size / 2;
        let mut len = 0usize;
        while len < max_u16 && *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let text = String::from_utf16_lossy(slice);
        GlobalUnlock(handle);

        let trimmed = text.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(text))
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn read_text_native() -> Result<Option<String>, String> {
    Err("Native clipboard access is currently implemented for Windows.".to_string())
}

/// Write plain text to the native OS clipboard (explicit user Copy action only).
#[cfg(target_os = "windows")]
pub fn write_text_native(text: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };

    const CF_UNICODETEXT: u32 = 13;

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Clipboard is currently busy in another application.".to_string());
        }
        let _guard = ClipboardGuard;
        if EmptyClipboard() == 0 {
            return Err("Failed to clear clipboard.".to_string());
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            return Err("Failed to allocate clipboard buffer.".to_string());
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            return Err("Failed to lock clipboard buffer.".to_string());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);

        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            return Err("Failed to write clipboard text.".to_string());
        }
        // Ownership of `hmem` transfers to the OS on success.
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
pub fn write_text_native(_text: &str) -> Result<(), String> {
    Err("Native clipboard access is currently implemented for Windows.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_supported_clipboard_urls_strictly() {
        assert_eq!(
            extract_supported_url("  https://www.youtube.com/@Timecop1983/releases  ").as_deref(),
            Some("https://www.youtube.com/@Timecop1983/releases")
        );
        assert_eq!(
            extract_supported_url("https://music.youtube.com/watch?v=QctPOiCkjt0").as_deref(),
            Some("https://music.youtube.com/watch?v=QctPOiCkjt0")
        );
        assert_eq!(
            extract_supported_url("https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy")
                .as_deref(),
            Some("https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy")
        );
        assert_eq!(
            extract_supported_url("spotify:track:4cOdK2wGLETKBW3PvgPWqT").as_deref(),
            Some("spotify:track:4cOdK2wGLETKBW3PvgPWqT")
        );
        assert_eq!(
            extract_supported_url("https://example.org/stream/master.m3u8?token=abc").as_deref(),
            Some("https://example.org/stream/master.m3u8?token=abc")
        );
        assert_eq!(
            extract_supported_url("https://example.org/archive.zip").as_deref(),
            Some("https://example.org/archive.zip")
        );

        // Unrelated text, multi-line text, passwords, oversized blobs MUST be rejected
        assert!(extract_supported_url("my-secret-password").is_none());
        assert!(extract_supported_url("line1\nline2").is_none());
        assert!(extract_supported_url("https://example.org/page").is_none());
        assert!(extract_supported_url(&"a".repeat(600)).is_none());
    }
}
