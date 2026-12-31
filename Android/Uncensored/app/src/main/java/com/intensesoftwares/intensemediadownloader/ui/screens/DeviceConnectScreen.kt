package com.intensesoftwares.intensemediadownloader.ui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.R
import com.intensesoftwares.intensemediadownloader.deviceconnect.DeviceConnectSnapshot
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferStatus
import com.intensesoftwares.intensemediadownloader.ui.theme.ImdCard
import com.intensesoftwares.intensemediadownloader.ui.theme.imdDialogContainerColor
import kotlinx.coroutines.launch

@Composable
fun DeviceConnectScreen(
    app: ImdApplication,
    snapshot: DeviceConnectSnapshot,
    onReviewTransfer: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var nameInput by remember(snapshot.deviceName) { mutableStateOf(snapshot.deviceName) }
    var setupPin by remember { mutableStateOf("") }
    var newPin by remember { mutableStateOf("") }
    var pairId by remember { mutableStateOf("") }
    var pairPin by remember { mutableStateOf("") }
    var pairHost by remember { mutableStateOf("") }
    var pairPort by remember { mutableStateOf("47831") }
    var statusMsg by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var showAutoPairWarning by remember { mutableStateOf(false) }

    if (showAutoPairWarning) {
        AlertDialog(
            containerColor = imdDialogContainerColor(),
            onDismissRequest = { showAutoPairWarning = false },
            title = { Text("Enable automatic pairing?") },
            text = {
                Text(
                    "Devices with a valid Device Connect PIN can pair automatically without manual confirmation on this device. Only enable this on networks and devices you trust.",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showAutoPairWarning = false
                        app.deviceConnect.setAutoAcceptPairing(true)
                        statusMsg = "Automatic pairing acceptance enabled for valid PIN handshakes."
                    },
                ) { Text("Enable") }
            },
            dismissButton = {
                TextButton(onClick = { showAutoPairWarning = false }) { Text("Cancel") }
            },
        )
    }

    LazyColumn(
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text("Device Connect", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                AssistChip(onClick = {}, label = { Text(if (snapshot.running) "Active" else "Off") })
            }
            Text(
                stringResource(R.string.app_device_connect_desc),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Column {
                            Text("Device ID", style = MaterialTheme.typography.labelMedium)
                            Text(snapshot.deviceId, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)
                        }
                        IconButton(
                            onClick = {
                                val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                cm.setPrimaryClip(ClipData.newPlainText("Device ID", snapshot.deviceId))
                                statusMsg = "Copied Device ID."
                            },
                        ) { Icon(Icons.Outlined.ContentCopy, contentDescription = "Copy Device ID") }
                    }
                    OutlinedTextField(
                        value = nameInput,
                        onValueChange = { nameInput = it },
                        label = { Text("Device Name") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (!snapshot.running) {
                        if (!snapshot.pinConfigured) {
                            OutlinedTextField(
                                value = setupPin,
                                onValueChange = { setupPin = it.filter(Char::isDigit).take(12) },
                                label = { Text("Set Device PIN (6–12 digits)") },
                                visualTransformation = PasswordVisualTransformation(),
                                singleLine = true,
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        Button(
                            enabled = !busy && (snapshot.pinConfigured || setupPin.length >= 6),
                            onClick = {
                                scope.launch {
                                    busy = true
                                    val res = app.deviceConnect.enableAsync(nameInput, setupPin.takeIf { it.isNotBlank() })
                                    setupPin = ""
                                    statusMsg = res.fold(
                                        onSuccess = { "Device Connect enabled on port $it." },
                                        onFailure = { it.message ?: "Failed to start Device Connect." },
                                    )
                                    busy = false
                                }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text(if (busy) "Starting…" else "Enable Device Connect") }
                    } else {
                        Text("Key fingerprint: ${snapshot.fingerprint} · Port ${snapshot.port}", style = MaterialTheme.typography.labelSmall)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedButton(onClick = { app.deviceConnect.setDeviceName(nameInput) }) { Text("Save Name") }
                            OutlinedButton(onClick = { app.deviceConnect.disable(); statusMsg = "Device Connect turned off." }) { Text("Turn Off") }
                        }
                        OutlinedTextField(
                            value = newPin,
                            onValueChange = { newPin = it.filter(Char::isDigit).take(12) },
                            label = { Text("Change PIN (requires re-pairing)") },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Button(
                            enabled = !busy && newPin.length >= 6,
                            onClick = {
                                scope.launch {
                                    busy = true
                                    val res = app.deviceConnect.setPinAsync(newPin)
                                    newPin = ""
                                    statusMsg = res.fold({ "PIN rotated. Re-pair existing devices." }, { it.message ?: "Invalid PIN." })
                                    busy = false
                                }
                            },
                        ) { Text(if (busy) "Updating…" else "Update PIN") }
                    }
                    HorizontalDivider(Modifier.padding(vertical = 4.dp))
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f).padding(end = 8.dp)) {
                            Text("Automatically accept incoming pairing requests", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                            Text(
                                "Default off. Valid PIN, signature, replay, rate-limit, and local-network checks still apply.",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Switch(
                            checked = snapshot.autoAcceptPairing,
                            onCheckedChange = { want ->
                                if (want) {
                                    showAutoPairWarning = true
                                } else {
                                    app.deviceConnect.setAutoAcceptPairing(false)
                                    statusMsg = "Manual 6-digit pairing confirmation restored."
                                }
                            },
                        )
                    }
                }
            }
        }

        statusMsg?.let { msg ->
            item {
                Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                    Text(msg, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall)
                }
            }
        }

        if (snapshot.running) {
            item {
                Text("Discoverable Devices", style = MaterialTheme.typography.titleMedium)
            }
            if (snapshot.discoveredDevices.isEmpty()) {
                item {
                    Text("No nearby IMD devices found yet. Open IMD on the other device with Device Connect ON.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            } else {
                items(snapshot.discoveredDevices.distinctBy { it.deviceId }, key = { "disc:${it.deviceId}" }) { dev ->
                    ImdCard(Modifier.fillMaxWidth()) {
                        Row(Modifier.padding(12.dp).fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(dev.deviceName, fontWeight = FontWeight.Medium)
                                Text("${dev.deviceType} · ${dev.deviceId}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            if (!dev.paired) {
                                TextButton(onClick = { pairId = dev.deviceId; pairHost = dev.host; pairPort = dev.port.toString() }) { Text("Select") }
                            } else {
                                Text("Paired", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                            }
                        }
                    }
                }
            }

            item {
                ImdCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("Connect to Device", style = MaterialTheme.typography.titleSmall)
                        OutlinedTextField(value = pairId, onValueChange = { pairId = it }, label = { Text("Device ID") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                        OutlinedTextField(
                            value = pairPin,
                            onValueChange = { pairPin = it.filter(Char::isDigit).take(12) },
                            label = { Text("PIN") },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(value = pairHost, onValueChange = { pairHost = it }, label = { Text("IP (optional)") }, singleLine = true, modifier = Modifier.weight(1f))
                            OutlinedTextField(value = pairPort, onValueChange = { pairPort = it.filter(Char::isDigit).take(5) }, label = { Text("Port") }, singleLine = true, modifier = Modifier.width(100.dp))
                        }
                        Button(
                            enabled = !busy && pairId.isNotBlank() && pairPin.length >= 6,
                            onClick = {
                                scope.launch {
                                    busy = true
                                    val res = app.deviceConnect.pairWithDevice(
                                        pairId,
                                        pairPin,
                                        pairHost.takeIf { it.isNotBlank() },
                                        pairPort.toIntOrNull(),
                                    )
                                    pairPin = ""
                                    statusMsg = res.fold(
                                        onSuccess = { "Paired with ${it.deviceName}." },
                                        onFailure = { it.message ?: "Pairing failed." },
                                    )
                                    busy = false
                                }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text(if (busy) "Connecting…" else "Connect") }
                    }
                }
            }
        }

        item { Text("Paired Devices", style = MaterialTheme.typography.titleMedium) }
        if (snapshot.pairedDevices.isEmpty()) {
            item { Text("No paired devices saved.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        } else {
            items(snapshot.pairedDevices.distinctBy { it.deviceId }, key = { "paired:${it.deviceId}" }) { dev ->
                ImdCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Text(dev.deviceName, fontWeight = FontWeight.Medium)
                            Text(
                                if (dev.requiresRepair) "Re-pair required" else if (dev.online) "Online" else "Offline",
                                style = MaterialTheme.typography.labelMedium,
                                color = if (dev.online && !dev.requiresRepair) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Text("${dev.deviceType} · ${dev.deviceId}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (!dev.online && !dev.requiresRepair) {
                            Text("The IMD app must be open with Device Connect ON to receive downloads.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        if (!dev.requiresRepair) {
                            Row(
                                Modifier.fillMaxWidth().padding(top = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Checkbox(
                                    checked = dev.autoAcceptDownloads,
                                    onCheckedChange = { checked ->
                                        val res = app.deviceConnect.setDeviceAutoAcceptDownloads(dev.deviceId, checked)
                                        statusMsg = res.fold(
                                            {
                                                if (checked) "Auto-accept download queues enabled for ${dev.deviceName}."
                                                else "Auto-accept download queues disabled for ${dev.deviceName}."
                                            },
                                            { it.message ?: "Failed updating preference." },
                                        )
                                    },
                                )
                                Text(
                                    "Automatically accept incoming download requests from this device",
                                    style = MaterialTheme.typography.bodySmall,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                        Row(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth()) {
                            if (snapshot.running && !dev.requiresRepair) {
                                TextButton(onClick = { scope.launch { val ok = app.deviceConnect.pingDevice(dev.deviceId); statusMsg = if (ok) "${dev.deviceName} is online." else "${dev.deviceName} is offline." } }) { Text("Check") }
                            }
                            TextButton(onClick = { app.deviceConnect.removePairedDevice(dev.deviceId) }) { Text("Remove") }
                        }
                    }
                }
            }
        }

        val allTransfers = (snapshot.incomingTransfers + snapshot.outgoingTransfers).sortedByDescending { it.updatedAt }
        if (allTransfers.isNotEmpty()) {
            item {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Transfer History", style = MaterialTheme.typography.titleMedium)
                    TextButton(onClick = { app.deviceConnect.clearTransferHistory() }) { Text("Clear") }
                }
            }
            items(allTransfers.distinctBy { it.transferId }.take(20), key = { "tx:${it.transferId}" }) { tr ->
                ImdCard(Modifier.fillMaxWidth()) {
                    Row(Modifier.padding(12.dp).fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("${if (tr.direction == "incoming") "Received from" else "Sent to"} ${tr.peerDeviceName}", fontWeight = FontWeight.Medium)
                            Text("${tr.itemCount} item(s) · ${tr.status.label}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            tr.message?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
                        }
                        if (tr.direction == "incoming" && tr.status == TransferStatus.AWAITING_APPROVAL) {
                            Button(onClick = { onReviewTransfer(tr.transferId) }) { Text("Review") }
                        }
                    }
                }
            }
        }
    }
}
