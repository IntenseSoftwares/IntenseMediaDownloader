package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import android.graphics.BitmapFactory
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.net.URI
import java.util.concurrent.TimeUnit
import kotlin.coroutines.cancellation.CancellationException

enum class SocialMediaKind { IMAGE, VIDEO }

enum class SocialFilterCategory(val key: String, val label: String) {
    IMAGE("image", "Images"),
    VIDEO("video", "Videos"),
    GIF("gif", "GIFs"),
}

object SocialPreviewFilter {
    fun categoryOf(item: SocialMediaItem): SocialFilterCategory {
        val ext = item.extension.trim().lowercase()
        val mime = item.mimeType.trim().lowercase()
        if (ext == "gif" || mime == "image/gif") return SocialFilterCategory.GIF
        return if (item.kind == SocialMediaKind.VIDEO || mime.startsWith("video/")) {
            SocialFilterCategory.VIDEO
        } else {
            SocialFilterCategory.IMAGE
        }
    }

    fun availableCounts(items: List<SocialMediaItem>): List<Pair<SocialFilterCategory, Int>> {
        val counts = linkedMapOf<SocialFilterCategory, Int>()
        for (item in items) {
            val cat = categoryOf(item)
            counts[cat] = (counts[cat] ?: 0) + 1
        }
        return SocialFilterCategory.entries.mapNotNull { cat -> counts[cat]?.takeIf { it > 0 }?.let { cat to it } }
    }

    fun matches(item: SocialMediaItem, activeCategories: Set<SocialFilterCategory>): Boolean =
        activeCategories.isEmpty() || categoryOf(item) in activeCategories

    fun resolveQueueHint(selectedItems: List<SocialMediaItem>): Pair<String, String?> {
        if (selectedItems.isEmpty()) return "auto" to null
        val cats = selectedItems.map { categoryOf(it) }.toSet()
        return when {
            cats == setOf(SocialFilterCategory.VIDEO) -> "video" to null
            cats.none { it == SocialFilterCategory.VIDEO } -> "auto" to "images_only"
            else -> "auto" to null
        }
    }
}

enum class SocialExtractState {
    READY,
    LOGIN_REQUIRED,
    RATE_LIMITED,
    CHALLENGE,
    UNAVAILABLE,
}

data class SocialMediaItem(
    val index: Int,
    val id: String,
    val kind: SocialMediaKind,
    val mediaUrl: String,
    val thumbnailUrl: String?,
    val width: Int?,
    val height: Int?,
    val extension: String,
    val mimeType: String,
    val filenameHint: String,
    val permalink: String,
)

data class SocialPostResult(
    val state: SocialExtractState,
    val route: RouteKind,
    val postId: String,
    val permalink: String,
    val author: String?,
    val caption: String?,
    val items: List<SocialMediaItem>,
    val errorMessage: String? = null,
)

/**
 * Clean-room public-first extractor for Instagram, Threads, and Facebook images, carousels,
 * albums, and videos.
 * - Resolves anonymously first with standard browser navigation headers (no login-wall or DRM bypass).
 * - Preserves JPEG/PNG/WebP images directly in Auto mode instead of forcing them through yt-dlp video flags.
 * - Rejects HTML/JSON error pages, tracking pixels, generic logos, and avatar icons via magic bytes.
 * - Refreshes expiring signed CDN URLs from the original source permalink on download/retry.
 */
object SocialMediaExtractor {
    private const val MAX_HTML_BYTES = 5 * 1024 * 1024
    private const val MAX_MEDIA_BYTES = 120L * 1024L * 1024L
    private const val BROWSER_UA =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

    private val client = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .followRedirects(true)
        .addNetworkInterceptor { chain ->
            val req = chain.request()
            if (!DirectAudioMetadata.isPublicAddress(req.url.host)) {
                throw java.io.IOException("Blocked non-public media host.")
            }
            chain.proceed(req)
        }
        .build()

    fun isSocialImageCapableRoute(route: RouteKind): Boolean =
        route == RouteKind.INSTAGRAM || route == RouteKind.THREADS || route == RouteKind.FACEBOOK

    fun extractInstagramShortcode(rawUrl: String): String? {
        val m = Regex("""instagram\.com/(?:[^/]+/)?(?:p|reel|reels|tv|share/p|share/reel|share)/([A-Za-z0-9_-]{5,40})""", RegexOption.IGNORE_CASE)
            .find(rawUrl)
        return m?.groupValues?.get(1)
    }

    fun extractThreadsPostCode(rawUrl: String): String? {
        val m = Regex("""threads\.(?:net|com)/(?:@[^/]+/post|t|share)/([A-Za-z0-9_-]{5,40})""", RegexOption.IGNORE_CASE)
            .find(rawUrl)
        return m?.groupValues?.get(1)
    }

