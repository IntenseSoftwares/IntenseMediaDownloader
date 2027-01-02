package com.intensesoftwares.intensemediadownloader.playstore.data

import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialFilterCategory
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialMediaItem
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialMediaKind
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialPreviewFilter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ResourceProfileAndFilterTest {
    @Test
    fun normalizesResourceProfilesSafely() {
        assertEquals("battery_saver", PlayStorePrefs.normalizeResourceProfile("eco"))
        assertEquals("battery_saver", PlayStorePrefs.normalizeResourceProfile("LOW_RESOURCE"))
        assertEquals("balanced", PlayStorePrefs.normalizeResourceProfile("unknown_value"))
        assertEquals("balanced", PlayStorePrefs.normalizeResourceProfile(null))
        assertEquals("performance", PlayStorePrefs.normalizeResourceProfile("Performance"))
        assertEquals("max_throughput", PlayStorePrefs.normalizeResourceProfile("max"))
        assertEquals("custom", PlayStorePrefs.normalizeResourceProfile("custom"))
    }

    @Test
    fun filtersMixedSocialItemsAndOmitsEmptyCategories() {
        val img = SocialMediaItem(0, "i1", SocialMediaKind.IMAGE, "https://example.com/1.jpg", null, 1080, 1080, "jpg", "image/jpeg", "1.jpg", "https://example.com/p/1")
        val gif = SocialMediaItem(1, "g1", SocialMediaKind.IMAGE, "https://example.com/2.gif", null, 500, 500, "gif", "image/gif", "2.gif", "https://example.com/p/1")
        val vid = SocialMediaItem(2, "v1", SocialMediaKind.VIDEO, "https://example.com/3.mp4", null, 1920, 1080, "mp4", "video/mp4", "3.mp4", "https://example.com/p/1")

        val counts = SocialPreviewFilter.availableCounts(listOf(img, gif, vid))
        assertEquals(
            listOf(SocialFilterCategory.IMAGE to 1, SocialFilterCategory.VIDEO to 1, SocialFilterCategory.GIF to 1),
            counts,
        )

        val videosOnlyCounts = SocialPreviewFilter.availableCounts(listOf(vid))
        assertEquals(listOf(SocialFilterCategory.VIDEO to 1), videosOnlyCounts)

        assertTrue(SocialPreviewFilter.matches(gif, setOf(SocialFilterCategory.GIF)))
        assertFalse(SocialPreviewFilter.matches(img, setOf(SocialFilterCategory.GIF)))
        assertTrue(SocialPreviewFilter.matches(vid, emptySet()))

        assertEquals("video" to null, SocialPreviewFilter.resolveQueueHint(listOf(vid)))
        assertEquals("auto" to "images_only", SocialPreviewFilter.resolveQueueHint(listOf(img, gif)))
        assertEquals("auto" to null, SocialPreviewFilter.resolveQueueHint(listOf(img, vid)))
    }
}
