package com.intensesoftwares.intensemediadownloader.playstore.data

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.util.Log
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.DcValidation
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TrustedDevice
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationSoundChoice
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import org.json.JSONArray
import org.json.JSONObject
import java.util.Base64

class PlayStorePrefs(context: Context) {
    private val prefs: SharedPreferences =
        context.getSharedPreferences("imd_playstore_prefs", Context.MODE_PRIVATE)
    private val pairedLock = Any()

    // Device Connect cryptographic identity, Argon2id PIN hash, PIN secret, and paired shared secrets
    // live strictly in Android Keystore-backed EncryptedSharedPreferences.
    private val securePrefs: SharedPreferences = runCatching {
        val mk = MasterKey.Builder(context)
            .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
            .build()
        EncryptedSharedPreferences.create(
            context,
            "imd_playstore_dc_secure",
            mk,
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
            EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
        )
    }.getOrElse {
        context.getSharedPreferences("imd_playstore_dc_fallback", Context.MODE_PRIVATE)
    }

    var themeMode: String
        get() = prefs.getString("theme_mode", "liquid_glass") ?: "liquid_glass"
        set(value) = prefs.edit().putString("theme_mode", value).apply()

    fun ensureFirstInstallThemeDefault(hasExistingDbData: Boolean): String {
        if (prefs.contains("theme_mode")) {
            return prefs.getString("theme_mode", "system") ?: "system"
        }
        val initial = if (prefs.all.isEmpty() && !hasExistingDbData) "liquid_glass" else "system"
        prefs.edit().putString("theme_mode", initial).apply()
        return initial
    }

    var ytDlpCheckedAppVersion: String?
        get() = prefs.getString("ytdlp_checked_app_ver", null)
        set(value) = prefs.edit().putString("ytdlp_checked_app_ver", value).apply()

    var ytDlpLastCheckAtMs: Long
        get() = prefs.getLong("ytdlp_last_check_at_ms", 0L)
        set(value) = prefs.edit().putLong("ytdlp_last_check_at_ms", value).apply()

    var ytDlpInstalledVersion: String?
        get() = prefs.getString("ytdlp_installed_ver", null)
        set(value) = prefs.edit().putString("ytdlp_installed_ver", value).apply()

    var ytDlpLatestVersion: String?
        get() = prefs.getString("ytdlp_latest_ver", null)
        set(value) = prefs.edit().putString("ytdlp_latest_ver", value).apply()

    var ytDlpDismissedVersion: String?
        get() = prefs.getString("ytdlp_dismissed_ver", null)
        set(value) = prefs.edit().putString("ytdlp_dismissed_ver", value).apply()

    var defaultAudioFormat: String
        get() = prefs.getString("audio_format", "mp3") ?: "mp3"
        set(value) = prefs.edit().putString("audio_format", value).apply()

    var defaultVideoFormat: String
        get() = prefs.getString("video_format", "mp4") ?: "mp4"
        set(value) = prefs.edit().putString("video_format", value).apply()

    var defaultVideoQuality: String
        get() = prefs.getString("video_quality", "1080") ?: "1080"
        set(value) = prefs.edit().putString("video_quality", value).apply()

    var saveLocationMode: SaveLocationMode
        get() = SaveLocationMode.fromKey(prefs.getString("save_location_mode", SaveLocationMode.PUBLIC_DOWNLOADS.key))
        set(value) = prefs.edit().putString("save_location_mode", value.key).apply()

    var maxConcurrentDownloads: Int
        get() = prefs.getInt("max_concurrent", 2).coerceIn(1, 4)
        set(value) = prefs.edit().putInt("max_concurrent", value.coerceIn(1, 4)).apply()

    // v7.1.0: Best-quality default for lossy image outputs (100); existing saved values preserved.
    var defaultImageQuality: Int
        get() = prefs.getInt("image_quality", 100).coerceIn(1, 100)
        set(value) = prefs.edit().putInt("image_quality", value.coerceIn(1, 100)).apply()

    // v7.1.0: Per-device resource profile (never synced across devices).
    var resourceProfile: String
        get() = prefs.getString("resource_profile", "balanced") ?: "balanced"
        set(value) = prefs.edit().putString("resource_profile", normalizeResourceProfile(value)).apply()

