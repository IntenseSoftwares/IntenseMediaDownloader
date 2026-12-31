# Queue Transfers

Once two devices are paired via [[Device Pairing]], you can send download queues from any supported downloader view:

- **Music & Video**
- **Social Media**
- **Universal Downloader**
- **M3U8 & Direct**
- **Bulk Import**

## How to Send a Queue

1. Paste or select links (or resolve a preview / bulk import).
2. Click **Send to Device**.
3. Pick an **Online** paired device. If a device appears **Offline**, open IMD on that device with **Device Connect** enabled on the same Wi-Fi network.
4. Click **Send**.

Only URLs and lightweight download preferences (audio/video mode, format, quality hint, relative folder hint) are transmitted — downloaded media files are **not** re-sent.

## Receiver Confirmation & Routing

On the receiving device, a confirmation dialog appears:

- **Review Queue:** Inspect every incoming URL and requested mode/format.
- **Accept:** Re-validates every URL, **ignores any untrusted client category hint**, re-classifies every URL using the receiver's own provider router, and enqueues jobs into the existing centralized scheduler.
- **Reject:** Discards the request without queuing anything.

| Incoming URL | Windows Routing |
|---|---|
| Spotify album / playlist / track | Spotify conversion pipeline |
| YouTube Music song | Music downloader |
| YouTube video | Video downloader |
| Instagram Reel / Facebook video | Social Media |
| `.m3u8` URL | M3U8 downloader |
| Direct file URL | Universal Downloader |

## Per-Device Auto-Accept Downloads (Default: OFF)

Under **Paired Devices**, every trusted device has an independent checkbox:

- **Automatically accept incoming download requests from this device**

When enabled for a specific device, valid incoming queues from that device skip the approval dialog, re-validate every item, re-classify every URL locally, reject unsupported URLs, add valid jobs to the centralized scheduler, and send a status update back to the sender. Changing the local PIN resets this setting for invalidated devices.

## Reliability & Idempotency

Every transfer uses a unique `transfer_id`. Retrying after a temporary disconnect will **not** duplicate queued items on the receiver. Statuses tracked in **Transfer History**: `Sending`, `Received`, `Awaiting approval`, `Accepted`, `Rejected`, `Failed`, `Device disconnected`.
