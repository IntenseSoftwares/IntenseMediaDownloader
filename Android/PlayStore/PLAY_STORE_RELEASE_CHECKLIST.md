# Google Play release checklist

## Project identity

- Package ID: `com.intensesoftwares.intensemediadownloader`
- Kotlin and resource namespace: `com.intensesoftwares.intensemediadownloader.playstore`
- Display label: `Intense Media Downloader`
- Version: `5.1.0` (`versionCode 50100`)
- SDK levels: minimum 26, compile 36, target 36
- This is the manual Play Store project. Do not build or publish the Uncensored edition in its place.

Google Play's current target API page says new apps and updates must target API 36 or higher from August 31, 2026. This project targets API 36. See [Target API level requirements](https://support.google.com/googleplay/android-developer/answer/11926878).

## Release outputs and checks

- AAB: `app/build/outputs/bundle/release/app-release.aab`
- APK: `app/build/outputs/apk/release/app-release-unsigned.apk` when no keystore is configured. A signed APK may have a different filename in the same directory.
- Checksums: `app/build/outputs/release-artifacts.sha256`
- Run `.\build-release.ps1` for an unsigned build when no key is configured.
- Run `.\build-release.ps1 -RequireSigning` to stop unless valid local signing configuration is available.
- The release bundle is optimized with R8 and resource shrinking. The release APK passed the 16 KB zip alignment check, and all bundled native library ELF load segments inspected in the AAB use 16 KB alignment.
- The AAB was validated with Google's bundletool 1.18.3. Update verification targets package ID above, version 5.1.0, code 50100.
- Current release outputs are unsigned until you provide your own upload key. Do not upload the current unsigned artifacts to Play Console.

## Signing setup

No keystore was created. There is no local `keystore.properties` and no signing environment variable is configured.

### Create and sign with Android Studio

1. Open this directory directly as the Android Studio project.
2. Select **Build > Generate Signed App Bundle / APK**.
3. Choose **Android App Bundle**, then select the `app` module and **release** variant.
4. Choose **Create new...** for the upload key. Save the keystore in a secure location outside this repository. Use an alias you can retain; `upload` matches the supplied example.
5. Set your own passwords, complete the wizard, and keep a secure offline backup of the upload keystore and its credentials.
6. Select the release destination and finish the wizard. Verify the generated AAB before uploading.
7. Enroll/use Play App Signing in Play Console and retain the upload key for future updates.

Do not send the keystore or passwords to anyone, put them in source files, or commit them.

### Sign Gradle release tasks locally

Copy `keystore.properties.example` to `keystore.properties` in this project root, then set:

```properties
storeFile=C:/path/to/imd-playstore-upload.jks
storePassword=YOUR_KEYSTORE_PASSWORD
keyAlias=upload
keyPassword=YOUR_KEY_PASSWORD
```

Use the values you chose in Android Studio. The root `.gitignore` excludes `keystore.properties`, `.jks`, `.keystore`, APKs, AABs, and Android build output. The Gradle build also accepts the four documented `IMD_PLAYSTORE_*` environment variables.

## Manifest permissions

- `INTERNET`: makes user-requested HTTPS download requests and supports optional Device Connect over the local network.
- `POST_NOTIFICATIONS`: optional runtime permission for download completion and failure notifications. The user can deny it.
- `FOREGROUND_SERVICE` and `FOREGROUND_SERVICE_DATA_SYNC`: user-started, long-running downloads with visible progress.
- AndroidX also contributes a generated signature-level `DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`; it is not a runtime permission.
- `ACCESS_NETWORK_STATE` was removed because the current app does not use it.
- No storage, all-files, location, contacts, media-library, or account permission is declared.
- `FileProvider` (`${applicationId}.fileprovider`, `exported="false"`) allows zero-permission Open and Share actions for files saved inside app-specific storage (internal folder name `Download/IntenseLinkDownloader/`, retained for storage compatibility with existing installs).

