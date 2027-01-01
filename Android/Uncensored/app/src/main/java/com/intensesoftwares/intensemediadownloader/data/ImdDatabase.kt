package com.intensesoftwares.intensemediadownloader.data

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferRecord
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferStatus
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.JobStatus
import com.intensesoftwares.intensemediadownloader.model.MediaMode
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import org.json.JSONArray
import org.json.JSONObject

class ImdDatabase(context: Context) : SQLiteOpenHelper(context, DB_NAME, null, DB_VERSION) {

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
                output_path TEXT,
                output_uri TEXT,
                mime_type TEXT,
                relative_path TEXT,
                error_message TEXT,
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
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN output_uri TEXT") }
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN mime_type TEXT") }
            runCatching { db.execSQL("ALTER TABLE jobs ADD COLUMN relative_path TEXT") }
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
            put("output_path", job.outputPath)
            put("output_uri", job.outputUri)
            put("mime_type", job.mimeType)
            put("relative_path", job.relativePath)
            put("error_message", job.errorMessage)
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

    fun listJobs(limit: Int = 300): List<DownloadJob> {
        val out = mutableListOf<DownloadJob>()
        readableDatabase.rawQuery(
            "SELECT * FROM jobs ORDER BY updated_at DESC LIMIT ?",
            arrayOf(limit.toString()),
        ).use { c ->
            while (c.moveToNext()) {
                out.add(
                    DownloadJob(
                        id = c.getString(c.getColumnIndexOrThrow("id")),
                        url = c.getString(c.getColumnIndexOrThrow("url")),
                        title = c.getString(c.getColumnIndexOrThrow("title")),
                        route = RouteKind.fromWire(c.getString(c.getColumnIndexOrThrow("route"))),
                        mode = MediaMode.entries.firstOrNull {
                            it.wire == c.getString(c.getColumnIndexOrThrow("mode"))
                        } ?: MediaMode.AUTO,
                        outputFormat = c.getString(c.getColumnIndexOrThrow("output_format")),
                        qualityHint = c.getString(c.getColumnIndexOrThrow("quality_hint")),
                        status = JobStatus.fromWire(c.getString(c.getColumnIndexOrThrow("status"))),
                        progressPercent = c.getInt(c.getColumnIndexOrThrow("progress_percent")),
                        outputPath = c.getString(c.getColumnIndexOrThrow("output_path")),
                        outputUri = c.getColumnIndex("output_uri").takeIf { it >= 0 }?.let { c.getString(it) },
                        mimeType = c.getColumnIndex("mime_type").takeIf { it >= 0 }?.let { c.getString(it) },
                        relativePath = c.getColumnIndex("relative_path").takeIf { it >= 0 }?.let { c.getString(it) },
                        errorMessage = c.getString(c.getColumnIndexOrThrow("error_message")),
                        directAudio = c.getColumnIndex("direct_audio").takeIf { it >= 0 }?.let { c.getInt(it) != 0 } ?: false,
                        thumbnailUrl = c.getColumnIndex("thumbnail_url").takeIf { it >= 0 }?.let { if (c.isNull(it)) null else c.getString(it) },
                        durationSeconds = c.getColumnIndex("duration_seconds").takeIf { it >= 0 }?.let { if (c.isNull(it)) null else c.getDouble(it) },
                        metadataWarning = c.getColumnIndex("metadata_warning").takeIf { it >= 0 }?.let { if (c.isNull(it)) null else c.getString(it) },
                        artworkWarning = c.getColumnIndex("artwork_warning").takeIf { it >= 0 }?.let { if (c.isNull(it)) null else c.getString(it) },
                        createdAt = c.getLong(c.getColumnIndexOrThrow("created_at")),
                        updatedAt = c.getLong(c.getColumnIndexOrThrow("updated_at")),
                    ),
                )
            }
        }
        return out
    }

    fun reconcileInterruptedJobs(): Int {
        val cv = ContentValues().apply {
            put("status", JobStatus.PAUSED.wire)
            put("error_message", "Paused after app restart. Tap Retry to resume.")
            put("updated_at", System.currentTimeMillis())
        }
        return writableDatabase.update(
            "jobs",
            cv,
            "status IN (?, ?, ?, ?)",
            arrayOf(
                JobStatus.QUEUED.wire,
                JobStatus.RESOLVING.wire,
                JobStatus.DOWNLOADING.wire,
                JobStatus.CONVERTING.wire,
            ),
        )
    }

    fun deleteJob(id: String) {
        writableDatabase.delete("jobs", "id = ?", arrayOf(id))
    }

    fun clearCompletedAndCancelled() {
        writableDatabase.delete(
            "jobs",
            "status IN (?, ?)",
            arrayOf(JobStatus.COMPLETED.wire, JobStatus.CANCELLED.wire),
        )
    }

    fun claimNotificationKey(key: String): Boolean {
        val cv = ContentValues().apply {
            put("event_key", key)
            put("created_at", System.currentTimeMillis())
        }
        val row = writableDatabase.insertWithOnConflict(
            "notified_keys",
            null,
            cv,
            SQLiteDatabase.CONFLICT_IGNORE,
        )
        return row != -1L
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
            arr.put(
                JSONObject().apply {
                    put("item_id", it.itemId)
                    put("url", it.url)
                    put("title", it.title ?: JSONObject.NULL)
                    put("mode", it.mode)
                    put("output_format", it.outputFormat ?: JSONObject.NULL)
                    put("quality_hint", it.qualityHint ?: JSONObject.NULL)
                    put("destination_hint", it.destinationHint ?: JSONObject.NULL)
                    put("collection_name", it.collectionName ?: JSONObject.NULL)
                    put("client_category_hint", it.clientCategoryHint ?: JSONObject.NULL)
                },
            )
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
                    val o = arr.optJSONObject(i) ?: continue
                    items.add(
                        TransferQueueItem(
                            itemId = o.optString("item_id", "item_$i"),
                            url = o.optString("url"),
                            title = if (o.isNull("title")) null else o.optString("title"),
                            mode = o.optString("mode", "auto"),
                            outputFormat = if (o.isNull("output_format")) null else o.optString("output_format"),
                            qualityHint = if (o.isNull("quality_hint")) null else o.optString("quality_hint"),
                            destinationHint = if (o.isNull("destination_hint")) null else o.optString("destination_hint"),
                            collectionName = if (o.isNull("collection_name")) null else o.optString("collection_name"),
                            clientCategoryHint = if (o.isNull("client_category_hint")) null else o.optString("client_category_hint"),
                        ),
                    )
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

    companion object {
        private const val DB_NAME = "imd_uncensored.db"
        private const val DB_VERSION = 4
    }
}