    fun extractFacebookPostId(rawUrl: String): String {
        val qMatch = Regex("""(?:fbid|story_fbid|v)=(\d{5,25})""").find(rawUrl)
        if (qMatch != null) return qMatch.groupValues[1]
        val pMatch = Regex("""/(?:reel|videos|posts)/(\d{5,25})""").find(rawUrl)
        if (pMatch != null) return pMatch.groupValues[1]
        return rawUrl.hashCode().toUInt().toString(16)
    }

    fun isGenericOrAvatarUrl(raw: String): Boolean {
        val low = raw.trim().lowercase()
        if (low.isEmpty() || (!low.startsWith("http://") && !low.startsWith("https://"))) return true
        val blocked = listOf(
            "static.cdninstagram.com/rsrc.php",
            "static.xx.fbcdn.net/rsrc.php",
            "/profile_images/",
            "/profile_banners/",
            "profile_pic",
            "s150x150",
            "s100x100",
            "c0.0.150.150",
            "favicon",
            "emoji",
            "safe_image.php",
            "pixel",
            "1x1",
        )
        return blocked.any { low.contains(it) } || low.endsWith(".svg") || low.endsWith(".ico")
    }

    /** Detects real raster image format from file magic bytes (never trusts extension or Content-Type alone). */
    fun detectImageFormatFromMagic(bytes: ByteArray): Pair<String, String>? {
        if (bytes.size < 12) return null
        val b0 = bytes[0].toInt() and 0xFF
        val b1 = bytes[1].toInt() and 0xFF
        val b2 = bytes[2].toInt() and 0xFF
        val b3 = bytes[3].toInt() and 0xFF
        // JPEG: FF D8 FF
        if (b0 == 0xFF && b1 == 0xD8 && b2 == 0xFF) return "jpg" to "image/jpeg"
        // PNG: 89 50 4E 47
        if (b0 == 0x89 && b1 == 0x50 && b2 == 0x4E && b3 == 0x47) return "png" to "image/png"
        // GIF: GIF8
        if (b0 == 0x47 && b1 == 0x49 && b2 == 0x46 && b3 == 0x38) return "gif" to "image/gif"
        // WebP: RIFF....WEBP
        if (b0 == 0x52 && b1 == 0x49 && b2 == 0x46 && b3 == 0x46 &&
            bytes[8].toInt() == 'W'.code && bytes[9].toInt() == 'E'.code &&
            bytes[10].toInt() == 'B'.code && bytes[11].toInt() == 'P'.code
        ) {
            return "webp" to "image/webp"
        }
        return null
    }

    fun looksLikeHtmlOrJsonError(bytes: ByteArray, contentType: String?): Boolean {
        val ct = contentType?.substringBefore(';')?.trim()?.lowercase().orEmpty()
        if (ct.contains("text/html") || ct.contains("application/json") || ct.contains("text/plain")) return true
        val head = String(bytes, 0, minOf(bytes.size, 64), Charsets.UTF_8).trimStart().lowercase()
        return head.startsWith("<!doctype") || head.startsWith("<html") || head.startsWith("{") || head.startsWith("[")
    }

    fun resolvePublic(rawUrl: String): SocialPostResult {
        val route = UrlClassifier.classify(rawUrl)
        if (!isSocialImageCapableRoute(route)) {
            return SocialPostResult(
                SocialExtractState.UNAVAILABLE,
                route,
                "",
                rawUrl,
                null,
                null,
                emptyList(),
                "Not a supported social media link.",
            )
        }
        return when (route) {
            RouteKind.INSTAGRAM -> resolveInstagramPublic(rawUrl)
            RouteKind.THREADS -> resolveThreadsPublic(rawUrl)
            RouteKind.FACEBOOK -> resolveFacebookPublic(rawUrl)
            else -> SocialPostResult(SocialExtractState.UNAVAILABLE, route, "", rawUrl, null, null, emptyList())
        }
    }

