package com.intensesoftwares.intensemediadownloader.deviceconnect

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import com.intensesoftwares.intensemediadownloader.ImdApplication

class DeviceConnectHostService : Service() {
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as ImdApplication
        val notif = app.notifications.buildServiceNotification(
            "Device Connect Active",
            "Available on local Wi-Fi as ${app.prefs.deviceName}",
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_ID, notif)
        }
        app.deviceConnect.startIfEnabled()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        val app = application as ImdApplication
        if (!app.prefs.deviceConnectEnabled) {
            app.deviceConnect.disable()
        }
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val NOTIF_ID = 4102
    }
}
