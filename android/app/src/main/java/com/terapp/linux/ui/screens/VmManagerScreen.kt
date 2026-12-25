package com.terapp.linux.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.Memory
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.terapp.linux.bridge.ActiveVmState
import com.terapp.linux.bridge.DistroEntry
import com.terapp.linux.bridge.VmProfileInfo
import com.terapp.linux.ui.theme.MonoFont
import com.terapp.linux.ui.theme.TerAppColors

data class DownloadProgressState(
    val activeLabel: String? = null,
    val downloadedBytes: Long = 0,
    val totalBytes: Long = 0,
    val statusMessage: String? = null
)

@Composable
fun VmManagerScreen(
    vms: List<VmProfileInfo>,
    catalog: List<DistroEntry>,
    activeState: ActiveVmState,
    downloadState: DownloadProgressState,
    onCreateVm: (name: String, distroId: String, backend: String, vcpus: Int, memMb: Int, diskMb: Int) -> Unit,
    onStartVm: (VmProfileInfo) -> Unit,
    onStopVm: () -> Unit,
    onDeleteVm: (String) -> Unit,
    onToggleNet: (String, Boolean) -> Unit,
    onSavePortForwards: (vmId: String, portForwards: String, lanExpose: Boolean) -> String?,
    onImportDisk: (String) -> Unit,
    onImportKernel: (String) -> Unit,
    onBootCatalog: (DistroEntry) -> Unit,
    onDownloadDistro: (DistroEntry) -> Unit,
    modifier: Modifier = Modifier
) {
    var showCreateDialog by remember { mutableStateOf(false) }
    var portDialogVm by remember { mutableStateOf<VmProfileInfo?>(null) }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(TerAppColors.Background)
            .padding(horizontal = 16.dp, vertical = 12.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    "Mesin Virtual ARM64",
                    color = TerAppColors.TextPrimary,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    "Image Debian / Armbian native tanpa translasi x86",
                    color = TerAppColors.TextMuted,
                    fontSize = 12.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Spacer(Modifier.width(12.dp))
            Button(
                onClick = { showCreateDialog = true },
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp),
                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Cyan)
            ) {
                Icon(Icons.Default.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(4.dp))
                Text("Baru", fontWeight = FontWeight.SemiBold, maxLines = 1, softWrap = false)
            }
        }

        if (downloadState.activeLabel != null || downloadState.statusMessage != null) {
            Spacer(Modifier.height(10.dp))
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(TerAppColors.Surface)
                    .border(1.dp, TerAppColors.Cyan.copy(alpha = 0.4f), RoundedCornerShape(10.dp))
                    .padding(12.dp)
            ) {
                val label = downloadState.activeLabel ?: downloadState.statusMessage.orEmpty()
                Text(label, color = TerAppColors.TextPrimary, fontSize = 12.sp, fontFamily = MonoFont)
                if (downloadState.activeLabel != null && downloadState.totalBytes > 0) {
                    Spacer(Modifier.height(6.dp))
                    val pct = (downloadState.downloadedBytes.toFloat() / downloadState.totalBytes.toFloat()).coerceIn(0f, 1f)
                    LinearProgressIndicator(progress = { pct }, modifier = Modifier.fillMaxWidth(), color = TerAppColors.Emerald)
                    Spacer(Modifier.height(4.dp))
                    Text(
                        "${downloadState.downloadedBytes / (1024 * 1024)} / ${downloadState.totalBytes / (1024 * 1024)} MiB",
                        color = TerAppColors.TextMuted,
                        fontSize = 11.sp,
                        fontFamily = MonoFont
                    )
                }
            }
        }

        Spacer(Modifier.height(12.dp))

        LazyColumn(
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            items(vms, key = { "vm:${it.id}" }) { vm ->
                val isRunning = activeState.vmId == vm.id && activeState.status == "running"
                VmCard(
                    vm = vm,
                    isRunning = isRunning,
                    onStart = { onStartVm(vm) },
                    onStop = onStopVm,
                    onDelete = { onDeleteVm(vm.id) },
                    onToggleNet = { enabled -> onToggleNet(vm.id, enabled) },
                    onConfigurePorts = { portDialogVm = vm },
                    onImportDisk = { onImportDisk(vm.id) },
                    onImportKernel = { onImportKernel(vm.id) }
                )
            }

            item(key = "catalog-header") {
                Spacer(Modifier.height(8.dp))
                Text(
                    "Katalog Image Resmi ARM64",
                    color = TerAppColors.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Spacer(Modifier.height(2.dp))
            }

            items(catalog, key = { "catalog:${it.id}" }) { entry ->
                DistroCard(
                    entry = entry,
                    isDownloading = downloadState.activeLabel != null,
                    onBoot = { onBootCatalog(entry) },
                    onDownload = { onDownloadDistro(entry) }
                )
            }
        }
    }

    if (showCreateDialog) {
        CreateVmDialog(
            catalog = catalog,
            onDismiss = { showCreateDialog = false },
            onConfirm = { name, distroId, backend, vcpus, memMb, diskMb ->
                showCreateDialog = false
                onCreateVm(name, distroId, backend, vcpus, memMb, diskMb)
            }
        )
    }

    portDialogVm?.let { targetVm ->
        PortForwardDialog(
            vm = targetVm,
            onDismiss = { portDialogVm = null },
            onSave = { ports, lanExpose ->
                onSavePortForwards(targetVm.id, ports, lanExpose)
            }
        )
    }
}

