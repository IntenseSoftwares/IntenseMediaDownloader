# Notification Sounds

Configure audio alerts under **Settings → Notifications & Sounds → Notification Sounds** (Windows) or **Settings → Notification Sounds** (Android).

## Controls

- **Enable notification sounds:** Master toggle for all alert chimes.
- **Individual sound events:** Enable or disable sound independently for each event type (synced directly with the Notifications channel selectors).
- **Built-in chimes:** `Soft Chime`, `Crystal Bell`, `Warm Tone`, and `Subtle Drop` (subtle PCM WAV chimes shared across Windows and Android).
- **Import custom sound:**
  - **Windows:** `.wav`, `.mp3`, `.ogg`, `.m4a`, `.flac` (max 5 MB). Files are validated for decodability and copied into `%APPDATA%\Intense Media Downloader\sounds\` so moving the original file never breaks playback.
  - **Android:** Pick any supported audio file via the Storage Access Framework.
- **Preview:** Plays through the exact same playback path used for real events and reports actionable errors if an audio device or file fails.
- **Volume:** `0–100%` (0% is silent).
- **Restore Defaults:** Resets notification channels, sound choice, volume, and custom sound cleanly.

## Windows Playback Architecture

Sound playback runs natively in Rust (`rodio`) on a dedicated non-blocking background thread (`imd-audio-notify`), with 350 ms burst coalescing and automatic output-device retry. Playback works even when the window is minimized or unfocused and never blocks the download scheduler or UI thread.

## Android Notification Channel Precedence

On Android 8+, the operating system locks each notification channel's sound once created. Changing a sound in app preferences never silently overrides Android's channel settings; use **System Channel Settings** to inspect or adjust OS-level sound preferences directly.
