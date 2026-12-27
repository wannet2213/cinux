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
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.Memory
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material.icons.filled.Tune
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
import androidx.compose.runtime.LaunchedEffect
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
    runningVmIds: Set<String> = emptySet(),
    downloadState: DownloadProgressState,
    storageState: SharedStorageState,
    recommendedBackend: String,
    preselectedBaseId: String?,
    onClearPreselectedBase: () -> Unit,
    onOpenBaseTab: () -> Unit,
    onRequestStoragePermission: () -> Unit,
    onCreateVm: (name: String, distroId: String, backend: String, vcpus: Int, memMb: Int, diskMb: Int, cloneBaseImage: Boolean, initMode: String) -> Unit,
    onStartVm: (VmProfileInfo) -> Unit,
    onOpenVmTab: (String) -> Unit = {},
    onStopVm: (String) -> Unit,
    onDeleteVm: (String) -> Unit,
    onToggleNet: (String, Boolean) -> Unit,
    onUpdateVmSettings: (vmId: String, settingsJson: String) -> String?,
    onResizeVmDisk: (vmId: String, newSizeMb: Int) -> String?,
    onImportDisk: (String) -> Unit,
    onImportKernel: (String) -> Unit,
    onOpenUrl: (String) -> Unit = {},
    modifier: Modifier = Modifier
) {
    var showCreateDialog by remember { mutableStateOf(false) }
    var dialogInitialBaseId by remember { mutableStateOf<String?>(null) }
    var settingsTarget by remember { mutableStateOf<Pair<VmProfileInfo, Int>?>(null) }
    var deleteTarget by remember { mutableStateOf<VmProfileInfo?>(null) }

    LaunchedEffect(preselectedBaseId) {
        if (!preselectedBaseId.isNullOrBlank()) {
            dialogInitialBaseId = preselectedBaseId
            showCreateDialog = true
        }
    }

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
                    if (runningVmIds.size >= 2) {
                        "${runningVmIds.size} VM aktif berjalan bersamaan"
                    } else {
                        "Image Debian / Armbian native tanpa translasi x86"
                    },
                    color = if (runningVmIds.size >= 2) TerAppColors.Emerald else TerAppColors.TextMuted,
                    fontSize = 12.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Spacer(Modifier.width(12.dp))
            Button(
                onClick = {
                    dialogInitialBaseId = null
                    showCreateDialog = true
                },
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

            if (vms.isEmpty()) {
                item(key = "vm-empty") {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(TerAppColors.Surface)
                            .border(1.dp, TerAppColors.Border, RoundedCornerShape(12.dp))
                            .padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Text(
                            "Belum ada VM",
                            color = TerAppColors.TextPrimary,
                            fontSize = 15.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Text(
                            "Buat VM baru dari Base Image yang sudah siap, atau unduh/impor Base Image baru di tab Base.",
                            color = TerAppColors.TextMuted,
                            fontSize = 12.sp,
                            lineHeight = 17.sp
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            Button(
                                onClick = {
                                    dialogInitialBaseId = null
                                    showCreateDialog = true
                                },
                                shape = RoundedCornerShape(10.dp),
                                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Cyan),
                                modifier = Modifier.weight(1f)
                            ) {
                                Text("+ Buat VM Baru", fontSize = 12.sp, maxLines = 1, softWrap = false)
                            }
                            OutlinedButton(
                                onClick = onOpenBaseTab,
                                shape = RoundedCornerShape(10.dp),
                                modifier = Modifier.weight(1f)
                            ) {
                                Text("Buka Tab Base", fontSize = 12.sp, maxLines = 1, softWrap = false)
                            }
                        }
                    }
                }
            } else {
                items(vms, key = { "vm:${it.id}" }) { vm ->
                    val isRunning = vm.id in runningVmIds || (activeState.vmId == vm.id && activeState.status == "running")
                    VmCard(
                        vm = vm,
                        isRunning = isRunning,
                        recommendedBackend = recommendedBackend,
                        onStart = { onStartVm(vm) },
                        onOpenTab = { onOpenVmTab(vm.id) },
                        onStop = { onStopVm(vm.id) },
                        onDelete = { deleteTarget = vm },
                        onToggleNet = { enabled -> onToggleNet(vm.id, enabled) },
                        onOpenSettings = { tabIdx -> settingsTarget = vm to tabIdx },
                        onImportDisk = { onImportDisk(vm.id) },
                        onImportKernel = { onImportKernel(vm.id) },
                        onOpenUrl = onOpenUrl
                    )
                }
            }
        }
    }

    if (showCreateDialog) {
        CreateVmDialog(
            catalog = catalog,
            initialBaseId = dialogInitialBaseId,
            onDismiss = {
                showCreateDialog = false
                dialogInitialBaseId = null
                onClearPreselectedBase()
            },
            onConfirm = { name, distroId, backend, vcpus, memMb, diskMb, cloneBase, initMode ->
                showCreateDialog = false
                dialogInitialBaseId = null
                onClearPreselectedBase()
                onCreateVm(name, distroId, backend, vcpus, memMb, diskMb, cloneBase, initMode)
            }
        )
    }

    settingsTarget?.let { (targetVm, initialTab) ->
        val freshVm = vms.firstOrNull { it.id == targetVm.id } ?: targetVm
        VmSettingsDialog(
            vm = freshVm,
            isRunning = freshVm.id in runningVmIds || (activeState.vmId == freshVm.id && activeState.status == "running"),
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

    deleteTarget?.let { target ->
        val isRunning = target.id in runningVmIds || (activeState.vmId == target.id && activeState.status == "running")
        val diskDetail = if (target.diskPath.isNotEmpty()) {
            "File disk ${target.diskPath.substringAfterLast('/')} (${target.diskSizeMb} MiB) akan dihapus permanen."
        } else {
            "Hanya profil VM yang dihapus (mode initramfs RAM)."
        }
        val bodyText = buildString {
            append("Yakin ingin menghapus VM \"${target.name}\"?\n\n")
            if (isRunning) {
                append("VM ini sedang berjalan dan akan dihentikan terlebih dahulu.\n\n")
            }
            append(diskDetail)
            append("\nBase Image dan folder /sdcard/cinux tidak ikut terhapus.")
        }
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            containerColor = TerAppColors.Surface,
            titleContentColor = TerAppColors.TextPrimary,
            textContentColor = TerAppColors.TextMuted,
            title = { Text("Hapus VM?", fontWeight = FontWeight.Bold) },
            text = { Text(bodyText, fontSize = 13.sp, lineHeight = 19.sp) },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) {
                    Text("Batal", maxLines = 1, softWrap = false)
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        deleteTarget = null
                        onDeleteVm(target.id)
                    },
                    shape = RoundedCornerShape(10.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Error)
                ) {
                    Text(
                        "Hapus",
                        color = TerAppColors.Background,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        softWrap = false
                    )
                }
            }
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
    recommendedBackend: String,
    onStart: () -> Unit,
    onOpenTab: () -> Unit,
    onStop: () -> Unit,
    onDelete: () -> Unit,
    onToggleNet: (Boolean) -> Unit,
    onOpenSettings: (Int) -> Unit,
    onImportDisk: () -> Unit,
    onImportKernel: () -> Unit,
    onOpenUrl: (String) -> Unit = {}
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
                if (isRunning) {
                    Box(
                        modifier = Modifier
                            .size(40.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(TerAppColors.Emerald.copy(alpha = 0.14f))
                            .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.45f), RoundedCornerShape(10.dp))
                            .clickable(onClick = onOpenTab),
                        contentAlignment = Alignment.Center
                    ) {
                        Icon(
                            Icons.Default.Terminal,
                            contentDescription = "Buka tab terminal VM",
                            tint = TerAppColors.Emerald,
                            modifier = Modifier.size(19.dp)
                        )
                    }
                }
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
            if (vm.initMode == "openrc") {
                StatChip("OpenRC")
            } else if (vm.initMode == "systemd_fast") {
                StatChip("systemd")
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
            val effectiveBackend = if (vm.backend == "auto") recommendedBackend else vm.backend
            val usesBundledUmlKernel = effectiveBackend == "uml_arm64"
            val kernelLabel = vm.kernelPath?.substringAfterLast('/')
                ?: if (usesBundledUmlKernel) "UML 7.2 bundled" else "(belum diatur)"
            Text(
                "Kernel: $kernelLabel",
                color = if (vm.kernelPath != null || usesBundledUmlKernel) TerAppColors.Emerald else TerAppColors.Amber,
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
                "Net (Native Rust NAT)",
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
                    val label = formatForwardBadgeLabel(token)
                    val hostPort = singleHostPortFromToken(token)
                    PortBadge(
                        label = label,
                        active = vm.netEnabled,
                        onClick = if (isRunning && vm.netEnabled && hostPort != null) {
                            { onOpenUrl("http://127.0.0.1:$hostPort") }
                        } else {
                            null
                        }
                    )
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
private fun defaultInitModeForBase(entry: DistroEntry?): String =
    if (entry != null &&
        entry.id != "alpine-uml-instant" &&
        (entry.id == "alpine-openrc-arm64" ||
            entry.family.contains("Alpine", ignoreCase = true) ||
            entry.name.contains("Alpine", ignoreCase = true))
    ) {
        "openrc"
    } else {
        "fast_shell"
    }

@Composable
private fun CreateVmDialog(
    catalog: List<DistroEntry>,
    initialBaseId: String? = null,
    onDismiss: () -> Unit,
    onConfirm: (String, String, String, Int, Int, Int, Boolean, String) -> Unit
) {
    val readyCatalog = remember(catalog) {
        catalog.filter { it.downloaded }
    }
    val initialEntry = remember(readyCatalog, initialBaseId) {
        readyCatalog.firstOrNull { it.id == initialBaseId } ?: readyCatalog.firstOrNull()
    }
    var name by remember(readyCatalog, initialBaseId) { mutableStateOf(initialEntry?.name?.substringBefore(" (") ?: "") }
    var nameEdited by remember(readyCatalog, initialBaseId) { mutableStateOf(false) }
    var selectedDistro by remember(readyCatalog, initialBaseId) { mutableStateOf(initialEntry?.id ?: "") }
    var selectedBackend by remember { mutableStateOf("auto") }
    var initMode by remember(readyCatalog, initialBaseId) { mutableStateOf(defaultInitModeForBase(initialEntry)) }
    var vcpus by remember { mutableFloatStateOf(2f) }
    var memMb by remember(readyCatalog, initialBaseId) { mutableFloatStateOf((initialEntry?.defaultMemoryMb ?: 1024L).toFloat().coerceIn(256f, 4096f)) }
    val initMinDiskMb = maxOf(initialEntry?.defaultDiskMb ?: 2048L, (initialEntry?.sizeBytes ?: 0L) / (1024L * 1024L))
    var diskMb by remember(readyCatalog, initialBaseId) { mutableFloatStateOf(initMinDiskMb.toFloat().coerceIn(256f, 8192f)) }

    val selectedEntry = readyCatalog.firstOrNull { it.id == selectedDistro }
    val minDiskForSelected = maxOf(
        256L,
        (selectedEntry?.sizeBytes ?: 0L) / (1024L * 1024L)
    ).toFloat().coerceAtMost(8192f)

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
                    "Base Distro (${readyCatalog.size} siap digunakan)",
                    color = TerAppColors.TextMuted,
                    fontSize = 11.sp
                )
                if (readyCatalog.isEmpty()) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(TerAppColors.SurfaceElevated)
                            .border(1.dp, TerAppColors.Amber.copy(alpha = 0.45f), RoundedCornerShape(8.dp))
                            .padding(12.dp)
                    ) {
                        Text(
                            "Belum ada image distro yang siap digunakan. Unduh atau impor image terlebih dahulu di tab Base.",
                            color = TerAppColors.Amber,
                            fontSize = 12.sp,
                            lineHeight = 17.sp
                        )
                    }
                } else {
                    readyCatalog.forEach { d ->
                        val chosen = d.id == selectedDistro
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (chosen) TerAppColors.Cyan.copy(alpha = 0.16f) else TerAppColors.SurfaceElevated)
                                .border(1.dp, if (chosen) TerAppColors.Cyan else TerAppColors.Border, RoundedCornerShape(8.dp))
                                .clickable {
                                    selectedDistro = d.id
                                    initMode = defaultInitModeForBase(d)
                                    if (!nameEdited) {
                                        name = d.name.substringBefore(" (")
                                    }
                                    memMb = d.defaultMemoryMb.toFloat().coerceIn(256f, 4096f)
                                    val baseMin = maxOf(d.defaultDiskMb, d.sizeBytes / (1024L * 1024L))
                                    diskMb = baseMin.toFloat().coerceIn(256f, 8192f)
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
                            Spacer(Modifier.width(8.dp))
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(4.dp))
                                    .background(TerAppColors.Emerald.copy(alpha = 0.16f))
                                    .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.5f), RoundedCornerShape(4.dp))
                                    .padding(horizontal = 6.dp, vertical = 2.dp)
                            ) {
                                Text(
                                    when {
                                        d.builtin -> "Bawaan"
                                        d.custom -> "Custom"
                                        else -> "Siap"
                                    },
                                    color = if (d.custom) TerAppColors.Cyan else TerAppColors.Emerald,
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

                if (selectedEntry != null && selectedEntry.id != "alpine-uml-instant") {
                    Text(
                        "Disk VM dibuat mandiri dari base (hapus base tidak memengaruhi VM).",
                        color = TerAppColors.TextMuted,
                        fontSize = 10.sp,
                        lineHeight = 14.sp
                    )
                }

                if (selectedEntry != null && selectedEntry.id != "alpine-uml-instant") {
                    Text("Mode Init (PID 1)", color = TerAppColors.TextMuted, fontSize = 11.sp)
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        BackendChip("Fast Shell (~1 dtk)", initMode == "fast_shell") {
                            initMode = "fast_shell"
                        }
                        BackendChip("OpenRC (rc-service)", initMode == "openrc") {
                            initMode = "openrc"
                        }
                        BackendChip("Systemd Fast (systemctl)", initMode == "systemd_fast") {
                            initMode = "systemd_fast"
                        }
                    }
                    Text(
                        buildString {
                            append(
                                when (initMode) {
                                    "openrc" -> "PID 1 init + OpenRC asli (rc-service, rc-status, rc-update) dengan auto-mount vec0, /sdcard/cinux & resize2fs."
                                    "systemd_fast" -> "PID 1 systemd asli (systemctl & journalctl) + optimasi boot cepat, journal RAM, vec0, /sdcard/cinux & auto-login root."
                                    else -> "Boot ~1 detik tanpa init manager (paling ringan)."
                                }
                            )
                            if (selectedEntry.id == "debian-12-uml-docker" && initMode == "systemd_fast") {
                                append("\nImage Debian 12 + Docker belum menyertakan systemd; Cinux akan memasang systemd otomatis via apt saat boot pertama (butuh Net aktif).")
                            }
                        },
                        color = TerAppColors.TextMuted,
                        fontSize = 10.sp,
                        lineHeight = 14.sp
                    )
                } else if (selectedEntry != null) {
                    Text(
                        "Mode Init: Fast Shell (initramfs RAM)",
                        color = TerAppColors.TextMuted,
                        fontSize = 10.sp,
                        lineHeight = 14.sp
                    )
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
                if (selectedEntry != null && selectedEntry.id != "alpine-uml-instant") {
                    val effectiveDiskMb = diskMb.coerceAtLeast(minDiskForSelected)
                    Text(
                        "Ukuran Disk Mandiri: ${effectiveDiskMb.toInt()} MiB",
                        color = TerAppColors.TextPrimary,
                        fontSize = 12.sp,
                        fontFamily = MonoFont
                    )
                    Slider(
                        value = effectiveDiskMb,
                        onValueChange = { diskMb = it.coerceAtLeast(minDiskForSelected) },
                        valueRange = minDiskForSelected..8192f.coerceAtLeast(minDiskForSelected)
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
                        val entry = selectedEntry ?: return@Button
                        onConfirm(
                            name,
                            entry.id,
                            selectedBackend,
                            vcpus.toInt(),
                            memMb.toInt(),
                            diskMb.coerceAtLeast(minDiskForSelected).toInt(),
                            entry.id != "alpine-uml-instant",
                            if (entry.id == "alpine-uml-instant") {
                                "fast_shell"
                            } else {
                                initMode
                            }
                        )
                    },
                    enabled = selectedEntry != null,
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
private fun PortBadge(label: String, active: Boolean, onClick: (() -> Unit)? = null) {
    val tint = if (active) TerAppColors.Cyan else TerAppColors.TextMuted
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(tint.copy(alpha = if (active) 0.12f else 0.08f))
            .border(1.dp, tint.copy(alpha = if (active) 0.45f else 0.25f), RoundedCornerShape(6.dp))
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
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
    onImportKernel: () -> Unit,
    onOpenUrl: (String) -> Unit = {}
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
    var initMode by remember(vm.id) { mutableStateOf(vm.initMode) }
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
                                "Partisi GPT/MBR & filesystem ext4 diperluas otomatis saat VM dijalankan.",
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
                        var quickTarget by remember(vm.id) { mutableStateOf("") }
                        var quickHostPort by remember(vm.id, portsText) {
                            mutableStateOf(suggestFreeHostPort(currentTokens, null))
                        }
                        SettingSwitchRow(
                            title = "Aktifkan Network (Native Rust NAT)",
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
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            OutlinedTextField(
                                value = quickTarget,
                                onValueChange = { raw ->
                                    quickTarget = raw
                                    errorMsg = null
                                    val cleaned = raw.trim().removePrefix("http://").removePrefix("https://").substringBefore('/')
                                    val tp = if (cleaned.contains(':')) cleaned.substringAfter(':').trim().toIntOrNull() else cleaned.trim().toIntOrNull()
                                    if (tp != null && tp in 1..65535) {
                                        quickHostPort = suggestFreeHostPort(currentTokens, tp)
                                    }
                                },
                                label = { Text("IP:Port / Port") },
                                placeholder = { Text("100.85.49.109:3000") },
                                singleLine = true,
                                modifier = Modifier.weight(1.4f)
                            )
                            OutlinedTextField(
                                value = quickHostPort,
                                onValueChange = { quickHostPort = it; errorMsg = null },
                                label = { Text("Port HP") },
                                singleLine = true,
                                modifier = Modifier.weight(0.75f)
                            )
                            OutlinedButton(
                                onClick = {
                                    val (tok, err) = buildForwardRuleToken(quickTarget, quickHostPort)
                                    if (err != null || tok == null) {
                                        errorMsg = err
                                    } else {
                                        portsText = (currentTokens + tok).joinToString(",")
                                        quickTarget = ""
                                        errorMsg = null
                                    }
                                },
                                shape = RoundedCornerShape(8.dp),
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 10.dp)
                            ) {
                                Text("+ Tambah", fontSize = 11.sp, maxLines = 1, softWrap = false)
                            }
                        }
                        OutlinedTextField(
                            value = portsText,
                            onValueChange = { portsText = it; errorMsg = null },
                            label = { Text("Daftar Port TCP") },
                            placeholder = { Text("3000,8081:100.85.49.109:3000") },
                            maxLines = 2,
                            modifier = Modifier.fillMaxWidth()
                        )
                        Text(
                            "Format: port, portHP:portVM, atau portHP:IP:port (mis. 8081:100.85.49.109:3000). Perubahan port forward langsung aktif tanpa restart VM.",
                            color = TerAppColors.TextMuted,
                            fontSize = 10.sp,
                            lineHeight = 14.sp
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
                        Text("Mode Init", color = TerAppColors.TextMuted, fontSize = 11.sp)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            BackendChip("Fast Shell", initMode == "fast_shell") {
                                initMode = "fast_shell"
                            }
                            BackendChip("OpenRC", initMode == "openrc") {
                                initMode = "openrc"
                                autoBootstrap = true
                            }
                            BackendChip("Systemd Fast", initMode == "systemd_fast") {
                                initMode = "systemd_fast"
                                autoBootstrap = true
                            }
                        }
                        Text(
                            buildString {
                                append(
                                    when (initMode) {
                                        "openrc" -> "PID 1 init + OpenRC asli (rc-service, rc-status, rc-update) dengan auto-mount vec0, /sdcard/cinux & resize2fs."
                                        "systemd_fast" -> "PID 1 systemd asli (systemctl & journalctl) + optimasi boot cepat, journal RAM, vec0, /sdcard/cinux & auto-login root."
                                        else -> "Boot ~1 detik tanpa init manager (paling ringan)."
                                    }
                                )
                                if (vm.distroId == "debian-12-uml-docker" && initMode == "systemd_fast") {
                                    append("\nImage Debian 12 + Docker belum menyertakan systemd; Cinux akan memasang systemd otomatis via apt saat boot pertama (butuh Net aktif).")
                                }
                                if (initMode != "fast_shell" && autoBootstrap) {
                                    append("\nParameter init= pada Kernel Cmdline dikelola otomatis saat Mode Init Systemd Fast / OpenRC + Auto-Bootstrap aktif.")
                                }
                            },
                            color = TerAppColors.TextMuted,
                            fontSize = 10.sp,
                            lineHeight = 14.sp
                        )
                        if (initMode != "fast_shell" && !autoBootstrap) {
                            Text(
                                "Auto-Bootstrap perlu aktif agar Mode Init Systemd Fast / OpenRC berjalan.",
                                color = TerAppColors.Amber,
                                fontSize = 10.sp,
                                lineHeight = 14.sp
                            )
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
                            put("init_mode", initMode)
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