@Composable
private fun StatChip(label: String) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(TerAppColors.SurfaceElevated)
            .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
            .padding(horizontal = 7.dp, vertical = 3.dp)
    ) {
        Text(
            text = label,
            color = TerAppColors.TextMuted,
            fontSize = 10.sp,
            fontFamily = MonoFont,
            maxLines = 1,
            softWrap = false
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun VmCard(
    vm: VmProfileInfo,
    isRunning: Boolean,
    onStart: () -> Unit,
    onStop: () -> Unit,
    onDelete: () -> Unit,
    onToggleNet: (Boolean) -> Unit,
    onConfigurePorts: () -> Unit,
    onImportDisk: () -> Unit,
    onImportKernel: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(TerAppColors.Surface)
            .border(
                1.dp,
                if (isRunning) TerAppColors.Emerald.copy(alpha = 0.6f) else TerAppColors.Border,
                RoundedCornerShape(12.dp)
            )
            .padding(14.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.Top
        ) {
            Text(
                vm.name,
                color = TerAppColors.TextPrimary,
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Box(
                    modifier = Modifier
                        .size(40.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .background(
                            if (isRunning) TerAppColors.Error.copy(alpha = 0.14f)
                            else TerAppColors.Emerald.copy(alpha = 0.14f)
                        )
                        .border(
                            1.dp,
                            if (isRunning) TerAppColors.Error.copy(alpha = 0.45f)
                            else TerAppColors.Emerald.copy(alpha = 0.45f),
                            RoundedCornerShape(10.dp)
                        )
                        .clickable { if (isRunning) onStop() else onStart() },
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        if (isRunning) Icons.Default.Stop else Icons.Default.PlayArrow,
                        contentDescription = if (isRunning) "Stop" else "Start",
                        tint = if (isRunning) TerAppColors.Error else TerAppColors.Emerald,
                        modifier = Modifier.size(20.dp)
                    )
                }
                Box(
                    modifier = Modifier
                        .size(40.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .background(TerAppColors.SurfaceElevated)
                        .border(1.dp, TerAppColors.Border, RoundedCornerShape(10.dp))
                        .clickable(onClick = onDelete),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        Icons.Default.Delete,
                        contentDescription = "Hapus",
                        tint = TerAppColors.TextMuted,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
        }

        Spacer(Modifier.height(8.dp))
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            StatChip(vm.backend)
            StatChip("${vm.vcpus} vCPU")
            StatChip("${vm.memoryMb} MiB")
            if (vm.diskSizeMb > 0) {
                StatChip("${vm.diskSizeMb} MiB Disk")
            }
        }

        Spacer(Modifier.height(10.dp))
        if (vm.initrdPath != null) {
            Text(
                "Initramfs: ready (${vm.initrdPath.substringAfterLast('/')})",
                color = TerAppColors.Emerald,
                fontSize = 11.sp,
                fontFamily = MonoFont,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        } else {
            Text(
                "Kernel: ${vm.kernelPath ?: if (vm.backend == "uml_arm64") "UML 7.2 bundled" else "(belum diatur)"}",
                color = if (vm.kernelPath != null || vm.backend == "uml_arm64") TerAppColors.Emerald else TerAppColors.Amber,
                fontSize = 11.sp,
                fontFamily = MonoFont,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
        Spacer(Modifier.height(2.dp))
        Text(
            "Disk: ${if (vm.diskPath.isEmpty()) "(initramfs RAM mode)" else vm.diskPath.substringAfterLast('/')}",
            color = TerAppColors.TextMuted,
            fontSize = 11.sp,
            fontFamily = MonoFont,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Row(
            modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                "Net (umnet + passt)",
                color = TerAppColors.TextMuted,
                fontSize = 12.sp,
                fontFamily = MonoFont,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            Switch(checked = vm.netEnabled, onCheckedChange = onToggleNet)
        }

        Spacer(Modifier.height(6.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    "Port Forward",
                    color = TerAppColors.TextPrimary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    if (vm.lanExpose) "Bind: 0.0.0.0 (LAN Wi-Fi)" else "Bind: 127.0.0.1 (Local HP)",
                    color = if (vm.netEnabled) TerAppColors.Cyan else TerAppColors.TextMuted,
                    fontSize = 10.sp,
                    fontFamily = MonoFont,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Spacer(Modifier.width(8.dp))
            OutlinedButton(
                onClick = onConfigurePorts,
                shape = RoundedCornerShape(8.dp),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
            ) {
                Text("Atur", fontSize = 11.sp, maxLines = 1, softWrap = false)
            }
        }
        Spacer(Modifier.height(6.dp))
        val portTokens = vm.portForwards
            .split(',')
            .map { it.trim() }
            .filter { it.isNotEmpty() }
        if (portTokens.isEmpty()) {
            Text(
                "Tidak ada port forward",
                color = TerAppColors.TextMuted,
                fontSize = 11.sp,
                fontFamily = MonoFont
            )
        } else {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                portTokens.forEach { token ->
                    val label = if (token.contains(':')) {
                        token.replace(':', '→')
                    } else {
                        ":$token"
                    }
                    PortBadge(label = label, active = vm.netEnabled)
                }
            }
        }

        Spacer(Modifier.height(8.dp))
        HorizontalDivider(color = TerAppColors.Border)
        Spacer(Modifier.height(10.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            OutlinedButton(
                onClick = onImportDisk,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(Icons.Default.FolderOpen, contentDescription = null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(6.dp))
                Text("Disk", fontSize = 12.sp, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            }
            OutlinedButton(
                onClick = onImportKernel,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(Icons.Default.Memory, contentDescription = null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(6.dp))
                Text("Kernel", fontSize = 12.sp, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun DistroCard(
    entry: DistroEntry,
    isDownloading: Boolean,
    onBoot: () -> Unit,
    onDownload: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(TerAppColors.Surface)
            .border(
                1.dp,
                if (entry.downloaded) TerAppColors.Emerald.copy(alpha = 0.45f) else TerAppColors.Border,
                RoundedCornerShape(12.dp)
            )
            .padding(14.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.Top
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    entry.name,
                    color = TerAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
                Spacer(Modifier.height(4.dp))
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    Text(
                        "${entry.family} · ${entry.arch}",
                        color = TerAppColors.Cyan,
                        fontSize = 11.sp,
                        fontFamily = MonoFont,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (entry.downloaded) {
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(4.dp))
                                .background(TerAppColors.Emerald.copy(alpha = 0.16f))
                                .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.5f), RoundedCornerShape(4.dp))
                                .padding(horizontal = 6.dp, vertical = 1.dp)
                        ) {
                            Text(
                                "Terunduh",
                                color = TerAppColors.Emerald,
                                fontSize = 10.sp,
                                fontFamily = MonoFont,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                softWrap = false
                            )
                        }
                    }
                }
            }
            if (entry.downloaded || entry.downloadUrl != null) {
                Spacer(Modifier.width(10.dp))
                if (entry.downloaded) {
                    OutlinedButton(
                        onClick = onBoot,
                        shape = RoundedCornerShape(10.dp),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)
                    ) {
                        Icon(Icons.Default.PlayArrow, contentDescription = null, modifier = Modifier.size(16.dp), tint = TerAppColors.Emerald)
                        Spacer(Modifier.width(4.dp))
                        Text("Boot", fontSize = 12.sp, color = TerAppColors.Emerald, maxLines = 1, softWrap = false)
                    }
                } else {
                    OutlinedButton(
                        onClick = onDownload,
                        enabled = !isDownloading,
                        shape = RoundedCornerShape(10.dp),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)
                    ) {
                        Icon(Icons.Default.Download, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Unduh", fontSize = 12.sp, maxLines = 1, softWrap = false)
                    }
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        Text(entry.notes, color = TerAppColors.TextMuted, fontSize = 11.sp, lineHeight = 16.sp)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CreateVmDialog(
    catalog: List<DistroEntry>,
    onDismiss: () -> Unit,
    onConfirm: (String, String, String, Int, Int, Int) -> Unit
) {
    var name by remember { mutableStateOf("Armbian Bookworm") }
    var selectedDistro by remember { mutableStateOf(catalog.firstOrNull()?.id ?: "armbian-bookworm-minimal") }
    var selectedBackend by remember { mutableStateOf("auto") }
    var vcpus by remember { mutableFloatStateOf(2f) }
    var memMb by remember { mutableFloatStateOf(1024f) }
    var diskMb by remember { mutableFloatStateOf(2048f) }

    val backends = listOf(
        "auto" to "Auto",
        "avf" to "AVF",
        "kvm_rust_vmm" to "KVM",
        "uml_arm64" to "UML",
        "qemu_aarch64" to "QEMU",
        "diagnostic_shell" to "Shell"
    )

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = TerAppColors.Surface,
        title = { Text("Buat VM ARM64 Baru", color = TerAppColors.TextPrimary) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Nama VM") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Text("Base Distro", color = TerAppColors.TextMuted, fontSize = 11.sp)
                catalog.take(3).forEach { d ->
                    val chosen = d.id == selectedDistro
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (chosen) TerAppColors.Cyan.copy(alpha = 0.16f) else TerAppColors.SurfaceElevated)
                            .border(1.dp, if (chosen) TerAppColors.Cyan else TerAppColors.Border, RoundedCornerShape(8.dp))
                            .clickable { selectedDistro = d.id }
                            .padding(horizontal = 12.dp, vertical = 10.dp)
                    ) {
                        Text(
                            d.name,
                            color = TerAppColors.TextPrimary,
                            fontSize = 12.sp,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
                Text("Backend Virtualisasi", color = TerAppColors.TextMuted, fontSize = 11.sp)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    backends.forEach { (id, label) ->
                        BackendChip(label, selectedBackend == id) { selectedBackend = id }
                    }
                }
                Text("vCPU: ${vcpus.toInt()}  ·  RAM: ${memMb.toInt()} MiB", color = TerAppColors.TextPrimary, fontSize = 12.sp, fontFamily = MonoFont)
                Slider(value = vcpus, onValueChange = { vcpus = it }, valueRange = 1f..4f, steps = 2)
                Slider(value = memMb, onValueChange = { memMb = it }, valueRange = 256f..4096f, steps = 14)
                Text("Sparse Disk: ${diskMb.toInt()} MiB", color = TerAppColors.TextPrimary, fontSize = 12.sp, fontFamily = MonoFont)
                Slider(value = diskMb, onValueChange = { diskMb = it }, valueRange = 256f..8192f, steps = 15)
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    onConfirm(name, selectedDistro, selectedBackend, vcpus.toInt(), memMb.toInt(), diskMb.toInt())
                },
                shape = RoundedCornerShape(10.dp)
            ) { Text("Buat", maxLines = 1, softWrap = false) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Batal", maxLines = 1, softWrap = false) }
        }
    )
}

@Composable
private fun BackendChip(label: String, selected: Boolean, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(8.dp))
            .background(if (selected) TerAppColors.Emerald.copy(alpha = 0.2f) else TerAppColors.SurfaceElevated)
            .border(1.dp, if (selected) TerAppColors.Emerald else TerAppColors.Border, RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 7.dp)
    ) {
        Text(
            label,
            color = if (selected) TerAppColors.Emerald else TerAppColors.TextMuted,
            fontSize = 11.sp,
            fontFamily = MonoFont,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            softWrap = false
        )
    }
}

@Composable
private fun PortBadge(label: String, active: Boolean) {
    val tint = if (active) TerAppColors.Cyan else TerAppColors.TextMuted
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(tint.copy(alpha = if (active) 0.12f else 0.08f))
            .border(1.dp, tint.copy(alpha = if (active) 0.45f else 0.25f), RoundedCornerShape(6.dp))
            .padding(horizontal = 7.dp, vertical = 3.dp)
    ) {
        Text(
            text = label,
            color = tint,
            fontSize = 10.sp,
            fontFamily = MonoFont,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            softWrap = false
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PortForwardDialog(
    vm: VmProfileInfo,
    onDismiss: () -> Unit,
    onSave: (portForwards: String, lanExpose: Boolean) -> String?
) {
    var portsText by remember(vm.id) { mutableStateOf(vm.portForwards) }
    var lanExpose by remember(vm.id) { mutableStateOf(vm.lanExpose) }
    var errorMsg by remember { mutableStateOf<String?>(null) }

    val commonTokens = listOf("3000", "5173", "8000", "8080", "8081:80", "2222:22")
    val currentTokens = portsText.split(',').map { it.trim() }.filter { it.isNotEmpty() }

    fun toggleToken(token: String) {
        val next = currentTokens.toMutableList()
        if (next.contains(token)) {
            next.removeAll { it == token }
        } else {
            next.add(token)
        }
        portsText = next.joinToString(",")
        errorMsg = null
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = TerAppColors.Surface,
        title = { Text("Port Forwarding TCP", color = TerAppColors.TextPrimary) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Text(
                    "Preset cepat",
                    color = TerAppColors.TextMuted,
                    fontSize = 11.sp
                )
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    BackendChip(
                        label = "Web Dev",
                        selected = portsText.trim() == "3000,5173,8000,8080",
                        onClick = {
                            portsText = "3000,5173,8000,8080"
                            errorMsg = null
                        }
                    )
                    BackendChip(
                        label = "Kosongkan",
                        selected = currentTokens.isEmpty(),
                        onClick = {
                            portsText = ""
                            errorMsg = null
                        }
                    )
                }

                Text(
                    "Port dev umum (ketuk untuk tambah/hapus)",
                    color = TerAppColors.TextMuted,
                    fontSize = 11.sp
                )
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    commonTokens.forEach { token ->
                        BackendChip(
                            label = if (token.contains(':')) token.replace(':', '→') else token,
                            selected = currentTokens.contains(token),
                            onClick = { toggleToken(token) }
                        )
                    }
                }

                OutlinedTextField(
                    value = portsText,
                    onValueChange = {
                        portsText = it
                        errorMsg = null
                    },
                    label = { Text("Daftar Port TCP") },
                    placeholder = { Text("3000,5173,8000,8080,8081:80") },
                    maxLines = 3,
                    isError = errorMsg != null,
                    modifier = Modifier.fillMaxWidth()
                )
                Text(
                    "Pisahkan koma. Format: PORT atau HOST:GUEST (port host 1024–65535; mis. 8080:80 untuk port 80 di Linux).",
                    color = TerAppColors.TextMuted,
                    fontSize = 11.sp,
                    lineHeight = 15.sp
                )

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                        Text(
                            "Akses dari LAN Wi-Fi (0.0.0.0)",
                            color = TerAppColors.TextPrimary,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium
                        )
                        Text(
                            "OFF: hanya browser HP (127.0.0.1) · ON: bisa dari PC/HP lain di 1 Wi-Fi",
                            color = TerAppColors.TextMuted,
                            fontSize = 10.sp,
                            lineHeight = 14.sp
                        )
                    }
                    Switch(checked = lanExpose, onCheckedChange = { lanExpose = it })
                }

                if (errorMsg != null) {
                    Text(
                        text = errorMsg.orEmpty(),
                        color = TerAppColors.Error,
                        fontSize = 11.sp,
                        lineHeight = 15.sp
                    )
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    val err = onSave(portsText, lanExpose)
                    if (err == null) {
                        onDismiss()
                    } else {
                        errorMsg = err
                    }
                },
                shape = RoundedCornerShape(10.dp)
            ) { Text("Simpan", maxLines = 1, softWrap = false) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Batal", maxLines = 1, softWrap = false) }
        }
    )
}
