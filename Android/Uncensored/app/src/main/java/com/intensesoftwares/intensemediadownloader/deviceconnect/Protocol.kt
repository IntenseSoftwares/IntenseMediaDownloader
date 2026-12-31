package com.intensesoftwares.intensemediadownloader.deviceconnect

import org.json.JSONArray
import org.json.JSONObject

object DcProtocol {
    const val PROTOCOL_VERSION = 1
    const val MDNS_SERVICE_TYPE = "_imd-connect._tcp."
    const val DEFAULT_TCP_PORT = 47831
    const val DISCOVERY_UDP_PORT = 47832
    const val BEACON_MAGIC = "IMD-DC-BEACON-v1"
    const val MAX_FRAME_BYTES = 1_048_576
    const val MAX_QUEUE_ITEMS = 500
    const val MAX_URL_LEN = 2048
    const val MAX_TIMESTAMP_DRIFT_MS = 120_000L
    const val HANDSHAKE_TIMEOUT_MS = 15_000
    const val TRANSFER_TIMEOUT_MS = 30_000
    const val PAIR_CONFIRM_TIMEOUT_MS = 90_000L
    const val DEVICE_TYPE = "android"
    const val DEVICE_PREFIX = "IMD-ANDROID"
}

data class DiscoveredDevice(
    val deviceId: String,
    val deviceName: String,
    val deviceType: String,
    val host: String,
    val port: Int,
    val fingerprint: String,
    val source: String,
    val online: Boolean = true,
    val paired: Boolean = false,
)

data class TrustedDevice(
    val deviceId: String,
    val deviceName: String,
    val deviceType: String,
    val ed25519PubB64: String,
    val fingerprint: String,
    val sharedSecretB64: String,
    val lastHost: String?,
    val lastPort: Int?,
    val pairedAt: String,
    val lastConnectedAt: String?,
    val requiresRepair: Boolean = false,
    val autoAcceptDownloads: Boolean = false,
)

data class PairedDeviceView(
    val deviceId: String,
    val deviceName: String,
    val deviceType: String,
    val fingerprint: String,
    val lastHost: String?,
    val lastPort: Int?,
    val pairedAt: String,
    val lastConnectedAt: String?,
    val online: Boolean,
    val requiresRepair: Boolean,
    val autoAcceptDownloads: Boolean = false,
)

data class PendingPairingRequest(
    val requestId: String,
    val direction: String, // "incoming" | "outgoing"
    val peerDeviceId: String,
    val peerDeviceName: String,
    val peerDeviceType: String,
    val peerFingerprint: String,
    val sasCode: String,
    val message: String,
)

data class TransferQueueItem(
    val itemId: String,
    val url: String,
    val title: String? = null,
    val mode: String = "auto",
    val outputFormat: String? = null,
    val qualityHint: String? = null,
    val destinationHint: String? = null,
    val collectionName: String? = null,
    val clientCategoryHint: String? = null,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("item_id", itemId)
        put("url", url)
        if (title != null) put("title", title)
        put("mode", mode)
        if (outputFormat != null) put("output_format", outputFormat)
        if (qualityHint != null) put("quality_hint", qualityHint)
        if (destinationHint != null) put("destination_hint", destinationHint)
        if (collectionName != null) put("collection_name", collectionName)
        if (clientCategoryHint != null) put("client_category_hint", clientCategoryHint)
    }

    companion object {
        fun fromJson(o: JSONObject, idx: Int): TransferQueueItem = TransferQueueItem(
            itemId = o.optString("item_id", "item_$idx"),
            url = o.optString("url"),
            title = if (o.isNull("title")) null else o.optString("title"),
            mode = o.optString("mode", "auto"),
            outputFormat = if (o.isNull("output_format")) null else o.optString("output_format"),
            qualityHint = if (o.isNull("quality_hint")) null else o.optString("quality_hint"),
            destinationHint = if (o.isNull("destination_hint")) null else o.optString("destination_hint"),
            collectionName = if (o.isNull("collection_name")) null else o.optString("collection_name"),
            clientCategoryHint = if (o.isNull("client_category_hint")) null else o.optString("client_category_hint"),
        )
    }
}

enum class TransferStatus(val wire: String, val label: String) {
    SENDING("sending", "Sending"),
    RECEIVED("received", "Received"),
    AWAITING_APPROVAL("awaiting_approval", "Awaiting approval"),
    ACCEPTED("accepted", "Accepted"),
    REJECTED("rejected", "Rejected"),
    FAILED("failed", "Failed"),
    DEVICE_DISCONNECTED("device_disconnected", "Device disconnected"),
    ;

    companion object {
        fun fromWire(value: String): TransferStatus =
            entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

data class TransferRecord(
    val transferId: String,
    val direction: String,
    val peerDeviceId: String,
    val peerDeviceName: String,
    val status: TransferStatus,
    val items: List<TransferQueueItem>,
    val itemCount: Int,
    val createdAt: String,
    val updatedAt: String,
    val message: String? = null,
    val queuedCount: Int? = null,
)

data class DeviceConnectSnapshot(
    val enabled: Boolean = false,
    val running: Boolean = false,
    val deviceId: String = "",
    val deviceName: String = "",
    val fingerprint: String = "",
    val port: Int = 0,
    val pinConfigured: Boolean = false,
    val autoAcceptPairing: Boolean = false,
    val lastError: String? = null,
    val discoveredDevices: List<DiscoveredDevice> = emptyList(),
    val pairedDevices: List<PairedDeviceView> = emptyList(),
    val pendingPairings: List<PendingPairingRequest> = emptyList(),
    val incomingTransfers: List<TransferRecord> = emptyList(),
    val outgoingTransfers: List<TransferRecord> = emptyList(),
)

fun List<TransferQueueItem>.toJsonArray(): JSONArray =
    JSONArray().apply { forEach { put(it.toJson()) } }