For target API 34+, declare the correct foreground-service type and permission. The manifest declares `dataSync`. `DirectDownloadService` starts from a user action and implements `onTimeout` to cancel work and stop itself. Android 15+ limits background `dataSync` to six hours per rolling 24-hour window. Play Console needs the FGS declaration for user-started downloads, including the use-case explanation, interruption impact, and a demonstration video. Check whether this use case qualifies under [foreground-service policy and declaration requirements](https://support.google.com/googleplay/android-developer/answer/13392821) and [Device and Network Abuse](https://support.google.com/googleplay/android-developer/answer/16559646).

## Data safety and privacy policy

Review the Data safety form against the final release and actual implementation:

- No app account, ads, analytics, or developer-operated download backend is present.
- Direct download requests go to the user-entered HTTPS origin.
- Optional Device Connect sends a user-selected link to a paired Windows IMD device over local Wi-Fi using the paired protocol. No cloud account or cloud relay is used.
- Pairing identifiers, keys, and the shared secret are stored on the device. Confirm the final policy and secure-storage behavior before describing them in Play Console.
- Do not select declarations until the Play Console form has been reviewed against all SDK behavior and the policy definition of collection and sharing.

**Privacy policy & Terms URLs are configured and linked inside Settings:**
- Privacy Policy: `https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy-policy/`
- Terms and Conditions: `https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms-and-conditions/`

Enter the exact Privacy Policy URL above in Play Console's App content → Privacy policy section. Both pages are publicly accessible over HTTPS without signing in. See [User Data](https://support.google.com/googleplay/android-developer/answer/10144311) and [Prepare your app for review](https://support.google.com/googleplay/android-developer/answer/9859455).

## Functionality and content disclosures

- The Play Store edition supports publicly accessible HTTPS direct resources and finite non-DRM HLS playlists with HTTPS media segments.
- HLS support rejects encrypted playlists, live playlists, byte ranges, discontinuities, low-latency segments, and separate audio renditions. Do not describe it as universal HLS support.
- Android does not include platform extractors, DRM circumvention, CAPTCHA handling, or anti-bot bypasses. Platform links are routed to the optional paired Windows app.
- Store copy should say downloads require permission from the content owner and that third-party sites may have their own terms.
- The main download screen works without Device Connect. For review, explain that pairing requires an Intense Media Downloader Windows instance on the same local Wi-Fi; do not invent reviewer credentials.
- Confirm the app label, icon, screenshots, short and full descriptions, category, support contact, content rating, target audience, ads declaration, and store graphics in Play Console.

## Testing before production

- Project verification performed here: Gradle sync, 14 debug and 14 release unit tests, debug build, minified release AAB/APK, app launch and direct HTTPS download on the existing Android 35 emulator, notification posting, and Device Connect UI display.
- HLS parser behavior has unit coverage. A live HLS media download was not run against an external content source.
- Run Play internal testing and the Play pre-launch report with the signed AAB. Test notification denial/allow, background download behavior, and the Device Connect pairing flow with your Windows installation.
- Google Play's current technical guidance says Android 15+ target apps must support 16 KB pages for updates starting February 1, 2027. Static AAB and APK alignment checks passed, including bundled native libraries; still run on a 16 KB page-size emulator/device before release. See [Android 16 KB page-size guidance](https://developer.android.com/guide/practices/page-sizes).
- If the developer account is a personal account created after November 13, 2023, Play currently requires a closed test with at least 12 opted-in testers for 14 continuous days before production access. Confirm account-specific status in Play Console. See [App testing requirements](https://support.google.com/googleplay/android-developer/answer/14151465).

## Remaining manual work

- Create and securely store your own upload keystore.
- Sign the release AAB and APK using Android Studio or local `keystore.properties`.
- Provide and add the public privacy policy URL to both the app and Play listing.
- Complete Play Console Data safety, foreground-service, content rating, audience, ads, app-access, and store-listing declarations.
- Run the signed bundle through Play internal testing and complete any account-specific closed-testing gate.
- Confirm `versionCode 50100` is greater than the latest code already present in Play Console before submitting an update.
- Upload only after reviewing the signed AAB; no submission or publication has been performed.