    var resourceProfilePromptedV710: Boolean
        get() = prefs.getBoolean("resource_profile_prompted_v710", false)
        set(value) = prefs.edit().putBoolean("resource_profile_prompted_v710", value).apply()

    fun applyResourceProfile(profileKey: String) {
        val norm = normalizeResourceProfile(profileKey)
        resourceProfile = norm
        if (norm != "custom") {
            maxConcurrentDownloads = when (norm) {
                "battery_saver" -> 1
                "balanced" -> 2
                "performance" -> 3
                "max_throughput" -> 4
                else -> maxConcurrentDownloads
            }
        }
    }

    var skipDuplicateUrls: Boolean
        get() = prefs.getBoolean("skip_duplicate_urls", true)
        set(value) = prefs.edit().putBoolean("skip_duplicate_urls", value).apply()

    var deviceConnectEnabled: Boolean
        get() = prefs.getBoolean("dc_enabled", false)
        set(value) = prefs.edit().putBoolean("dc_enabled", value).apply()

    var deviceName: String
        get() = prefs.getString("dc_name", defaultName()) ?: defaultName()
        set(value) = prefs.edit().putString("dc_name", value.trim().take(48)).apply()

    var deviceConnectPort: Int
        get() = prefs.getInt("dc_port", 47831)
        set(value) = prefs.edit().putInt("dc_port", value).apply()

    var autoAcceptPairing: Boolean
        get() = prefs.getBoolean("dc_auto_accept_pairing", false)
        set(value) { prefs.edit().putBoolean("dc_auto_accept_pairing", value).commit() }

    var notificationPromptShown: Boolean
        get() = prefs.getBoolean("notif_startup_prompt_shown", false)
        set(value) = prefs.edit().putBoolean("notif_startup_prompt_shown", value).apply()

    var notificationPermissionRequestedOnce: Boolean
        get() = prefs.getBoolean("notif_perm_requested_once", false)
        set(value) = prefs.edit().putBoolean("notif_perm_requested_once", value).apply()

    var channelEpoch: Int
        get() = prefs.getInt("notif_channel_epoch", 1)
        set(value) = prefs.edit().putInt("notif_channel_epoch", value).apply()

    // Occasional Play Store In-App Review milestones
    var completedDownloadsCount: Int
        get() = prefs.getInt("review_completed_downloads", 0)
        set(value) = prefs.edit().putInt("review_completed_downloads", value.coerceAtLeast(0)).apply()

    var lastReviewPromptAtMs: Long
        get() = prefs.getLong("review_last_prompt_at_ms", 0L)
        private set(value) = prefs.edit().putLong("review_last_prompt_at_ms", value).apply()

    var lastReviewPromptDownloadCount: Int
        get() = prefs.getInt("review_last_prompt_dl_count", 0)
        private set(value) = prefs.edit().putInt("review_last_prompt_dl_count", value).apply()

    var reviewPromptCount: Int
        get() = prefs.getInt("review_prompt_count", 0)
        private set(value) = prefs.edit().putInt("review_prompt_count", value).apply()

    fun incrementCompletedDownloads(): Int {
        val next = completedDownloadsCount + 1
        completedDownloadsCount = next
        return next
    }

    fun recordReviewPrompt(nowMs: Long, completedCount: Int) {
        prefs.edit()
            .putLong("review_last_prompt_at_ms", nowMs)
            .putInt("review_last_prompt_dl_count", completedCount)
            .putInt("review_prompt_count", reviewPromptCount + 1)
            .apply()
    }

