package com.intensesoftwares.intensemediadownloader.data

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.util.Log
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.intensesoftwares.intensemediadownloader.deviceconnect.DcValidation
import com.intensesoftwares.intensemediadownloader.deviceconnect.TrustedDevice
import com.intensesoftwares.intensemediadownloader.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.model.NotificationSoundChoice
import org.json.JSONArray
import org.json.JSONObject
import java.util.Base64

class PreferencesStore(context: Context) {
    private val prefs: SharedPreferences =
        context.getSharedPreferences("imd_uncensored_prefs", Context.MODE_PRIVATE)
    private val pairedLock = Any()

    // Secrets (Ed25519 private key, Argon2id PIN hash, PIN secret, paired shared secrets)
    // live strictly in Android Keystore-backed EncryptedSharedPreferences.
    private val securePrefs: SharedPreferences = runCatching {
        val masterKey = MasterKey.Builder(context)
            .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
            .build()
        EncryptedSharedPreferences.create(
            context,
            "imd_uncensored_secure_dc",
            masterKey,
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
            EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
        )
    }.getOrElse {
        context.getSharedPreferences("imd_uncensored_dc_fallback", Context.MODE_PRIVATE)
    }

    var themeMode: String
        get() = prefs.getString("theme_mode", "liquid_glass") ?: "liquid_glass"
        set(value) = prefs.edit().putString("theme_mode", value).apply()

    /**
     * Applies Liquid Glass ONLY on a genuinely fresh install when no theme preference
     * has ever been persisted and no pre-existing app data exists. Existing users upgrading
     * from earlier releases keep their previous implicit/explicit theme choice intact.
     */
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

    // v7.1.0: Best-quality default for lossy image outputs (100); existing saved values preserved.
    var defaultImageQuality: Int
        get() = prefs.getInt("image_quality", 100).coerceIn(1, 100)
        set(value) = prefs.edit().putInt("image_quality", value.coerceIn(1, 100)).apply()

    // v7.1.0: Per-device resource profile (never synced across devices).
    var resourceProfile: String
        get() = prefs.getString("resource_profile", "balanced") ?: "balanced"
        set(value) = prefs.edit().putString("resource_profile", normalizeResourceProfile(value)).apply()

    var maxConcurrentDownloads: Int
        get() = prefs.getInt("max_concurrent", 2).coerceIn(1, 6)
        set(value) = prefs.edit().putInt("max_concurrent", value.coerceIn(1, 6)).apply()

    var resourceProfilePromptedV710: Boolean
        get() = prefs.getBoolean("resource_profile_prompted_v710", false)
        set(value) = prefs.edit().putBoolean("resource_profile_prompted_v710", value).apply()

    fun applyResourceProfile(profileKey: String) {
        val norm = normalizeResourceProfile(profileKey)
        resourceProfile = norm
        val conc = when (norm) {
            "battery_saver" -> 1
            "balanced" -> 2
            "performance" -> 3
            "max_throughput" -> 4
            else -> maxConcurrentDownloads
        }
        if (norm != "custom") {
            maxConcurrentDownloads = conc
        }
    }

    var deviceConnectEnabled: Boolean
        get() = prefs.getBoolean("dc_enabled", false)
        set(value) = prefs.edit().putBoolean("dc_enabled", value).apply()

    var deviceName: String
        get() = prefs.getString("dc_name", defaultAndroidDeviceName()) ?: defaultAndroidDeviceName()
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

    fun getNotificationPrefs(): NotificationPreferences = NotificationPreferences(
        notifyIndividualComplete = prefs.getBoolean("n_ind_ok", false),
        notifyIndividualFailed = prefs.getBoolean("n_ind_fail", true),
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
        soundChoice = NotificationSoundChoice.fromKey(prefs.getString("s_choice", "soft_chime") ?: "soft_chime"),
        soundVolumePercent = prefs.getInt("s_volume", 70).coerceIn(0, 100),
        customSoundUri = prefs.getString("s_custom_uri", null),
        customSoundName = prefs.getString("s_custom_name", null),
    )

    fun saveNotificationPrefs(np: NotificationPreferences) {
        prefs.edit()
            .putBoolean("n_ind_ok", np.notifyIndividualComplete)
            .putBoolean("n_ind_fail", np.notifyIndividualFailed)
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

    var channelEpoch: Int
        get() = prefs.getInt("notif_channel_epoch", 1)
        set(value) = prefs.edit().putInt("notif_channel_epoch", value).apply()

    // Secure Device Connect storage
    var deviceId: String?
        get() = securePrefs.getString("dc_device_id", null)
        set(value) = securePrefs.edit().putString("dc_device_id", value).apply()

    var ed25519PubB64: String?
        get() = securePrefs.getString("dc_ed_pub", null)
        set(value) = securePrefs.edit().putString("dc_ed_pub", value).apply()

    var ed25519PrivB64: String?
        get() = securePrefs.getString("dc_ed_priv", null)
        set(value) = securePrefs.edit().putString("dc_ed_priv", value).apply()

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
        val raw = runCatching { securePrefs.getString("dc_paired_json", "[]") ?: "[]" }
            .onFailure { Log.w(TAG, "Failed reading paired devices store (${it.javaClass.simpleName}).") }
            .getOrDefault("[]")
        val arr = runCatching { JSONArray(raw) }.getOrDefault(JSONArray())
        val byId = linkedMapOf<String, TrustedDevice>()
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            val rawId = o.optString("device_id")
            val validId = runCatching { DcValidation.validateDeviceId(rawId) }.getOrNull() ?: continue
            val edPub = o.optString("ed25519_pub_b64")
            val edValid = runCatching { Base64.getDecoder().decode(edPub.trim()).size == 32 }.getOrDefault(false)
            if (!edValid) {
                Log.w(TAG, "Skipping corrupted paired device entry id=$validId (invalid public key).")
                continue
            }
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
            val lastPortRaw = if (o.isNull("last_port")) null else o.optInt("last_port")
            byId[validId] = TrustedDevice(
                deviceId = validId,
                deviceName = cleanName,
                deviceType = o.optString("device_type", "unknown").take(24),
                ed25519PubB64 = edPub.trim(),
                fingerprint = o.optString("fingerprint", "").take(16),
                sharedSecretB64 = if (safeRequiresRepair) "" else secretB64.trim(),
                lastHost = if (o.isNull("last_host")) null else o.optString("last_host").takeIf { it.isNotBlank() },
                lastPort = lastPortRaw?.takeIf { it in 1024..65535 },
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
            securePrefs.edit().putString("dc_paired_json", arr.toString()).commit()
        }.onFailure {
            Log.e(TAG, "Failed saving paired devices store (${it.javaClass.simpleName}).")
        }
    }

    fun updatePairedDevices(transform: (List<TrustedDevice>) -> List<TrustedDevice>): List<TrustedDevice> =
        synchronized(pairedLock) {
            val next = transform(loadPairedDevices())
            savePairedDevices(next)
            next
        }

    companion object {
        private const val TAG = "ImdPreferences"

        fun normalizeResourceProfile(raw: String?): String = when (raw?.trim()?.lowercase()) {
            "battery_saver", "low_resource", "eco" -> "battery_saver"
            "balanced" -> "balanced"
            "performance" -> "performance"
            "max_throughput", "max" -> "max_throughput"
            "custom" -> "custom"
            else -> "balanced"
        }

        private fun defaultAndroidDeviceName(): String {
            val model = Build.MODEL?.trim().orEmpty()
            return if (model.isNotEmpty()) model.take(48) else "IMD Android Phone"
        }
    }
}
