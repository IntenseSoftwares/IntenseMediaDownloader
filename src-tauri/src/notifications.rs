//! Built-in subtle notification chimes synthesized as PCM WAV data URIs (zero binary bloat)
//! plus safe custom sound file loading. Never blocks the download pipeline.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use std::f64::consts::PI;
use std::path::Path;

const SAMPLE_RATE: u32 = 44_100;

/// Synthesize a subtle, pleasant desktop notification chime and return it as a `data:audio/wav;base64,...` URI.
pub fn builtin_sound_data_uri(choice: &str) -> String {
    let notes: &[(f64, f64, f64)] = match choice {
        // (start_sec, duration_sec, freq_hz)
        "crystal_bell" => &[
            (0.0, 0.42, 880.0),
            (0.09, 0.50, 1318.51),
            (0.18, 0.55, 1760.0),
        ],
        "warm_tone" => &[(0.0, 0.35, 392.00), (0.12, 0.45, 523.25)],
        _ => &[
            // "soft_chime" default
            (0.0, 0.30, 523.25),
            (0.10, 0.38, 659.25),
            (0.20, 0.48, 783.99),
        ],
    };
    let wav = render_chime_wav(notes, 0.16);
    format!("data:audio/wav;base64,{}", BASE64.encode(wav))
}

/// Read a user-chosen local audio file (`.wav`, `.mp3`, `.ogg`, `.m4a`) into a data URI for safe playback.
pub fn load_custom_sound_data_uri(path_str: &str) -> Result<String, String> {
    let p = Path::new(path_str.trim());
    if !p.is_file() {
        return Err("Custom sound file does not exist.".to_string());
    }
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if meta.len() > 5 * 1024 * 1024 {
        return Err("Custom sound file must be smaller than 5 MB.".to_string());
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mime = match ext.as_str() {
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        _ => return Err("Supported custom sound formats: .wav, .mp3, .ogg, .m4a".to_string()),
    };
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    Ok(format!("data:{mime};base64,{}", BASE64.encode(bytes)))
}

fn render_chime_wav(notes: &[(f64, f64, f64)], gain: f64) -> Vec<u8> {
    let total_secs = notes.iter().map(|(s, d, _)| s + d).fold(0.5_f64, f64::max) + 0.05;
    let total_samples = (total_secs * SAMPLE_RATE as f64).ceil() as usize;
    let mut mix = vec![0.0_f64; total_samples];

    for &(start, dur, freq) in notes {
        let start_i = (start * SAMPLE_RATE as f64) as usize;
        let len_i = (dur * SAMPLE_RATE as f64) as usize;
        for i in 0..len_i {
            let idx = start_i + i;
            if idx >= total_samples {
                break;
            }
            let t = i as f64 / SAMPLE_RATE as f64;
            let attack = (t / 0.012).min(1.0);
            let decay = (-t * 5.2 / dur).exp();
            let env = attack * decay;
            let fundamental = (2.0 * PI * freq * t).sin();
            let overtone = 0.22 * (2.0 * PI * freq * 2.0 * t).sin();
            mix[idx] += (fundamental + overtone) * env * gain;
        }
    }

    let mut out = Vec::with_capacity(44 + total_samples * 2);
    let data_len = (total_samples * 2) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in mix {
        let clamped = (s.clamp(-0.98, 0.98) * i16::MAX as f64) as i16;
        out.extend_from_slice(&clamped.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_valid_wav_data_uris() {
        for name in ["soft_chime", "crystal_bell", "warm_tone"] {
            let uri = builtin_sound_data_uri(name);
            assert!(uri.starts_with("data:audio/wav;base64,"));
            let raw = BASE64.decode(uri.split(',').nth(1).unwrap()).unwrap();
            assert_eq!(&raw[0..4], b"RIFF");
            assert_eq!(&raw[8..12], b"WAVE");
            assert!(raw.len() > 10000);
        }
    }
}
