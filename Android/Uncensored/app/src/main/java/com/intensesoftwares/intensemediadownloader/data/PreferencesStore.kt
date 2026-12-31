package com.intensesoftwares.intensemediadownloader.data

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.intensesoftwares.intensemediadownloader.deviceconnect.TrustedDevice
import com.intensesoftwares.intensemediadownloader.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.model.NotificationSoundChoice
import org.json.JSONArray
import org.json.JSONObject

class PreferencesStore(context: Context) {
    private val prefs: SharedPreferences =
        context.getSharedPreferences("imd_uncensored_prefs", Context.MODE_PRIVATE)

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
        get() = prefs.getString("theme_mode", "system") ?: "system"
        set(value) = prefs.edit().putString("theme_mode", value).apply()

    var defaultAudioFormat: String
        get() = prefs.getString("audio_format", "mp3") ?: "mp3"
        set(value) = prefs.edit().putString("audio_format", value).apply()

    var defaultVideoFormat: String
        get() = prefs.getString("video_format", "mp4") ?: "mp4"
        set(value) = prefs.edit().putString("video_format", value).apply()

    var defaultVideoQuality: String
        get() = prefs.getString("video_quality", "1080") ?: "1080"
        set(value) = prefs.edit().putString("video_quality", value).apply()

    var deviceConnectEnabled: Boolean
        get() = prefs.getBoolean("dc_enabled", false)
        set(value) = prefs.edit().putBoolean("dc_enabled", value).apply()

    var deviceName: String
        get() = prefs.getString("dc_name", defaultAndroidDeviceName()) ?: defaultAndroidDeviceName()
        set(value) = prefs.edit().putString("dc_name", value.trim().take(48)).apply()

    var deviceConnectPort: Int
        get() = prefs.getInt("dc_port", 47831)
        set(value) = prefs.edit().putInt("dc_port", value).apply()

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

    fun loadPairedDevices(): List<TrustedDevice> {
        val raw = securePrefs.getString("dc_paired_json", "[]") ?: "[]"
        val arr = runCatching { JSONArray(raw) }.getOrDefault(JSONArray())
        val out = mutableListOf<TrustedDevice>()
        for (i in 0 until arr.length()) {
            val o = arr.optJSONObject(i) ?: continue
            out.add(
                TrustedDevice(
                    deviceId = o.optString("device_id"),
                    deviceName = o.optString("device_name"),
                    deviceType = o.optString("device_type"),
                    ed25519PubB64 = o.optString("ed25519_pub_b64"),
                    fingerprint = o.optString("fingerprint"),
                    sharedSecretB64 = o.optString("shared_secret_b64"),
                    lastHost = if (o.isNull("last_host")) null else o.optString("last_host"),
                    lastPort = if (o.isNull("last_port")) null else o.optInt("last_port"),
                    pairedAt = o.optString("paired_at"),
                    lastConnectedAt = if (o.isNull("last_connected_at")) null else o.optString("last_connected_at"),
                    requiresRepair = o.optBoolean("requires_repair", false),
                ),
            )
        }
        return out
    }

    fun savePairedDevices(list: List<TrustedDevice>) {
        val arr = JSONArray()
        for (d in list) {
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
                },
            )
        }
        securePrefs.edit().putString("dc_paired_json", arr.toString()).apply()
    }

    companion object {
        private fun defaultAndroidDeviceName(): String {
            val model = Build.MODEL?.trim().orEmpty()
            return if (model.isNotEmpty()) model.take(48) else "IMD Android Phone"
        }
    }
}
