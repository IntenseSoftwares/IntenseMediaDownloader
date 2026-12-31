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
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.data.PublishedMedia
import com.intensesoftwares.intensemediadownloader.playstore.engine.DownloadService
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationSoundChoice

/**
 * Manages Android 8+ NotificationChannels accurately:
 * recreates versioned channels via `channelEpoch` when sound preferences change
 * because Android locks channel sound/importance once created.
 */
class PlayStoreNotifier(
    private val context: Context,
    private val prefs: PlayStorePrefs,
) {
    private val mgr = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    fun ensureChannels(recreateForNewSound: Boolean = false) {
        if (recreateForNewSound) {
            val prev = prefs.channelEpoch
            listOf(
                channelId(CH_DONE, prev),
                channelId(CH_FAIL, prev),
                channelId(CH_QUEUE, prev),
                channelId(CH_ATTENTION, prev),
                channelId(CH_UPDATES, prev),
                channelId(CH_DEVICE_CONNECT, prev),
            ).forEach { runCatching { mgr.deleteNotificationChannel(it) } }
            prefs.channelEpoch = prev + 1
        }
        val np = prefs.getNotificationPrefs()
        val epoch = prefs.channelEpoch
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        val soundUri = resolveSoundUri(np)

        val channels = listOf(
            NotificationChannel(CH_PROGRESS, "Active Downloads", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Ongoing download progress"
                setSound(null, null)
            },
            NotificationChannel(channelId(CH_QUEUE, epoch), "Queue Completed", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Alerts when all queued downloads finish"
                if (np.soundEnabled && np.soundQueueComplete && np.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
            NotificationChannel(channelId(CH_DONE, epoch), "Completed Downloads", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Alerts for completed downloads"
                if (np.soundEnabled && np.soundIndividualComplete && np.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
            NotificationChannel(channelId(CH_FAIL, epoch), "Failed Downloads", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Alerts when downloads fail"
                if (np.soundEnabled && np.soundIndividualFailed && np.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
            NotificationChannel(channelId(CH_ATTENTION, epoch), "Action Required", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Alerts requiring user attention"
                if (np.soundEnabled && np.soundAttention && np.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
            NotificationChannel(channelId(CH_UPDATES, epoch), "Updates", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Application and tool update notices"
                if (np.soundEnabled && (np.soundAppUpdate || np.soundToolUpdate) && np.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
            NotificationChannel(channelId(CH_DEVICE_CONNECT, epoch), "Device Connect", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Local Wi-Fi pairing requests and incoming links"
                if (np.soundEnabled && np.soundDeviceConnect && np.soundVolumePercent > 0) setSound(soundUri, attrs) else setSound(null, null)
            },
        )
        channels.forEach { mgr.createNotificationChannel(it) }
    }

    fun hasPermission(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    fun openChannelSettings(channelKey: String = CH_DONE) {
        runCatching {
            context.startActivity(
                Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS).apply {
                    putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                    putExtra(Settings.EXTRA_CHANNEL_ID, channelId(channelKey, prefs.channelEpoch))
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                },
            )
        }
    }

    fun progressNotification(title: String, body: String, pct: Int): Notification {
        val openPi = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val cancelPi = PendingIntent.getService(
            context,
            1,
            Intent(context, DownloadService::class.java).setAction(DownloadService.ACTION_CANCEL_ALL),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(context, CH_PROGRESS)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title)
            .setContentText(body)
            .setProgress(100, pct.coerceIn(0, 100), pct < 0)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openPi)
            .addAction(android.R.drawable.ic_menu_close_clear_cancel, "Cancel", cancelPi)
            .build()
    }

    fun buildServiceNotification(title: String, content: String): Notification {
        val openPi = PendingIntent.getActivity(
            context,
            2,
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(context, CH_PROGRESS)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle(title)
            .setContentText(content)
            .setContentIntent(openPi)
            .setOngoing(true)
            .build()
    }

    fun notifyEvent(kind: String, title: String, body: String) {
        if (!hasPermission()) return
        val np = prefs.getNotificationPrefs()
        val epoch = prefs.channelEpoch
        val (allowed, chId) = when (kind) {
            "individual" -> np.notifyIndividualComplete to channelId(CH_DONE, epoch)
            "failure" -> np.notifyIndividualFailed to channelId(CH_FAIL, epoch)
            "queue_complete" -> np.notifyQueueComplete to channelId(CH_QUEUE, epoch)
            "attention" -> np.notifyAttention to channelId(CH_ATTENTION, epoch)
            "app_update" -> np.notifyAppUpdate to channelId(CH_UPDATES, epoch)
            "tool_update" -> np.notifyToolUpdate to channelId(CH_UPDATES, epoch)
            "device_connect" -> np.notifyDeviceConnect to channelId(CH_DEVICE_CONNECT, epoch)
            else -> np.notifyQueueComplete to channelId(CH_QUEUE, epoch)
        }
        if (!allowed) return
        val openPi = PendingIntent.getActivity(
            context,
            kind.hashCode(),
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val n = NotificationCompat.Builder(context, chId)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setAutoCancel(true)
            .setContentIntent(openPi)
            .build()
        mgr.notify((System.currentTimeMillis() and 0x7fffffff).toInt(), n)
    }

    fun notifyDownloadComplete(job: DownloadJob, media: PublishedMedia) {
        if (!hasPermission()) return
        val np = prefs.getNotificationPrefs()
        if (!np.notifyIndividualComplete) return
        val chId = channelId(CH_DONE, prefs.channelEpoch)
        val reqCode = job.id.hashCode()
        val openIntent = PlayStoreStorage.buildOpenFileIntent(media.contentUri, media.mimeType)
        val hasViewer = openIntent.resolveActivity(context.packageManager) != null
        val contentIntent = if (hasViewer) {
            PendingIntent.getActivity(context, reqCode, openIntent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        } else {
            PendingIntent.getActivity(context, reqCode, Intent(context, MainActivity::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        }
        val builder = NotificationCompat.Builder(context, chId)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle("Completed")
            .setContentText(media.displayName)
            .setStyle(NotificationCompat.BigTextStyle().bigText("${media.displayName}\n${media.relativePath}"))
            .setAutoCancel(true)
            .setContentIntent(contentIntent)
        if (hasViewer) {
            builder.addAction(android.R.drawable.ic_menu_view, "Open", contentIntent)
        }
        mgr.notify(reqCode, builder.build())
    }

    fun previewSound(np: NotificationPreferences = prefs.getNotificationPrefs()): Result<Unit> = runCatching {
        val vol = np.soundVolumePercent.coerceIn(0, 100) / 100f
        require(vol > 0f) { "Volume is 0% (silent). Raise the slider to hear a preview." }
        val uri = resolveSoundUri(np) ?: error("No sound selected.")
        val mp = MediaPlayer()
        mp.setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_NOTIFICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build(),
        )
        mp.setDataSource(context, uri)
        mp.setVolume(vol, vol)
        mp.setOnCompletionListener { it.release() }
        mp.setOnErrorListener { player, _, _ ->
            player.release()
            true
        }
        mp.prepare()
        mp.start()
    }

    fun resolveSoundUri(np: NotificationPreferences): Uri? {
        if (np.soundChoice == NotificationSoundChoice.CUSTOM && !np.customSoundUri.isNullOrBlank()) {
            return Uri.parse(np.customSoundUri)
        }
        val resId = when (np.soundChoice) {
            NotificationSoundChoice.CRYSTAL_BELL -> R.raw.crystal_bell
            NotificationSoundChoice.WARM_TONE -> R.raw.warm_tone
            NotificationSoundChoice.SUBTLE_DROP -> R.raw.subtle_drop
            else -> R.raw.soft_chime
        }
        return Uri.parse("android.resource://${context.packageName}/$resId")
    }

    companion object {
        const val CH_PROGRESS = "imd_ps_progress"
        const val CH_QUEUE = "imd_ps_queue"
        const val CH_DONE = "imd_ps_done"
        const val CH_FAIL = "imd_ps_fail"
        const val CH_ATTENTION = "imd_ps_attention"
        const val CH_UPDATES = "imd_ps_updates"
        const val CH_DEVICE_CONNECT = "imd_ps_dc"

        private fun channelId(key: String, epoch: Int) = "${key}_v$epoch"
    }
}
