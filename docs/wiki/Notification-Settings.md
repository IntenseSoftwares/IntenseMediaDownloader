# Notification Settings

Intense Media Downloader provides configurable, persistently deduplicated notifications across every download, conversion, update, and Device Connect event.

## Event Defaults

| Event | Default |
|---|---|
| Individual download completed | Off (configurable; avoids ringing on every track in a playlist) |
| Individual download failed | Notification + Sound (configurable) |
| Entire queue completed | Enabled (Notification + Sound, debounced once per queue drain cycle) |
| Download requires user attention | Enabled (Notification + Sound for candidate review & login holds) |
| Playlist or release completed | Notification (configurable) |
| Bulk batch completed | Notification + Sound (configurable) |
| Social media batch completed | Notification + Sound (configurable) |
| Universal / Direct / M3U8 completed | Notification (configurable) |
| Conversion completed | Notification (configurable) |
| Application update available | Enabled (Notification) |
| External tools update available | Notification (configurable) |
| Device Connect queue received | Enabled (Notification + Sound) |

## Platform Notes

- **Windows:** Focused windows display an in-app toast; unfocused or minimized windows send a Windows Toast notification. Click **Test Notification** in **Settings → Notifications & Sounds** to verify permissions and audio.
- **Android:** Uses proper Android 8+ Notification Channels, requests `POST_NOTIFICATIONS` on Android 13+ with a one-time startup explanation dialog, refreshes permission state live on return from Settings (showing **Open App Settings** when permanently denied), and provides a direct **Open** action on completed download notifications pointing to that exact job's downloaded URI. If you mute or customize a channel inside Android System Settings, Android always prioritizes your system setting over app preferences.
