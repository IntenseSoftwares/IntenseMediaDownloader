package com.intensesoftwares.intensemediadownloader.playstore

import android.app.Application
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStorePrefs
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.DeviceConnectClient
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectDownloadEngine
import com.intensesoftwares.intensemediadownloader.playstore.notify.PlayStoreNotifier
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

data class ProgressState(
    val url: String = "",
    val percent: Int = 0,
    val status: String = "",
)

class PlayStoreApp : Application() {
    lateinit var prefs: PlayStorePrefs
        private set
    lateinit var notifications: PlayStoreNotifier
        private set
    lateinit var engine: DirectDownloadEngine
        private set
    lateinit var deviceConnect: DeviceConnectClient
        private set

    private val _progress = MutableStateFlow(ProgressState())
    val progress: StateFlow<ProgressState> = _progress.asStateFlow()

    override fun onCreate() {
        super.onCreate()
        prefs = PlayStorePrefs(this)
        notifications = PlayStoreNotifier(this, prefs)
        notifications.ensureChannels()
        engine = DirectDownloadEngine(this)
        deviceConnect = DeviceConnectClient(prefs)
    }

    fun setDownloadProgress(url: String, percent: Int, status: String) {
        _progress.value = ProgressState(url, percent, status)
    }
}
