package com.intensesoftwares.intensemediadownloader.playstore.deviceconnect

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.R

class DeviceConnectHostService : Service() {
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as PlayStoreApp
        val notif = app.notifications.buildServiceNotification(
            "${getString(R.string.app_name)} · Device Connect",
            "Available on local Wi-Fi as ${app.prefs.deviceName}",
        )
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            } else {
                startForeground(NOTIF_ID, notif)
            }
        } catch (e: Exception) {
            Log.w(TAG, "Unable to start foreground service (${e.javaClass.simpleName}): ${e.message}")
            stopSelf(startId)
            return START_NOT_STICKY
        }
        app.deviceConnect.startIfEnabled()
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "Foreground dataSync timeout reached; stopping Device Connect host service.")
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf(startId)
    }

    override fun onDestroy() {
        val app = application as PlayStoreApp
        if (!app.prefs.deviceConnectEnabled) {
            app.deviceConnect.disable()
        }
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val TAG = "ImdPlayDcHost"
        private const val NOTIF_ID = 5202
    }
}
