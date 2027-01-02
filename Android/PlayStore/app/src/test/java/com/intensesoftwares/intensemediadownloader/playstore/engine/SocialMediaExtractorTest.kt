package com.intensesoftwares.intensemediadownloader.playstore.engine

import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import com.intensesoftwares.intensemediadownloader.playstore.ui.components.calculateInSampleSize
import com.intensesoftwares.intensemediadownloader.playstore.ui.components.clampCarouselIndex
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SocialMediaExtractorTest {
    @Test
    fun detectsImageMagicBytesAndRejectsHtmlOrJsonErrors() {
        val jpeg = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte(), 0, 16, 74, 70, 73, 70, 0, 1)
        assertEquals("jpg" to "image/jpeg", SocialMediaExtractor.detectImageFormatFromMagic(jpeg))
        assertFalse(SocialMediaExtractor.looksLikeHtmlOrJsonError(jpeg, "image/jpeg"))

        val png = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13)
        assertEquals("png" to "image/png", SocialMediaExtractor.detectImageFormatFromMagic(png))

        val gif = "GIF89a\u0001\u0000\u0001\u0000\u0000\u0000".toByteArray(Charsets.ISO_8859_1)
        assertEquals("gif" to "image/gif", SocialMediaExtractor.detectImageFormatFromMagic(gif))

        val webp = "RIFF\u0020\u0000\u0000\u0000WEBP".toByteArray(Charsets.ISO_8859_1)
        assertEquals("webp" to "image/webp", SocialMediaExtractor.detectImageFormatFromMagic(webp))

        val html = "<!DOCTYPE html><html><body>Login</body></html>".toByteArray(Charsets.UTF_8)
        assertNull(SocialMediaExtractor.detectImageFormatFromMagic(html))
        assertTrue(SocialMediaExtractor.looksLikeHtmlOrJsonError(html, "image/jpeg"))

        val json = """{"error":"expired"}""".toByteArray(Charsets.UTF_8)
        assertTrue(SocialMediaExtractor.looksLikeHtmlOrJsonError(json, "application/octet-stream"))
    }

    @Test
    fun extractsInstagramCarouselAndSelectsHighestResolution() {
        val json = JSONObject(
            """
            {
              "owner": {"username": "sample_artist"},
              "edge_sidecar_to_children": {
                "edges": [
                  {
                    "node": {
                      "id": "img1",
                      "is_video": false,
                      "display_resources": [
                        {"src": "https://scontent.cdninstagram.com/small.jpg", "config_width": 320, "config_height": 320},
                        {"src": "https://scontent.cdninstagram.com/orig.jpg", "config_width": 1080, "config_height": 1350}
                      ]
                    }
                  },
                  {
                    "node": {
                      "id": "img2",
                      "is_video": false,
                      "display_url": "https://scontent.cdninstagram.com/slide2.webp"
                    }
                  }
                ]
              }
            }
            """.trimIndent(),
        )
        val res = SocialMediaExtractor.parseMediaObject(json, RouteKind.INSTAGRAM, "AbC123", "https://www.instagram.com/p/AbC123/")
        assertEquals(SocialExtractState.READY, res.state)
        assertEquals(2, res.items.size)
        assertEquals("https://scontent.cdninstagram.com/orig.jpg", res.items[0].mediaUrl)
        assertEquals("webp", res.items[1].extension)
    }

    @Test
    fun parsesThreadsAndFacebookAlbumsAndHelpers() {
        val threadsHtml = """
            <html><body>
            <script type="application/json" data-sjs>
              {"post":{"code":"ThRd99","carousel_media":[
                {"id":"t1","media_type":1,"image_versions2":{"candidates":[
                  {"url":"https://scontent.cdninstagram.com/t_full.png","width":1440,"height":1800}
                ]}}
              ]}}
            </script>
            </body></html>
        """.trimIndent()
        val th = SocialMediaExtractor.parseThreadsHtml(threadsHtml, "ThRd99", "https://www.threads.com/@u/post/ThRd99")
        assertNotNull(th)
        assertEquals(1, th!!.items.size)
        assertEquals("png", th.items[0].extension)

        val fbHtml = """
            <html><body>
            <script type="application/json">
              {"node_v2":{"all_subattachments":{"nodes":[
                {"media":{"image":{"uri":"https://scontent.xx.fbcdn.net/fb1.jpg","width":2048,"height":1365}}}
              ]}}}
            </script>
            </body></html>
        """.trimIndent()
        val fb = SocialMediaExtractor.parseFacebookHtml(fbHtml, "123456789", "https://www.facebook.com/posts/123456789")
        assertNotNull(fb)
        assertEquals(1, fb!!.items.size)

        assertEquals(2, clampCarouselIndex(-1, 3))
        assertEquals(4, calculateInSampleSize(4000, 3000, 1440))
        assertTrue(YtDlpUpdateChecker.isVersionNewer("2026.03.17", "2026.02.01"))
        assertFalse(YtDlpUpdateChecker.isVersionNewer("2026.02.01", "2026.02.01"))
    }
}
