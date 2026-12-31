package com.intensesoftwares.intensemediadownloader.notify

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
import com.intensesoftwares.intensemediadownloader.MainActivity
import com.intensesoftwares.intensemediadownloader.R
import com.intensesoftwares.intensemediadownloader.data.PreferencesStore
import com.intensesoftwares.intensemediadownloader.engine.MediaStorageHelper
import com.intensesoftwares.intensemediadownloader.engine.PublishedMedia
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.model.NotificationSoundChoice

/**
 * Manages Android 8+ NotificationChannels honestly:
 * Android locks channel sound/importance once created; user overrides in Android system settings
 * ALWAYS take precedence over app preferences.
 */
class NotificationHelper(
    private val context: Context,
    private val prefs: PreferencesStore,
) {
    private val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    fun ensureChannels(recreateForNewSound: Boolean = false) {
        if (recreateForNewSound) {
            val prev = prefs.channelEpoch
            listOf(
                baseChannelId(CH_QUEUE, prev),
                baseChannelId(CH_DOWNLOADS, prev),
                baseChannelId(CH_FAILURES, prev),
                baseChannelId(CH_ATTENTION, prev),
                baseChannelId(CH_UPDATES, prev),
                baseChannelId(CH_DEVICE_CONNECT, prev),
            ).forEach { runCatching { manager.deleteNotificationChannel(it) } }
            prefs.channelEpoch = prev + 1
        }
        val np = prefs.getNotificationPrefs()
        val epoch = prefs.channelEpoch
        val audioAttrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        val soundUri = resolveSoundUri(np)

        val channels = listOf(
            NotificationChannel(CH_PROGRESS, "Active Downloads", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Ongoing download progress and Device Connect service status"
                setSound(null, null)
            },
            NotificationChannel(baseChannelId(CH_QUEUE, epoch), "Queue Completed", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Alerts when the entire download queue completes"
                if (np.soundEnabled && np.soundQueueComplete && np.soundVolumePercent > 0) {
                    setSound(soundUri, audioAttrs)
                } else {
                    setSound(null, null)
                }
            },
            NotificationChannel(baseChannelId(CH_DOWNLOADS, epoch), "Individual Downloads", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Alerts for individual completed downloads"
                if (np.soundEnabled && np.soundIndividualComplete && np.soundVolumePercent > 0) {
                    setSound(soundUri, audioAttrs)
                } else {
                    setSound(null, null)
                }
            },
            NotificationChannel(baseChannelId(CH_FAILURES, epoch), "Download Failures", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Alerts when downloads fail"
                if (np.soundEnabled && np.soundIndividualFailed && np.soundVolumePercent > 0) {
                    setSound(soundUri, audioAttrs)
                } else {
                    setSound(null, null)
                }
            },
            NotificationChannel(baseChannelId(CH_ATTENTION, epoch), "Action Required", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Downloads needing user attention or verification"
                if (np.soundEnabled && np.soundAttention && np.soundVolumePercent > 0) {
                    setSound(soundUri, audioAttrs)
                } else {
                    setSound(null, null)
                }
            },
            NotificationChannel(baseChannelId(CH_UPDATES, epoch), "Updates", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Application and tool update notices"
                if (np.soundEnabled && (np.soundAppUpdate || np.soundToolUpdate) && np.soundVolumePercent > 0) {
                    setSound(soundUri, audioAttrs)
                } else {
                    setSound(null, null)
                }
            },
            NotificationChannel(baseChannelId(CH_DEVICE_CONNECT, epoch), "Device Connect", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Pairing confirmations and incoming download queues"
                if (np.soundEnabled && np.soundDeviceConnect && np.soundVolumePercent > 0) {
                    setSound(soundUri, audioAttrs)
                } else {
                    setSound(null, null)
                }
            },
        )
        channels.forEach { manager.createNotificationChannel(it) }
    }

    fun hasNotificationPermission(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
                PackageManager.PERMISSION_GRANTED
        } else {
            true
        }

    fun openSystemChannelSettings(channelKey: String) {
        val intent = Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS).apply {
            putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            putExtra(Settings.EXTRA_CHANNEL_ID, baseChannelId(channelKey, prefs.channelEpoch))
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching { context.startActivity(intent) }
    }

    fun buildProgressNotification(title: String, content: String, progress: Int): Notification {
        val pi = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(context, CH_PROGRESS)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title)
            .setContentText(content)
            .setContentIntent(pi)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setProgress(100, progress.coerceIn(0, 100), progress < 0)
            .build()
    }

    fun buildServiceNotification(title: String, content: String): Notification {
        val pi = PendingIntent.getActivity(
            context,
            1,
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(context, CH_PROGRESS)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle(title)
            .setContentText(content)
            .setContentIntent(pi)
            .setOngoing(true)
            .build()
    }

    fun notifyEvent(kind: String, title: String, body: String) {
        if (!hasNotificationPermission()) return
        val np = prefs.getNotificationPrefs()
        val epoch = prefs.channelEpoch
        val (allowed, channelId, soundAllowed) = when (kind) {
            "individual" -> Triple(np.notifyIndividualComplete, baseChannelId(CH_DOWNLOADS, epoch), np.soundIndividualComplete)
            "failure" -> Triple(np.notifyIndividualFailed, baseChannelId(CH_FAILURES, epoch), np.soundIndividualFailed)
            "queue_complete" -> Triple(np.notifyQueueComplete, baseChannelId(CH_QUEUE, epoch), np.soundQueueComplete)
            "attention" -> Triple(np.notifyAttention, baseChannelId(CH_ATTENTION, epoch), np.soundAttention)
            "app_update" -> Triple(np.notifyAppUpdate, baseChannelId(CH_UPDATES, epoch), np.soundAppUpdate)
            "tool_update" -> Triple(np.notifyToolUpdate, baseChannelId(CH_UPDATES, epoch), np.soundToolUpdate)
            "device_connect" -> Triple(np.notifyDeviceConnect, baseChannelId(CH_DEVICE_CONNECT, epoch), np.soundDeviceConnect)
            else -> Triple(np.notifyQueueComplete, baseChannelId(CH_QUEUE, epoch), np.soundQueueComplete)
        }
        if (!allowed) return
        val pi = PendingIntent.getActivity(
            context,
            kind.hashCode(),
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val n = NotificationCompat.Builder(context, channelId)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setAutoCancel(true)
            .setContentIntent(pi)
            .build()
        manager.notify((System.currentTimeMillis() and 0x7fffffff).toInt(), n)
        if (np.soundEnabled && soundAllowed && np.soundVolumePercent > 0) {
            // Note: respects Android channel mute/DND; previewSound handles direct in-app playback.
        }
    }

    fun notifyDownloadComplete(job: DownloadJob, media: PublishedMedia) {
        if (!hasNotificationPermission()) return
        val np = prefs.getNotificationPrefs()
        if (!np.notifyIndividualComplete) return
        val channelId = baseChannelId(CH_DOWNLOADS, prefs.channelEpoch)
        val reqCode = job.id.hashCode()
        val openIntent = MediaStorageHelper.buildOpenFileIntent(media.contentUri, media.mimeType)
        val hasViewer = openIntent.resolveActivity(context.packageManager) != null
        val contentIntent = if (hasViewer) {
            PendingIntent.getActivity(
                context,
                reqCode,
                openIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        } else {
            PendingIntent.getActivity(
                context,
                reqCode,
                Intent(context, MainActivity::class.java),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        }
        val builder = NotificationCompat.Builder(context, channelId)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle("${context.getString(R.string.app_name)} · Downloaded")
            .setContentText("${media.displayName} (${media.relativePath})")
            .setStyle(NotificationCompat.BigTextStyle().bigText("${media.displayName}\nSaved to ${media.relativePath}"))
            .setAutoCancel(true)
            .setContentIntent(contentIntent)
        if (hasViewer) {
            builder.addAction(
                android.R.drawable.ic_menu_view,
                "Open",
                contentIntent,
            )
        }
        manager.notify(reqCode, builder.build())
    }

    fun previewSound(np: NotificationPreferences): Result<Unit> = runCatching {
        val vol = (np.soundVolumePercent.coerceIn(0, 100)) / 100f
        if (vol <= 0f) error("Volume is 0% (silent). Raise the slider to hear a preview.")
        val uri = resolveSoundUri(np) ?: error("No sound selected.")
        val player = MediaPlayer()
        player.setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_NOTIFICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build(),
        )
        player.setDataSource(context, uri)
        player.setVolume(vol, vol)
        player.setOnCompletionListener { it.release() }
        player.setOnErrorListener { mp, _, _ ->
            mp.release()
            true
        }
        player.prepare()
        player.start()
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
        const val CH_PROGRESS = "imd_progress"
        const val CH_QUEUE = "imd_queue_complete"
        const val CH_DOWNLOADS = "imd_downloads"
        const val CH_FAILURES = "imd_failures"
        const val CH_ATTENTION = "imd_attention"
        const val CH_UPDATES = "imd_updates"
        const val CH_DEVICE_CONNECT = "imd_device_connect"

        private fun baseChannelId(key: String, epoch: Int) = "${key}_v$epoch"
    }
}
