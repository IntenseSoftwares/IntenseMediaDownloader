package com.intensesoftwares.intensemediadownloader.playstore.data

import android.content.Context
import android.os.Build
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import org.json.JSONArray
import org.json.JSONObject

data class PairedWindowsDevice(
    val deviceId: String,
    val deviceName: String,
    val deviceType: String,
    val ed25519PubB64: String,
    val fingerprint: String,
    val sharedSecretB64: String,
    val host: String?,
    val port: Int?,
)

class PlayStorePrefs(context: Context) {
    private val prefs = context.getSharedPreferences("imd_playstore_prefs", Context.MODE_PRIVATE)
    private val securePrefs = runCatching {
        val mk = MasterKey.Builder(context).setKeyScheme(MasterKey.KeyScheme.AES256_GCM).build()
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
        get() = prefs.getString("theme_mode", "system") ?: "system"
        set(value) = prefs.edit().putString("theme_mode", value).apply()

    var deviceConnectEnabled: Boolean
        get() = prefs.getBoolean("dc_enabled", false)
        set(value) = prefs.edit().putBoolean("dc_enabled", value).apply()

    var deviceName: String
        get() = prefs.getString("dc_name", defaultName()) ?: defaultName()
        set(value) = prefs.edit().putString("dc_name", value.trim().take(48)).apply()

    var soundChoice: String
        get() = prefs.getString("s_choice", "soft_chime") ?: "soft_chime"
        set(value) = prefs.edit().putString("s_choice", value).apply()

    var soundEnabled: Boolean
        get() = prefs.getBoolean("s_enabled", true)
        set(value) = prefs.edit().putBoolean("s_enabled", value).apply()

    var soundVolumePercent: Int
        get() = prefs.getInt("s_volume", 70).coerceIn(0, 100)
        set(value) = prefs.edit().putInt("s_volume", value.coerceIn(0, 100)).apply()

    var notifyComplete: Boolean
        get() = prefs.getBoolean("n_complete", true)
        set(value) = prefs.edit().putBoolean("n_complete", value).apply()

    var notifyFailed: Boolean
        get() = prefs.getBoolean("n_failed", true)
        set(value) = prefs.edit().putBoolean("n_failed", value).apply()

    var deviceId: String?
        get() = securePrefs.getString("dc_id", null)
        set(value) = securePrefs.edit().putString("dc_id", value).apply()

    var ed25519PubB64: String?
        get() = securePrefs.getString("dc_pub", null)
        set(value) = securePrefs.edit().putString("dc_pub", value).apply()

    var ed25519PrivB64: String?
        get() = securePrefs.getString("dc_priv", null)
        set(value) = securePrefs.edit().putString("dc_priv", value).apply()

    fun loadPaired(): List<PairedWindowsDevice> {
        val raw = securePrefs.getString("paired_json", "[]") ?: "[]"
        val arr = runCatching { JSONArray(raw) }.getOrDefault(JSONArray())
        return (0 until arr.length()).mapNotNull { i ->
            val o = arr.optJSONObject(i) ?: return@mapNotNull null
            PairedWindowsDevice(
                deviceId = o.optString("device_id"),
                deviceName = o.optString("device_name"),
                deviceType = o.optString("device_type"),
                ed25519PubB64 = o.optString("ed25519_pub_b64"),
                fingerprint = o.optString("fingerprint"),
                sharedSecretB64 = o.optString("shared_secret_b64"),
                host = if (o.isNull("host")) null else o.optString("host"),
                port = if (o.isNull("port")) null else o.optInt("port"),
            )
        }
    }

    fun savePaired(list: List<PairedWindowsDevice>) {
        val arr = JSONArray()
        list.forEach { d ->
            arr.put(
                JSONObject().apply {
                    put("device_id", d.deviceId)
                    put("device_name", d.deviceName)
                    put("device_type", d.deviceType)
                    put("ed25519_pub_b64", d.ed25519PubB64)
                    put("fingerprint", d.fingerprint)
                    put("shared_secret_b64", d.sharedSecretB64)
                    put("host", d.host ?: JSONObject.NULL)
                    put("port", d.port ?: JSONObject.NULL)
                },
            )
        }
        securePrefs.edit().putString("paired_json", arr.toString()).apply()
    }

    private fun defaultName(): String = (Build.MODEL?.trim().orEmpty()).ifEmpty { "Android Device" }.take(48)
}
