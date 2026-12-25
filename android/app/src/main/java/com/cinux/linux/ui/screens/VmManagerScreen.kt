package com.cinux.linux.ui.screens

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
import androidx.compose.foundation.layout.heightIn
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
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.Memory
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.Tune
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
import androidx.compose.runtime.mutableIntStateOf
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
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.cinux.linux.bridge.ActiveVmState
import com.cinux.linux.bridge.DistroEntry
import com.cinux.linux.bridge.VmProfileInfo
import com.cinux.linux.ui.theme.MonoFont
import com.cinux.linux.ui.theme.TerAppColors
import org.json.JSONObject

data class DownloadProgressState(
    val activeLabel: String? = null,
    val downloadedBytes: Long = 0,
    val totalBytes: Long = 0,
    val statusMessage: String? = null
)

data class SharedStorageState(
    val permissionGranted: Boolean = false,
    val hostPath: String = "/storage/emulated/0/cinux",
    val ready: Boolean = false
)

@Composable
fun VmManagerScreen(
    vms: List<VmProfileInfo>,
    catalog: List<DistroEntry>,
    activeState: ActiveVmState,
    downloadState: DownloadProgressState,
    storageState: SharedStorageState,
    onRequestStoragePermission: () -> Unit,
    onCreateVm: (name: String, distroId: String, backend: String, vcpus: Int, memMb: Int, diskMb: Int, cloneBaseImage: Boolean) -> Unit,
    onStartVm: (VmProfileInfo) -> Unit,
    onStopVm: () -> Unit,
    onDeleteVm: (String) -> Unit,
    onToggleNet: (String, Boolean) -> Unit,
    onUpdateVmSettings: (vmId: String, settingsJson: String) -> String?,
    onResizeVmDisk: (vmId: String, newSizeMb: Int) -> String?,
    onImportDisk: (String) -> Unit,
    onImportKernel: (String) -> Unit,
    onBootCatalog: (DistroEntry) -> Unit,
    onDownloadDistro: (DistroEntry) -> Unit,
    modifier: Modifier = Modifier
) {
    var showCreateDialog by remember { mutableStateOf(false) }
    var settingsTarget by remember { mutableStateOf<Pair<VmProfileInfo, Int>?>(null) }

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
            item(key = "shared-storage-card") {
                SharedStorageCard(
                    storageState = storageState,
                    onRequestPermission = onRequestStoragePermission
                )
            }

            items(vms, key = { "vm:${it.id}" }) { vm ->
                val isRunning = activeState.vmId == vm.id && activeState.status == "running"
                VmCard(
                    vm = vm,
                    isRunning = isRunning,
                    onStart = { onStartVm(vm) },
                    onStop = onStopVm,
                    onDelete = { onDeleteVm(vm.id) },
                    onToggleNet = { enabled -> onToggleNet(vm.id, enabled) },
                    onOpenSettings = { tabIdx -> settingsTarget = vm to tabIdx },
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
            onConfirm = { name, distroId, backend, vcpus, memMb, diskMb, cloneBase ->
                showCreateDialog = false
                onCreateVm(name, distroId, backend, vcpus, memMb, diskMb, cloneBase)
            }
        )
    }

    settingsTarget?.let { (targetVm, initialTab) ->
        val freshVm = vms.firstOrNull { it.id == targetVm.id } ?: targetVm
        VmSettingsDialog(
            vm = freshVm,
            isRunning = activeState.vmId == freshVm.id && activeState.status == "running",
            initialTab = initialTab,
            storageState = storageState,
            onRequestStoragePermission = onRequestStoragePermission,
            onDismiss = { settingsTarget = null },
            onSave = { json -> onUpdateVmSettings(freshVm.id, json) },
            onResizeDisk = { newMb -> onResizeVmDisk(freshVm.id, newMb) },
            onImportDisk = { onImportDisk(freshVm.id) },
            onImportKernel = { onImportKernel(freshVm.id) }
        )
    }
}

