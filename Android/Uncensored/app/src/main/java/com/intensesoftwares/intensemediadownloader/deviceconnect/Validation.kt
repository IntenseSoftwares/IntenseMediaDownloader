package com.intensesoftwares.intensemediadownloader.deviceconnect

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.URI

object DcValidation {
    private val ALLOWED_FORMATS = setOf(
        "original", "mp3", "m4a", "aac", "opus", "flac", "wav",
        "mp4", "mkv", "webm", "jpg", "jpeg", "png", "webp", "pdf", "zip",
    )
    private val ALLOWED_MODES = setOf("audio", "video", "auto")

    fun isLocalNetworkIp(addr: InetAddress): Boolean {
        if (addr.isLoopbackAddress || addr.isLinkLocalAddress || addr.isSiteLocalAddress) return true
        if (addr is Inet6Address) {
            val b = addr.address
            // Unique local address fc00::/7
            return (b[0].toInt() and 0xfe) == 0xfc
        }
        if (addr is Inet4Address) {
            val b = addr.address.map { it.toInt() and 0xff }
            return b[0] == 10 || (b[0] == 172 && b[1] in 16..31) || (b[0] == 192 && b[1] == 168) ||
                (b[0] == 169 && b[1] == 254) || b[0] == 127
        }
        return false
    }

    fun validateDeviceName(raw: String): String {
        val clean = raw.filter { !it.isISOControl() }.trim().take(48)
        require(clean.isNotEmpty()) { "Device name cannot be empty." }
        return clean
    }

    fun validateDeviceId(raw: String): String {
        val id = raw.trim().uppercase()
        require(id.length in 8..40 && id.startsWith("IMD-") && id.all { it.isLetterOrDigit() || it == '-' }) {
            "Invalid device ID format."
        }
        return id
    }

    fun validatePin(raw: String): String {
        val pin = raw.trim()
        require(pin.length in 6..12 && pin.all { it.isDigit() }) {
            "Device PIN must be 6 to 12 digits."
        }
        require(!pin.all { it == pin[0] }) {
            "Avoid using all identical digits for the PIN."
        }
        return pin
    }

    fun validateUrl(raw: String): String {
        val u = raw.trim()
        require(u.isNotEmpty() && u.length <= DcProtocol.MAX_URL_LEN && u.none { it.isISOControl() }) {
            "Invalid URL."
        }
        val uri = URI(u)
        val scheme = uri.scheme?.lowercase()
        require(scheme == "http" || scheme == "https") { "Only http:// and https:// URLs are allowed." }
        require(!uri.host.isNullOrBlank()) { "URL must include a valid host." }
        return u
    }

    fun sanitizeDestinationHint(raw: String?): String? {
        val s = raw?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        require(s.length <= 120 && s.none { it.isISOControl() }) { "Invalid destination hint." }
        require(!s.startsWith("/") && !s.startsWith("\\") && !s.contains(":")) {
            "Destination hint must be relative."
        }
        val parts = s.replace("\\", "/").split("/").map { it.trim() }.filter { it.isNotEmpty() }
        require(parts.none { it == "." || it == ".." }) { "Path traversal rejected." }
        return parts.map { p -> p.filterNot { it in "<>:\"/\\|?*" }.take(48) }
            .filter { it.isNotEmpty() }
            .joinToString("/")
            .ifEmpty { null }
    }

    fun validateItems(items: List<TransferQueueItem>): List<TransferQueueItem> {
        require(items.isNotEmpty()) { "Transfer queue cannot be empty." }
        require(items.size <= DcProtocol.MAX_QUEUE_ITEMS) { "Too many items in transfer queue." }
        return items.mapIndexed { idx, it ->
            val mode = it.mode.trim().lowercase().let { m -> if (m in ALLOWED_MODES) m else "auto" }
            val fmt = it.outputFormat?.trim()?.lowercase()?.takeIf { f -> f in ALLOWED_FORMATS }
            TransferQueueItem(
                itemId = it.itemId.filter { !it.isISOControl() }.take(64).ifEmpty { "item_$idx" },
                url = validateUrl(it.url),
                title = it.title?.filter { !it.isISOControl() }?.trim()?.take(200)?.ifEmpty { null },
                mode = mode,
                outputFormat = fmt,
                qualityHint = it.qualityHint?.filter { !it.isISOControl() }?.trim()?.take(32)?.ifEmpty { null },
                destinationHint = sanitizeDestinationHint(it.destinationHint),
                collectionName = it.collectionName?.filter { !it.isISOControl() }?.trim()?.take(120)?.ifEmpty { null },
                clientCategoryHint = it.clientCategoryHint?.filter { !it.isISOControl() }?.trim()?.take(40)?.ifEmpty { null },
            )
        }
    }
}
