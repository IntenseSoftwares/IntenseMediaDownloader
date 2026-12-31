//! Strict input, URL, path, PIN, and local-network boundary validation for Device Connect.

use crate::device_connect::protocol::{
    TransferQueueItem, MAX_DEVICE_NAME_LEN, MAX_QUEUE_ITEMS, MAX_URL_LEN,
};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Component;
use url::Url;

const ALLOWED_OUTPUT_FORMATS: &[&str] = &[
    "original", "mp3", "m4a", "aac", "opus", "flac", "wav", "mp4", "mkv", "webm", "jpg", "jpeg",
    "png", "webp", "avif", "bmp", "tiff", "pdf", "zip",
];

const ALLOWED_MODES: &[&str] = &["audio", "video", "auto"];

/// Returns `true` strictly for loopback, RFC1918 private IPv4, link-local IPv4,
/// IPv6 loopback, unique local (fc00::/7), or IPv6 link-local (fe80::/10) addresses.
/// Never allows public internet peers.
pub fn is_local_network_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_local_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_local_ipv4(mapped);
            }
            is_local_ipv6(v6)
        }
    }
}

fn is_local_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_private() || ip.is_link_local()
}

fn is_local_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() {
        return true;
    }
    let seg0 = ip.segments()[0];
    // Unique local address (fc00::/7) or link-local unicast (fe80::/10)
    (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
}

pub fn validate_device_name(raw: &str) -> Result<String, String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_DEVICE_NAME_LEN)
        .collect();
    if cleaned.is_empty() {
        return Err("Device name cannot be empty.".to_string());
    }
    Ok(cleaned)
}