@Composable
private fun SharedStorageCard(
    storageState: SharedStorageState,
    onRequestPermission: () -> Unit
) {
    val accent = if (storageState.ready) TerAppColors.Emerald else TerAppColors.Amber
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(TerAppColors.Surface)
            .border(1.dp, accent.copy(alpha = 0.45f), RoundedCornerShape(12.dp))
            .padding(14.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.weight(1f)
            ) {
                Icon(
                    Icons.Default.FolderOpen,
                    contentDescription = null,
                    tint = accent,
                    modifier = Modifier.size(18.dp)
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    "Storage Android (/sdcard/cinux)",
                    color = TerAppColors.TextPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Spacer(Modifier.width(8.dp))
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .background(accent.copy(alpha = 0.16f))
                    .border(1.dp, accent.copy(alpha = 0.5f), RoundedCornerShape(6.dp))
                    .padding(horizontal = 8.dp, vertical = 3.dp)
            ) {
                Text(
                    if (storageState.ready) "Aktif" else "Perlu Izin",
                    color = accent,
                    fontSize = 10.sp,
                    fontFamily = MonoFont,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    softWrap = false
                )
            }
        }
        Spacer(Modifier.height(6.dp))
        Text(
            if (storageState.ready) {
                "Terisolasi 1 folder saja · mount otomatis di /mnt/cinux (/sdcard/cinux, ~/cinux)"
            } else {
                "Izinkan akses file agar Linux hanya dapat mengakses 1 folder khusus /sdcard/cinux"
            },
            color = TerAppColors.TextMuted,
            fontSize = 11.sp,
            lineHeight = 15.sp
        )
        if (!storageState.ready) {
            Spacer(Modifier.height(8.dp))
            OutlinedButton(
                onClick = onRequestPermission,
                shape = RoundedCornerShape(8.dp),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
            ) {
                Text("Beri Izin", fontSize = 12.sp, maxLines = 1, softWrap = false)
            }
        }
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
    onOpenSettings: (Int) -> Unit,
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
                        .clickable { onOpenSettings(0) },
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        Icons.Default.Tune,
                        contentDescription = "Pengaturan",
                        tint = TerAppColors.Cyan,
                        modifier = Modifier.size(18.dp)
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
            if (vm.diskReadonly) {
                StatChip("RO")
            }
            if (vm.sharedFolderEnabled) {
                StatChip("/sdcard/cinux")
            }
            if (vm.isolateHostLoopback) {
                StatChip("Isolated")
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
                onClick = { onOpenSettings(2) },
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
                onClick = { onOpenSettings(0) },
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(Icons.Default.Tune, contentDescription = null, modifier = Modifier.size(15.dp))
                Spacer(Modifier.width(4.dp))
                Text("Atur", fontSize = 12.sp, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            }
            OutlinedButton(
                onClick = onImportDisk,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(Icons.Default.FolderOpen, contentDescription = null, modifier = Modifier.size(15.dp))
                Spacer(Modifier.width(4.dp))
                Text("Disk", fontSize = 12.sp, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            }
            OutlinedButton(
                onClick = onImportKernel,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(Icons.Default.Memory, contentDescription = null, modifier = Modifier.size(15.dp))
                Spacer(Modifier.width(4.dp))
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
    onConfirm: (String, String, String, Int, Int, Int, Boolean) -> Unit
) {
    val orderedCatalog = remember(catalog) {
        catalog.sortedByDescending { it.downloaded }
    }
    val initialEntry = orderedCatalog.firstOrNull()
    var name by remember { mutableStateOf(initialEntry?.name?.substringBefore(" (") ?: "Debian ARM64") }
    var nameEdited by remember { mutableStateOf(false) }
    var selectedDistro by remember { mutableStateOf(initialEntry?.id ?: "armbian-bookworm-minimal") }
    var selectedBackend by remember { mutableStateOf("auto") }
    var vcpus by remember { mutableFloatStateOf(2f) }
    var memMb by remember { mutableFloatStateOf((initialEntry?.defaultMemoryMb ?: 1024L).toFloat().coerceIn(256f, 4096f)) }
    var diskMb by remember { mutableFloatStateOf((initialEntry?.defaultDiskMb ?: 2048L).toFloat().coerceIn(256f, 8192f)) }
    var cloneBaseImage by remember { mutableStateOf(initialEntry?.downloaded == true && initialEntry.id != "alpine-uml-instant") }

    val selectedEntry = orderedCatalog.firstOrNull { it.id == selectedDistro }
    val canClone = selectedEntry != null &&
        selectedEntry.downloaded &&
        selectedEntry.id != "alpine-uml-instant" &&
        !selectedEntry.localPath.isNullOrBlank() &&
        selectedEntry.localPath.endsWith(".gz").not()

    val backends = listOf(
        "auto" to "Auto",
        "avf" to "AVF",
        "kvm_rust_vmm" to "KVM",
        "uml_arm64" to "UML",
        "qemu_aarch64" to "QEMU",
        "diagnostic_shell" to "Shell"
    )

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth(0.94f)
                .heightIn(max = 640.dp)
                .clip(RoundedCornerShape(16.dp))
                .background(TerAppColors.Surface)
                .border(1.dp, TerAppColors.Border, RoundedCornerShape(16.dp))
                .padding(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    "Buat VM ARM64 Baru",
                    color = TerAppColors.TextPrimary,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                Box(
                    modifier = Modifier
                        .size(34.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onDismiss),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(Icons.Default.Close, contentDescription = "Tutup", tint = TerAppColors.TextMuted)
                }
            }

            Spacer(Modifier.height(10.dp))
            Column(
                modifier = Modifier
                    .weight(1f, fill = false)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(
                    value = name,
                    onValueChange = {
                        name = it
                        nameEdited = true
                    },
                    label = { Text("Nama VM") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Text(
                    "Base Distro (${orderedCatalog.size} tersedia, yang terunduh di atas)",
                    color = TerAppColors.TextMuted,
                    fontSize = 11.sp
                )
                orderedCatalog.forEach { d ->
                    val chosen = d.id == selectedDistro
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (chosen) TerAppColors.Cyan.copy(alpha = 0.16f) else TerAppColors.SurfaceElevated)
                            .border(1.dp, if (chosen) TerAppColors.Cyan else TerAppColors.Border, RoundedCornerShape(8.dp))
                            .clickable {
                                selectedDistro = d.id
                                if (!nameEdited) {
                                    name = d.name.substringBefore(" (")
                                }
                                memMb = d.defaultMemoryMb.toFloat().coerceIn(256f, 4096f)
                                diskMb = d.defaultDiskMb.toFloat().coerceIn(256f, 8192f)
                                cloneBaseImage = d.downloaded && d.id != "alpine-uml-instant" && d.localPath?.endsWith(".gz") == false
                            }
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                d.name,
                                color = TerAppColors.TextPrimary,
                                fontSize = 12.sp,
                                fontWeight = if (chosen) FontWeight.SemiBold else FontWeight.Normal,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                "${d.family} · ${d.arch}",
                                color = TerAppColors.TextMuted,
                                fontSize = 10.sp,
                                fontFamily = MonoFont,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        if (d.downloaded) {
                            Spacer(Modifier.width(8.dp))
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(4.dp))
                                    .background(TerAppColors.Emerald.copy(alpha = 0.16f))
                                    .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.5f), RoundedCornerShape(4.dp))
                                    .padding(horizontal = 6.dp, vertical = 2.dp)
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

                if (canClone) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(TerAppColors.SurfaceElevated)
                            .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.35f), RoundedCornerShape(8.dp))
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                            Text(
                                "Salin dari image terunduh",
                                color = TerAppColors.TextPrimary,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium
                            )
                            Text(
                                "ON: membuat salinan disk mandiri siap boot · OFF: disk kosong sparse",
                                color = TerAppColors.TextMuted,
                                fontSize = 10.sp,
                                lineHeight = 14.sp
                            )
                        }
                        Switch(checked = cloneBaseImage, onCheckedChange = { cloneBaseImage = it })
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
                Slider(value = vcpus, onValueChange = { vcpus = it }, valueRange = 1f..8f, steps = 6)
                Slider(value = memMb, onValueChange = { memMb = it }, valueRange = 256f..4096f, steps = 14)
                if (selectedDistro != "alpine-uml-instant") {
                    Text(
                        if (canClone && cloneBaseImage) "Ukuran Minimum Disk: ${diskMb.toInt()} MiB" else "Sparse Disk: ${diskMb.toInt()} MiB",
                        color = TerAppColors.TextPrimary,
                        fontSize = 12.sp,
                        fontFamily = MonoFont
                    )
                    Slider(value = diskMb, onValueChange = { diskMb = it }, valueRange = 256f..8192f, steps = 15)
                }
            }

            Spacer(Modifier.height(12.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically
            ) {
                TextButton(onClick = onDismiss) { Text("Batal", maxLines = 1, softWrap = false) }
                Spacer(Modifier.width(8.dp))
                Button(
                    onClick = {
                        onConfirm(
                            name,
                            selectedDistro,
                            selectedBackend,
                            vcpus.toInt(),
                            memMb.toInt(),
                            diskMb.toInt(),
                            canClone && cloneBaseImage
                        )
                    },
                    shape = RoundedCornerShape(10.dp)
                ) { Text("Buat", maxLines = 1, softWrap = false) }
            }
        }
    }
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
private fun VmSettingsDialog(
    vm: VmProfileInfo,
    isRunning: Boolean,
    initialTab: Int,
    storageState: SharedStorageState,
    onRequestStoragePermission: () -> Unit,
    onDismiss: () -> Unit,
    onSave: (String) -> String?,
    onResizeDisk: (Int) -> String?,
    onImportDisk: () -> Unit,
    onImportKernel: () -> Unit
) {
    var activeTab by remember(vm.id, initialTab) { mutableIntStateOf(initialTab.coerceIn(0, 3)) }
    var name by remember(vm.id) { mutableStateOf(vm.name) }
    var hostname by remember(vm.id) { mutableStateOf(vm.hostname) }
    var backend by remember(vm.id) { mutableStateOf(vm.backend) }
    var vcpus by remember(vm.id) { mutableFloatStateOf(vm.vcpus.toFloat().coerceIn(1f, 8f)) }
    var memMb by remember(vm.id) { mutableFloatStateOf(vm.memoryMb.toFloat().coerceIn(256f, 4096f)) }
    var extraEnv by remember(vm.id) { mutableStateOf(vm.extraEnv) }
    var startupCmd by remember(vm.id) { mutableStateOf(vm.startupCmd) }

    var diskReadonly by remember(vm.id) { mutableStateOf(vm.diskReadonly) }
    var sharedFolder by remember(vm.id) { mutableStateOf(vm.sharedFolderEnabled) }

    var netEnabled by remember(vm.id) { mutableStateOf(vm.netEnabled) }
    var guestIp by remember(vm.id) { mutableStateOf(vm.guestIp) }
    var gatewayIp by remember(vm.id) { mutableStateOf(vm.gatewayIp) }
    var dnsServers by remember(vm.id) { mutableStateOf(vm.dnsServers) }
    var macAddress by remember(vm.id) { mutableStateOf(vm.macAddress) }
    var isolateLoopback by remember(vm.id) { mutableStateOf(vm.isolateHostLoopback) }
    var portsText by remember(vm.id) { mutableStateOf(vm.portForwards) }
    var lanExpose by remember(vm.id) { mutableStateOf(vm.lanExpose) }

    var cmdline by remember(vm.id) { mutableStateOf(vm.cmdline) }
    var autoBootstrap by remember(vm.id) { mutableStateOf(vm.autoBootstrap) }
    var clearKernel by remember(vm.id) { mutableStateOf(false) }
    var clearInitrd by remember(vm.id) { mutableStateOf(false) }

    var errorMsg by remember { mutableStateOf<String?>(null) }

    val tabLabels = listOf("Sistem", "Storage", "Jaringan", "Boot")
    val backends = listOf(
        "auto" to "Auto",
        "avf" to "AVF",
        "kvm_rust_vmm" to "KVM",
        "uml_arm64" to "UML",
        "qemu_aarch64" to "QEMU",
        "diagnostic_shell" to "Shell"
    )
    val commonTokens = listOf("3000", "5173", "8000", "8080", "8081:80", "2222:22")
    val currentTokens = portsText.split(',').map { it.trim() }.filter { it.isNotEmpty() }

    fun toggleToken(token: String) {
        val next = currentTokens.toMutableList()
        if (next.contains(token)) next.removeAll { it == token } else next.add(token)
        portsText = next.joinToString(",")
        errorMsg = null
    }

    fun applyInitPreset(initToken: String) {
        val kept = cmdline.split(" ").map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("init=") }
        cmdline = (kept + initToken).joinToString(" ")
        errorMsg = null
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth(0.94f)
                .heightIn(max = 640.dp)
                .clip(RoundedCornerShape(16.dp))
                .background(TerAppColors.Surface)
                .border(1.dp, TerAppColors.Border, RoundedCornerShape(16.dp))
                .padding(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        "Pengaturan VM",
                        color = TerAppColors.TextPrimary,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.Bold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        vm.name,
                        color = TerAppColors.TextMuted,
                        fontSize = 11.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Box(
                    modifier = Modifier
                        .size(34.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onDismiss),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(Icons.Default.Close, contentDescription = "Tutup", tint = TerAppColors.TextMuted)
                }
            }

            Spacer(Modifier.height(10.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                tabLabels.forEachIndexed { idx, label ->
                    val selected = activeTab == idx
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (selected) TerAppColors.Cyan.copy(alpha = 0.2f) else TerAppColors.SurfaceElevated)
                            .border(1.dp, if (selected) TerAppColors.Cyan else TerAppColors.Border, RoundedCornerShape(8.dp))
                            .clickable { activeTab = idx }
                            .padding(vertical = 8.dp),
                        contentAlignment = Alignment.Center
                    ) {
                        Text(
                            label,
                            color = if (selected) TerAppColors.Cyan else TerAppColors.TextMuted,
                            fontSize = 11.sp,
                            fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                }
            }

            Spacer(Modifier.height(12.dp))
            Column(
                modifier = Modifier
                    .weight(1f, fill = false)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                when (activeTab) {
                    0 -> {
                        OutlinedTextField(
                            value = name,
                            onValueChange = { name = it; errorMsg = null },
                            label = { Text("Nama VM") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = hostname,
                            onValueChange = { hostname = it; errorMsg = null },
                            label = { Text("Hostname Guest") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        Text("Backend Virtualisasi", color = TerAppColors.TextMuted, fontSize = 11.sp)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            backends.forEach { (id, label) ->
                                BackendChip(label, backend == id) { backend = id }
                            }
                        }
                        Text(
                            "vCPU: ${vcpus.toInt()}  ·  RAM: ${memMb.toInt()} MiB",
                            color = TerAppColors.TextPrimary,
                            fontSize = 12.sp,
                            fontFamily = MonoFont
                        )
                        Slider(value = vcpus, onValueChange = { vcpus = it }, valueRange = 1f..8f, steps = 6)
                        Slider(value = memMb, onValueChange = { memMb = it }, valueRange = 256f..4096f, steps = 14)
                        Text(
                            "Catatan: UML ARM64 berjalan 1 core guest; nilai vCPU aktif di AVF, KVM, dan QEMU.",
                            color = TerAppColors.TextMuted,
                            fontSize = 10.sp,
                            lineHeight = 14.sp
                        )
                        OutlinedTextField(
                            value = extraEnv,
                            onValueChange = { extraEnv = it; errorMsg = null },
                            label = { Text("Extra Env (KEY=VALUE per baris)") },
                            placeholder = { Text("NODE_ENV=development\nAPP_PORT=3000") },
                            minLines = 2,
                            maxLines = 4,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = startupCmd,
                            onValueChange = { startupCmd = it; errorMsg = null },
                            label = { Text("Startup Command (opsional)") },
                            placeholder = { Text("mis. echo Siap ngoding") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }
                    1 -> {
                        Text(
                            "Disk: ${if (vm.diskPath.isEmpty()) "(mode initramfs RAM)" else vm.diskPath.substringAfterLast('/')}",
                            color = TerAppColors.TextPrimary,
                            fontSize = 12.sp,
                            fontFamily = MonoFont
                        )
                        Text(
                            "Ukuran file saat ini: ${vm.diskSizeMb} MiB",
                            color = TerAppColors.TextMuted,
                            fontSize = 11.sp,
                            fontFamily = MonoFont
                        )
                        OutlinedButton(
                            onClick = onImportDisk,
                            shape = RoundedCornerShape(10.dp),
                            modifier = Modifier.fillMaxWidth()
                        ) {
                            Icon(Icons.Default.FolderOpen, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Impor / Ganti File Disk", fontSize = 12.sp, maxLines = 1, softWrap = false)
                        }
                        if (vm.diskPath.isNotEmpty()) {
                            Text("Perbesar Ukuran Disk (grow-only)", color = TerAppColors.TextMuted, fontSize = 11.sp)
                            if (isRunning) {
                                Text(
                                    "Hentikan VM terlebih dahulu untuk memperbesar disk.",
                                    color = TerAppColors.Amber,
                                    fontSize = 11.sp
                                )
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                listOf(512 to "+512 MiB", 1024 to "+1 GiB", 2048 to "+2 GiB").forEach { (delta, lbl) ->
                                    OutlinedButton(
                                        onClick = {
                                            val err = onResizeDisk((vm.diskSizeMb + delta).toInt())
                                            errorMsg = err
                                        },
                                        enabled = !isRunning,
                                        shape = RoundedCornerShape(8.dp),
                                        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 6.dp),
                                        modifier = Modifier.weight(1f)
                                    ) {
                                        Text(lbl, fontSize = 11.sp, maxLines = 1, softWrap = false)
                                    }
                                }
                            }
                            Text(
                                "Setelah file disk diperbesar, perluas partisi di dalam Linux via growpart / resize2fs.",
                                color = TerAppColors.TextMuted,
                                fontSize = 10.sp,
                                lineHeight = 14.sp
                            )
                        }
                        HorizontalDivider(color = TerAppColors.Border)
                        SettingSwitchRow(
                            title = "Mode Read-Only (ro)",
                            subtitle = "Melindungi disk dari perubahan (cocok untuk uji coba aman)",
                            checked = diskReadonly,
                            onCheckedChange = { diskReadonly = it }
                        )
                        SettingSwitchRow(
                            title = "Folder Android (/sdcard/cinux)",
                            subtitle = "Isolasi 1 folder via hostfs → /mnt/cinux (shortcut /sdcard/cinux & ~/cinux)",
                            checked = sharedFolder,
                            onCheckedChange = { sharedFolder = it }
                        )
                        if (sharedFolder) {
                            if (storageState.ready) {
                                Text(
                                    "Host: ${storageState.hostPath} → Linux: /mnt/cinux",
                                    color = TerAppColors.Emerald,
                                    fontSize = 10.sp,
                                    fontFamily = MonoFont,
                                    lineHeight = 14.sp
                                )
                            } else {
                                Text(
                                    "Izin storage Android belum aktif. Ketuk tombol di bawah lalu aktifkan untuk Cinux.",
                                    color = TerAppColors.Amber,
                                    fontSize = 10.sp,
                                    lineHeight = 14.sp
                                )
                                OutlinedButton(
                                    onClick = onRequestStoragePermission,
                                    shape = RoundedCornerShape(8.dp),
                                    modifier = Modifier.fillMaxWidth()
                                ) {
                                    Text("Beri Izin /sdcard/cinux", fontSize = 12.sp, maxLines = 1, softWrap = false)
                                }
                            }
                        }
                    }
                    2 -> {
                        SettingSwitchRow(
                            title = "Aktifkan Network (umnet + passt)",
                            subtitle = "MATI: mode offline sepenuhnya",
                            checked = netEnabled,
                            onCheckedChange = { netEnabled = it }
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            OutlinedTextField(
                                value = guestIp,
                                onValueChange = { guestIp = it; errorMsg = null },
                                label = { Text("Guest IP") },
                                singleLine = true,
                                modifier = Modifier.weight(1f)
                            )
                            OutlinedTextField(
                                value = gatewayIp,
                                onValueChange = { gatewayIp = it; errorMsg = null },
                                label = { Text("Gateway IP") },
                                singleLine = true,
                                modifier = Modifier.weight(1f)
                            )
                        }
                        OutlinedTextField(
                            value = dnsServers,
                            onValueChange = { dnsServers = it; errorMsg = null },
                            label = { Text("DNS Servers (pisah koma)") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = macAddress,
                            onValueChange = { macAddress = it; errorMsg = null },
                            label = { Text("MAC Address") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        SettingSwitchRow(
                            title = "Isolasi Host Loopback",
                            subtitle = "Cegah guest Linux mengakses service localhost Android lewat gateway",
                            checked = isolateLoopback,
                            onCheckedChange = { isolateLoopback = it }
                        )
                        HorizontalDivider(color = TerAppColors.Border)
                        Text("Port Forwarding TCP", color = TerAppColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            BackendChip(
                                label = "Web Dev",
                                selected = portsText.trim() == "3000,5173,8000,8080",
                                onClick = { portsText = "3000,5173,8000,8080"; errorMsg = null }
                            )
                            BackendChip(
                                label = "Kosongkan",
                                selected = currentTokens.isEmpty(),
                                onClick = { portsText = ""; errorMsg = null }
                            )
                        }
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
                            onValueChange = { portsText = it; errorMsg = null },
                            label = { Text("Daftar Port TCP") },
                            placeholder = { Text("3000,5173,8000,8080,8081:80") },
                            maxLines = 2,
                            modifier = Modifier.fillMaxWidth()
                        )
                        SettingSwitchRow(
                            title = "Akses dari LAN Wi-Fi (0.0.0.0)",
                            subtitle = "OFF: hanya browser HP (127.0.0.1) · ON: bisa dari PC/HP lain di 1 Wi-Fi",
                            checked = lanExpose,
                            onCheckedChange = { lanExpose = it }
                        )
                    }
                    3 -> {
                        Text(
                            "Kernel: ${if (clearKernel || vm.kernelPath == null) "Default / UML 7.2 bundled" else vm.kernelPath.substringAfterLast('/')}",
                            color = TerAppColors.Emerald,
                            fontSize = 11.sp,
                            fontFamily = MonoFont
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            OutlinedButton(
                                onClick = onImportKernel,
                                shape = RoundedCornerShape(8.dp),
                                modifier = Modifier.weight(1f)
                            ) { Text("Impor Kernel", fontSize = 12.sp, maxLines = 1, softWrap = false) }
                            if (vm.kernelPath != null && !clearKernel) {
                                OutlinedButton(
                                    onClick = { clearKernel = true },
                                    shape = RoundedCornerShape(8.dp)
                                ) { Text("Reset", fontSize = 12.sp, maxLines = 1, softWrap = false) }
                            }
                        }
                        if (vm.initrdPath != null && !clearInitrd) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text(
                                    "Initrd: ${vm.initrdPath.substringAfterLast('/')}",
                                    color = TerAppColors.TextMuted,
                                    fontSize = 11.sp,
                                    fontFamily = MonoFont,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f)
                                )
                                TextButton(onClick = { clearInitrd = true }) {
                                    Text("Lepas", fontSize = 11.sp, color = TerAppColors.Error)
                                }
                            }
                        }
                        OutlinedTextField(
                            value = cmdline,
                            onValueChange = { cmdline = it; errorMsg = null },
                            label = { Text("Kernel Cmdline") },
                            minLines = 2,
                            maxLines = 3,
                            modifier = Modifier.fillMaxWidth()
                        )
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            listOf("init=/bin/bash", "init=/sbin/init", "init=/bin/sh").forEach { preset ->
                                BackendChip(preset, cmdline.contains(preset)) { applyInitPreset(preset) }
                            }
                        }
                        SettingSwitchRow(
                            title = "Auto-Bootstrap (Net, DNS & TTY)",
                            subtitle = "Otomatis mount /proc, /sys, /dev/pts, konfigurasi vec0, DNS, dan setsid /dev/tty0 saat boot",
                            checked = autoBootstrap,
                            onCheckedChange = { autoBootstrap = it }
                        )
                    }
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

            Spacer(Modifier.height(12.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically
            ) {
                TextButton(onClick = onDismiss) { Text("Batal", maxLines = 1, softWrap = false) }
                Spacer(Modifier.width(8.dp))
                Button(
                    onClick = {
                        val payload = JSONObject().apply {
                            put("name", name)
                            put("hostname", hostname)
                            put("backend", backend)
                            put("vcpus", vcpus.toInt())
                            put("memory_mb", memMb.toInt())
                            put("cmdline", cmdline)
                            put("net_enabled", netEnabled)
                            put("guest_ip", guestIp)
                            put("gateway_ip", gatewayIp)
                            put("dns_servers", dnsServers)
                            put("mac_address", macAddress)
                            put("isolate_host_loopback", isolateLoopback)
                            put("port_forwards", portsText)
                            put("lan_expose", lanExpose)
                            put("disk_readonly", diskReadonly)
                            put("shared_folder_enabled", sharedFolder)
                            put("auto_bootstrap", autoBootstrap)
                            put("extra_env", extraEnv)
                            put("startup_cmd", startupCmd)
                            if (clearKernel) put("clear_kernel", true)
                            if (clearInitrd) put("clear_initrd", true)
                        }
                        val err = onSave(payload.toString())
                        if (err == null) {
                            onDismiss()
                        } else {
                            errorMsg = err
                        }
                    },
                    shape = RoundedCornerShape(10.dp)
                ) { Text("Simpan", maxLines = 1, softWrap = false) }
            }
        }
    }
}

@Composable
private fun SettingSwitchRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
            Text(
                title,
                color = TerAppColors.TextPrimary,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium
            )
            Text(
                subtitle,
                color = TerAppColors.TextMuted,
                fontSize = 10.sp,
                lineHeight = 14.sp
            )
        }
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}
