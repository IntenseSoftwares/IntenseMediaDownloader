package com.intensesoftwares.intensemediadownloader.updater

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GitHubAppUpdaterTest {
    @Test
    fun comparesStrictSemverVersions() {
        assertTrue(GitHubAppUpdater.compareSemver("7.0.2", "7.0.1")!! > 0)
        assertEquals(0, GitHubAppUpdater.compareSemver("v7.0.2", "7.0.2"))
        assertTrue(GitHubAppUpdater.compareSemver("7.0.1", "7.0.2")!! < 0)
        assertNull(GitHubAppUpdater.compareSemver("7.0.2-beta", "7.0.1"))
    }

    @Test
    fun ignoresDraftPrereleaseAndDevAssetsAndPrefersUniversalApk() {
        val draftJson = """
            {"draft":true,"prerelease":false,"tag_name":"v7.0.9","assets":[]}
        """.trimIndent()
        assertNull(GitHubAppUpdater.parseLatestReleaseJson(draftJson, "7.0.1", listOf("arm64-v8a")))

        val preJson = """
            {"draft":false,"prerelease":true,"tag_name":"v7.0.9","assets":[]}
        """.trimIndent()
        assertNull(GitHubAppUpdater.parseLatestReleaseJson(preJson, "7.0.1", listOf("arm64-v8a")))

        val releaseJson = """
            {
              "draft": false,
              "prerelease": false,
              "tag_name": "v7.0.2",
              "body": "Bug fixes",
              "html_url": "https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/tag/v7.0.2",
              "assets": [
                {"name": "Intense-Media-Downloader-Plus-7.0.2-Android-Uncensored-dev.apk", "browser_download_url": "https://github.com/x/dev.apk", "size": 100},
                {"name": "Intense-Media-Downloader-Plus-7.0.2-Android-Uncensored-arm64-v8a.apk", "browser_download_url": "https://github.com/x/arm64.apk", "size": 200},
                {"name": "Intense-Media-Downloader-Plus-Android-Uncensored.apk", "browser_download_url": "https://github.com/x/universal.apk", "size": 300}
              ]
            }
        """.trimIndent()
        val info = GitHubAppUpdater.parseLatestReleaseJson(releaseJson, "7.0.1", listOf("arm64-v8a"))
        assertNotNull(info)
        assertEquals("7.0.2", info!!.versionName)
        assertEquals("Intense-Media-Downloader-Plus-Android-Uncensored.apk", info.apkAsset.name)
    }

    @Test
    fun fallsBackToMatchingAbiAndParsesSha256Sums() {
        val abiJson = """
            {
              "draft": false,
              "prerelease": false,
              "tag_name": "v7.0.2",
              "assets": [
                {"name": "Intense-Media-Downloader-Plus-7.0.2-Android-Uncensored-arm64-v8a.apk", "browser_download_url": "https://github.com/x/arm64.apk", "size": 200},
                {"name": "Intense-Media-Downloader-Plus-7.0.2-Android-Uncensored-dev.apk", "browser_download_url": "https://github.com/x/dev.apk", "size": 100}
              ]
            }
        """.trimIndent()
        val info = GitHubAppUpdater.parseLatestReleaseJson(abiJson, "7.0.1", listOf("arm64-v8a", "x86_64"))
        assertNotNull(info)
        assertEquals("Intense-Media-Downloader-Plus-7.0.2-Android-Uncensored-arm64-v8a.apk", info!!.apkAsset.name)

        val expected = "a".repeat(64)
        val sums = """
            $expected *Intense-Media-Downloader-Plus-Android-Uncensored.apk
            ${"b".repeat(64)}  other.apk
        """.trimIndent()
        assertEquals(expected, GitHubAppUpdater.parseExpectedSha256(sums, "Intense-Media-Downloader-Plus-Android-Uncensored.apk"))
        assertNull(GitHubAppUpdater.parseExpectedSha256(sums, "missing.apk"))
    }
}
