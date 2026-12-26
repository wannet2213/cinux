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
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Code
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.Key
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Public
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material.icons.filled.Upload
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.cinux.linux.bridge.KnownHostInfo
import com.cinux.linux.bridge.RemoteHostInfo
import com.cinux.linux.bridge.SftpEntryInfo
import com.cinux.linux.bridge.SftpTransferInfo
import com.cinux.linux.bridge.SnippetInfo
import com.cinux.linux.bridge.SshKeyMetaInfo
import com.cinux.linux.bridge.TerminalTabInfo
import com.cinux.linux.ui.theme.MonoFont
import com.cinux.linux.ui.theme.TerAppColors

private val SNIPPET_VAR_REGEX = Regex("""\{\{([A-Za-z_][A-Za-z0-9_]*)\}\}""")

fun extractSnippetVars(command: String): List<String> =
    SNIPPET_VAR_REGEX.findAll(command).map { it.groupValues[1] }.distinct().toList()

fun applySnippetVars(command: String, values: Map<String, String>): String =
    SNIPPET_VAR_REGEX.replace(command) { m -> values[m.groupValues[1]] ?: m.value }

@Composable
fun RemoteScreen(
    subTab: Int,
    onSelectSubTab: (Int) -> Unit,
    hosts: List<RemoteHostInfo>,
    keys: List<SshKeyMetaInfo>,
    snippets: List<SnippetInfo>,
    knownHosts: List<KnownHostInfo>,
    terminalTabs: List<TerminalTabInfo>,
    hasVaultPassword: (String) -> Boolean,
    sftpSelectedHostId: String?,
    onSftpSelectHostId: (String?) -> Unit,
    sftpSessionId: String?,
    sftpConnectedHostId: String?,
    sftpRemoteCwd: String,
    sftpRemoteEntries: List<SftpEntryInfo>,
    sftpLoading: Boolean,
    sftpStatusMessage: String?,
    sftpActiveTransfer: SftpTransferInfo?,
    storageReady: Boolean,
    localRootPath: String,
    onSaveHost: (RemoteHostInfo, passwordToSave: String?) -> Unit,
    onDeleteHost: (RemoteHostInfo) -> Unit,
    onConnectHost: (RemoteHostInfo) -> Unit,
    onOpenHostSftp: (RemoteHostInfo) -> Unit,
    onGenerateKey: (name: String, algorithm: String, passphrase: String) -> Unit,
    onImportKeyText: (name: String, pem: String, passphrase: String) -> Unit,
    onPickKeyFile: () -> Unit,
    onDeleteKey: (SshKeyMetaInfo) -> Unit,
    onDeployKeyToHost: (SshKeyMetaInfo, RemoteHostInfo) -> Unit,
    onDeleteKnownHost: (KnownHostInfo) -> Unit,
    onSaveSnippet: (SnippetInfo) -> Unit,
    onDeleteSnippet: (SnippetInfo) -> Unit,
    onRunSnippet: (SnippetInfo, resolvedCommand: String, targetTabKeys: List<String>) -> Unit,
    onSftpConnectHost: (RemoteHostInfo) -> Unit,
    onSftpDisconnect: () -> Unit,
    onSftpNavigateRemote: (String) -> Unit,
    onSftpMkdir: (String) -> Unit,
    onSftpRename: (String, String) -> Unit,
    onSftpDelete: (SftpEntryInfo) -> Unit,
    onSftpChmod: (String, Int) -> Unit,
    onSftpOpenTextEditor: (SftpEntryInfo, (String) -> Unit) -> Unit,
    onSftpSaveTextEditor: (String, String, () -> Unit) -> Unit,
    onSftpUploadLocalFile: (String, String) -> Unit,
    onSftpDownloadRemoteFile: (SftpEntryInfo, String) -> Unit,
    onSftpPickUploadFile: (String) -> Unit,
    onSftpCancelTransfer: (String) -> Unit,
    onRequestStoragePermission: () -> Unit,
    modifier: Modifier = Modifier
) {
    val activeRemoteHostIds = remember(terminalTabs) {
        terminalTabs.filter { it.kind == "remote" && it.running }.mapNotNull { it.hostId }.toSet()
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(TerAppColors.Background)
    ) {
        // Header + Sub-tabs
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(TerAppColors.Surface)
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Icon(Icons.Default.Public, contentDescription = null, tint = TerAppColors.Cyan, modifier = Modifier.size(18.dp))
            Text(
                "Remote VPS",
                color = TerAppColors.TextPrimary,
                fontSize = 15.sp,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f)
            )
            Text(
                "Vault AES-256",
                color = TerAppColors.Emerald,
                fontSize = 10.sp,
                fontFamily = MonoFont,
                modifier = Modifier
                    .clip(RoundedCornerShape(5.dp))
                    .background(TerAppColors.Emerald.copy(alpha = 0.14f))
                    .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.4f), RoundedCornerShape(5.dp))
                    .padding(horizontal = 6.dp, vertical = 3.dp)
            )
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(TerAppColors.Surface)
                .padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            val labels = listOf("Hosts", "SFTP", "Keys", "Snippets")
            labels.forEachIndexed { idx, label ->
                SubTabPill(
                    label = label,
                    selected = subTab == idx,
                    modifier = Modifier.weight(1f),
                    onClick = { onSelectSubTab(idx) }
                )
            }
        }
        HorizontalDivider(color = TerAppColors.Border)

        when (subTab) {
            0 -> HostsTabContent(
                hosts = hosts,
                keys = keys,
                snippets = snippets,
                activeHostIds = activeRemoteHostIds,
                hasVaultPassword = hasVaultPassword,
                onSaveHost = onSaveHost,
                onDeleteHost = onDeleteHost,
                onConnectHost = onConnectHost,
                onOpenHostSftp = onOpenHostSftp
            )
            1 -> SftpBrowserPane(
                hosts = hosts,
                selectedHostId = sftpSelectedHostId,
                onSelectHostId = onSftpSelectHostId,
                sftpSessionId = sftpSessionId,
                connectedHostId = sftpConnectedHostId,
                remoteCwd = sftpRemoteCwd,
                remoteEntries = sftpRemoteEntries,
                loading = sftpLoading,
                statusMessage = sftpStatusMessage,
                activeTransfer = sftpActiveTransfer,
                storageReady = storageReady,
                localRootPath = localRootPath,
                onConnectHost = onSftpConnectHost,
                onDisconnect = onSftpDisconnect,
                onNavigateRemote = onSftpNavigateRemote,
                onMkdir = onSftpMkdir,
                onRename = onSftpRename,
                onDelete = onSftpDelete,
                onChmod = onSftpChmod,
                onOpenTextEditor = onSftpOpenTextEditor,
                onSaveTextEditor = onSftpSaveTextEditor,
                onUploadLocalFile = onSftpUploadLocalFile,
                onDownloadRemoteFile = onSftpDownloadRemoteFile,
                onPickUploadFile = onSftpPickUploadFile,
                onCancelTransfer = onSftpCancelTransfer,
                onRequestStoragePermission = onRequestStoragePermission
            )
            2 -> KeysTabContent(
                keys = keys,
                hosts = hosts,
                knownHosts = knownHosts,
                onGenerateKey = onGenerateKey,
                onImportKeyText = onImportKeyText,
                onPickKeyFile = onPickKeyFile,
                onDeleteKey = onDeleteKey,
                onDeployKeyToHost = onDeployKeyToHost,
                onDeleteKnownHost = onDeleteKnownHost
            )
            3 -> SnippetsTabContent(
                snippets = snippets,
                terminalTabs = terminalTabs,
                onSaveSnippet = onSaveSnippet,
                onDeleteSnippet = onDeleteSnippet,
                onRunSnippet = onRunSnippet
            )
        }
    }
}

