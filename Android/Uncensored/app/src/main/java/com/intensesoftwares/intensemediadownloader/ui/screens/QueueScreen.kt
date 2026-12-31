package com.intensesoftwares.intensemediadownloader.ui.screens

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.JobStatus

@Composable
fun QueueScreen(
    app: ImdApplication,
    jobs: List<DownloadJob>,
    onSendToDevice: (List<TransferQueueItem>, String) -> Unit,
) {
    var tab by remember { mutableIntStateOf(0) }
    val filtered = remember(jobs, tab) {
        when (tab) {
            0 -> jobs.filter { it.status.isActive || it.status == JobStatus.PAUSED }
            1 -> jobs.filter { it.status == JobStatus.FAILED || it.status == JobStatus.AWAITING_ATTENTION }
            else -> jobs.filter { it.status == JobStatus.COMPLETED || it.status == JobStatus.CANCELLED }
        }
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text("Downloads", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (filtered.isNotEmpty()) {
                    TextButton(
                        onClick = {
                            onSendToDevice(
                                filtered.mapIndexed { i, j ->
                                    TransferQueueItem("q_$i", j.url, j.title, j.mode.wire, j.outputFormat, j.qualityHint)
                                },
                                "Queue",
                            )
                        },
                    ) {
                        Text("Send")
                    }
                }
                if (tab == 2 && filtered.isNotEmpty()) {
                    TextButton(onClick = { app.clearCompleted() }) { Text("Clear") }
                }
            }
        }

        TabRow(selectedTabIndex = tab) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("Active") })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("Failed") })
            Tab(selected = tab == 2, onClick = { tab = 2 }, text = { Text("History") })
        }

        if (filtered.isEmpty()) {
            Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(
                    when (tab) {
                        0 -> "No active downloads."
                        1 -> "No failed downloads."
                        else -> "No completed downloads yet."
                    },
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            LazyColumn(
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                items(filtered, key = { it.id }) { job ->
                    ElevatedCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text(job.title, style = MaterialTheme.typography.titleSmall, maxLines = 1, modifier = Modifier.weight(1f))
                                AssistChip(onClick = {}, label = { Text(job.status.label) })
                            }
                            Text(
                                "${job.route.label} · ${job.outputFormat.uppercase()} · ${job.url}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                            )
                            if (job.status == JobStatus.DOWNLOADING || job.status == JobStatus.CONVERTING) {
                                LinearProgressIndicator(
                                    progress = { job.progressPercent / 100f },
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                            job.errorMessage?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                            }
                            job.outputPath?.let {
                                Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                            }
                            Row(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth()) {
                                if (job.status == JobStatus.FAILED || job.status == JobStatus.PAUSED || job.status == JobStatus.AWAITING_ATTENTION) {
                                    TextButton(onClick = { app.retryJob(job) }) { Text("Retry") }
                                }
                                TextButton(onClick = { app.removeJob(job.id) }) { Text("Remove") }
                            }
                        }
                    }
                }
            }
        }
    }
}