    fun getNotificationPrefs(): NotificationPreferences = NotificationPreferences(
        notifyIndividualComplete = prefs.getBoolean("n_complete", false),
        notifyIndividualFailed = prefs.getBoolean("n_failed", true),
        notifyQueueComplete = prefs.getBoolean("n_queue_ok", true),
        notifyAttention = prefs.getBoolean("n_attention", true),
        notifyAppUpdate = prefs.getBoolean("n_app_upd", true),
        notifyToolUpdate = prefs.getBoolean("n_tool_upd", false),
        notifyDeviceConnect = prefs.getBoolean("n_dc", true),
        soundEnabled = prefs.getBoolean("s_enabled", true),
        soundIndividualComplete = prefs.getBoolean("s_ind_ok", false),
        soundIndividualFailed = prefs.getBoolean("s_ind_fail", true),
        soundQueueComplete = prefs.getBoolean("s_queue_ok", true),
        soundAttention = prefs.getBoolean("s_attention", true),
        soundAppUpdate = prefs.getBoolean("s_app_upd", false),
        soundToolUpdate = prefs.getBoolean("s_tool_upd", false),
        soundDeviceConnect = prefs.getBoolean("s_dc", true),
        soundChoice = NotificationSoundChoice.fromKey(prefs.getString("s_choice", "soft_chime")),
        soundVolumePercent = prefs.getInt("s_volume", 70).coerceIn(0, 100),
        customSoundUri = prefs.getString("s_custom_uri", null),
        customSoundName = prefs.getString("s_custom_name", null),
    )

    fun saveNotificationPrefs(np: NotificationPreferences) {
        prefs.edit()
            .putBoolean("n_complete", np.notifyIndividualComplete)
            .putBoolean("n_failed", np.notifyIndividualFailed)
            .putBoolean("n_queue_ok", np.notifyQueueComplete)
            .putBoolean("n_attention", np.notifyAttention)
            .putBoolean("n_app_upd", np.notifyAppUpdate)
            .putBoolean("n_tool_upd", np.notifyToolUpdate)
            .putBoolean("n_dc", np.notifyDeviceConnect)
            .putBoolean("s_enabled", np.soundEnabled)
            .putBoolean("s_ind_ok", np.soundIndividualComplete)
            .putBoolean("s_ind_fail", np.soundIndividualFailed)
            .putBoolean("s_queue_ok", np.soundQueueComplete)
            .putBoolean("s_attention", np.soundAttention)
            .putBoolean("s_app_upd", np.soundAppUpdate)
            .putBoolean("s_tool_upd", np.soundToolUpdate)
            .putBoolean("s_dc", np.soundDeviceConnect)
            .putString("s_choice", np.soundChoice.key)
            .putInt("s_volume", np.soundVolumePercent.coerceIn(0, 100))
            .putString("s_custom_uri", np.customSoundUri)
            .putString("s_custom_name", np.customSoundName)
            .apply()
    }

    // Secure Device Connect storage
    var deviceId: String?
        get() = securePrefs.getString("dc_id", null)
        set(value) = securePrefs.edit().putString("dc_id", value).apply()

    var ed25519PubB64: String?
        get() = securePrefs.getString("dc_pub", null)
        set(value) = securePrefs.edit().putString("dc_pub", value).apply()

    var ed25519PrivB64: String?
        get() = securePrefs.getString("dc_priv", null)
        set(value) = securePrefs.edit().putString("dc_priv", value).apply()

    var pinHash: String?
        get() = securePrefs.getString("dc_pin_hash", null)
        set(value) = securePrefs.edit().putString("dc_pin_hash", value).apply()

    var pinSaltB64: String?
        get() = securePrefs.getString("dc_pin_salt", null)
        set(value) = securePrefs.edit().putString("dc_pin_salt", value).apply()

    var pinSecretB64: String?
        get() = securePrefs.getString("dc_pin_secret", null)
        set(value) = securePrefs.edit().putString("dc_pin_secret", value).apply()

