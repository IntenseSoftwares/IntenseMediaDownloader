package com.intensesoftwares.intensemediadownloader.playstore.data

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferRecord
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.MediaMode
import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import org.json.JSONArray
import org.json.JSONObject

class PlayStoreDatabase(context: Context) : SQLiteOpenHelper(context, DB_NAME, null, DB_VERSION) {

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE jobs (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                route TEXT NOT NULL,
                mode TEXT NOT NULL,
                output_format TEXT NOT NULL,
                quality_hint TEXT NOT NULL,
                status TEXT NOT NULL,
                progress_percent INTEGER NOT NULL,
                bytes_downloaded INTEGER NOT NULL DEFAULT 0,
                total_bytes INTEGER NOT NULL DEFAULT -1,
                speed_bps INTEGER NOT NULL DEFAULT 0,
                output_path TEXT,
                output_uri TEXT,
                mime_type TEXT,
                relative_path TEXT,
                error_message TEXT,
                etag TEXT,
                last_modified TEXT,
                part_path TEXT,
                selected_variant_url TEXT,
                save_location TEXT,
                direct_audio INTEGER NOT NULL DEFAULT 0,
                thumbnail_url TEXT,
                duration_seconds REAL,
                metadata_warning TEXT,
                artwork_warning TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            )
            """.trimIndent(),
        )
        db.execSQL(
            """
            CREATE TABLE transfers (
                transfer_id TEXT PRIMARY KEY,
                direction TEXT NOT NULL,
                peer_device_id TEXT NOT NULL,
                peer_device_name TEXT NOT NULL,
                status TEXT NOT NULL,
                items_json TEXT NOT NULL,
                item_count INTEGER NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                message TEXT,
                queued_count INTEGER
            )
            """.trimIndent(),
        )
        db.execSQL(
            """
            CREATE TABLE notified_keys (
                event_key TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL
            )
            """.trimIndent(),
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) {
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN save_location TEXT") }
        }
        if (oldVersion < 3) {
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN direct_audio INTEGER NOT NULL DEFAULT 0") }
        }
        if (oldVersion < 4) {
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN thumbnail_url TEXT") }
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN duration_seconds REAL") }
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN metadata_warning TEXT") }
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN artwork_warning TEXT") }
        }
    }

    fun upsertJob(job: DownloadJob) {
        val cv = ContentValues().apply {
            put("id", job.id)
            put("url", job.url)
            put("title", job.title)
            put("route", job.route.wire)
            put("mode", job.mode.wire)
            put("output_format", job.outputFormat)
            put("quality_hint", job.qualityHint)
            put("status", job.status.wire)
            put("progress_percent", job.progressPercent)
            put("bytes_downloaded", job.bytesDownloaded)
            put("total_bytes", job.totalBytes)
            put("speed_bps", job.speedBps)
            put("output_path", job.outputPath)
            put("output_uri", job.outputUri)
            put("mime_type", job.mimeType)
            put("relative_path", job.relativePath)
            put("error_message", job.errorMessage)
            put("etag", job.etag)
            put("last_modified", job.lastModified)
            put("part_path", job.partPath)
            put("selected_variant_url", job.selectedVariantUrl)
            put("save_location", job.saveLocation?.key)
            put("direct_audio", if (job.directAudio) 1 else 0)
            put("thumbnail_url", job.thumbnailUrl)
            if (job.durationSeconds != null) put("duration_seconds", job.durationSeconds) else putNull("duration_seconds")
            put("metadata_warning", job.metadataWarning)
            put("artwork_warning", job.artworkWarning)
            put("created_at", job.createdAt)
            put("updated_at", job.updatedAt)
        }
        writableDatabase.insertWithOnConflict("jobs", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
    }

    fun getJob(id: String): DownloadJob? =
        readableDatabase.rawQuery("SELECT * FROM jobs WHERE id = ?", arrayOf(id)).use { c ->
            if (c.moveToFirst()) readJobRow(c) else null
        }

    fun listJobs(limit: Int = 500): List<DownloadJob> {
        val out = mutableListOf<DownloadJob>()
        readableDatabase.rawQuery(
            "SELECT * FROM jobs ORDER BY updated_at DESC LIMIT ?",
            arrayOf(limit.toString()),
        ).use { c ->
            while (c.moveToNext()) out.add(readJobRow(c))
        }
        return out
    }

    fun activeOrPausedPartPaths(): Set<String> {
        val out = mutableSetOf<String>()
        readableDatabase.rawQuery(
            "SELECT part_path FROM jobs WHERE part_path IS NOT NULL AND status IN (?, ?, ?, ?, ?, ?)",
            arrayOf(
                JobStatus.QUEUED.wire,
                JobStatus.RESOLVING.wire,
                JobStatus.PREPARING.wire,
                JobStatus.DOWNLOADING.wire,
                JobStatus.CONVERTING.wire,
                JobStatus.PAUSED.wire,
            ),
        ).use { c ->
            while (c.moveToNext()) {
                c.getString(0)?.takeIf { it.isNotBlank() }?.let(out::add)
            }
        }
        return out
    }

    fun reconcileInterruptedJobs(): Int {
        val cv = ContentValues().apply {
            put("status", JobStatus.PAUSED.wire)
            put("speed_bps", 0L)
            put("error_message", "Paused after app restart. Tap Resume to continue.")
            put("updated_at", System.currentTimeMillis())
        }
        return writableDatabase.update(
            "jobs",
            cv,
            "status IN (?, ?, ?, ?, ?)",
            arrayOf(
                JobStatus.QUEUED.wire,
                JobStatus.RESOLVING.wire,
                JobStatus.PREPARING.wire,
                JobStatus.DOWNLOADING.wire,
                JobStatus.CONVERTING.wire,
            ),
        )
    }

    fun deleteJob(id: String) {
        writableDatabase.delete("jobs", "id = ?", arrayOf(id))
    }

    fun clearHistory() {
        writableDatabase.delete(
            "jobs",
            "status IN (?, ?)",
            arrayOf(JobStatus.COMPLETED.wire, JobStatus.CANCELLED.wire),
        )
    }

    fun recordTransfer(rec: TransferRecord): Boolean {
        val exists = readableDatabase.rawQuery(
            "SELECT transfer_id FROM transfers WHERE transfer_id = ?",
            arrayOf(rec.transferId),
        ).use { it.moveToFirst() }
        if (exists) return false
        upsertTransfer(rec)
        return true
    }

    fun upsertTransfer(rec: TransferRecord) {
        val arr = JSONArray()
        for (it in rec.items) {
            arr.put(it.toJson())
        }
        val cv = ContentValues().apply {
            put("transfer_id", rec.transferId)
            put("direction", rec.direction)
            put("peer_device_id", rec.peerDeviceId)
            put("peer_device_name", rec.peerDeviceName)
            put("status", rec.status.wire)
            put("items_json", arr.toString())
            put("item_count", rec.itemCount)
            put("created_at", rec.createdAt)
            put("updated_at", rec.updatedAt)
            put("message", rec.message)
            if (rec.queuedCount != null) put("queued_count", rec.queuedCount) else putNull("queued_count")
        }
        writableDatabase.insertWithOnConflict("transfers", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
    }

    fun getTransfer(transferId: String): TransferRecord? =
        listTransfers(200).firstOrNull { it.transferId == transferId }

    fun listTransfers(limit: Int = 100): List<TransferRecord> {
        val out = mutableListOf<TransferRecord>()
        readableDatabase.rawQuery(
            "SELECT * FROM transfers ORDER BY updated_at DESC LIMIT ?",
            arrayOf(limit.toString()),
        ).use { c ->
            while (c.moveToNext()) {
                val items = mutableListOf<TransferQueueItem>()
                val arr = runCatching {
                    JSONArray(c.getString(c.getColumnIndexOrThrow("items_json")))
                }.getOrDefault(JSONArray())
                for (i in 0 until arr.length()) {
                    val o: JSONObject = arr.optJSONObject(i) ?: continue
                    items.add(TransferQueueItem.fromJson(o, i))
                }
                val qIdx = c.getColumnIndexOrThrow("queued_count")
                out.add(
                    TransferRecord(
                        transferId = c.getString(c.getColumnIndexOrThrow("transfer_id")),
                        direction = c.getString(c.getColumnIndexOrThrow("direction")),
                        peerDeviceId = c.getString(c.getColumnIndexOrThrow("peer_device_id")),
                        peerDeviceName = c.getString(c.getColumnIndexOrThrow("peer_device_name")),
                        status = TransferStatus.fromWire(c.getString(c.getColumnIndexOrThrow("status"))),
                        items = items,
                        itemCount = c.getInt(c.getColumnIndexOrThrow("item_count")),
                        createdAt = c.getString(c.getColumnIndexOrThrow("created_at")),
                        updatedAt = c.getString(c.getColumnIndexOrThrow("updated_at")),
                        message = c.getString(c.getColumnIndexOrThrow("message")),
                        queuedCount = if (c.isNull(qIdx)) null else c.getInt(qIdx),
                    ),
                )
            }
        }
        return out
    }

    fun clearFinishedTransfers() {
        writableDatabase.delete(
            "transfers",
            "status != ?",
            arrayOf(TransferStatus.AWAITING_APPROVAL.wire),
        )
    }

    private fun readJobRow(c: android.database.Cursor): DownloadJob = DownloadJob(
        id = c.getString(c.getColumnIndexOrThrow("id")),
        url = c.getString(c.getColumnIndexOrThrow("url")),
        title = c.getString(c.getColumnIndexOrThrow("title")),
        route = RouteKind.fromWire(c.getString(c.getColumnIndexOrThrow("route"))),
        mode = MediaMode.fromWire(c.getString(c.getColumnIndexOrThrow("mode"))),
        outputFormat = c.getString(c.getColumnIndexOrThrow("output_format")),
        qualityHint = c.getString(c.getColumnIndexOrThrow("quality_hint")),
        status = JobStatus.fromWire(c.getString(c.getColumnIndexOrThrow("status"))),
        progressPercent = c.getInt(c.getColumnIndexOrThrow("progress_percent")),
        bytesDownloaded = c.getLong(c.getColumnIndexOrThrow("bytes_downloaded")),
        totalBytes = c.getLong(c.getColumnIndexOrThrow("total_bytes")),
        speedBps = c.getLong(c.getColumnIndexOrThrow("speed_bps")),
        outputPath = c.getString(c.getColumnIndexOrThrow("output_path")),
        outputUri = c.getString(c.getColumnIndexOrThrow("output_uri")),
        mimeType = c.getString(c.getColumnIndexOrThrow("mime_type")),
        relativePath = c.getString(c.getColumnIndexOrThrow("relative_path")),
        errorMessage = c.getString(c.getColumnIndexOrThrow("error_message")),
        etag = c.getString(c.getColumnIndexOrThrow("etag")),
        lastModified = c.getString(c.getColumnIndexOrThrow("last_modified")),
        partPath = c.getString(c.getColumnIndexOrThrow("part_path")),
        selectedVariantUrl = c.getString(c.getColumnIndexOrThrow("selected_variant_url")),
        saveLocation = c.getColumnIndex("save_location").takeIf { it >= 0 }
            ?.let { idx -> if (c.isNull(idx)) null else SaveLocationMode.fromKey(c.getString(idx)) },
        directAudio = c.getColumnIndex("direct_audio").takeIf { it >= 0 }
            ?.let { idx -> c.getInt(idx) != 0 } ?: false,
        thumbnailUrl = c.getColumnIndex("thumbnail_url").takeIf { it >= 0 }
            ?.let { idx -> if (c.isNull(idx)) null else c.getString(idx) },
        durationSeconds = c.getColumnIndex("duration_seconds").takeIf { it >= 0 }
            ?.let { idx -> if (c.isNull(idx)) null else c.getDouble(idx) },
        metadataWarning = c.getColumnIndex("metadata_warning").takeIf { it >= 0 }
            ?.let { idx -> if (c.isNull(idx)) null else c.getString(idx) },
        artworkWarning = c.getColumnIndex("artwork_warning").takeIf { it >= 0 }
            ?.let { idx -> if (c.isNull(idx)) null else c.getString(idx) },
        createdAt = c.getLong(c.getColumnIndexOrThrow("created_at")),
        updatedAt = c.getLong(c.getColumnIndexOrThrow("updated_at")),
    )

    companion object {
        private const val DB_NAME = "imd_playstore.db"
        private const val DB_VERSION = 4
    }
}
