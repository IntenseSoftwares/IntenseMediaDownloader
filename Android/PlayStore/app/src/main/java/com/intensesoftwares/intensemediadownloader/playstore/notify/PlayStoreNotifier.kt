package com.intensesoftwares.intensemediadownloader.playstore.notify

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import com.intensesoftwares.intensemediadownloader.playstore.MainActivity
import com.intensesoftwares.intensemediadownloader.playstore.R
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStorePrefs

class PlayStoreNotifier(
    private val context: Context,
    private val prefs: PlayStorePrefs,
) {
    private val mgr = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    fun ensureChannels() {
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        val soundUri = soundUri()
        mgr.createNotificationChannel(
            NotificationChannel(CH_PROGRESS, "Downloads in progress", NotificationManager.IMPORTANCE_LOW).apply {
                setSound(null, null)
            },
        )
        mgr.createNotificationChannel(
            NotificationChannel(CH_DONE, "Completed downloads", NotificationManager.IMPORTANCE_DEFAULT).apply {
                if (prefs.soundEnabled && prefs.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
        )
        mgr.createNotificationChannel(
            NotificationChannel(CH_FAIL, "Failed downloads", NotificationManager.IMPORTANCE_HIGH).apply {
                if (prefs.soundEnabled && prefs.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
        )
    }

    fun hasPermission(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    fun openChannelSettings() {
        runCatching {
            context.startActivity(
                Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS).apply {
                    putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                    putExtra(Settings.EXTRA_CHANNEL_ID, CH_DONE)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                },
            )
        }
    }

    fun progressNotification(title: String, body: String, pct: Int): Notification {
        val pi = PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        return NotificationCompat.Builder(context, CH_PROGRESS)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title)
            .setContentText(body)
            .setProgress(100, pct.coerceIn(0, 100), pct == 0)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(pi)
            .build()
    }

    fun updateProgress(notifId: Int, title: String, body: String, pct: Int) {
        mgr.notify(notifId, progressNotification(title, body, pct))
    }

    fun notifyDone(title: String, body: String, failed: Boolean) {
        if (!hasPermission()) return
        if (failed && !prefs.notifyFailed) return
        if (!failed && !prefs.notifyComplete) return
        val n = NotificationCompat.Builder(context, if (failed) CH_FAIL else CH_DONE)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(body)
            .setAutoCancel(true)
            .build()
        mgr.notify((System.currentTimeMillis() and 0x7fffffff).toInt(), n)
    }

    fun previewSound(): Result<Unit> = runCatching {
        val vol = prefs.soundVolumePercent / 100f
        require(vol > 0f) { "Volume is 0% (silent)." }
        val mp = MediaPlayer()
        mp.setDataSource(context, soundUri())
        mp.setVolume(vol, vol)
        mp.setOnCompletionListener { it.release() }
        mp.prepare()
        mp.start()
    }

    private fun soundUri(): Uri {
        val resId = when (prefs.soundChoice) {
            "crystal_bell" -> R.raw.crystal_bell
            "warm_tone" -> R.raw.warm_tone
            "subtle_drop" -> R.raw.subtle_drop
            else -> R.raw.soft_chime
        }
        return Uri.parse("android.resource://${context.packageName}/$resId")
    }

    companion object {
        const val CH_PROGRESS = "imd_ps_progress"
        const val CH_DONE = "imd_ps_done"
        const val CH_FAIL = "imd_ps_fail"
    }
}