    private fun fetchHtml(url: String, referer: String, iframe: Boolean = false): Triple<Int, String, String> {
        val req = Request.Builder()
            .url(url)
            .header("User-Agent", BROWSER_UA)
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Referer", referer)
            .header("Sec-Fetch-Dest", if (iframe) "iframe" else "document")
            .header("Sec-Fetch-Mode", "navigate")
            .build()
        client.newCall(req).execute().use { resp ->
            val finalUrl = resp.request.url.toString()
            val body = resp.body ?: return Triple(resp.code, finalUrl, "")
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16 * 1024)
            var total = 0
            body.byteStream().use { ins ->
                while (true) {
                    val n = ins.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > MAX_HTML_BYTES) break
                    out.write(buf, 0, n)
                }
            }
            return Triple(resp.code, finalUrl, String(out.toByteArray(), Charsets.UTF_8))
        }
    }

    private fun classifyHttpBlock(code: Int, finalUrl: String, html: String): SocialExtractState? {
        if (code == 429) return SocialExtractState.RATE_LIMITED
        if (code == 401) return SocialExtractState.LOGIN_REQUIRED
        val lowUrl = finalUrl.lowercase()
        val lowHtml = html.lowercase()
        if (lowUrl.contains("/accounts/login") || lowUrl.contains("/login.php") || lowUrl.contains("/login/")) {
            return SocialExtractState.LOGIN_REQUIRED
        }
        if (lowHtml.contains("checkpoint") || lowHtml.contains("challenge") || lowHtml.contains("captcha")) {
            if (!lowHtml.contains("og:image") && !lowHtml.contains("edge_sidecar_to_children")) {
                return SocialExtractState.CHALLENGE
            }
        }
        if (code == 403 || code == 404 || code >= 500) return SocialExtractState.UNAVAILABLE
        return null
    }

    private fun resolveInstagramPublic(rawUrl: String): SocialPostResult {
        val code = extractInstagramShortcode(rawUrl)
            ?: return SocialPostResult(
                SocialExtractState.UNAVAILABLE, RouteKind.INSTAGRAM, "", rawUrl, null, null, emptyList(),
                "Could not identify an Instagram post or reel code.",
            )
        // 1. Public embed page (cleanest source for single images, carousels, and videos)
        val embedUrl = "https://www.instagram.com/p/$code/embed/captioned/"
        val embedRes = runCatching { fetchHtml(embedUrl, "https://www.instagram.com/", iframe = true) }.getOrNull()
        if (embedRes != null) {
            val (status, finalUrl, html) = embedRes
            if (status == 429) {
                return SocialPostResult(
                    SocialExtractState.RATE_LIMITED, RouteKind.INSTAGRAM, code, rawUrl, null, null, emptyList(),
                    "Instagram temporarily rate-limited requests (HTTP 429). Wait and retry later.",
                )
            }
            if (status in 200..299 && html.isNotBlank()) {
                val parsed = parseInstagramEmbedHtml(html, code, rawUrl)
                if (parsed != null && parsed.items.isNotEmpty()) return parsed
            }
            classifyHttpBlock(status, finalUrl, html)?.let { blocked ->
                if (blocked == SocialExtractState.CHALLENGE || blocked == SocialExtractState.RATE_LIMITED) {
                    return SocialPostResult(blocked, RouteKind.INSTAGRAM, code, rawUrl, null, null, emptyList(), stateMessage(blocked, "Instagram"))
                }
            }
        }

        // 2. Canonical public page fallback (Open Graph / embedded JSON)
        val pageRes = runCatching { fetchHtml(rawUrl, "https://www.instagram.com/") }.getOrNull()
            ?: return SocialPostResult(
                SocialExtractState.UNAVAILABLE, RouteKind.INSTAGRAM, code, rawUrl, null, null, emptyList(),
                "Network error reaching Instagram.",
            )
        val (status, finalUrl, html) = pageRes
        val parsed = parseGenericSocialHtml(html, RouteKind.INSTAGRAM, code, rawUrl)
        if (parsed.items.isNotEmpty()) return parsed
        val st = classifyHttpBlock(status, finalUrl, html) ?: SocialExtractState.UNAVAILABLE
        return parsed.copy(state = st, errorMessage = stateMessage(st, "Instagram"))
    }

    private fun resolveThreadsPublic(rawUrl: String): SocialPostResult {
        val code = extractThreadsPostCode(rawUrl)
            ?: return SocialPostResult(
                SocialExtractState.UNAVAILABLE, RouteKind.THREADS, "", rawUrl, null, null, emptyList(),
                "Could not identify a Threads post ID.",
            )
        val pageRes = runCatching { fetchHtml(rawUrl, "https://www.threads.com/") }.getOrNull()
            ?: return SocialPostResult(
                SocialExtractState.UNAVAILABLE, RouteKind.THREADS, code, rawUrl, null, null, emptyList(),
                "Network error reaching Threads.",
            )
        val (status, finalUrl, html) = pageRes
        if (status == 429) {
            return SocialPostResult(
                SocialExtractState.RATE_LIMITED, RouteKind.THREADS, code, rawUrl, null, null, emptyList(),
                stateMessage(SocialExtractState.RATE_LIMITED, "Threads"),
            )
        }
        val parsed = parseThreadsHtml(html, code, rawUrl)
        if (parsed != null && parsed.items.isNotEmpty()) return parsed
        val fallback = parseGenericSocialHtml(html, RouteKind.THREADS, code, rawUrl)
        if (fallback.items.isNotEmpty()) return fallback
        val st = classifyHttpBlock(status, finalUrl, html) ?: SocialExtractState.UNAVAILABLE
        return fallback.copy(state = st, errorMessage = stateMessage(st, "Threads"))
    }

    private fun resolveFacebookPublic(rawUrl: String): SocialPostResult {
        val id = extractFacebookPostId(rawUrl)
        val pageRes = runCatching { fetchHtml(rawUrl, "https://www.facebook.com/") }.getOrNull()
            ?: return SocialPostResult(
                SocialExtractState.UNAVAILABLE, RouteKind.FACEBOOK, id, rawUrl, null, null, emptyList(),
                "Network error reaching Facebook.",
            )
        val (status, finalUrl, html) = pageRes
        if (status == 429) {
            return SocialPostResult(
                SocialExtractState.RATE_LIMITED, RouteKind.FACEBOOK, id, rawUrl, null, null, emptyList(),
                stateMessage(SocialExtractState.RATE_LIMITED, "Facebook"),
            )
        }
        val parsed = parseFacebookHtml(html, id, rawUrl)
        if (parsed != null && parsed.items.isNotEmpty()) return parsed
        val fallback = parseGenericSocialHtml(html, RouteKind.FACEBOOK, id, rawUrl)
        if (fallback.items.isNotEmpty()) return fallback
        val st = classifyHttpBlock(status, finalUrl, html) ?: SocialExtractState.UNAVAILABLE
        return fallback.copy(state = st, errorMessage = stateMessage(st, "Facebook"))
    }

    internal fun parseInstagramEmbedHtml(html: String, postId: String, permalink: String): SocialPostResult? {
        val marker = "\"init\",[],["
        var offset = 0
        while (true) {
            val rel = html.indexOf(marker, offset)
            if (rel < 0) break
            val start = rel + marker.length
            val jsonSlice = sliceBalancedObject(html, start)
            if (jsonSlice != null) {
                val obj = runCatching { JSONObject(jsonSlice) }.getOrNull()
                val ctxVal = obj?.opt("contextJSON")
                if (ctxVal is String) {
                    val ctx = runCatching { JSONObject(ctxVal) }.getOrNull()
                    if (ctx != null) {
                        val mediaNode = ctx.optJSONObject("gql_data")?.optJSONObject("shortcode_media")
                            ?: ctx.optJSONObject("gql_data")?.optJSONObject("xdt_shortcode_media")
                            ?: ctx.optJSONObject("media")
                            ?: ctx
                        val result = parseMediaObject(mediaNode, RouteKind.INSTAGRAM, postId, permalink)
                        if (result.items.isNotEmpty()) return result
                    }
                }
            }
            offset = start
        }
        return null
    }

    internal fun parseThreadsHtml(html: String, postId: String, permalink: String): SocialPostResult? {
        val scriptRe = Regex("""<script[^>]*data-sjs[^>]*>([\s\S]*?)</script>""", RegexOption.IGNORE_CASE)
        for (m in scriptRe.findAll(html)) {
            val txt = m.groupValues[1].trim()
            if (txt.length < 40 || !txt.contains(postId)) continue
            val root = runCatching { JSONObject(txt) }.getOrNull() ?: continue
            val node = findJsonByCode(root, postId, 0) ?: continue
            val res = parseMediaObject(node, RouteKind.THREADS, postId, permalink)
            if (res.items.isNotEmpty()) return res
        }
        return null
    }

    internal fun parseFacebookHtml(html: String, postId: String, permalink: String): SocialPostResult? {
        val scriptRe = Regex("""<script[^>]*type=["']application/json["'][^>]*>([\s\S]*?)</script>""", RegexOption.IGNORE_CASE)
        val items = mutableListOf<SocialMediaItem>()
        val seen = mutableSetOf<String>()
        for (m in scriptRe.findAll(html)) {
            val txt = m.groupValues[1].trim()
            if (!txt.contains("all_subattachments") && !txt.contains("playable_url") && !txt.contains("node_v2")) continue
            val root = runCatching { JSONObject(txt) }.getOrNull() ?: continue
            collectFacebookMedia(root, postId, permalink, items, seen, 0)
            if (items.isNotEmpty()) {
                return SocialPostResult(
                    SocialExtractState.READY,
                    RouteKind.FACEBOOK,
                    postId,
                    permalink,
                    null,
                    extractMeta(html, "og:description"),
                    items,
                )
            }
        }
        return null
    }

    private fun collectFacebookMedia(
        node: Any?,
        postId: String,
        permalink: String,
        out: MutableList<SocialMediaItem>,
        seen: MutableSet<String>,
        depth: Int,
    ) {
        if (depth > 24 || out.size >= 50) return
        when (node) {
            is JSONObject -> {
                // Multi-photo album (`all_subattachments.nodes`)
                node.optJSONObject("all_subattachments")?.optJSONArray("nodes")?.let { arr ->
                    for (i in 0 until arr.length()) {
                        val sub = arr.optJSONObject(i) ?: continue
                        val media = sub.optJSONObject("media") ?: sub
                        val imgObj = media.optJSONObject("image") ?: media.optJSONObject("photo_image")
                        val uri = imgObj?.optString("uri")?.takeIf { it.startsWith("http") && !isGenericOrAvatarUrl(it) }
                        if (uri != null && seen.add(uri)) {
                            val w = imgObj.optInt("width", 0).takeIf { it > 0 }
                            val h = imgObj.optInt("height", 0).takeIf { it > 0 }
                            val ext = inferExt(uri, "jpg")
                            out.add(
                                SocialMediaItem(
                                    index = out.size + 1,
                                    id = "${postId}_${out.size + 1}",
                                    kind = SocialMediaKind.IMAGE,
                                    mediaUrl = uri,
                                    thumbnailUrl = uri,
                                    width = w,
                                    height = h,
                                    extension = ext,
                                    mimeType = extToMime(ext),
                                    filenameHint = "facebook_${postId}_${out.size + 1}.$ext",
                                    permalink = permalink,
                                ),
                            )
                        }
                    }
                    if (out.isNotEmpty()) return
                }
                // Single playable video
                val vidUrl = node.optString("browser_native_hd_url").takeIf { it.startsWith("http") }
                    ?: node.optString("playable_url_quality_hd").takeIf { it.startsWith("http") }
                    ?: node.optString("browser_native_sd_url").takeIf { it.startsWith("http") }
                    ?: node.optString("playable_url").takeIf { it.startsWith("http") }
                if (vidUrl != null && !isGenericOrAvatarUrl(vidUrl) && seen.add(vidUrl)) {
                    out.add(
                        SocialMediaItem(
                            index = out.size + 1,
                            id = "${postId}_${out.size + 1}",
                            kind = SocialMediaKind.VIDEO,
                            mediaUrl = vidUrl,
                            thumbnailUrl = node.optJSONObject("preferred_thumbnail")?.optJSONObject("image")?.optString("uri"),
                            width = node.optInt("width", 0).takeIf { it > 0 },
                            height = node.optInt("height", 0).takeIf { it > 0 },
                            extension = "mp4",
                            mimeType = "video/mp4",
                            filenameHint = "facebook_${postId}_${out.size + 1}.mp4",
                            permalink = permalink,
                        ),
                    )
                    return
                }
                val keys = node.keys()
                while (keys.hasNext()) {
                    collectFacebookMedia(node.opt(keys.next()), postId, permalink, out, seen, depth + 1)
                }
            }
            is JSONArray -> {
                for (i in 0 until node.length()) {
                    collectFacebookMedia(node.opt(i), postId, permalink, out, seen, depth + 1)
                }
            }
        }
    }

    internal fun parseMediaObject(
        obj: JSONObject,
        route: RouteKind,
        postId: String,
        permalink: String,
    ): SocialPostResult {
        val items = mutableListOf<SocialMediaItem>()
        val seen = mutableSetOf<String>()
        val owner = obj.optJSONObject("owner") ?: obj.optJSONObject("user")
        val author = owner?.optString("username")?.takeIf { it.isNotBlank() }
            ?: owner?.optString("full_name")?.takeIf { it.isNotBlank() }
        val caption = obj.optJSONObject("edge_media_to_caption")?.optJSONArray("edges")
            ?.optJSONObject(0)?.optJSONObject("node")?.optString("text")?.takeIf { it.isNotBlank() }
            ?: obj.optJSONObject("caption")?.optString("text")?.takeIf { it.isNotBlank() }

        val sidecarEdges = obj.optJSONObject("edge_sidecar_to_children")?.optJSONArray("edges")
        val carousel = obj.optJSONArray("carousel_media")
        when {
            sidecarEdges != null && sidecarEdges.length() > 0 -> {
                for (i in 0 until sidecarEdges.length()) {
                    val node = sidecarEdges.optJSONObject(i)?.optJSONObject("node") ?: continue
                    addItemFromNode(node, route, postId, author, permalink, items, seen)
                }
            }
            carousel != null && carousel.length() > 0 -> {
                for (i in 0 until carousel.length()) {
                    val node = carousel.optJSONObject(i) ?: continue
                    addItemFromNode(node, route, postId, author, permalink, items, seen)
                }
            }
            else -> addItemFromNode(obj, route, postId, author, permalink, items, seen)
        }
        return SocialPostResult(
            state = if (items.isNotEmpty()) SocialExtractState.READY else SocialExtractState.UNAVAILABLE,
            route = route,
            postId = postId,
            permalink = permalink,
            author = author,
            caption = caption,
            items = items,
        )
    }

    private fun addItemFromNode(
        node: JSONObject,
        route: RouteKind,
        postId: String,
        author: String?,
        permalink: String,
        out: MutableList<SocialMediaItem>,
        seen: MutableSet<String>,
    ) {
        val isVideo = node.optBoolean("is_video", false) ||
            node.optInt("media_type", 0) == 2 ||
            node.optString("video_url").startsWith("http") ||
            (node.optJSONArray("video_versions")?.length() ?: 0) > 0
        val bestImage = bestImageCandidate(node)
        val slug = (author ?: route.wire).replace(Regex("""[^A-Za-z0-9_.-]"""), "_").take(32)
        if (isVideo) {
            val vUrl = node.optString("video_url").takeIf { it.startsWith("http") }
                ?: node.optJSONArray("video_versions")?.let { arr ->
                    (0 until arr.length()).mapNotNull { arr.optJSONObject(it) }
                        .maxByOrNull { it.optInt("width", 0) * it.optInt("height", 0) }
                        ?.optString("url")
                }?.takeIf { it.startsWith("http") }
            if (vUrl != null && !isGenericOrAvatarUrl(vUrl) && seen.add(vUrl)) {
                val w = node.optInt("original_width", node.optJSONObject("dimensions")?.optInt("width", 0) ?: 0).takeIf { it > 0 }
                val h = node.optInt("original_height", node.optJSONObject("dimensions")?.optInt("height", 0) ?: 0).takeIf { it > 0 }
                out.add(
                    SocialMediaItem(
                        index = out.size + 1,
                        id = node.optString("id").ifBlank { "${postId}_${out.size + 1}" },
                        kind = SocialMediaKind.VIDEO,
                        mediaUrl = vUrl,
                        thumbnailUrl = bestImage?.first,
                        width = w,
                        height = h,
                        extension = "mp4",
                        mimeType = "video/mp4",
                        filenameHint = "${slug}_${postId}_${out.size + 1}.mp4",
                        permalink = permalink,
                    ),
                )
            }
            return
        }
        val (imgUrl, w, h) = bestImage ?: return
        if (isGenericOrAvatarUrl(imgUrl) || !seen.add(imgUrl)) return
        val ext = inferExt(imgUrl, "jpg")
        out.add(
            SocialMediaItem(
                index = out.size + 1,
                id = node.optString("id").ifBlank { "${postId}_${out.size + 1}" },
                kind = SocialMediaKind.IMAGE,
                mediaUrl = imgUrl,
                thumbnailUrl = imgUrl,
                width = w,
                height = h,
                extension = ext,
                mimeType = extToMime(ext),
                filenameHint = "${slug}_${postId}_${out.size + 1}.$ext",
                permalink = permalink,
            ),
        )
    }

    internal fun bestImageCandidate(obj: JSONObject): Triple<String, Int?, Int?>? {
        val candidates = mutableListOf<Triple<String, Int, Int>>()
        obj.optJSONObject("image_versions2")?.optJSONArray("candidates")?.let { arr ->
            for (i in 0 until arr.length()) {
                val c = arr.optJSONObject(i) ?: continue
                val u = c.optString("url")
                if (u.startsWith("http") && !isGenericOrAvatarUrl(u)) {
                    candidates.add(Triple(u, c.optInt("width", 0), c.optInt("height", 0)))
                }
            }
        }
        obj.optJSONArray("display_resources")?.let { arr ->
            for (i in 0 until arr.length()) {
                val c = arr.optJSONObject(i) ?: continue
                val u = c.optString("src")
                if (u.startsWith("http") && !isGenericOrAvatarUrl(u)) {
                    candidates.add(Triple(u, c.optInt("config_width", 0), c.optInt("config_height", 0)))
                }
            }
        }
        if (candidates.isNotEmpty()) {
            val best = candidates.maxBy { it.second.toLong() * it.third.toLong() }
            return Triple(best.first, best.second.takeIf { it > 0 }, best.third.takeIf { it > 0 })
        }
        val direct = obj.optString("display_url").takeIf { it.startsWith("http") && !isGenericOrAvatarUrl(it) }
            ?: obj.optString("thumbnail_src").takeIf { it.startsWith("http") && !isGenericOrAvatarUrl(it) }
            ?: return null
        val d = obj.optJSONObject("dimensions")
        return Triple(direct, d?.optInt("width", 0)?.takeIf { it > 0 }, d?.optInt("height", 0)?.takeIf { it > 0 })
    }

    internal fun parseGenericSocialHtml(html: String, route: RouteKind, postId: String, permalink: String): SocialPostResult {
        val ogType = extractMeta(html, "og:type")?.lowercase().orEmpty()
        val ogVideo = extractMeta(html, "og:video:secure_url") ?: extractMeta(html, "og:video")
        val ogImage = extractMeta(html, "og:image:secure_url") ?: extractMeta(html, "og:image")
        val desc = extractMeta(html, "og:description")
        val items = mutableListOf<SocialMediaItem>()
        if (!ogVideo.isNullOrBlank() && ogVideo.startsWith("http") && !isGenericOrAvatarUrl(ogVideo)) {
            items.add(
                SocialMediaItem(
                    index = 1,
                    id = "${postId}_1",
                    kind = SocialMediaKind.VIDEO,
                    mediaUrl = ogVideo,
                    thumbnailUrl = ogImage?.takeIf { !isGenericOrAvatarUrl(it) },
                    width = null,
                    height = null,
                    extension = "mp4",
                    mimeType = "video/mp4",
                    filenameHint = "${route.wire}_${postId}_1.mp4",
                    permalink = permalink,
                ),
            )
        } else if (!ogType.contains("video") && !ogImage.isNullOrBlank() && ogImage.startsWith("http") && !isGenericOrAvatarUrl(ogImage)) {
            val ext = inferExt(ogImage, "jpg")
            items.add(
                SocialMediaItem(
                    index = 1,
                    id = "${postId}_1",
                    kind = SocialMediaKind.IMAGE,
                    mediaUrl = ogImage,
                    thumbnailUrl = ogImage,
                    width = null,
                    height = null,
                    extension = ext,
                    mimeType = extToMime(ext),
                    filenameHint = "${route.wire}_${postId}_1.$ext",
                    permalink = permalink,
                ),
            )
        }
        return SocialPostResult(
            state = if (items.isNotEmpty()) SocialExtractState.READY else SocialExtractState.UNAVAILABLE,
            route = route,
            postId = postId,
            permalink = permalink,
            author = null,
            caption = desc,
            items = items,
        )
    }

    fun downloadAndValidateItem(
        context: Context,
        jobId: String,
        item: SocialMediaItem,
        isCancelled: () -> Boolean,
        onProgress: (Int) -> Unit,
    ): PublishedMedia {
        val tempDir = MediaStorageHelper.tempWorkDir(context, "${jobId}_${item.index}")
        val firstTry = runCatching { fetchAndVerifyMedia(tempDir, item, isCancelled, onProgress) }
        if (firstTry.isSuccess) {
            val (file, ext, mime) = firstTry.getOrThrow()
            try {
                val baseName = item.filenameHint.substringBeforeLast('.') + ".$ext"
                return MediaStorageHelper.publishFile(
                    context = context,
                    sourceFile = file,
                    subfolder = MediaStorageHelper.categoryFolder(UrlClassifier.classify(item.permalink)),
                    preferredName = baseName,
                    mimeHint = mime,
                )
            } finally {
                runCatching { tempDir.deleteRecursively() }
            }
        }
        // Expired signed CDN URL -> refresh once from source permalink!
        val err = firstTry.exceptionOrNull()
        if (err is CancellationException) {
            runCatching { tempDir.deleteRecursively() }
            throw err
        }
        val refreshed = resolvePublic(item.permalink)
        val freshItem = refreshed.items.firstOrNull { it.id == item.id }
            ?: refreshed.items.getOrNull(item.index - 1)
            ?: run {
                runCatching { tempDir.deleteRecursively() }
                throw (err ?: IllegalStateException("Could not refresh expired media URL."))
            }
        try {
            val (file, ext, mime) = fetchAndVerifyMedia(tempDir, freshItem, isCancelled, onProgress)
            val baseName = freshItem.filenameHint.substringBeforeLast('.') + ".$ext"
            return MediaStorageHelper.publishFile(
                context = context,
                sourceFile = file,
                subfolder = MediaStorageHelper.categoryFolder(refreshed.route),
                preferredName = baseName,
                mimeHint = mime,
            )
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    private fun fetchAndVerifyMedia(
        tempDir: File,
        item: SocialMediaItem,
        isCancelled: () -> Boolean,
        onProgress: (Int) -> Unit,
    ): Triple<File, String, String> {
        val req = Request.Builder()
            .url(item.mediaUrl)
            .header("User-Agent", BROWSER_UA)
            .header("Accept", if (item.kind == SocialMediaKind.IMAGE) "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8" else "video/mp4,*/*;q=0.8")
            .build()
        client.newCall(req).execute().use { resp ->
            check(resp.isSuccessful) { "Media host returned HTTP ${resp.code}." }
            val ct = resp.header("Content-Type")
            val body = resp.body ?: error("Empty media response.")
            val total = body.contentLength()
            val outFile = File(tempDir, "item_${item.index}.bin")
            var written = 0L
            body.byteStream().use { ins ->
                FileOutputStream(outFile).use { out ->
                    val buf = ByteArray(16 * 1024)
                    while (true) {
                        if (isCancelled()) throw CancellationException("Cancelled.")
                        val n = ins.read(buf)
                        if (n < 0) break
                        written += n
                        check(written <= MAX_MEDIA_BYTES) { "Media file exceeded 120 MB limit." }
                        out.write(buf, 0, n)
                        if (total > 0L) onProgress(((written * 95L) / total).toInt().coerceIn(0, 95))
                    }
                }
            }
            check(written > 64L) { "Downloaded file was empty or too small." }
            val head = outFile.inputStream().use { ins ->
                val b = ByteArray(minOf(128, written.toInt()))
                ins.read(b)
                b
            }
            check(!looksLikeHtmlOrJsonError(head, ct)) {
                "Media host returned HTML/JSON instead of a valid media file."
            }
            if (item.kind == SocialMediaKind.IMAGE) {
                val (realExt, realMime) = detectImageFormatFromMagic(head)
                    ?: error("Downloaded image failed magic-byte validation.")
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeFile(outFile.absolutePath, bounds)
                check(bounds.outWidth >= 32 && bounds.outHeight >= 32) {
                    "Downloaded image is too small or corrupt (${bounds.outWidth}×${bounds.outHeight})."
                }
                return Triple(outFile, realExt, realMime)
            }
            return Triple(outFile, "mp4", "video/mp4")
        }
    }

    private fun extractMeta(html: String, key: String): String? {
        val re = Regex("""<meta[^>]+(?:property|name)=["']${Regex.escape(key)}["'][^>]+content=["']([^"']+)["']""", RegexOption.IGNORE_CASE)
        val re2 = Regex("""<meta[^>]+content=["']([^"']+)["'][^>]+(?:property|name)=["']${Regex.escape(key)}["']""", RegexOption.IGNORE_CASE)
        val raw = re.find(html)?.groupValues?.get(1) ?: re2.find(html)?.groupValues?.get(1) ?: return null
        return raw.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").trim()
    }

    private fun findJsonByCode(node: Any?, code: String, depth: Int): JSONObject? {
        if (depth > 26) return null
        return when (node) {
            is JSONObject -> {
                if (node.optString("code") == code &&
                    (node.has("image_versions2") || node.has("video_versions") || node.has("carousel_media"))
                ) {
                    return node
                }
                val it = node.keys()
                while (it.hasNext()) {
                    findJsonByCode(node.opt(it.next()), code, depth + 1)?.let { return it }
                }
                null
            }
            is JSONArray -> {
                for (i in 0 until node.length()) {
                    findJsonByCode(node.opt(i), code, depth + 1)?.let { return it }
                }
                null
            }
            else -> null
        }
    }

    private fun sliceBalancedObject(input: String, fromIndex: Int): String? {
        val start = input.indexOf('{', fromIndex)
        if (start < 0) return null
        var depth = 0
        var inStr = false
        var esc = false
        for (i in start until input.length) {
            val ch = input[i]
            if (inStr) {
                if (esc) esc = false
                else if (ch == '\\') esc = true
                else if (ch == '"') inStr = false
                continue
            }
            when (ch) {
                '"' -> inStr = true
                '{' -> depth++
                '}' -> {
                    depth--
                    if (depth == 0) return input.substring(start, i + 1)
                }
            }
        }
        return null
    }

    private fun inferExt(url: String, fallback: String): String {
        val path = runCatching { URI(url).path.orEmpty().lowercase() }.getOrDefault(url.lowercase())
        return when {
            path.endsWith(".png") || url.contains("format=png", true) -> "png"
            path.endsWith(".webp") || url.contains("format=webp", true) -> "webp"
            path.endsWith(".gif") -> "gif"
            path.endsWith(".jpg") || path.endsWith(".jpeg") -> "jpg"
            else -> fallback
        }
    }

    private fun extToMime(ext: String): String = when (ext.lowercase()) {
        "png" -> "image/png"
        "webp" -> "image/webp"
        "gif" -> "image/gif"
        else -> "image/jpeg"
    }

    private fun stateMessage(state: SocialExtractState, platform: String): String = when (state) {
        SocialExtractState.LOGIN_REQUIRED -> "$platform requires sign-in to access this post. Private or login-gated content is not bypassed."
        SocialExtractState.RATE_LIMITED -> "$platform temporarily rate-limited requests (HTTP 429). Wait before retrying."
        SocialExtractState.CHALLENGE -> "$platform requested verification in a browser. Open the link in your browser and try again later."
        else -> "Could not extract downloadable public media from this $platform post."
    }
}
