package com.cinux.linux.ui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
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
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.CloudUpload
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.CreateNewFolder
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Description
import androidx.compose.material.icons.filled.DriveFileRenameOutline
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.UploadFile
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.cinux.linux.bridge.RemoteHostInfo
import com.cinux.linux.bridge.SftpEntryInfo
import com.cinux.linux.bridge.SftpTransferInfo
import com.cinux.linux.ui.theme.MonoFont
import com.cinux.linux.ui.theme.TerAppColors
import java.io.File

@Composable
fun SftpBrowserPane(
    hosts: List<RemoteHostInfo>,
    selectedHostId: String?,
    onSelectHostId: (String?) -> Unit,
    sftpSessionId: String?,
    connectedHostId: String?,
    remoteCwd: String,
    remoteEntries: List<SftpEntryInfo>,
    loading: Boolean,
    statusMessage: String?,
    activeTransfer: SftpTransferInfo?,
    storageReady: Boolean,
    localRootPath: String,
    onConnectHost: (RemoteHostInfo) -> Unit,
    onDisconnect: () -> Unit,
    onNavigateRemote: (String) -> Unit,
    onMkdir: (String) -> Unit,
    onRename: (String, String) -> Unit,
    onDelete: (SftpEntryInfo) -> Unit,
    onChmod: (String, Int) -> Unit,
    onOpenTextEditor: (SftpEntryInfo, (String) -> Unit) -> Unit,
    onSaveTextEditor: (String, String, () -> Unit) -> Unit,
    onUploadLocalFile: (localPath: String, remotePath: String) -> Unit,
    onDownloadRemoteFile: (SftpEntryInfo, localDir: String) -> Unit,
    onPickUploadFile: (remoteDir: String) -> Unit,
    onCancelTransfer: (String) -> Unit,
    onRequestStoragePermission: () -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    var showHidden by remember { mutableStateOf(false) }
    var portraitPane by remember { mutableIntStateOf(0) } // 0 = Remote, 1 = Local
    var hostMenuExpanded by remember { mutableStateOf(false) }
    var localCwd by remember(localRootPath) { mutableStateOf(localRootPath) }
    var localRefreshKey by remember { mutableIntStateOf(0) }

    var showMkdirDialog by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<SftpEntryInfo?>(null) }
    var chmodTarget by remember { mutableStateOf<SftpEntryInfo?>(null) }
    var deleteTarget by remember { mutableStateOf<SftpEntryInfo?>(null) }
    var editorTarget by remember { mutableStateOf<Pair<SftpEntryInfo, String>?>(null) }

    LaunchedEffect(activeTransfer?.status) {
        if (activeTransfer?.status == "completed") {
            localRefreshKey++
        }
    }

    val selectedHost = remember(hosts, selectedHostId, connectedHostId) {
        hosts.firstOrNull { it.id == (connectedHostId ?: selectedHostId) } ?: hosts.firstOrNull()
    }

    val visibleRemoteEntries = remember(remoteEntries, showHidden) {
        if (showHidden) remoteEntries else remoteEntries.filter { !it.name.startsWith(".") }
    }

    val localEntries = remember(localCwd, showHidden, localRefreshKey, storageReady) {
        val dir = File(localCwd)
        if (!dir.exists() || !dir.isDirectory) {
            emptyList()
        } else {
            val raw = dir.listFiles()?.toList().orEmpty()
            raw.filter { showHidden || !it.name.startsWith(".") }
                .sortedWith(compareByDescending<File> { it.isDirectory }.thenBy { it.name.lowercase() })
        }
    }

    Column(modifier = modifier.fillMaxSize()) {
        // Host selector bar
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Box(modifier = Modifier.weight(1f)) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(TerAppColors.Surface)
                        .border(1.dp, TerAppColors.Border, RoundedCornerShape(8.dp))
                        .clickable(enabled = hosts.isNotEmpty()) { hostMenuExpanded = true }
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = selectedHost?.name ?: "Belum ada Host SSH",
                            color = TerAppColors.TextPrimary,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        if (selectedHost != null) {
                            Text(
                                text = "${selectedHost.username}@${selectedHost.host}:${selectedHost.port}",
                                color = TerAppColors.TextMuted,
                                fontSize = 10.sp,
                                fontFamily = MonoFont,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                    }
                    Text(
                        if (sftpSessionId != null) "AKTIF" else "PILIH",
                        color = if (sftpSessionId != null) TerAppColors.Emerald else TerAppColors.Cyan,
                        fontSize = 10.sp,
                        fontFamily = MonoFont,
                        fontWeight = FontWeight.Bold
                    )
                }
                DropdownMenu(
                    expanded = hostMenuExpanded,
                    onDismissRequest = { hostMenuExpanded = false },
                    containerColor = TerAppColors.SurfaceElevated
                ) {
                    hosts.filter { it.protocol == "ssh" || it.protocol == "mosh" }.forEach { host ->
                        DropdownMenuItem(
                            text = {
                                Column {
                                    Text(host.name, color = TerAppColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                                    Text("${host.username}@${host.host}:${host.port}", color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont)
                                }
                            },
                            onClick = {
                                hostMenuExpanded = false
                                onSelectHostId(host.id)
                            }
                        )
                    }
                }
            }

            if (sftpSessionId != null) {
                OutlinedButton(
                    onClick = onDisconnect,
                    shape = RoundedCornerShape(8.dp),
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
                ) {
                    Text("Putus", color = TerAppColors.Error, fontSize = 11.sp, maxLines = 1, softWrap = false)
                }
            } else {
                Button(
                    onClick = { selectedHost?.let(onConnectHost) },
                    enabled = selectedHost != null && !loading,
                    shape = RoundedCornerShape(8.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                ) {
                    Text("Connect", color = TerAppColors.Background, fontSize = 11.sp, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
                }
            }
        }

        // Transfer progress banner
        if (activeTransfer != null && activeTransfer.status == "running") {
            val pct = if (activeTransfer.totalBytes > 0) {
                (activeTransfer.bytesDone.toFloat() / activeTransfer.totalBytes.toFloat()).coerceIn(0f, 1f)
            } else 0f
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 12.dp, vertical = 4.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(TerAppColors.SurfaceElevated)
                    .border(1.dp, TerAppColors.Cyan.copy(alpha = 0.5f), RoundedCornerShape(8.dp))
                    .padding(10.dp),
                verticalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Text(
                        text = "${if (activeTransfer.direction == "upload") "Upload" else "Download"}: ${activeTransfer.remotePath.substringAfterLast('/')}",
                        color = TerAppColors.Cyan,
                        fontSize = 11.sp,
                        fontFamily = MonoFont,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f)
                    )
                    TextButton(
                        onClick = { onCancelTransfer(activeTransfer.id) },
                        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp)
                    ) {
                        Text("Batal", color = TerAppColors.Error, fontSize = 11.sp)
                    }
                }
                LinearProgressIndicator(
                    progress = { pct },
                    modifier = Modifier.fillMaxWidth(),
                    color = TerAppColors.Cyan,
                    trackColor = TerAppColors.Border
                )
                Text(
                    "${formatFileSize(activeTransfer.bytesDone)} / ${formatFileSize(activeTransfer.totalBytes)} (${(pct * 100).toInt()}%)",
                    color = TerAppColors.TextMuted,
                    fontSize = 10.sp,
                    fontFamily = MonoFont
                )
            }
        }

        if (!statusMessage.isNullOrBlank()) {
            Text(
                text = statusMessage,
                color = TerAppColors.Amber,
                fontSize = 11.sp,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 2.dp),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
        }

        BoxWithConstraints(modifier = Modifier.fillMaxWidth().weight(1f)) {
            val dualPane = maxWidth >= 600.dp

            val remotePane: @Composable (Modifier) -> Unit = { mod ->
                Column(modifier = mod) {
                    // Remote toolbar
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(TerAppColors.Surface)
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp)
                    ) {
                        IconButton(
                            onClick = {
                                val parent = remoteParentPath(remoteCwd)
                                onNavigateRemote(parent)
                            },
                            enabled = sftpSessionId != null && remoteCwd != "/",
                            modifier = Modifier.size(30.dp)
                        ) {
                            Icon(Icons.Default.ArrowUpward, contentDescription = "Naik", tint = TerAppColors.TextPrimary, modifier = Modifier.size(16.dp))
                        }
                        Text(
                            text = if (sftpSessionId != null) remoteCwd else "Belum terhubung",
                            color = TerAppColors.Cyan,
                            fontSize = 11.sp,
                            fontFamily = MonoFont,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier
                                .weight(1f)
                                .horizontalScroll(rememberScrollState())
                                .padding(horizontal = 4.dp)
                        )
                        IconButton(
                            onClick = { showHidden = !showHidden },
                            modifier = Modifier.size(30.dp)
                        ) {
                            Icon(
                                if (showHidden) Icons.Default.Visibility else Icons.Default.VisibilityOff,
                                contentDescription = "Hidden files",
                                tint = if (showHidden) TerAppColors.Cyan else TerAppColors.TextMuted,
                                modifier = Modifier.size(16.dp)
                            )
                        }
                        IconButton(
                            onClick = { showMkdirDialog = true },
                            enabled = sftpSessionId != null,
                            modifier = Modifier.size(30.dp)
                        ) {
                            Icon(Icons.Default.CreateNewFolder, contentDescription = "Folder baru", tint = TerAppColors.Emerald, modifier = Modifier.size(16.dp))
                        }
                        IconButton(
                            onClick = { onPickUploadFile(remoteCwd) },
                            enabled = sftpSessionId != null,
                            modifier = Modifier.size(30.dp)
                        ) {
                            Icon(Icons.Default.UploadFile, contentDescription = "Upload file", tint = TerAppColors.Cyan, modifier = Modifier.size(16.dp))
                        }
                        IconButton(
                            onClick = { onNavigateRemote(remoteCwd) },
                            enabled = sftpSessionId != null,
                            modifier = Modifier.size(30.dp)
                        ) {
                            Icon(Icons.Default.Refresh, contentDescription = "Segarkan", tint = TerAppColors.TextMuted, modifier = Modifier.size(16.dp))
                        }
                    }
                    HorizontalDivider(color = TerAppColors.Border)

                    when {
                        sftpSessionId == null -> {
                            Box(modifier = Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
                                Text(
                                    text = if (hosts.isEmpty()) "Tambahkan Host SSH dulu di tab Hosts." else "Pilih host lalu ketuk Connect untuk menjelajahi file VPS.",
                                    color = TerAppColors.TextMuted,
                                    fontSize = 12.sp
                                )
                            }
                        }
                        loading -> {
                            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                CircularProgressIndicator(color = TerAppColors.Cyan, modifier = Modifier.size(28.dp))
                            }
                        }
                        visibleRemoteEntries.isEmpty() -> {
                            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                Text("Folder kosong.", color = TerAppColors.TextMuted, fontSize = 12.sp)
                            }
                        }
                        else -> {
                            LazyColumn(
                                modifier = Modifier.fillMaxSize(),
                                contentPadding = PaddingValues(vertical = 4.dp)
                            ) {
                                items(visibleRemoteEntries, key = { it.path }) { entry ->
                                    RemoteFileRow(
                                        entry = entry,
                                        onOpen = {
                                            if (entry.isDir) {
                                                onNavigateRemote(entry.path)
                                            } else {
                                                onOpenTextEditor(entry) { text ->
                                                    editorTarget = entry to text
                                                }
                                            }
                                        },
                                        onDownload = {
                                            val dlDir = File(localRootPath, "downloads").apply { mkdirs() }.absolutePath
                                            onDownloadRemoteFile(entry, dlDir)
                                        },
                                        onEditText = {
                                            onOpenTextEditor(entry) { text ->
                                                editorTarget = entry to text
                                            }
                                        },
                                        onRename = { renameTarget = entry },
                                        onChmod = { chmodTarget = entry },
                                        onCopyPath = {
                                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                            cm.setPrimaryClip(ClipData.newPlainText("SFTP Path", entry.path))
                                            Toast.makeText(context, "Path disalin", Toast.LENGTH_SHORT).show()
                                        },
                                        onDelete = { deleteTarget = entry }
                                    )
                                }
                            }
                        }
                    }
                }
            }

            val localPane: @Composable (Modifier) -> Unit = { mod ->
                Column(modifier = mod) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(TerAppColors.Surface)
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        IconButton(
                            onClick = {
                                val parent = File(localCwd).parentFile
                                if (parent != null && parent.absolutePath.startsWith(localRootPath)) {
                                    localCwd = parent.absolutePath
                                }
                            },
                            enabled = localCwd != localRootPath,
                            modifier = Modifier.size(30.dp)
                        ) {
                            Icon(Icons.Default.ArrowUpward, contentDescription = "Naik", tint = TerAppColors.TextPrimary, modifier = Modifier.size(16.dp))
                        }
                        Text(
                            text = localCwd.replace(localRootPath, "/sdcard/cinux"),
                            color = TerAppColors.Emerald,
                            fontSize = 11.sp,
                            fontFamily = MonoFont,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f)
                        )
                        IconButton(
                            onClick = { localRefreshKey++ },
                            modifier = Modifier.size(30.dp)
                        ) {
                            Icon(Icons.Default.Refresh, contentDescription = "Segarkan", tint = TerAppColors.TextMuted, modifier = Modifier.size(16.dp))
                        }
                    }
                    HorizontalDivider(color = TerAppColors.Border)

                    if (!storageReady) {
                        Column(
                            modifier = Modifier.fillMaxSize().padding(20.dp),
                            verticalArrangement = Arrangement.Center,
                            horizontalAlignment = Alignment.CenterHorizontally
                        ) {
                            Text("Izin akses /sdcard/cinux belum aktif.", color = TerAppColors.TextMuted, fontSize = 12.sp)
                            Spacer(Modifier.height(8.dp))
                            Button(
                                onClick = onRequestStoragePermission,
                                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Cyan)
                            ) {
                                Text("Izinkan Storage", color = TerAppColors.Background, fontWeight = FontWeight.Bold, fontSize = 12.sp)
                            }
                        }
                    } else if (localEntries.isEmpty()) {
                        Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            Text("Folder /sdcard/cinux kosong.", color = TerAppColors.TextMuted, fontSize = 12.sp)
                        }
                    } else {
                        LazyColumn(
                            modifier = Modifier.fillMaxSize(),
                            contentPadding = PaddingValues(vertical = 4.dp)
                        ) {
                            items(localEntries, key = { it.absolutePath }) { f ->
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clickable {
                                            if (f.isDirectory) {
                                                localCwd = f.absolutePath
                                            }
                                        }
                                        .padding(horizontal = 12.dp, vertical = 9.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                                ) {
                                    Icon(
                                        if (f.isDirectory) Icons.Default.Folder else Icons.Default.Description,
                                        contentDescription = null,
                                        tint = if (f.isDirectory) TerAppColors.Amber else TerAppColors.TextMuted,
                                        modifier = Modifier.size(19.dp)
                                    )
                                    Column(modifier = Modifier.weight(1f)) {
                                        Text(f.name, color = TerAppColors.TextPrimary, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        Text(
                                            if (f.isDirectory) "Folder" else formatFileSize(f.length()),
                                            color = TerAppColors.TextMuted,
                                            fontSize = 10.sp,
                                            fontFamily = MonoFont
                                        )
                                    }
                                    if (!f.isDirectory && sftpSessionId != null) {
                                        IconButton(
                                            onClick = {
                                                val remotePath = joinRemotePath(remoteCwd, f.name)
                                                onUploadLocalFile(f.absolutePath, remotePath)
                                            },
                                            modifier = Modifier.size(30.dp)
                                        ) {
                                            Icon(Icons.Default.CloudUpload, contentDescription = "Upload ke VPS", tint = TerAppColors.Cyan, modifier = Modifier.size(18.dp))
                                        }
                                    }
                                }
                                HorizontalDivider(color = TerAppColors.Border.copy(alpha = 0.4f))
                            }
                        }
                    }
                }
            }

            if (dualPane) {
                Row(modifier = Modifier.fillMaxSize()) {
                    localPane(Modifier.weight(1f).fillMaxHeight())
                    Box(modifier = Modifier.width(1.dp).fillMaxHeight().background(TerAppColors.Border))
                    remotePane(Modifier.weight(1f).fillMaxHeight())
                }
            } else {
                Column(modifier = Modifier.fillMaxSize()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        PaneToggleChip("Remote VPS", portraitPane == 0, TerAppColors.Cyan, Modifier.weight(1f)) { portraitPane = 0 }
                        PaneToggleChip("Android (/cinux)", portraitPane == 1, TerAppColors.Emerald, Modifier.weight(1f)) { portraitPane = 1 }
                    }
                    if (portraitPane == 0) {
                        remotePane(Modifier.fillMaxWidth().weight(1f))
                    } else {
                        localPane(Modifier.fillMaxWidth().weight(1f))
                    }
                }
            }
        }
    }

    if (showMkdirDialog) {
        var name by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showMkdirDialog = false },
            containerColor = TerAppColors.Surface,
            title = { Text("Buat Folder Remote", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Nama Folder") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val clean = name.trim()
                        if (clean.isNotEmpty()) {
                            onMkdir(joinRemotePath(remoteCwd, clean))
                        }
                        showMkdirDialog = false
                    }
                ) { Text("Buat", color = TerAppColors.Emerald) }
            },
            dismissButton = {
                TextButton(onClick = { showMkdirDialog = false }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }

    renameTarget?.let { entry ->
        var newName by remember(entry.path) { mutableStateOf(entry.name) }
        AlertDialog(
            onDismissRequest = { renameTarget = null },
            containerColor = TerAppColors.Surface,
            title = { Text("Ganti Nama", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = {
                OutlinedTextField(
                    value = newName,
                    onValueChange = { newName = it },
                    label = { Text("Nama Baru") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val clean = newName.trim()
                        if (clean.isNotEmpty() && clean != entry.name) {
                            val parent = remoteParentPath(entry.path)
                            onRename(entry.path, joinRemotePath(parent, clean))
                        }
                        renameTarget = null
                    }
                ) { Text("Simpan", color = TerAppColors.Cyan) }
            },
            dismissButton = {
                TextButton(onClick = { renameTarget = null }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }

    chmodTarget?.let { entry ->
        var octal by remember(entry.path) { mutableStateOf(entry.permissions.toString(8).padStart(3, '0')) }
        AlertDialog(
            onDismissRequest = { chmodTarget = null },
            containerColor = TerAppColors.Surface,
            title = { Text("Chmod: ${entry.name}", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("755", "644", "600", "700").forEach { preset ->
                            PaneToggleChip(preset, octal == preset, TerAppColors.Cyan, Modifier.weight(1f)) { octal = preset }
                        }
                    }
                    OutlinedTextField(
                        value = octal,
                        onValueChange = { if (it.length <= 4) octal = it.filter { c -> c in '0'..'7' } },
                        label = { Text("Permission (Oktal)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val parsed = octal.toIntOrNull(8)
                        if (parsed != null) onChmod(entry.path, parsed)
                        chmodTarget = null
                    }
                ) { Text("Terapkan", color = TerAppColors.Emerald) }
            },
            dismissButton = {
                TextButton(onClick = { chmodTarget = null }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }

    deleteTarget?.let { entry ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            containerColor = TerAppColors.Surface,
            title = { Text("Hapus ${if (entry.isDir) "Folder" else "File"}?", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = { Text("Yakin ingin menghapus '${entry.path}' dari VPS?", color = TerAppColors.TextMuted, fontSize = 12.sp) },
            confirmButton = {
                TextButton(
                    onClick = {
                        onDelete(entry)
                        deleteTarget = null
                    }
                ) { Text("Hapus", color = TerAppColors.Error, fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }

    editorTarget?.let { (entry, initialContent) ->
        var text by remember(entry.path) { mutableStateOf(initialContent) }
        var saving by remember { mutableStateOf(false) }
        Dialog(
            onDismissRequest = { if (!saving) editorTarget = null },
            properties = DialogProperties(usePlatformDefaultWidth = false)
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth(0.95f)
                    .heightIn(max = 640.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .background(TerAppColors.Surface)
                    .border(1.dp, TerAppColors.Border, RoundedCornerShape(14.dp))
                    .padding(12.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(entry.name, color = TerAppColors.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(entry.path, color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    IconButton(onClick = { if (!saving) editorTarget = null }, modifier = Modifier.size(30.dp)) {
                        Icon(Icons.Default.Close, contentDescription = "Tutup", tint = TerAppColors.TextMuted)
                    }
                }
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    textStyle = TextStyle(fontFamily = MonoFont, fontSize = 11.sp, color = TerAppColors.TextPrimary, lineHeight = 16.sp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .verticalScroll(rememberScrollState())
                )
                Spacer(Modifier.height(8.dp))
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    TextButton(onClick = { editorTarget = null }, enabled = !saving) {
                        Text("Batal", color = TerAppColors.TextMuted)
                    }
                    Spacer(Modifier.width(8.dp))
                    Button(
                        enabled = !saving,
                        onClick = {
                            saving = true
                            onSaveTextEditor(entry.path, text) {
                                saving = false
                                editorTarget = null
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald)
                    ) {
                        Text(if (saving) "Menyimpan..." else "Simpan", color = TerAppColors.Background, fontWeight = FontWeight.Bold)
                    }
                }
            }
        }
    }
}

@Composable
private fun RemoteFileRow(
    entry: SftpEntryInfo,
    onOpen: () -> Unit,
    onDownload: () -> Unit,
    onEditText: () -> Unit,
    onRename: () -> Unit,
    onChmod: () -> Unit,
    onCopyPath: () -> Unit,
    onDelete: () -> Unit
) {
    var menuOpen by remember { mutableStateOf(false) }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onOpen)
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Icon(
            if (entry.isDir) Icons.Default.Folder else Icons.Default.Description,
            contentDescription = null,
            tint = if (entry.isDir) TerAppColors.Cyan else TerAppColors.TextMuted,
            modifier = Modifier.size(19.dp)
        )
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = if (entry.isSymlink) "${entry.name} →" else entry.name,
                color = TerAppColors.TextPrimary,
                fontSize = 12.sp,
                fontWeight = if (entry.isDir) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Text(
                text = "${entry.permissions.toString(8).padStart(3, '0')} · ${if (entry.isDir) "dir" else formatFileSize(entry.size)}",
                color = TerAppColors.TextMuted,
                fontSize = 10.sp,
                fontFamily = MonoFont
            )
        }
        if (!entry.isDir) {
            IconButton(onClick = onDownload, modifier = Modifier.size(30.dp)) {
                Icon(Icons.Default.CloudDownload, contentDescription = "Download", tint = TerAppColors.Emerald, modifier = Modifier.size(17.dp))
            }
        }
        Box {
            IconButton(onClick = { menuOpen = true }, modifier = Modifier.size(30.dp)) {
                Icon(Icons.Default.MoreVert, contentDescription = "Aksi", tint = TerAppColors.TextMuted, modifier = Modifier.size(17.dp))
            }
            DropdownMenu(
                expanded = menuOpen,
                onDismissRequest = { menuOpen = false },
                containerColor = TerAppColors.SurfaceElevated
            ) {
                if (!entry.isDir) {
                    DropdownMenuItem(
                        text = { Text("Edit Teks", color = TerAppColors.TextPrimary, fontSize = 12.sp) },
                        leadingIcon = { Icon(Icons.Default.Edit, contentDescription = null, tint = TerAppColors.Cyan, modifier = Modifier.size(16.dp)) },
                        onClick = { menuOpen = false; onEditText() }
                    )
                    DropdownMenuItem(
                        text = { Text("Download ke /cinux", color = TerAppColors.TextPrimary, fontSize = 12.sp) },
                        leadingIcon = { Icon(Icons.Default.CloudDownload, contentDescription = null, tint = TerAppColors.Emerald, modifier = Modifier.size(16.dp)) },
                        onClick = { menuOpen = false; onDownload() }
                    )
                }
                DropdownMenuItem(
                    text = { Text("Ganti Nama", color = TerAppColors.TextPrimary, fontSize = 12.sp) },
                    leadingIcon = { Icon(Icons.Default.DriveFileRenameOutline, contentDescription = null, tint = TerAppColors.TextMuted, modifier = Modifier.size(16.dp)) },
                    onClick = { menuOpen = false; onRename() }
                )
                DropdownMenuItem(
                    text = { Text("Chmod", color = TerAppColors.TextPrimary, fontSize = 12.sp) },
                    leadingIcon = { Icon(Icons.Default.Lock, contentDescription = null, tint = TerAppColors.Amber, modifier = Modifier.size(16.dp)) },
                    onClick = { menuOpen = false; onChmod() }
                )
                DropdownMenuItem(
                    text = { Text("Salin Path", color = TerAppColors.TextPrimary, fontSize = 12.sp) },
                    leadingIcon = { Icon(Icons.Default.ContentCopy, contentDescription = null, tint = TerAppColors.TextMuted, modifier = Modifier.size(16.dp)) },
                    onClick = { menuOpen = false; onCopyPath() }
                )
                HorizontalDivider(color = TerAppColors.Border)
                DropdownMenuItem(
                    text = { Text("Hapus", color = TerAppColors.Error, fontSize = 12.sp) },
                    leadingIcon = { Icon(Icons.Default.Delete, contentDescription = null, tint = TerAppColors.Error, modifier = Modifier.size(16.dp)) },
                    onClick = { menuOpen = false; onDelete() }
                )
            }
        }
    }
    HorizontalDivider(color = TerAppColors.Border.copy(alpha = 0.4f))
}

@Composable
private fun PaneToggleChip(
    label: String,
    selected: Boolean,
    accent: androidx.compose.ui.graphics.Color,
    modifier: Modifier = Modifier,
    onClick: () -> Unit
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(7.dp))
            .background(if (selected) accent.copy(alpha = 0.16f) else TerAppColors.SurfaceElevated)
            .border(1.dp, if (selected) accent else TerAppColors.Border, RoundedCornerShape(7.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 6.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = if (selected) accent else TerAppColors.TextMuted,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

private fun joinRemotePath(base: String, name: String): String =
    if (base == "/") "/$name" else "${base.trimEnd('/')}/$name"

private fun remoteParentPath(path: String): String {
    val clean = path.trimEnd('/')
    if (clean.isEmpty() || clean == "/") return "/"
    val idx = clean.lastIndexOf('/')
    return if (idx <= 0) "/" else clean.substring(0, idx)
}

private fun formatFileSize(bytes: Long): String = when {
    bytes >= 1024L * 1024L * 1024L -> String.format("%.1f GB", bytes / (1024.0 * 1024.0 * 1024.0))
    bytes >= 1024L * 1024L -> String.format("%.1f MB", bytes / (1024.0 * 1024.0))
    bytes >= 1024L -> String.format("%.1f KB", bytes / 1024.0)
    else -> "$bytes B"
}
