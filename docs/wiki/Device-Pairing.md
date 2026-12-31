# Device Pairing

Step-by-step guide to pairing a Windows PC and an Android phone (or any two IMD devices) on your local Wi-Fi network.

## Step 1: Enable on Device A (e.g., Windows PC)

1. Open **Settings → Device Connect**.
2. Enter a friendly **Device Name** (e.g., `Parijat's Desktop`).
3. Set a **6–12 digit PIN** (e.g., `482916`; avoid repeated digits like `000000`).
4. Click **Enable Device Connect**.
5. Note your **Device ID** (e.g., `IMD-DESKTOP-A8F32C`).

## Step 2: Enable on Device B (e.g., Android phone)

1. Open the **Devices** tab (`Android/Uncensored`) or **Connect** tab (`Android/PlayStore`).
2. Enter your device name, set a PIN (Uncensored edition), and tap **Enable Device Connect**.

## Step 3: Pair Both Devices

1. On Device B, select Device A from **Discoverable Devices**, or enter Device A's **Device ID** and **PIN** manually (with optional local IP/Port if multicast mDNS is blocked by your router).
2. Tap **Connect**.
3. Both devices display a **6-digit verification code (SAS)**. Confirm the two codes match!
4. On Device A, click **Accept & Pair**.

Once paired, future transfers connect automatically using the saved Ed25519 public key and encrypted shared pairing secret — no PIN entry is needed again unless you change the PIN or revoke trust.

## Optional Auto-Accept Pairing (Default: OFF)

In **Settings → Device Connect** (Windows) or the **Devices** tab (Android), you can optionally enable **Automatically accept incoming pairing requests**.

- Shows a trust warning before enabling: devices with a valid Device Connect PIN can pair automatically without manual confirmation on this device.
- Preserves PIN-based cryptographic proof, Ed25519 identity signature verification, replay protection, rate limiting, protocol version checks, and local-network restrictions.
- Malformed requests and wrong PINs are always rejected.

## Managing Trust & Security

- **Rate limiting:** After 5 incorrect PIN attempts from an IP, pairing locks out exponentially (30s to 900s).
- **Changing the PIN:** Rotating the PIN immediately marks existing paired devices as **Re-pair required** and invalidates old credentials.
- **Revoking a device:** Click **Remove** on any paired device to delete its saved identity key and shared secret immediately.