pub fn validate_device_id(id: &str) -> Result<String, String> {
    let trimmed = id.trim().to_uppercase();
    if trimmed.len() < 8 || trimmed.len() > 40 {
        return Err("Invalid device ID format.".to_string());
    }
    if !trimmed.starts_with("IMD-") {
        return Err("Device ID must start with 'IMD-'.".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err("Device ID contains invalid characters.".to_string());
    }
    Ok(trimmed)
}

pub fn validate_pin(pin: &str) -> Result<String, String> {
    let trimmed = pin.trim();
    if trimmed.len() < 6 || trimmed.len() > 12 {
        return Err("Device PIN must be 6 to 12 digits.".to_string());
    }
    if !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Err("Device PIN must contain digits only.".to_string());
    }
    // Block trivial repeated PINs like 000000 or 111111
    let first = trimmed.chars().next().unwrap();
    if trimmed.chars().all(|c| c == first) {
        return Err("Please choose a stronger PIN (avoid all identical digits).".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn validate_transfer_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Transfer URL is empty.".to_string());
    }
    if trimmed.len() > MAX_URL_LEN {
        return Err("Transfer URL exceeds maximum allowed length (2048).".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Transfer URL contains invalid control characters.".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "Malformed transfer URL.".to_string())?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return Err("Only http:// and https:// URLs are permitted.".to_string()),
    }
    if parsed.host_str().is_none_or(|h| h.trim().is_empty()) {
        return Err("Transfer URL must include a valid host.".to_string());
    }
    Ok(parsed.to_string())
}

/// Rejects absolute paths, drive letters, UNC prefixes, and `..` traversal.
pub fn sanitize_destination_hint(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(s) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if s.len() > 120 || s.chars().any(|c| c.is_control()) {
        return Err("Destination hint is invalid.".to_string());
    }
    if s.starts_with('/') || s.starts_with('\\') || s.contains(':') {
        return Err("Destination hint must be a relative folder name.".to_string());
    }
    let normalized = s.replace('\\', "/");
    let mut clean_parts = Vec::new();
    for seg in normalized.split('/') {
        let part = seg.trim();
        if part.is_empty() {
            continue;
        }
        if part == "." || part == ".." {
            return Err("Destination hint must not contain path traversal.".to_string());
        }
        let p = std::path::Path::new(part);
        if p.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err("Destination hint contains invalid path segments.".to_string());
        }
        let safe: String = part
            .chars()
            .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
            .take(48)
            .collect();
        if !safe.is_empty() {
            clean_parts.push(safe);
        }
    }
    if clean_parts.is_empty() {
        Ok(None)
    } else {
        Ok(Some(clean_parts.join("/")))
    }
}

fn sanitize_optional_text(raw: Option<&str>, max_len: usize) -> Option<String> {
    let s: String = raw?
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(max_len)
        .collect();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

pub fn validate_transfer_items(items: &[TransferQueueItem]) -> Result<Vec<TransferQueueItem>, String> {
    if items.is_empty() {
        return Err("Transfer queue cannot be empty.".to_string());
    }
    if items.len() > MAX_QUEUE_ITEMS {
        return Err(format!(
            "Transfer queue exceeds maximum of {MAX_QUEUE_ITEMS} items."
        ));
    }
    let mut out = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let url = validate_transfer_url(&item.url)?;
        let item_id = sanitize_optional_text(Some(&item.item_id), 64)
            .unwrap_or_else(|| format!("item_{idx}"));
        let mode_low = item.mode.trim().to_lowercase();
        let mode = if ALLOWED_MODES.contains(&mode_low.as_str()) {
            mode_low
        } else {
            "auto".to_string()
        };
        let output_format = item
            .output_format
            .as_deref()
            .map(|f| f.trim().to_lowercase())
            .filter(|f| ALLOWED_OUTPUT_FORMATS.contains(&f.as_str()));
        let destination_hint = sanitize_destination_hint(item.destination_hint.as_deref())?;
        out.push(TransferQueueItem {
            item_id,
            url,
            title: sanitize_optional_text(item.title.as_deref(), 200),
            mode,
            output_format,
            quality_hint: sanitize_optional_text(item.quality_hint.as_deref(), 32),
            destination_hint,
            collection_name: sanitize_optional_text(item.collection_name.as_deref(), 120),
            // Preserved as untrusted metadata for display only; never used to route execution.
            client_category_hint: sanitize_optional_text(item.client_category_hint.as_deref(), 40),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_local_network_ip_boundaries() {
        assert!(is_local_network_ip("127.0.0.1".parse().unwrap()));
        assert!(is_local_network_ip("192.168.1.42".parse().unwrap()));
        assert!(is_local_network_ip("10.0.0.5".parse().unwrap()));
        assert!(is_local_network_ip("172.16.4.9".parse().unwrap()));
        assert!(is_local_network_ip("169.254.10.2".parse().unwrap()));
        assert!(is_local_network_ip("::1".parse().unwrap()));
        assert!(is_local_network_ip("fe80::1".parse().unwrap()));
        assert!(is_local_network_ip("fd12:3456::1".parse().unwrap()));
        assert!(!is_local_network_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_local_network_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_local_network_ip("2606:2800:220:1::1".parse().unwrap()));
    }

    #[test]
    fn validates_pin_and_rejects_weak_or_alpha() {
        assert!(validate_pin("482916").is_ok());
        assert!(validate_pin("12345").is_err());
        assert!(validate_pin("000000").is_err());
        assert!(validate_pin("48291a").is_err());
        assert!(validate_pin("1234567890123").is_err());
    }

    #[test]
    fn blocks_unsafe_urls_and_path_traversal() {
        assert!(validate_transfer_url("https://example.com/file.mp4").is_ok());
        assert!(validate_transfer_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_transfer_url("javascript:alert(1)").is_err());
        assert!(validate_transfer_url("data:text/html,hi").is_err());
        assert!(sanitize_destination_hint(Some("../secret")).is_err());
        assert!(sanitize_destination_hint(Some("C:\\Windows")).is_err());
        assert!(sanitize_destination_hint(Some("/etc/passwd")).is_err());
        assert_eq!(
            sanitize_destination_hint(Some("Music/Playlists")).unwrap(),
            Some("Music/Playlists".to_string())
        );
    }
}