@Composable
private fun HostsTabContent(
    hosts: List<RemoteHostInfo>,
    keys: List<SshKeyMetaInfo>,
    snippets: List<SnippetInfo>,
    activeHostIds: Set<String>,
    hasVaultPassword: (String) -> Boolean,
    onSaveHost: (RemoteHostInfo, String?) -> Unit,
    onDeleteHost: (RemoteHostInfo) -> Unit,
    onConnectHost: (RemoteHostInfo) -> Unit,
    onOpenHostSftp: (RemoteHostInfo) -> Unit
) {
    var search by remember { mutableStateOf("") }
    var selectedGroup by remember { mutableStateOf("Semua") }
    var editHost by remember { mutableStateOf<RemoteHostInfo?>(null) }
    var showCreate by remember { mutableStateOf(false) }
    var deleteTarget by remember { mutableStateOf<RemoteHostInfo?>(null) }

    val groups = remember(hosts) {
        listOf("Semua") + hosts.map { it.group.trim() }.filter { it.isNotEmpty() }.distinct().sorted()
    }
    val filtered = remember(hosts, search, selectedGroup) {
        val q = search.trim().lowercase()
        hosts.filter { h ->
            (selectedGroup == "Semua" || h.group.equals(selectedGroup, ignoreCase = true)) &&
                (q.isEmpty() || h.name.lowercase().contains(q) || h.host.lowercase().contains(q) || h.username.lowercase().contains(q))
        }
    }

    Column(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            OutlinedTextField(
                value = search,
                onValueChange = { search = it },
                placeholder = { Text("Cari host / IP...", fontSize = 12.sp) },
                singleLine = true,
                modifier = Modifier.weight(1f)
            )
            Button(
                onClick = { showCreate = true },
                shape = RoundedCornerShape(10.dp),
                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Cyan),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp)
            ) {
                Icon(Icons.Default.Add, contentDescription = null, tint = TerAppColors.Background, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("Host", color = TerAppColors.Background, fontWeight = FontWeight.Bold, fontSize = 12.sp, maxLines = 1, softWrap = false)
            }
        }

        if (groups.size > 1) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 12.dp, vertical = 2.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                groups.forEach { g ->
                    FilterChipBox(g, selectedGroup == g, TerAppColors.Cyan) { selectedGroup = g }
                }
            }
        }

        if (filtered.isEmpty()) {
            Box(modifier = Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        if (hosts.isEmpty()) "Belum ada remote VPS tersimpan." else "Tidak ada host yang cocok.",
                        color = TerAppColors.TextMuted,
                        fontSize = 13.sp
                    )
                    if (hosts.isEmpty()) {
                        Text(
                            "Ketuk '+ Host' untuk menyimpan VPS (SSH password atau SSH key terenkripsi AES-256-GCM di Android Keystore).",
                            color = TerAppColors.TextMuted,
                            fontSize = 11.sp
                        )
                    }
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(12.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                items(filtered, key = { it.id }) { host ->
                    val isActive = host.id in activeHostIds
                    val authLabel = when (host.authType) {
                        "key" -> "SSH Key"
                        "key_and_password" -> "Key+PW"
                        "prompt" -> "Tanya"
                        else -> if (hasVaultPassword(host.id)) "PW Vault" else "Password"
                    }
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(TerAppColors.Surface)
                            .border(1.dp, if (isActive) TerAppColors.Cyan else TerAppColors.Border, RoundedCornerShape(12.dp))
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(8.dp)
                                    .clip(CircleShape)
                                    .background(if (isActive) TerAppColors.Emerald else TerAppColors.TextMuted.copy(alpha = 0.5f))
                            )
                            Text(
                                host.name,
                                color = TerAppColors.TextPrimary,
                                fontSize = 14.sp,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f)
                            )
                            val protoColor = when (host.protocol) {
                                "mosh" -> TerAppColors.Emerald
                                "telnet" -> TerAppColors.Amber
                                else -> TerAppColors.Cyan
                            }
                            BadgePill(host.protocol.uppercase(), protoColor)
                            if (host.protocol != "telnet") {
                                BadgePill(authLabel, TerAppColors.Emerald)
                            } else {
                                BadgePill("PLAINTEXT", TerAppColors.Amber)
                            }
                        }
                        Text(
                            (if (host.protocol == "telnet") "${host.host}:${host.port}" else "${host.username}@${host.host}:${host.port}") +
                                (if (host.group.isNotBlank()) " · ${host.group}" else ""),
                            color = TerAppColors.TextMuted,
                            fontSize = 11.sp,
                            fontFamily = MonoFont,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Button(
                                onClick = { onConnectHost(host) },
                                shape = RoundedCornerShape(8.dp),
                                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald),
                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                                modifier = Modifier.weight(1f)
                            ) {
                                Icon(Icons.Default.PlayArrow, contentDescription = null, tint = TerAppColors.Background, modifier = Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Connect", color = TerAppColors.Background, fontWeight = FontWeight.Bold, fontSize = 12.sp, maxLines = 1, softWrap = false)
                            }
                            if (host.protocol != "telnet") {
                                OutlinedButton(
                                    onClick = { onOpenHostSftp(host) },
                                    shape = RoundedCornerShape(8.dp),
                                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
                                ) {
                                    Icon(Icons.Default.FolderOpen, contentDescription = null, tint = TerAppColors.Cyan, modifier = Modifier.size(15.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text("SFTP", color = TerAppColors.Cyan, fontSize = 11.sp, maxLines = 1, softWrap = false)
                                }
                            }
                            IconButton(onClick = { editHost = host }, modifier = Modifier.size(34.dp)) {
                                Icon(Icons.Default.Edit, contentDescription = "Edit", tint = TerAppColors.TextMuted, modifier = Modifier.size(18.dp))
                            }
                            IconButton(onClick = { deleteTarget = host }, modifier = Modifier.size(34.dp)) {
                                Icon(Icons.Default.Delete, contentDescription = "Hapus", tint = TerAppColors.Error, modifier = Modifier.size(18.dp))
                            }
                        }
                    }
                }
            }
        }
    }

    if (showCreate || editHost != null) {
        HostEditorDialog(
            initial = editHost,
            keys = keys,
            snippets = snippets,
            hasStoredPassword = editHost?.let { hasVaultPassword(it.id) } ?: false,
            onDismiss = {
                showCreate = false
                editHost = null
            },
            onSave = { host, password ->
                onSaveHost(host, password)
                showCreate = false
                editHost = null
            }
        )
    }

    deleteTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            containerColor = TerAppColors.Surface,
            title = { Text("Hapus Host?", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = { Text("Hapus '${target.name}' (${target.host}) beserta kredensialnya dari Vault?", color = TerAppColors.TextMuted, fontSize = 12.sp) },
            confirmButton = {
                TextButton(onClick = { onDeleteHost(target); deleteTarget = null }) {
                    Text("Hapus", color = TerAppColors.Error, fontWeight = FontWeight.Bold)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }
}

@Composable
private fun HostEditorDialog(
    initial: RemoteHostInfo?,
    keys: List<SshKeyMetaInfo>,
    snippets: List<SnippetInfo>,
    hasStoredPassword: Boolean,
    onDismiss: () -> Unit,
    onSave: (RemoteHostInfo, passwordToSave: String?) -> Unit
) {
    var name by remember { mutableStateOf(initial?.name ?: "") }
    var group by remember { mutableStateOf(initial?.group ?: "") }
    var protocol by remember { mutableStateOf(initial?.protocol ?: "ssh") }
    var host by remember { mutableStateOf(initial?.host ?: "") }
    var portText by remember { mutableStateOf((initial?.port ?: 22).toString()) }
    var username by remember { mutableStateOf(initial?.username ?: "root") }
    var authType by remember { mutableStateOf(initial?.authType ?: "password") }
    var selectedKeyId by remember { mutableStateOf(initial?.sshKeyId ?: keys.firstOrNull()?.id) }
    var selectedSnippetId by remember { mutableStateOf(initial?.startupSnippetId) }
    var password by remember { mutableStateOf("") }
    var keepaliveText by remember { mutableStateOf((initial?.keepaliveSecs ?: 20).toString()) }
    var moshUdpPort by remember { mutableStateOf(initial?.moshUdpPort ?: "") }
    var moshServerPath by remember { mutableStateOf(initial?.moshServerPath ?: "") }
    var moshFallbackSsh by remember { mutableStateOf(initial?.moshFallbackSsh ?: true) }
    var keyMenuOpen by remember { mutableStateOf(false) }
    var snipMenuOpen by remember { mutableStateOf(false) }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth(0.94f)
                .heightIn(max = 650.dp)
                .clip(RoundedCornerShape(14.dp))
                .background(TerAppColors.Surface)
                .border(1.dp, TerAppColors.Border, RoundedCornerShape(14.dp))
                .padding(14.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    if (initial == null) "Tambah Remote Host" else "Edit Host",
                    color = TerAppColors.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Bold
                )
                IconButton(onClick = onDismiss, modifier = Modifier.size(30.dp)) {
                    Icon(Icons.Default.Close, contentDescription = "Tutup", tint = TerAppColors.TextMuted)
                }
            }
            Spacer(Modifier.height(6.dp))
            Column(
                modifier = Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text("Protokol", color = TerAppColors.TextMuted, fontSize = 11.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf(
                        Triple("ssh", "SSH", TerAppColors.Cyan),
                        Triple("mosh", "Mosh (UDP)", TerAppColors.Emerald),
                        Triple("telnet", "Telnet", TerAppColors.Amber)
                    ).forEach { (id, label, color) ->
                        FilterChipBox(label, protocol == id, color) {
                            val prev = protocol
                            protocol = id
                            if (id == "telnet" && (portText == "22" || portText.isBlank())) {
                                portText = "23"
                            } else if (prev == "telnet" && id != "telnet" && (portText == "23" || portText.isBlank())) {
                                portText = "22"
                            }
                        }
                    }
                }
                OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Label (mis. VPS Jakarta)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = host, onValueChange = { host = it }, label = { Text("Hostname / IP") }, singleLine = true, modifier = Modifier.weight(1.7f))
                    OutlinedTextField(value = portText, onValueChange = { portText = it.filter(Char::isDigit) }, label = { Text("Port") }, singleLine = true, modifier = Modifier.weight(0.8f))
                }
                if (protocol == "telnet") {
                    OutlinedTextField(value = group, onValueChange = { group = it }, label = { Text("Grup") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    Text(
                        "Peringatan: Telnet mengirim data tanpa enkripsi (plaintext). Gunakan hanya di jaringan lokal / perangkat lama tepercaya.",
                        color = TerAppColors.Amber,
                        fontSize = 11.sp,
                        lineHeight = 15.sp,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(TerAppColors.Amber.copy(alpha = 0.12f))
                            .border(1.dp, TerAppColors.Amber.copy(alpha = 0.45f), RoundedCornerShape(8.dp))
                            .padding(10.dp)
                    )
                } else {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(value = username, onValueChange = { username = it }, label = { Text("Username") }, singleLine = true, modifier = Modifier.weight(1f))
                        OutlinedTextField(value = group, onValueChange = { group = it }, label = { Text("Grup") }, singleLine = true, modifier = Modifier.weight(1f))
                    }

                    Text(if (protocol == "mosh") "Autentikasi Bootstrap SSH" else "Metode Autentikasi", color = TerAppColors.TextMuted, fontSize = 11.sp)
                    Row(modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("password" to "Password", "key" to "SSH Key", "key_and_password" to "Key+PW", "prompt" to "Tanya").forEach { (id, label) ->
                            FilterChipBox(label, authType == id, TerAppColors.Emerald) { authType = id }
                        }
                    }

                    if (authType == "key" || authType == "key_and_password") {
                        Box {
                            val keyName = keys.firstOrNull { it.id == selectedKeyId }?.name ?: if (keys.isEmpty()) "Belum ada key (buat di tab Keys)" else "Pilih SSH Key"
                            OutlinedButton(onClick = { if (keys.isNotEmpty()) keyMenuOpen = true }, modifier = Modifier.fillMaxWidth(), shape = RoundedCornerShape(8.dp)) {
                                Icon(Icons.Default.Key, contentDescription = null, tint = TerAppColors.Cyan, modifier = Modifier.size(16.dp))
                                Spacer(Modifier.width(6.dp))
                                Text(keyName, color = TerAppColors.TextPrimary, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            DropdownMenu(expanded = keyMenuOpen, onDismissRequest = { keyMenuOpen = false }, containerColor = TerAppColors.SurfaceElevated) {
                                keys.forEach { k ->
                                    DropdownMenuItem(
                                        text = { Text("${k.name} (${k.algorithm})", color = TerAppColors.TextPrimary, fontSize = 12.sp) },
                                        onClick = { selectedKeyId = k.id; keyMenuOpen = false }
                                    )
                                }
                            }
                        }
                    }

                    if (authType == "password" || authType == "key_and_password") {
                        OutlinedTextField(
                            value = password,
                            onValueChange = { password = it },
                            label = {
                                Text(if (hasStoredPassword) "Password baru (kosong = pertahankan)" else "Password (dienkripsi AES-256-GCM)")
                            },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }

                    if (protocol == "mosh") {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                value = moshUdpPort,
                                onValueChange = { moshUdpPort = it.filter { c -> c.isDigit() || c == ':' } },
                                label = { Text("Port UDP (opsional)") },
                                placeholder = { Text("60000:61000") },
                                singleLine = true,
                                modifier = Modifier.weight(1f)
                            )
                            OutlinedTextField(
                                value = moshServerPath,
                                onValueChange = { moshServerPath = it },
                                label = { Text("mosh-server (ops.)") },
                                placeholder = { Text("mosh-server") },
                                singleLine = true,
                                modifier = Modifier.weight(1f)
                            )
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text("Auto-fallback ke SSH jika Mosh gagal", color = TerAppColors.TextPrimary, fontSize = 12.sp)
                            Switch(checked = moshFallbackSsh, onCheckedChange = { moshFallbackSsh = it })
                        }
                    }

                    OutlinedTextField(
                        value = keepaliveText,
                        onValueChange = { keepaliveText = it.filter(Char::isDigit) },
                        label = { Text("Keepalive SSH (detik)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }

                Box {
                    val snipName = snippets.firstOrNull { it.id == selectedSnippetId }?.name ?: "Startup Snippet: Tidak ada"
                    OutlinedButton(onClick = { snipMenuOpen = true }, modifier = Modifier.fillMaxWidth(), shape = RoundedCornerShape(8.dp)) {
                        Icon(Icons.Default.Code, contentDescription = null, tint = TerAppColors.TextMuted, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(snipName, color = TerAppColors.TextPrimary, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    DropdownMenu(expanded = snipMenuOpen, onDismissRequest = { snipMenuOpen = false }, containerColor = TerAppColors.SurfaceElevated) {
                        DropdownMenuItem(text = { Text("Tidak ada", color = TerAppColors.TextMuted, fontSize = 12.sp) }, onClick = { selectedSnippetId = null; snipMenuOpen = false })
                        snippets.forEach { s ->
                            DropdownMenuItem(text = { Text(s.name, color = TerAppColors.TextPrimary, fontSize = 12.sp) }, onClick = { selectedSnippetId = s.id; snipMenuOpen = false })
                        }
                    }
                }
            }
            Spacer(Modifier.height(10.dp))
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onDismiss) { Text("Batal", color = TerAppColors.TextMuted) }
                Spacer(Modifier.width(8.dp))
                Button(
                    enabled = host.isNotBlank(),
                    onClick = {
                        val defaultPort = if (protocol == "telnet") 23 else 22
                        val info = RemoteHostInfo(
                            id = initial?.id ?: "",
                            name = name.trim().ifBlank { host.trim() },
                            group = group.trim(),
                            protocol = protocol,
                            host = host.trim(),
                            port = portText.toIntOrNull()?.coerceIn(1, 65535) ?: defaultPort,
                            username = if (protocol == "telnet") "telnet" else username.trim().ifBlank { "root" },
                            authType = if (protocol == "telnet") "prompt" else authType,
                            sshKeyId = if (protocol != "telnet" && (authType == "key" || authType == "key_and_password")) selectedKeyId else null,
                            startupSnippetId = selectedSnippetId,
                            keepaliveSecs = keepaliveText.toIntOrNull()?.coerceIn(5, 300) ?: 20,
                            moshServerPath = if (protocol == "mosh") moshServerPath.trim() else "",
                            moshUdpPort = if (protocol == "mosh") moshUdpPort.trim() else "",
                            moshFallbackSsh = moshFallbackSsh,
                            createdAtEpoch = initial?.createdAtEpoch ?: 0L
                        )
                        val pwArg = if (protocol == "telnet") null else password.takeIf { it.isNotEmpty() }
                        onSave(info, pwArg)
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald)
                ) {
                    Text("Simpan", color = TerAppColors.Background, fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}

@Composable
private fun KeysTabContent(
    keys: List<SshKeyMetaInfo>,
    hosts: List<RemoteHostInfo>,
    knownHosts: List<KnownHostInfo>,
    onGenerateKey: (String, String, String) -> Unit,
    onImportKeyText: (String, String, String) -> Unit,
    onPickKeyFile: () -> Unit,
    onDeleteKey: (SshKeyMetaInfo) -> Unit,
    onDeployKeyToHost: (SshKeyMetaInfo, RemoteHostInfo) -> Unit,
    onDeleteKnownHost: (KnownHostInfo) -> Unit
) {
    val context = LocalContext.current
    var showGenerate by remember { mutableStateOf(false) }
    var showImport by remember { mutableStateOf(false) }
    var deployKey by remember { mutableStateOf<SshKeyMetaInfo?>(null) }
    var deleteKey by remember { mutableStateOf<SshKeyMetaInfo?>(null) }
    var showKnownHosts by remember { mutableStateOf(false) }

    Column(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Button(
                onClick = { showGenerate = true },
                shape = RoundedCornerShape(8.dp),
                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald),
                modifier = Modifier.weight(1f),
                contentPadding = PaddingValues(vertical = 8.dp)
            ) {
                Icon(Icons.Default.Add, contentDescription = null, tint = TerAppColors.Background, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("Generate", color = TerAppColors.Background, fontWeight = FontWeight.Bold, fontSize = 12.sp, maxLines = 1, softWrap = false)
            }
            OutlinedButton(
                onClick = { showImport = true },
                shape = RoundedCornerShape(8.dp),
                modifier = Modifier.weight(1f),
                contentPadding = PaddingValues(vertical = 8.dp)
            ) {
                Icon(Icons.Default.Upload, contentDescription = null, tint = TerAppColors.Cyan, modifier = Modifier.size(15.dp))
                Spacer(Modifier.width(4.dp))
                Text("Impor", color = TerAppColors.Cyan, fontSize = 12.sp, maxLines = 1, softWrap = false)
            }
            OutlinedButton(
                onClick = { showKnownHosts = !showKnownHosts },
                shape = RoundedCornerShape(8.dp),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp)
            ) {
                Icon(Icons.Default.Shield, contentDescription = "Known Hosts", tint = TerAppColors.Amber, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(3.dp))
                Text("${knownHosts.size}", color = TerAppColors.Amber, fontSize = 11.sp, fontFamily = MonoFont)
            }
        }

        if (showKnownHosts) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 12.dp, vertical = 4.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(TerAppColors.Surface)
                    .border(1.dp, TerAppColors.Border, RoundedCornerShape(10.dp))
                    .padding(10.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text("Known Hosts (TOFU SHA-256)", color = TerAppColors.Amber, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                if (knownHosts.isEmpty()) {
                    Text("Belum ada host fingerprint tersimpan.", color = TerAppColors.TextMuted, fontSize = 11.sp)
                } else {
                    knownHosts.forEach { kh ->
                        Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(kh.hostPort, color = TerAppColors.TextPrimary, fontSize = 11.sp, fontFamily = MonoFont, fontWeight = FontWeight.SemiBold)
                                Text("${kh.algorithm} · ${kh.fingerprintSha256}", color = TerAppColors.TextMuted, fontSize = 9.sp, fontFamily = MonoFont, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            IconButton(onClick = { onDeleteKnownHost(kh) }, modifier = Modifier.size(28.dp)) {
                                Icon(Icons.Default.Delete, contentDescription = "Hapus fingerprint", tint = TerAppColors.Error, modifier = Modifier.size(15.dp))
                            }
                        }
                    }
                }
            }
        }

        if (keys.isEmpty()) {
            Box(modifier = Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
                Text(
                    "Belum ada SSH Key. Generate Ed25519 atau impor private key OpenSSH — disimpan terenkripsi AES-256-GCM di Android Keystore.",
                    color = TerAppColors.TextMuted,
                    fontSize = 12.sp
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(12.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                items(keys, key = { it.id }) { key ->
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(TerAppColors.Surface)
                            .border(1.dp, TerAppColors.Border, RoundedCornerShape(12.dp))
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Icon(Icons.Default.Key, contentDescription = null, tint = TerAppColors.Cyan, modifier = Modifier.size(16.dp))
                            Text(key.name, color = TerAppColors.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                            BadgePill(key.algorithm, TerAppColors.Cyan)
                            if (key.hasPassphrase) BadgePill("PASS", TerAppColors.Amber)
                        }
                        Text(key.fingerprint, color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            OutlinedButton(
                                onClick = {
                                    val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                    cm.setPrimaryClip(ClipData.newPlainText("SSH Public Key", key.publicKey))
                                    Toast.makeText(context, "Public key disalin!", Toast.LENGTH_SHORT).show()
                                },
                                shape = RoundedCornerShape(8.dp),
                                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                                modifier = Modifier.weight(1f)
                            ) {
                                Icon(Icons.Default.ContentCopy, contentDescription = null, tint = TerAppColors.Cyan, modifier = Modifier.size(14.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Copy PubKey", color = TerAppColors.Cyan, fontSize = 11.sp, maxLines = 1, softWrap = false)
                            }
                            Button(
                                onClick = { deployKey = key },
                                enabled = hosts.any { it.protocol == "ssh" || it.protocol == "mosh" },
                                shape = RoundedCornerShape(8.dp),
                                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald),
                                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                                modifier = Modifier.weight(1f)
                            ) {
                                Icon(Icons.AutoMirrored.Filled.Send, contentDescription = null, tint = TerAppColors.Background, modifier = Modifier.size(14.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Deploy ke VPS", color = TerAppColors.Background, fontSize = 11.sp, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
                            }
                            IconButton(onClick = { deleteKey = key }, modifier = Modifier.size(34.dp)) {
                                Icon(Icons.Default.Delete, contentDescription = "Hapus", tint = TerAppColors.Error, modifier = Modifier.size(18.dp))
                            }
                        }
                    }
                }
            }
        }
    }

    if (showGenerate) {
        var name by remember { mutableStateOf("") }
        var alg by remember { mutableStateOf("ed25519") }
        var pass by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showGenerate = false },
            containerColor = TerAppColors.Surface,
            title = { Text("Generate SSH Key", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Nama Key (mis. cinux-hp)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("ed25519" to "Ed25519", "ecdsa_p256" to "ECDSA", "rsa_4096" to "RSA-4096").forEach { (id, label) ->
                            FilterChipBox(label, alg == id, TerAppColors.Cyan) { alg = id }
                        }
                    }
                    OutlinedTextField(
                        value = pass,
                        onValueChange = { pass = it },
                        label = { Text("Passphrase (opsional)") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        onGenerateKey(name.trim().ifBlank { "cinux-key" }, alg, pass)
                        showGenerate = false
                    }
                ) { Text("Generate", color = TerAppColors.Emerald, fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                TextButton(onClick = { showGenerate = false }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }

    if (showImport) {
        var name by remember { mutableStateOf("") }
        var pem by remember { mutableStateOf("") }
        var pass by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showImport = false },
            containerColor = TerAppColors.Surface,
            title = { Text("Impor Private Key", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Nama Key") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedButton(onClick = { showImport = false; onPickKeyFile() }, modifier = Modifier.fillMaxWidth()) {
                        Text("Pilih File Private Key", color = TerAppColors.Cyan, fontSize = 12.sp)
                    }
                    OutlinedTextField(
                        value = pem,
                        onValueChange = { pem = it },
                        label = { Text("Atau tempel OpenSSH/PEM") },
                        textStyle = TextStyle(fontFamily = MonoFont, fontSize = 10.sp, color = TerAppColors.TextPrimary),
                        maxLines = 5,
                        modifier = Modifier.fillMaxWidth()
                    )
                    OutlinedTextField(
                        value = pass,
                        onValueChange = { pass = it },
                        label = { Text("Passphrase (jika terenkripsi)") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            },
            confirmButton = {
                TextButton(
                    enabled = pem.isNotBlank(),
                    onClick = {
                        onImportKeyText(name.trim().ifBlank { "imported-key" }, pem, pass)
                        showImport = false
                    }
                ) { Text("Impor", color = TerAppColors.Emerald, fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                TextButton(onClick = { showImport = false }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }

    deployKey?.let { key ->
        AlertDialog(
            onDismissRequest = { deployKey = null },
            containerColor = TerAppColors.Surface,
            title = { Text("Deploy '${key.name}' ke VPS", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Pilih host SSH tujuan (menambahkan public key ke ~/.ssh/authorized_keys):", color = TerAppColors.TextMuted, fontSize = 11.sp)
                    hosts.filter { it.protocol == "ssh" || it.protocol == "mosh" }.forEach { h ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(8.dp))
                                .background(TerAppColors.SurfaceElevated)
                                .border(1.dp, TerAppColors.Border, RoundedCornerShape(8.dp))
                                .clickable {
                                    onDeployKeyToHost(key, h)
                                    deployKey = null
                                }
                                .padding(10.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(h.name, color = TerAppColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                                Text("${h.username}@${h.host}:${h.port}", color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont)
                            }
                            Text("Deploy", color = TerAppColors.Emerald, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { deployKey = null }) { Text("Tutup", color = TerAppColors.TextMuted) }
            }
        )
    }

    deleteKey?.let { key ->
        AlertDialog(
            onDismissRequest = { deleteKey = null },
            containerColor = TerAppColors.Surface,
            title = { Text("Hapus SSH Key?", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = { Text("Hapus '${key.name}' dari daftar dan Vault Keystore?", color = TerAppColors.TextMuted, fontSize = 12.sp) },
            confirmButton = {
                TextButton(onClick = { onDeleteKey(key); deleteKey = null }) {
                    Text("Hapus", color = TerAppColors.Error, fontWeight = FontWeight.Bold)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleteKey = null }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }
}

@Composable
private fun SnippetsTabContent(
    snippets: List<SnippetInfo>,
    terminalTabs: List<TerminalTabInfo>,
    onSaveSnippet: (SnippetInfo) -> Unit,
    onDeleteSnippet: (SnippetInfo) -> Unit,
    onRunSnippet: (SnippetInfo, String, List<String>) -> Unit
) {
    var search by remember { mutableStateOf("") }
    var category by remember { mutableStateOf("Semua") }
    var editSnippet by remember { mutableStateOf<SnippetInfo?>(null) }
    var showCreate by remember { mutableStateOf(false) }
    var deleteTarget by remember { mutableStateOf<SnippetInfo?>(null) }
    var runTarget by remember { mutableStateOf<SnippetInfo?>(null) }

    val categories = remember(snippets) {
        listOf("Semua") + snippets.map { it.category }.filter { it.isNotBlank() }.distinct().sorted()
    }
    val filtered = remember(snippets, search, category) {
        val q = search.trim().lowercase()
        snippets.filter { s ->
            (category == "Semua" || s.category.equals(category, ignoreCase = true)) &&
                (q.isEmpty() || s.name.lowercase().contains(q) || s.command.lowercase().contains(q))
        }
    }

    Column(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            OutlinedTextField(
                value = search,
                onValueChange = { search = it },
                placeholder = { Text("Cari snippet...", fontSize = 12.sp) },
                singleLine = true,
                modifier = Modifier.weight(1f)
            )
            Button(
                onClick = { showCreate = true },
                shape = RoundedCornerShape(10.dp),
                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Cyan),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp)
            ) {
                Icon(Icons.Default.Add, contentDescription = null, tint = TerAppColors.Background, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("Snippet", color = TerAppColors.Background, fontWeight = FontWeight.Bold, fontSize = 12.sp, maxLines = 1, softWrap = false)
            }
        }
        if (categories.size > 1) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 12.dp, vertical = 2.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                categories.forEach { c ->
                    FilterChipBox(c, category == c, TerAppColors.Cyan) { category = c }
                }
            }
        }
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            items(filtered, key = { it.id }) { s ->
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(TerAppColors.Surface)
                        .border(1.dp, TerAppColors.Border, RoundedCornerShape(12.dp))
                        .padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(s.name, color = TerAppColors.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        BadgePill(s.category, TerAppColors.Cyan)
                        BadgePill(if (s.autoEnter) "AUTO-ENTER" else "PASTE", if (s.autoEnter) TerAppColors.Emerald else TerAppColors.Amber)
                    }
                    Text(
                        s.command,
                        color = TerAppColors.TextPrimary,
                        fontSize = 11.sp,
                        fontFamily = MonoFont,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(6.dp))
                            .background(TerAppColors.Background)
                            .padding(8.dp)
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Button(
                            onClick = { runTarget = s },
                            shape = RoundedCornerShape(8.dp),
                            colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald),
                            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                            modifier = Modifier.weight(1f)
                        ) {
                            Icon(Icons.Default.PlayArrow, contentDescription = null, tint = TerAppColors.Background, modifier = Modifier.size(15.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("Jalankan", color = TerAppColors.Background, fontWeight = FontWeight.Bold, fontSize = 12.sp)
                        }
                        IconButton(onClick = { editSnippet = s }, modifier = Modifier.size(34.dp)) {
                            Icon(Icons.Default.Edit, contentDescription = "Edit", tint = TerAppColors.TextMuted, modifier = Modifier.size(18.dp))
                        }
                        IconButton(onClick = { deleteTarget = s }, modifier = Modifier.size(34.dp)) {
                            Icon(Icons.Default.Delete, contentDescription = "Hapus", tint = TerAppColors.Error, modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
        }
    }

    if (showCreate || editSnippet != null) {
        SnippetEditorDialog(
            initial = editSnippet,
            onDismiss = { showCreate = false; editSnippet = null },
            onSave = {
                onSaveSnippet(it)
                showCreate = false
                editSnippet = null
            }
        )
    }

    runTarget?.let { snip ->
        SnippetRunnerDialog(
            snippet = snip,
            terminalTabs = terminalTabs,
            onDismiss = { runTarget = null },
            onConfirm = { resolved, targets ->
                onRunSnippet(snip, resolved, targets)
                runTarget = null
            }
        )
    }

    deleteTarget?.let { snip ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            containerColor = TerAppColors.Surface,
            title = { Text("Hapus Snippet?", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = { Text("Hapus snippet '${snip.name}'?", color = TerAppColors.TextMuted, fontSize = 12.sp) },
            confirmButton = {
                TextButton(onClick = { onDeleteSnippet(snip); deleteTarget = null }) {
                    Text("Hapus", color = TerAppColors.Error, fontWeight = FontWeight.Bold)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("Batal", color = TerAppColors.TextMuted) }
            }
        )
    }
}

@Composable
private fun SnippetEditorDialog(
    initial: SnippetInfo?,
    onDismiss: () -> Unit,
    onSave: (SnippetInfo) -> Unit
) {
    var name by remember { mutableStateOf(initial?.name ?: "") }
    var category by remember { mutableStateOf(initial?.category ?: "General") }
    var command by remember { mutableStateOf(initial?.command ?: "") }
    var autoEnter by remember { mutableStateOf(initial?.autoEnter ?: true) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = TerAppColors.Surface,
        title = { Text(if (initial == null) "Tambah Snippet" else "Edit Snippet", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Nama") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(value = category, onValueChange = { category = it }, label = { Text("Kategori (Docker, Systemd, ...)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(
                    value = command,
                    onValueChange = { command = it },
                    label = { Text("Perintah (dukung {{variabel}})") },
                    textStyle = TextStyle(fontFamily = MonoFont, fontSize = 11.sp, color = TerAppColors.TextPrimary),
                    maxLines = 5,
                    modifier = Modifier.fillMaxWidth()
                )
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text("Auto-Enter (langsung eksekusi)", color = TerAppColors.TextPrimary, fontSize = 12.sp)
                    Switch(checked = autoEnter, onCheckedChange = { autoEnter = it })
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = name.isNotBlank() && command.isNotEmpty(),
                onClick = {
                    onSave(
                        SnippetInfo(
                            id = initial?.id ?: "",
                            name = name.trim(),
                            category = category.trim().ifBlank { "General" },
                            command = command,
                            autoEnter = autoEnter,
                            createdAtEpoch = initial?.createdAtEpoch ?: 0L
                        )
                    )
                }
            ) { Text("Simpan", color = TerAppColors.Emerald, fontWeight = FontWeight.Bold) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Batal", color = TerAppColors.TextMuted) }
        }
    )
}

@Composable
fun SnippetRunnerDialog(
    snippet: SnippetInfo,
    terminalTabs: List<TerminalTabInfo>,
    onDismiss: () -> Unit,
    onConfirm: (resolvedCommand: String, targetTabKeys: List<String>) -> Unit
) {
    val vars = remember(snippet.command) { extractSnippetVars(snippet.command) }
    val varValues = remember(snippet.id) { mutableStateOf(vars.associateWith { "" }) }
    val activeKey = remember(terminalTabs) { terminalTabs.firstOrNull { it.active }?.key ?: terminalTabs.firstOrNull()?.key }
    val selectedKeys = remember(terminalTabs) {
        mutableStateListOf<String>().apply { activeKey?.let { add(it) } }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = TerAppColors.Surface,
        title = { Text("Jalankan: ${snippet.name}", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        text = {
            Column(modifier = Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                vars.forEach { v ->
                    OutlinedTextField(
                        value = varValues.value[v].orEmpty(),
                        onValueChange = { next ->
                            varValues.value = varValues.value.toMutableMap().apply { put(v, next) }
                        },
                        label = { Text("Variabel {{$v}}") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }
                val preview = applySnippetVars(snippet.command, varValues.value)
                Text(
                    preview,
                    color = TerAppColors.Emerald,
                    fontSize = 11.sp,
                    fontFamily = MonoFont,
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(6.dp))
                        .background(TerAppColors.Background)
                        .padding(8.dp)
                )
                if (terminalTabs.size > 1) {
                    Text("Kirim ke Tab (Broadcast):", color = TerAppColors.TextMuted, fontSize = 11.sp)
                    terminalTabs.forEach { t ->
                        val checked = t.key in selectedKeys
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable {
                                    if (checked) selectedKeys.remove(t.key) else selectedKeys.add(t.key)
                                },
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Checkbox(
                                checked = checked,
                                onCheckedChange = { c ->
                                    if (c && t.key !in selectedKeys) selectedKeys.add(t.key)
                                    if (!c) selectedKeys.remove(t.key)
                                }
                            )
                            Text("${t.kind.uppercase()} · ${t.title}", color = TerAppColors.TextPrimary, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        },
        confirmButton = {
            Button(
                enabled = selectedKeys.isNotEmpty() || activeKey != null,
                onClick = {
                    val resolved = applySnippetVars(snippet.command, varValues.value)
                    val targets = if (selectedKeys.isNotEmpty()) selectedKeys.toList() else listOfNotNull(activeKey)
                    onConfirm(resolved, targets)
                },
                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald)
            ) {
                Text(if (snippet.autoEnter) "Jalankan" else "Tempel", color = TerAppColors.Background, fontWeight = FontWeight.Bold)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Batal", color = TerAppColors.TextMuted) }
        }
    )
}

@Composable
fun SnippetsQuickDialog(
    snippets: List<SnippetInfo>,
    terminalTabs: List<TerminalTabInfo>,
    onDismiss: () -> Unit,
    onRunSnippet: (SnippetInfo, resolvedCommand: String, targetTabKeys: List<String>) -> Unit
) {
    var search by remember { mutableStateOf("") }
    var runTarget by remember { mutableStateOf<SnippetInfo?>(null) }
    val filtered = remember(snippets, search) {
        val q = search.trim().lowercase()
        if (q.isEmpty()) snippets else snippets.filter {
            it.name.lowercase().contains(q) || it.category.lowercase().contains(q) || it.command.lowercase().contains(q)
        }
    }
    val activeKey = remember(terminalTabs) { terminalTabs.firstOrNull { it.active }?.key ?: terminalTabs.firstOrNull()?.key }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            modifier = Modifier
                .fillMaxWidth(0.92f)
                .heightIn(max = 520.dp)
                .clip(RoundedCornerShape(14.dp))
                .background(TerAppColors.Surface)
                .border(1.dp, TerAppColors.Border, RoundedCornerShape(14.dp))
                .padding(14.dp)
        ) {
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text("Snippets Cepat", color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                IconButton(onClick = onDismiss, modifier = Modifier.size(30.dp)) {
                    Icon(Icons.Default.Close, contentDescription = "Tutup", tint = TerAppColors.TextMuted)
                }
            }
            OutlinedTextField(
                value = search,
                onValueChange = { search = it },
                placeholder = { Text("Cari perintah cepat...", fontSize = 12.sp) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp)
            )
            LazyColumn(
                modifier = Modifier.weight(1f, fill = false),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                items(filtered, key = { it.id }) { s ->
                    val needsPrompt = extractSnippetVars(s.command).isNotEmpty()
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(TerAppColors.SurfaceElevated)
                            .border(1.dp, TerAppColors.Border, RoundedCornerShape(8.dp))
                            .clickable {
                                if (needsPrompt) {
                                    runTarget = s
                                } else if (activeKey != null) {
                                    onRunSnippet(s, s.command, listOf(activeKey))
                                    onDismiss()
                                }
                            }
                            .padding(10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(s.name, color = TerAppColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(s.command, color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        if (terminalTabs.size > 1) {
                            IconButton(
                                onClick = { runTarget = s },
                                modifier = Modifier.size(28.dp)
                            ) {
                                Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Broadcast", tint = TerAppColors.Cyan, modifier = Modifier.size(16.dp))
                            }
                        } else {
                            Icon(Icons.Default.PlayArrow, contentDescription = null, tint = TerAppColors.Emerald, modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
        }
    }

    runTarget?.let { snip ->
        SnippetRunnerDialog(
            snippet = snip,
            terminalTabs = terminalTabs,
            onDismiss = { runTarget = null },
            onConfirm = { resolved, targets ->
                onRunSnippet(snip, resolved, targets)
                runTarget = null
                onDismiss()
            }
        )
    }
}

@Composable
private fun SubTabPill(label: String, selected: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(if (selected) TerAppColors.Cyan.copy(alpha = 0.16f) else TerAppColors.SurfaceElevated)
            .border(1.dp, if (selected) TerAppColors.Cyan else TerAppColors.Border, RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 7.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = if (selected) TerAppColors.Cyan else TerAppColors.TextMuted,
            fontSize = 11.sp,
            fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun FilterChipBox(label: String, selected: Boolean, accent: Color, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(16.dp))
            .background(if (selected) accent.copy(alpha = 0.16f) else TerAppColors.SurfaceElevated)
            .border(1.dp, if (selected) accent else TerAppColors.Border, RoundedCornerShape(16.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = if (selected) accent else TerAppColors.TextMuted,
            fontSize = 11.sp,
            fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
            maxLines = 1,
            softWrap = false
        )
    }
}

@Composable
private fun BadgePill(label: String, color: Color) {
    Text(
        text = label,
        color = color,
        fontSize = 9.sp,
        fontFamily = MonoFont,
        fontWeight = FontWeight.Bold,
        maxLines = 1,
        softWrap = false,
        modifier = Modifier
            .clip(RoundedCornerShape(4.dp))
            .background(color.copy(alpha = 0.14f))
            .border(1.dp, color.copy(alpha = 0.4f), RoundedCornerShape(4.dp))
            .padding(horizontal = 5.dp, vertical = 2.dp)
    )
}