    fun loadPairedDevices(): List<TrustedDevice> = synchronized(pairedLock) {
        val raw = runCatching { securePrefs.getString("paired_json", "[]") ?: "[]" }
            .onFailure { Log.w(TAG, "Failed reading paired devices (${it.javaClass.simpleName}).") }
            .getOrDefault("[]")
        val arr = runCatching { JSONArray(raw) }.getOrDefault(JSONArray())
        val byId = linkedMapOf<String, TrustedDevice>()
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            val validId = runCatching { DcValidation.validateDeviceId(o.optString("device_id")) }.getOrNull() ?: continue
            val edPub = o.optString("ed25519_pub_b64")
            val edValid = runCatching { Base64.getDecoder().decode(edPub.trim()).size == 32 }.getOrDefault(false)
            if (!edValid) continue
            val requiresRepair = o.optBoolean("requires_repair", false)
            val secretB64 = o.optString("shared_secret_b64")
            val secretValid = secretB64.isNotBlank() &&
                runCatching { Base64.getDecoder().decode(secretB64.trim()).size == 32 }.getOrDefault(false)
            val safeRequiresRepair = requiresRepair || !secretValid
            val cleanName = o.optString("device_name", validId)
                .filter { !it.isISOControl() }
                .trim()
                .take(48)
                .ifEmpty { validId }
            val lastHostRaw = when {
                !o.isNull("last_host") -> o.optString("last_host")
                !o.isNull("host") -> o.optString("host")
                else -> ""
            }
            val lastPortRaw = when {
                !o.isNull("last_port") -> o.optInt("last_port")
                !o.isNull("port") -> o.optInt("port")
                else -> -1
            }
            byId[validId] = TrustedDevice(
                deviceId = validId,
                deviceName = cleanName,
                deviceType = o.optString("device_type", "windows").take(24),
                ed25519PubB64 = edPub.trim(),
                fingerprint = o.optString("fingerprint", "").take(16),
                sharedSecretB64 = if (safeRequiresRepair) "" else secretB64.trim(),
                lastHost = lastHostRaw.takeIf { it.isNotBlank() },
                lastPort = lastPortRaw.takeIf { it in 1024..65535 },
                pairedAt = o.optString("paired_at"),
                lastConnectedAt = if (o.isNull("last_connected_at")) null else o.optString("last_connected_at"),
                requiresRepair = safeRequiresRepair,
                autoAcceptDownloads = if (safeRequiresRepair) false else o.optBoolean("auto_accept_downloads", false),
            )
        }
        byId.values.toList()
    }

    fun savePairedDevices(list: List<TrustedDevice>) = synchronized(pairedLock) {
        val deduped = linkedMapOf<String, TrustedDevice>()
        for (d in list) {
            val validId = runCatching { DcValidation.validateDeviceId(d.deviceId) }.getOrNull() ?: continue
            deduped[validId] = d.copy(deviceId = validId)
        }
        val arr = JSONArray()
        for (d in deduped.values) {
            arr.put(
                JSONObject().apply {
                    put("device_id", d.deviceId)
                    put("device_name", d.deviceName)
                    put("device_type", d.deviceType)
                    put("ed25519_pub_b64", d.ed25519PubB64)
                    put("fingerprint", d.fingerprint)
                    put("shared_secret_b64", d.sharedSecretB64)
                    put("last_host", d.lastHost ?: JSONObject.NULL)
                    put("last_port", d.lastPort ?: JSONObject.NULL)
                    put("paired_at", d.pairedAt)
                    put("last_connected_at", d.lastConnectedAt ?: JSONObject.NULL)
                    put("requires_repair", d.requiresRepair)
                    put("auto_accept_downloads", d.autoAcceptDownloads)
                },
            )
        }
        runCatching {
            securePrefs.edit().putString("paired_json", arr.toString()).commit()
        }.onFailure {
            Log.e(TAG, "Failed saving paired devices (${it.javaClass.simpleName}).")
        }
    }

    fun updatePairedDevices(transform: (List<TrustedDevice>) -> List<TrustedDevice>): List<TrustedDevice> =
        synchronized(pairedLock) {
            val next = transform(loadPairedDevices())
            savePairedDevices(next)
            next
        }

    companion object {
        private const val TAG = "ImdPlayPrefs"

        fun normalizeResourceProfile(raw: String?): String = when (raw?.trim()?.lowercase()) {
            "battery_saver", "low_resource", "eco" -> "battery_saver"
            "balanced" -> "balanced"
            "performance" -> "performance"
            "max_throughput", "max" -> "max_throughput"
            "custom" -> "custom"
            else -> "balanced"
        }

        private fun defaultName(): String = (Build.MODEL?.trim().orEmpty()).ifEmpty { "Android Device" }.take(48)
    }
}
