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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.deviceconnect.DeviceConnectSnapshot
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferStatus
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
                "Pair with Windows or Android IMD installations on the same local Wi-Fi network. Disabled by default. No cloud server required.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        item {
            ElevatedCard(Modifier.fillMaxWidth()) {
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
                                val res = app.deviceConnect.enable(nameInput, setupPin.takeIf { it.isNotBlank() })
                                setupPin = ""
                                statusMsg = res.fold(
                                    onSuccess = { "Device Connect enabled on port $it." },
                                    onFailure = { it.message ?: "Failed to start Device Connect." },
                                )
                            },
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text("Enable Device Connect") }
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
                            enabled = newPin.length >= 6,
                            onClick = {
                                val res = app.deviceConnect.setPin(newPin)
                                newPin = ""
                                statusMsg = res.fold({ "PIN rotated. Re-pair existing devices." }, { it.message ?: "Invalid PIN." })
                            },
                        ) { Text("Update PIN") }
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
                items(snapshot.discoveredDevices, key = { it.deviceId }) { dev ->
                    ElevatedCard(Modifier.fillMaxWidth()) {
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
                ElevatedCard(Modifier.fillMaxWidth()) {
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
            items(snapshot.pairedDevices, key = { it.deviceId }) { dev ->
                ElevatedCard(Modifier.fillMaxWidth()) {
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
                        if (!dev.online) {
                            Text("The IMD app must be open with Device Connect ON to receive downloads.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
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
            items(allTransfers.take(20), key = { it.transferId }) { tr ->
                ElevatedCard(Modifier.fillMaxWidth()) {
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
