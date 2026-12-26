package com.cinux.linux.ui.screens

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DeveloperBoard
import androidx.compose.material.icons.filled.Dns
import androidx.compose.material.icons.filled.Public
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.cinux.linux.bridge.ActiveVmState
import com.cinux.linux.bridge.AvfBackendBridge
import com.cinux.linux.bridge.DeviceProbeInfo
import com.cinux.linux.bridge.DistroEntry
import com.cinux.linux.bridge.KnownHostInfo
import com.cinux.linux.bridge.RemoteHostInfo
import com.cinux.linux.bridge.SftpEntryInfo
import com.cinux.linux.bridge.SftpTransferInfo
import com.cinux.linux.bridge.SnippetInfo
import com.cinux.linux.bridge.SshKeyMetaInfo
import com.cinux.linux.bridge.TerminalTabInfo
import com.cinux.linux.bridge.TerAppNative
import com.cinux.linux.bridge.VmProfileInfo
import com.cinux.linux.security.CredentialVault
import com.cinux.linux.service.VmForegroundService
import com.cinux.linux.ui.theme.MonoFont
import com.cinux.linux.ui.theme.TerAppColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL

private const val TAG = "Cinux"
private const val BUNDLED_ALPINE_DISK_ASSET = "alpine-openrc-arm64.ext4.xz"
private const val BUNDLED_ALPINE_DISK_FILE = "alpine-openrc-arm64.ext4"
private const val BUNDLED_ALPINE_VERSION = "3.25.1-r1"

private data class HostKeyPromptState(
    val hostPort: String,
    val algorithm: String,
    val fingerprint: String,
    val expectedFingerprint: String?,
    val isMismatch: Boolean,
    val onConfirm: (policy: String) -> Unit
)

private data class CredentialPromptState(
    val title: String,
    val subtitle: String,
    val onSubmit: (secret: String) -> Unit
)

@Composable
fun TerAppRoot(autostartVmId: String? = null) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val vault = remember(context) { CredentialVault(context) }

    var tab by remember { mutableIntStateOf(0) }
    var vmSubTab by remember { mutableIntStateOf(0) } // 0 = Mesin VM, 1 = Base Image
    var remoteSubTab by remember { mutableIntStateOf(0) } // 0=Hosts, 1=SFTP, 2=Keys, 3=Snippets
    var probe by remember { mutableStateOf<DeviceProbeInfo?>(null) }
    var catalog by remember { mutableStateOf<List<DistroEntry>>(emptyList()) }
    var vms by remember { mutableStateOf<List<VmProfileInfo>>(emptyList()) }
    var remoteHosts by remember { mutableStateOf<List<RemoteHostInfo>>(emptyList()) }
    var sshKeys by remember { mutableStateOf<List<SshKeyMetaInfo>>(emptyList()) }
    var snippets by remember { mutableStateOf<List<SnippetInfo>>(emptyList()) }
    var knownHosts by remember { mutableStateOf<List<KnownHostInfo>>(emptyList()) }
    var activeState by remember {
        mutableStateOf(
            ActiveVmState("local:1", "Android Terminal", "diagnostic_shell", "running", null, 60, 24)
        )
    }
    var terminalTabs by remember { mutableStateOf<List<TerminalTabInfo>>(emptyList()) }
    var downloadState by remember { mutableStateOf(DownloadProgressState()) }
    var nativeReady by remember { mutableStateOf(false) }
    var pendingStorageGrant by remember { mutableStateOf(false) }
    var storageState by remember {
        mutableStateOf(
            SharedStorageState(
                permissionGranted = hasAllFilesAccess(context),
                hostPath = resolveExternalCinuxDir().absolutePath,
                ready = false
            )
        )
    }

    var pendingImportVmId by remember { mutableStateOf<String?>(null) }
    var pendingImportKind by remember { mutableStateOf("disk") }
    var preselectedBaseId by remember { mutableStateOf<String?>(null) }

    // SFTP state
    var sftpSelectedHostId by remember { mutableStateOf<String?>(null) }
    var sftpSessionId by remember { mutableStateOf<String?>(null) }
    var sftpConnectedHostId by remember { mutableStateOf<String?>(null) }
    var sftpRemoteCwd by remember { mutableStateOf("/") }
    var sftpRemoteEntries by remember { mutableStateOf<List<SftpEntryInfo>>(emptyList()) }
    var sftpLoading by remember { mutableStateOf(false) }
    var sftpStatusMessage by remember { mutableStateOf<String?>(null) }
    var sftpActiveTransfer by remember { mutableStateOf<SftpTransferInfo?>(null) }
    var pendingSftpUploadDir by remember { mutableStateOf<String?>(null) }

    // Security dialogs
    var hostKeyPrompt by remember { mutableStateOf<HostKeyPromptState?>(null) }
    var credentialPrompt by remember { mutableStateOf<CredentialPromptState?>(null) }

    fun reloadLists() {
        runCatching {
            vms = TerAppNative.parseVms(TerAppNative.nativeListVmsJson())
            catalog = TerAppNative.parseCatalog(TerAppNative.nativeDistroCatalogJson())
            activeState = TerAppNative.parseActiveState(TerAppNative.nativeActiveStateJson())
            terminalTabs = TerAppNative.parseTerminalTabs(TerAppNative.nativeListTerminalTabsJson())
            remoteHosts = TerAppNative.parseRemoteHosts(TerAppNative.nativeListRemoteHostsJson())
            sshKeys = TerAppNative.parseSshKeys(TerAppNative.nativeListSshKeysJson())
            snippets = TerAppNative.parseSnippets(TerAppNative.nativeListSnippetsJson())
            knownHosts = TerAppNative.parseKnownHosts(TerAppNative.nativeListKnownHostsJson())
        }.onFailure { err ->
            Log.w(TAG, "reloadLists failed: ${err.message}")
        }
    }

    fun syncSharedStorage(autoEnableExistingVms: Boolean, notifyOnReady: Boolean) {
        scope.launch {
            val granted = hasAllFilesAccess(context)
            val dir = resolveExternalCinuxDir()
            val ready = withContext(Dispatchers.IO) {
                if (!granted) {
                    if (nativeReady) {
                        TerAppNative.nativeSetSharedStorageDir("")
                    }
                    false
                } else {
                    if (!dir.exists()) {
                        dir.mkdirs()
                    }
                    val accessible = dir.isDirectory && dir.canRead()
                    if (nativeReady) {
                        TerAppNative.nativeSetSharedStorageDir(if (accessible) dir.absolutePath else "")
                    }
                    accessible
                }
            }
            storageState = SharedStorageState(
                permissionGranted = granted,
                hostPath = dir.absolutePath,
                ready = ready
            )
            if (ready && nativeReady && autoEnableExistingVms) {
                val currentVms = vms
                if (currentVms.isNotEmpty() && currentVms.none { it.sharedFolderEnabled }) {
                    withContext(Dispatchers.IO) {
                        val enableJson = JSONObject().put("shared_folder_enabled", true).toString()
                        currentVms.forEach { vm ->
                            runCatching { TerAppNative.nativeUpdateVmSettings(vm.id, enableJson) }
                        }
                    }
                    reloadLists()
                }
            }
            if (ready && notifyOnReady) {
                Toast.makeText(
                    context,
                    "Folder /sdcard/cinux siap! Restart VM jika sedang berjalan.",
                    Toast.LENGTH_LONG
                ).show()
            }
        }
    }

    val allFilesSettingsLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.StartActivityForResult()
    ) {
        val notify = pendingStorageGrant
        pendingStorageGrant = false
        syncSharedStorage(autoEnableExistingVms = notify, notifyOnReady = notify)
    }

    val legacyStorageLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission()
    ) { _ ->
        val notify = pendingStorageGrant
        pendingStorageGrant = false
        syncSharedStorage(autoEnableExistingVms = notify, notifyOnReady = notify)
    }

    fun requestStoragePermission() {
        if (hasAllFilesAccess(context)) {
            syncSharedStorage(autoEnableExistingVms = true, notifyOnReady = true)
            return
        }
        pendingStorageGrant = true
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val appIntent = Intent(
                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                Uri.parse("package:${context.packageName}")
            )
            runCatching {
                allFilesSettingsLauncher.launch(appIntent)
            }.onFailure {
                runCatching {
                    allFilesSettingsLauncher.launch(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
                }.onFailure { err ->
                    pendingStorageGrant = false
                    Toast.makeText(
                        context,
                        "Tidak dapat membuka pengaturan izin file: ${err.message}",
                        Toast.LENGTH_LONG
                    ).show()
                }
            }
        } else {
            legacyStorageLauncher.launch(Manifest.permission.WRITE_EXTERNAL_STORAGE)
        }
    }

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, nativeReady) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME && nativeReady) {
                val notify = pendingStorageGrant
                if (notify) pendingStorageGrant = false
                syncSharedStorage(autoEnableExistingVms = notify, notifyOnReady = notify)
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    DisposableEffect(context, nativeReady) {
        if (!nativeReady) {
            return@DisposableEffect onDispose {}
        }
        val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            ?: return@DisposableEffect onDispose {}
        var lastNetKey: String? = null
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                val lp = cm.getLinkProperties(network)
                val key = "${network.networkHandle}|${lp?.interfaceName}|${lp?.linkAddresses}"
                if (lastNetKey != null && lastNetKey != key) {
                    runCatching { TerAppNative.nativeNotifyNetworkChanged() }
                }
                lastNetKey = key
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                val key = "${network.networkHandle}|${linkProperties.interfaceName}|${linkProperties.linkAddresses}"
                if (lastNetKey != null && lastNetKey != key) {
                    runCatching { TerAppNative.nativeNotifyNetworkChanged() }
                }
                lastNetKey = key
            }

            override fun onLost(network: Network) {
                if (lastNetKey != null) {
                    lastNetKey = null
                    runCatching { TerAppNative.nativeNotifyNetworkChanged() }
                }
            }
        }
        val registered = runCatching {
            cm.registerDefaultNetworkCallback(callback)
        }.isSuccess
        onDispose {
            if (registered) {
                runCatching { cm.unregisterNetworkCallback(callback) }
            }
        }
    }

    fun safeStartService(vmName: String) {
        runCatching { VmForegroundService.start(context, vmName) }
            .onFailure { err -> Log.w(TAG, "VmForegroundService.start failed: ${err.message}") }
    }

    fun safeStopService() {
        runCatching { VmForegroundService.stop(context) }
            .onFailure { err -> Log.w(TAG, "VmForegroundService.stop failed: ${err.message}") }
    }

    fun syncForegroundServiceForRunningVms(tabs: List<TerminalTabInfo>) {
        val runningVms = tabs.filter { it.kind == "vm" && it.running }
        val runningRemotes = tabs.filter { it.kind == "remote" && it.running }
        val total = runningVms.size + runningRemotes.size
        if (total == 0) {
            safeStopService()
        } else {
            val label = when {
                runningVms.size == 1 && runningRemotes.isEmpty() -> runningVms[0].title
                runningRemotes.size == 1 && runningVms.isEmpty() -> {
                    val proto = when (runningRemotes[0].backend) {
                        "remote_mosh" -> "Mosh"
                        "remote_telnet" -> "Telnet"
                        else -> "SSH"
                    }
                    "$proto: ${runningRemotes[0].title}"
                }
                else -> buildList {
                    if (runningVms.isNotEmpty()) add("${runningVms.size} VM")
                    if (runningRemotes.isNotEmpty()) add("${runningRemotes.size} Remote")
                }.joinToString(" · ") + " aktif"
            }
            safeStartService(label)
        }
    }

    fun resolveHostSecrets(
        host: RemoteHostInfo,
        overridePassword: String? = null,
        overridePassphrase: String? = null
    ): Triple<String, String, String> {
        val pw = overridePassword ?: vault.getHostPassword(host.id).orEmpty()
        val keyId = host.sshKeyId
        val pem = if ((host.authType == "key" || host.authType == "key_and_password") && !keyId.isNullOrBlank()) {
            vault.getKeyPrivatePem(keyId).orEmpty()
        } else ""
        val pass = overridePassphrase ?: if (!keyId.isNullOrBlank()) {
            vault.getKeyPassphrase(keyId).orEmpty()
        } else ""
        return Triple(pw, pem, pass)
    }

    fun handleHostKeyRejected(
        obj: JSONObject,
        retryAction: (policy: String) -> Unit
    ): Boolean {
        val status = obj.optString("host_key_status")
        if (status != "unknown" && status != "mismatch") return false
        hostKeyPrompt = HostKeyPromptState(
            hostPort = obj.optString("host_port"),
            algorithm = obj.optString("algorithm"),
            fingerprint = obj.optString("fingerprint"),
            expectedFingerprint = if (obj.isNull("expected_fingerprint")) null else obj.optString("expected_fingerprint"),
            isMismatch = status == "mismatch",
            onConfirm = { policy ->
                hostKeyPrompt = null
                retryAction(policy)
            }
        )
        return true
    }

    fun connectRemoteHost(
        host: RemoteHostInfo,
        policy: String = "ask",
        overridePassword: String? = null,
        overridePassphrase: String? = null
    ) {
        if (host.protocol != "telnet" && host.authType == "prompt" && overridePassword == null) {
            credentialPrompt = CredentialPromptState(
                title = "Password ${host.protocol.uppercase()}",
                subtitle = "${host.username}@${host.host}:${host.port}",
                onSubmit = { entered ->
                    credentialPrompt = null
                    connectRemoteHost(host, policy, overridePassword = entered)
                }
            )
            return
        }
        val (pw, pem, pass) = resolveHostSecrets(host, overridePassword, overridePassphrase)
        scope.launch {
            Toast.makeText(context, "Menghubungkan ke ${host.name}...", Toast.LENGTH_SHORT).show()
            val raw = withContext(Dispatchers.IO) {
                TerAppNative.nativeConnectRemoteHost(host.id, pw, pem, pass, policy)
            }
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
            if (obj.optBoolean("ok", false)) {
                reloadLists()
                syncForegroundServiceForRunningVms(terminalTabs)
                tab = 0
            } else if (!handleHostKeyRejected(obj) { nextPolicy ->
                    connectRemoteHost(host, nextPolicy, overridePassword, overridePassphrase)
                }
            ) {
                val err = obj.optString("error").ifBlank { "Gagal terhubung ke VPS." }
                Toast.makeText(context, err, Toast.LENGTH_LONG).show()
            }
        }
    }

    fun refreshSftpDir(sessionId: String, path: String) {
        scope.launch {
            sftpLoading = true
            sftpStatusMessage = null
            val raw = withContext(Dispatchers.IO) {
                TerAppNative.nativeSftpListDir(sessionId, path)
            }
            sftpLoading = false
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
            if (obj.optBoolean("ok", false)) {
                sftpRemoteCwd = obj.optString("cwd", path)
                sftpRemoteEntries = obj.optJSONArray("entries")?.let { TerAppNative.parseSftpEntries(it) }.orEmpty()
            } else {
                sftpStatusMessage = obj.optString("error").ifBlank { "Gagal membaca folder remote." }
            }
        }
    }

    fun connectSftpHost(
        host: RemoteHostInfo,
        policy: String = "ask",
        overridePassword: String? = null
    ) {
        if (host.authType == "prompt" && overridePassword == null) {
            credentialPrompt = CredentialPromptState(
                title = "Password SFTP",
                subtitle = "${host.username}@${host.host}:${host.port}",
                onSubmit = { entered ->
                    credentialPrompt = null
                    connectSftpHost(host, policy, overridePassword = entered)
                }
            )
            return
        }
        val (pw, pem, pass) = resolveHostSecrets(host, overridePassword)
        sftpSelectedHostId = host.id
        scope.launch {
            sftpLoading = true
            sftpStatusMessage = "Menghubungkan SFTP ke ${host.name}..."
            val raw = withContext(Dispatchers.IO) {
                TerAppNative.nativeSftpConnect(host.id, pw, pem, pass, policy)
            }
            sftpLoading = false
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
            if (obj.optBoolean("ok", false)) {
                val sid = obj.optString("session_id")
                val cwd = obj.optString("cwd", "/")
                sftpSessionId?.let { old -> withContext(Dispatchers.IO) { TerAppNative.nativeSftpDisconnect(old) } }
                sftpSessionId = sid
                sftpConnectedHostId = host.id
                sftpRemoteCwd = cwd
                sftpStatusMessage = null
                refreshSftpDir(sid, cwd)
            } else if (!handleHostKeyRejected(obj) { nextPolicy ->
                    connectSftpHost(host, nextPolicy, overridePassword)
                }
            ) {
                sftpStatusMessage = obj.optString("error").ifBlank { "Gagal koneksi SFTP." }
            } else {
                sftpStatusMessage = null
            }
        }
    }

    fun startSftpUpload(localPath: String, remotePath: String) {
        val sid = sftpSessionId ?: return
        scope.launch {
            val raw = withContext(Dispatchers.IO) {
                TerAppNative.nativeSftpStartUpload(sid, localPath, remotePath)
            }
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
            if (obj.optBoolean("ok", false)) {
                val tid = obj.optString("transfer_id")
                sftpActiveTransfer = SftpTransferInfo(tid, "upload", localPath, remotePath, 0L, File(localPath).length(), "running")
            } else {
                sftpStatusMessage = obj.optString("error").ifBlank { "Gagal memulai upload." }
            }
        }
    }

    fun deployKeyToHost(
        key: SshKeyMetaInfo,
        host: RemoteHostInfo,
        policy: String = "ask",
        overridePassword: String? = null
    ) {
        val hasVaultPw = vault.hasHostPassword(host.id)
        if (host.authType == "prompt" && overridePassword == null && !hasVaultPw) {
            credentialPrompt = CredentialPromptState(
                title = "Password untuk Deploy Key",
                subtitle = "${host.username}@${host.host}:${host.port}",
                onSubmit = { entered ->
                    credentialPrompt = null
                    deployKeyToHost(key, host, policy, overridePassword = entered)
                }
            )
            return
        }
        val (pw, pem, pass) = resolveHostSecrets(host, overridePassword)
        scope.launch {
            val raw = withContext(Dispatchers.IO) {
                TerAppNative.nativeDeploySshPublicKey(host.id, pw, pem, pass, policy, key.publicKey)
            }
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
            if (obj.optBoolean("ok", false)) {
                Toast.makeText(context, obj.optString("message", "Public key berhasil dipasang!"), Toast.LENGTH_LONG).show()
            } else if (!handleHostKeyRejected(obj) { nextPolicy ->
                    deployKeyToHost(key, host, nextPolicy, overridePassword)
                }
            ) {
                Toast.makeText(context, obj.optString("error").ifBlank { "Gagal deploy key." }, Toast.LENGTH_LONG).show()
            }
        }
    }

    fun runSnippetOnTabs(snippet: SnippetInfo, resolvedCommand: String, targetTabKeys: List<String>) {
        val payload = if (snippet.autoEnter && !resolvedCommand.endsWith('\n') && !resolvedCommand.endsWith('\r')) {
            "$resolvedCommand\r"
        } else {
            resolvedCommand
        }
        val bytes = payload.toByteArray(Charsets.UTF_8)
        targetTabKeys.forEach { key ->
            runCatching { TerAppNative.nativeSendBytesToTab(key, bytes) }
        }
        tab = 0
    }

    LaunchedEffect(sftpActiveTransfer?.id, sftpActiveTransfer?.status) {
        val tx = sftpActiveTransfer ?: return@LaunchedEffect
        if (tx.status != "running") return@LaunchedEffect
        while (true) {
            delay(250L)
            val raw = withContext(Dispatchers.IO) { TerAppNative.nativeSftpTransferStatus(tx.id) }
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: break
            if (!obj.optBoolean("ok", false)) break
            val next = obj.optJSONObject("transfer")?.let { TerAppNative.parseSftpTransfer(it) } ?: break
            sftpActiveTransfer = next
            if (next.status != "running") {
                if (next.status == "completed") {
                    Toast.makeText(
                        context,
                        if (next.direction == "upload") "Upload selesai!" else "Download selesai ke /sdcard/cinux/downloads",
                        Toast.LENGTH_SHORT
                    ).show()
                    sftpSessionId?.let { refreshSftpDir(it, sftpRemoteCwd) }
                } else if (next.status == "failed") {
                    sftpStatusMessage = next.error ?: "Transfer gagal."
                }
                break
            }
        }
    }

    fun startVmProfile(vmId: String, vmName: String) {
        val res = runCatching {
            TerAppNative.parseStartResult(TerAppNative.nativeStartVm(vmId, "auto"))
        }.getOrElse { err ->
            Log.e(TAG, "nativeStartVm failed", err)
            Toast.makeText(context, err.message ?: "Gagal memulai VM", Toast.LENGTH_LONG).show()
            return
        }
        Log.i(TAG, "startVm($vmId) -> ok=${res.ok} backend=${res.activeBackend} msg=${res.message}")
        if (res.activeBackend == "avf" && res.avfLaunchSpec != null) {
            scope.launch(Dispatchers.IO) {
                AvfBackendBridge.launchFromSpec(context, res.avfLaunchSpec)
            }
        } else if (!res.ok) {
            Toast.makeText(context, res.message, Toast.LENGTH_LONG).show()
        }
        reloadLists()
        syncForegroundServiceForRunningVms(terminalTabs)
        tab = 0
    }

    LaunchedEffect(Unit) {
        val dataDir = File(context.filesDir, "cinux").apply { mkdirs() }
        val initrdPath = withContext(Dispatchers.IO) {
            prepareBundledAlpineAsset(context, dataDir)
        }
        val avfProbe = AvfBackendBridge.probe(context)
        val probeJson = withContext(Dispatchers.IO) {
            TerAppNative.nativeInit(
                dataDir = dataDir.absolutePath,
                nativeLibDir = context.applicationInfo.nativeLibraryDir,
                sdkInt = Build.VERSION.SDK_INT,
                deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}",
                avfAvailable = avfProbe.available,
                avfPermGranted = avfProbe.permissionGranted,
                avfReason = avfProbe.reason,
                bundledInitrdPath = initrdPath
            )
        }
        withContext(Dispatchers.IO) {
            val imagesDir = File(dataDir, "images")
            val outDisk = File(imagesDir, BUNDLED_ALPINE_DISK_FILE)
            if (outDisk.exists() && outDisk.length() >= 16L * 1024L * 1024L) {
                runCatching {
                    File(imagesDir, ".alpine-openrc-arm64.ver").writeText(BUNDLED_ALPINE_VERSION)
                }
            }
        }
        probe = TerAppNative.parseProbe(probeJson)
        nativeReady = true
        val initialGranted = hasAllFilesAccess(context)
        val initialDir = resolveExternalCinuxDir()
        val initialReady = withContext(Dispatchers.IO) {
            if (!initialGranted) {
                TerAppNative.nativeSetSharedStorageDir("")
                false
            } else {
                if (!initialDir.exists()) {
                    initialDir.mkdirs()
                }
                val accessible = initialDir.isDirectory && initialDir.canRead()
                TerAppNative.nativeSetSharedStorageDir(if (accessible) initialDir.absolutePath else "")
                accessible
            }
        }
        storageState = SharedStorageState(
            permissionGranted = initialGranted,
            hostPath = initialDir.absolutePath,
            ready = initialReady
        )
        catalog = TerAppNative.parseCatalog(TerAppNative.nativeDistroCatalogJson())
        reloadLists()

        if (!autostartVmId.isNullOrBlank()) {
            val target = vms.firstOrNull { it.id == autostartVmId }
            if (target != null) {
                startVmProfile(target.id, target.name)
                delay(4000L)
                val screen = withContext(Dispatchers.Default) { TerAppNative.nativeVisibleText() }
                Log.i(TAG, "=== AUTOSTART CONSOLE SNAPSHOT ($autostartVmId) ===")
                screen.lineSequence().filter { it.isNotBlank() }.take(30).forEach { line ->
                    Log.i(TAG, "VM: $line")
                }
            } else {
                Log.w(TAG, "autostart_vm '$autostartVmId' not found")
            }
        }
    }

    val documentPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri: Uri? ->
        val vmId = pendingImportVmId
        val kind = pendingImportKind
        if (uri != null && vmId != null) {
            scope.launch {
                val destDir = File(context.filesDir, "cinux/${if (kind == "kernel") "kernels" else "disks"}")
                destDir.mkdirs()
                val destFile = File(destDir, "${vmId}-${kind}.bin")
                downloadState = DownloadProgressState(activeLabel = "Menyalin $kind...")
                val ok = withContext(Dispatchers.IO) {
                    copyUriToFile(context, uri, destFile)
                }
                if (ok) {
                    if (kind == "kernel") {
                        TerAppNative.nativeAttachImage(vmId, "", destFile.absolutePath)
                    } else {
                        TerAppNative.nativeAttachImage(vmId, destFile.absolutePath, "")
                    }
                    downloadState = DownloadProgressState(statusMessage = "Berhasil impor $kind: ${destFile.name}")
                    reloadLists()
                } else {
                    downloadState = DownloadProgressState(statusMessage = "Gagal menyalin file $kind.")
                }
            }
        }
    }

    val baseImportPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                val dlDir = File(context.filesDir, "cinux/downloads").apply { mkdirs() }
                val rawName = resolveDisplayName(context, uri)
                val destFile = File(dlDir, "import-${System.currentTimeMillis()}.raw")
                downloadState = DownloadProgressState(activeLabel = "Menyalin & mengekstrak base $rawName...")
                val copied = withContext(Dispatchers.IO) {
                    copyUriToFile(context, uri, destFile)
                }
                if (!copied) {
                    destFile.delete()
                    downloadState = DownloadProgressState(statusMessage = "Gagal menyalin file base image.")
                    return@launch
                }
                val baseName = cleanBaseDisplayName(rawName)
                val resJson = withContext(Dispatchers.IO) {
                    TerAppNative.nativeImportCustomBase(baseName, destFile.absolutePath)
                }
                val ok = runCatching { JSONObject(resJson).optBoolean("ok", false) }.getOrDefault(false)
                reloadLists()
                if (ok) {
                    downloadState = DownloadProgressState(statusMessage = "Base '$baseName' siap dipakai!")
                    Toast.makeText(
                        context,
                        "Base '$baseName' siap! Buat VM lewat tab VM (+ Baru).",
                        Toast.LENGTH_LONG
                    ).show()
                } else {
                    destFile.delete()
                    val errMsg = runCatching { JSONObject(resJson).optString("error") }
                        .getOrDefault("Gagal mengimpor base image.")
                    downloadState = DownloadProgressState(statusMessage = "Gagal: $errMsg")
                    Toast.makeText(context, "Gagal: $errMsg", Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    val sftpUploadPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri: Uri? ->
        val remoteDir = pendingSftpUploadDir ?: return@rememberLauncherForActivityResult
        pendingSftpUploadDir = null
        if (uri != null && sftpSessionId != null) {
            scope.launch {
                val rawName = resolveDisplayName(context, uri)
                val cacheDir = File(context.cacheDir, "sftp_stage").apply { mkdirs() }
                val staged = File(cacheDir, "${System.currentTimeMillis()}-$rawName")
                val copied = withContext(Dispatchers.IO) { copyUriToFile(context, uri, staged) }
                if (copied) {
                    val dst = if (remoteDir == "/") "/$rawName" else "${remoteDir.trimEnd('/')}/$rawName"
                    startSftpUpload(staged.absolutePath, dst)
                } else {
                    sftpStatusMessage = "Gagal membaca file yang dipilih."
                }
            }
        }
    }

    val keyFilePicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                val rawName = resolveDisplayName(context, uri).substringBeforeLast('.')
                val pem = withContext(Dispatchers.IO) {
                    context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() }.orEmpty()
                }
                if (pem.isBlank()) {
                    Toast.makeText(context, "File private key kosong.", Toast.LENGTH_SHORT).show()
                    return@launch
                }
                val raw = withContext(Dispatchers.IO) {
                    TerAppNative.nativeImportSshKey(rawName.ifBlank { "imported-key" }, pem, "")
                }
                val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                if (obj.optBoolean("ok", false)) {
                    val meta = obj.getJSONObject("key")
                    val kid = meta.optString("id")
                    val normPem = obj.optString("private_key_pem")
                    vault.saveKeyMaterial(kid, normPem, "")
                    reloadLists()
                    Toast.makeText(context, "SSH key '${meta.optString("name")}' diimpor!", Toast.LENGTH_SHORT).show()
                } else {
                    Toast.makeText(context, obj.optString("error").ifBlank { "Gagal impor key (jika ber-passphrase, gunakan menu tempel)." }, Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    val imeVisible = WindowInsets.ime.getBottom(LocalDensity.current) > 0

    Scaffold(
        modifier = Modifier.imePadding(),
        containerColor = TerAppColors.Background,
        bottomBar = {
            if (!(tab == 0 && imeVisible)) {
                Column {
                    HorizontalDivider(color = TerAppColors.Border)
                    NavigationBar(containerColor = TerAppColors.Surface) {
                        NavigationBarItem(
                            selected = tab == 0,
                            onClick = { tab = 0 },
                            icon = { Icon(Icons.Default.Terminal, contentDescription = "Terminal") },
                            label = { Text("Terminal", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis) },
                            colors = NavigationBarItemDefaults.colors(
                                selectedIconColor = TerAppColors.Cyan,
                                selectedTextColor = TerAppColors.Cyan,
                                unselectedIconColor = TerAppColors.TextMuted,
                                unselectedTextColor = TerAppColors.TextMuted,
                                indicatorColor = TerAppColors.SurfaceElevated
                            )
                        )
                        NavigationBarItem(
                            selected = tab == 1,
                            onClick = {
                                reloadLists()
                                tab = 1
                            },
                            icon = { Icon(Icons.Default.Public, contentDescription = "Remote") },
                            label = { Text("Remote", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis) },
                            colors = NavigationBarItemDefaults.colors(
                                selectedIconColor = TerAppColors.Cyan,
                                selectedTextColor = TerAppColors.Cyan,
                                unselectedIconColor = TerAppColors.TextMuted,
                                unselectedTextColor = TerAppColors.TextMuted,
                                indicatorColor = TerAppColors.SurfaceElevated
                            )
                        )
                        NavigationBarItem(
                            selected = tab == 2,
                            onClick = {
                                reloadLists()
                                tab = 2
                            },
                            icon = { Icon(Icons.Default.Dns, contentDescription = "VM") },
                            label = { Text("VM", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis) },
                            colors = NavigationBarItemDefaults.colors(
                                selectedIconColor = TerAppColors.Cyan,
                                selectedTextColor = TerAppColors.Cyan,
                                unselectedIconColor = TerAppColors.TextMuted,
                                unselectedTextColor = TerAppColors.TextMuted,
                                indicatorColor = TerAppColors.SurfaceElevated
                            )
                        )
                        NavigationBarItem(
                            selected = tab == 3,
                            onClick = { tab = 3 },
                            icon = { Icon(Icons.Default.DeveloperBoard, contentDescription = "Probe") },
                            label = { Text("Probe", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis) },
                            colors = NavigationBarItemDefaults.colors(
                                selectedIconColor = TerAppColors.Cyan,
                                selectedTextColor = TerAppColors.Cyan,
                                unselectedIconColor = TerAppColors.TextMuted,
                                unselectedTextColor = TerAppColors.TextMuted,
                                indicatorColor = TerAppColors.SurfaceElevated
                            )
                        )
                    }
                }
            }
        }
    ) { padding ->
        when (tab) {
            0 -> TerminalScreen(
                activeState = activeState,
                activeVm = vms.firstOrNull { it.id == activeState.vmId },
                terminalTabs = terminalTabs,
                availableVms = vms,
                remoteHosts = remoteHosts,
                snippets = snippets,
                onSelectTab = { key ->
                    runCatching { TerAppNative.nativeSelectTerminalTab(key) }
                    reloadLists()
                },
                onCloseTab = { tabItem ->
                    when (tabItem.kind) {
                        "vm" -> {
                            if (tabItem.backend == "avf") AvfBackendBridge.stop()
                            runCatching { TerAppNative.nativeStopVmById(tabItem.id) }
                        }
                        "remote" -> {
                            runCatching { TerAppNative.nativeDisconnectRemoteSession(tabItem.id) }
                        }
                        else -> {
                            runCatching { TerAppNative.nativeCloseLocalSession(tabItem.id.toIntOrNull() ?: 1) }
                        }
                    }
                    reloadLists()
                    syncForegroundServiceForRunningVms(terminalTabs)
                },
                onNewLocalSession = {
                    val raw = runCatching { TerAppNative.nativeNewLocalSession() }.getOrNull()
                    val obj = raw?.let { runCatching { JSONObject(it) }.getOrNull() }
                    if (obj?.optBoolean("ok", false) != true) {
                        val err = obj?.optString("error")?.takeIf { it.isNotBlank() }
                            ?: "Gagal membuat sesi terminal baru."
                        Toast.makeText(context, err, Toast.LENGTH_SHORT).show()
                    }
                    reloadLists()
                },
                onStartVm = { vm -> startVmProfile(vm.id, vm.name) },
                onConnectRemoteHost = { host -> connectRemoteHost(host) },
                onOpenHostSftp = { host ->
                    remoteSubTab = 1
                    tab = 1
                    connectSftpHost(host)
                },
                onRunSnippet = { snippet, resolved, targets ->
                    runSnippetOnTabs(snippet, resolved, targets)
                },
                onBootLinux = {
                    val readyDiskVm = vms.firstOrNull {
                        it.id != "alpine-uml-instant" && it.diskPath.isNotBlank() && File(it.diskPath).let { f -> f.exists() && f.length() >= 16L * 1024L * 1024L }
                    }
                    val preferred = readyDiskVm ?: vms.firstOrNull { it.id == "alpine-uml-instant" } ?: vms.firstOrNull()
                    if (preferred != null) {
                        startVmProfile(preferred.id, preferred.name)
                    } else {
                        Toast.makeText(context, "Belum ada VM. Buat dulu lewat tab VM (+ Baru).", Toast.LENGTH_SHORT).show()
                        vmSubTab = 0
                        tab = 2
                    }
                },
                onStopVm = {
                    val targetId = activeState.vmId
                    if (activeState.backend == "avf") AvfBackendBridge.stop()
                    when {
                        !targetId.isNullOrBlank() && targetId.startsWith("remote:") -> {
                            runCatching { TerAppNative.nativeDisconnectRemoteSession(targetId.removePrefix("remote:")) }
                        }
                        !targetId.isNullOrBlank() && !targetId.startsWith("local:") -> {
                            runCatching { TerAppNative.nativeStopVmById(targetId) }
                        }
                        else -> {
                            runCatching { TerAppNative.nativeStopAllVms() }
                        }
                    }
                    reloadLists()
                    syncForegroundServiceForRunningVms(terminalTabs)
                },
                onUpdatePortForwards = { vmId, portForwards, lanExpose ->
                    val raw = runCatching {
                        TerAppNative.nativeSetVmPortForwards(vmId, portForwards, lanExpose)
                    }.getOrElse { err ->
                        Log.e(TAG, "nativeSetVmPortForwards failed", err)
                        return@TerminalScreen (err.message ?: "Gagal memperbarui port forward.")
                    }
                    val obj = runCatching { JSONObject(raw) }.getOrNull()
                    if (obj?.optBoolean("ok", false) == true) {
                        reloadLists()
                        Toast.makeText(
                            context,
                            "Port forward diperbarui langsung (tanpa restart VM)",
                            Toast.LENGTH_SHORT
                        ).show()
                        null
                    } else {
                        obj?.optString("error")?.takeIf { it.isNotBlank() }
                            ?: "Aturan port forward tidak valid."
                    }
                },
                onOpenUrl = { url ->
                    runCatching {
                        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
                    }.onFailure {
                        Toast.makeText(context, "Tidak ada browser untuk membuka $url", Toast.LENGTH_LONG).show()
                    }
                },
                onRefreshState = { reloadLists() },
                modifier = Modifier.padding(padding)
            )
            1 -> RemoteScreen(
                subTab = remoteSubTab,
                onSelectSubTab = { remoteSubTab = it },
                hosts = remoteHosts,
                keys = sshKeys,
                snippets = snippets,
                knownHosts = knownHosts,
                terminalTabs = terminalTabs,
                hasVaultPassword = { hid -> vault.hasHostPassword(hid) },
                sftpSelectedHostId = sftpSelectedHostId,
                onSftpSelectHostId = { sftpSelectedHostId = it },
                sftpSessionId = sftpSessionId,
                sftpConnectedHostId = sftpConnectedHostId,
                sftpRemoteCwd = sftpRemoteCwd,
                sftpRemoteEntries = sftpRemoteEntries,
                sftpLoading = sftpLoading,
                sftpStatusMessage = sftpStatusMessage,
                sftpActiveTransfer = sftpActiveTransfer,
                storageReady = storageState.ready,
                localRootPath = storageState.hostPath,
                onSaveHost = { host, passwordToSave ->
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) {
                            TerAppNative.nativeSaveRemoteHost(TerAppNative.remoteHostToJson(host))
                        }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            val savedId = obj.getJSONObject("host").optString("id")
                            if (!passwordToSave.isNullOrEmpty()) {
                                vault.saveHostPassword(savedId, passwordToSave)
                            }
                            reloadLists()
                            Toast.makeText(context, "Host '${host.name}' tersimpan", Toast.LENGTH_SHORT).show()
                        } else {
                            Toast.makeText(context, obj.optString("error").ifBlank { "Gagal menyimpan host." }, Toast.LENGTH_LONG).show()
                        }
                    }
                },
                onDeleteHost = { host ->
                    scope.launch {
                        withContext(Dispatchers.IO) { TerAppNative.nativeDeleteRemoteHost(host.id) }
                        vault.deleteHostSecrets(host.id)
                        reloadLists()
                        Toast.makeText(context, "Host '${host.name}' dihapus", Toast.LENGTH_SHORT).show()
                    }
                },
                onConnectHost = { host -> connectRemoteHost(host) },
                onOpenHostSftp = { host ->
                    remoteSubTab = 1
                    connectSftpHost(host)
                },
                onGenerateKey = { name, alg, pass ->
                    scope.launch {
                        Toast.makeText(context, "Membuat SSH key $alg...", Toast.LENGTH_SHORT).show()
                        val raw = withContext(Dispatchers.IO) {
                            TerAppNative.nativeGenerateSshKey(name, alg, pass)
                        }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            val kid = obj.getJSONObject("key").optString("id")
                            val pem = obj.optString("private_key_pem")
                            vault.saveKeyMaterial(kid, pem, pass)
                            reloadLists()
                            Toast.makeText(context, "SSH key '$name' siap di Vault!", Toast.LENGTH_SHORT).show()
                        } else {
                            Toast.makeText(context, obj.optString("error").ifBlank { "Gagal generate key." }, Toast.LENGTH_LONG).show()
                        }
                    }
                },
                onImportKeyText = { name, pem, pass ->
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) {
                            TerAppNative.nativeImportSshKey(name, pem, pass)
                        }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            val kid = obj.getJSONObject("key").optString("id")
                            val normPem = obj.optString("private_key_pem")
                            vault.saveKeyMaterial(kid, normPem, pass)
                            reloadLists()
                            Toast.makeText(context, "SSH key '$name' diimpor!", Toast.LENGTH_SHORT).show()
                        } else {
                            Toast.makeText(context, obj.optString("error").ifBlank { "Gagal impor key." }, Toast.LENGTH_LONG).show()
                        }
                    }
                },
                onPickKeyFile = { keyFilePicker.launch(arrayOf("*/*")) },
                onDeleteKey = { key ->
                    scope.launch {
                        withContext(Dispatchers.IO) { TerAppNative.nativeDeleteSshKey(key.id) }
                        vault.deleteKeySecrets(key.id)
                        reloadLists()
                    }
                },
                onDeployKeyToHost = { key, host -> deployKeyToHost(key, host) },
                onDeleteKnownHost = { kh ->
                    scope.launch {
                        withContext(Dispatchers.IO) { TerAppNative.nativeDeleteKnownHost(kh.hostPort) }
                        reloadLists()
                    }
                },
                onSaveSnippet = { snip ->
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) {
                            TerAppNative.nativeSaveSnippet(TerAppNative.snippetToJson(snip))
                        }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            reloadLists()
                        } else {
                            Toast.makeText(context, obj.optString("error").ifBlank { "Gagal menyimpan snippet." }, Toast.LENGTH_LONG).show()
                        }
                    }
                },
                onDeleteSnippet = { snip ->
                    scope.launch {
                        withContext(Dispatchers.IO) { TerAppNative.nativeDeleteSnippet(snip.id) }
                        reloadLists()
                    }
                },
                onRunSnippet = { snip, resolved, targets -> runSnippetOnTabs(snip, resolved, targets) },
                onSftpConnectHost = { host -> connectSftpHost(host) },
                onSftpDisconnect = {
                    sftpSessionId?.let { sid ->
                        scope.launch {
                            withContext(Dispatchers.IO) { TerAppNative.nativeSftpDisconnect(sid) }
                        }
                    }
                    sftpSessionId = null
                    sftpConnectedHostId = null
                    sftpRemoteEntries = emptyList()
                    sftpStatusMessage = null
                },
                onSftpNavigateRemote = { path -> sftpSessionId?.let { refreshSftpDir(it, path) } },
                onSftpMkdir = { path ->
                    val sid = sftpSessionId ?: return@RemoteScreen
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) { TerAppNative.nativeSftpMkdir(sid, path) }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            refreshSftpDir(sid, sftpRemoteCwd)
                        } else {
                            sftpStatusMessage = obj.optString("error").ifBlank { "Gagal membuat folder." }
                        }
                    }
                },
                onSftpRename = { oldP, newP ->
                    val sid = sftpSessionId ?: return@RemoteScreen
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) { TerAppNative.nativeSftpRename(sid, oldP, newP) }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            refreshSftpDir(sid, sftpRemoteCwd)
                        } else {
                            sftpStatusMessage = obj.optString("error").ifBlank { "Gagal rename." }
                        }
                    }
                },
                onSftpDelete = { entry ->
                    val sid = sftpSessionId ?: return@RemoteScreen
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) { TerAppNative.nativeSftpDelete(sid, entry.path, entry.isDir) }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            refreshSftpDir(sid, sftpRemoteCwd)
                        } else {
                            sftpStatusMessage = obj.optString("error").ifBlank { "Gagal menghapus." }
                        }
                    }
                },
                onSftpChmod = { path, mode ->
                    val sid = sftpSessionId ?: return@RemoteScreen
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) { TerAppNative.nativeSftpChmod(sid, path, mode) }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            refreshSftpDir(sid, sftpRemoteCwd)
                        } else {
                            sftpStatusMessage = obj.optString("error").ifBlank { "Gagal chmod." }
                        }
                    }
                },
                onSftpOpenTextEditor = { entry, onLoaded ->
                    val sid = sftpSessionId ?: return@RemoteScreen
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) { TerAppNative.nativeSftpReadText(sid, entry.path, 512 * 1024) }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            onLoaded(obj.optString("content"))
                        } else {
                            sftpStatusMessage = obj.optString("error").ifBlank { "File tidak bisa dibuka di editor." }
                        }
                    }
                },
                onSftpSaveTextEditor = { path, content, onDone ->
                    val sid = sftpSessionId ?: return@RemoteScreen
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) { TerAppNative.nativeSftpWriteText(sid, path, content) }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            Toast.makeText(context, "File disimpan!", Toast.LENGTH_SHORT).show()
                            refreshSftpDir(sid, sftpRemoteCwd)
                        } else {
                            sftpStatusMessage = obj.optString("error").ifBlank { "Gagal menyimpan file." }
                        }
                        onDone()
                    }
                },
                onSftpUploadLocalFile = { lp, rp -> startSftpUpload(lp, rp) },
                onSftpDownloadRemoteFile = { entry, localDir ->
                    val sid = sftpSessionId ?: return@RemoteScreen
                    val dst = File(localDir, entry.name).absolutePath
                    scope.launch {
                        val raw = withContext(Dispatchers.IO) {
                            TerAppNative.nativeSftpStartDownload(sid, entry.path, dst)
                        }
                        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
                        if (obj.optBoolean("ok", false)) {
                            val tid = obj.optString("transfer_id")
                            sftpActiveTransfer = SftpTransferInfo(tid, "download", dst, entry.path, 0L, entry.size, "running")
                        } else {
                            sftpStatusMessage = obj.optString("error").ifBlank { "Gagal memulai download." }
                        }
                    }
                },
                onSftpPickUploadFile = { remoteDir ->
                    pendingSftpUploadDir = remoteDir
                    sftpUploadPicker.launch(arrayOf("*/*"))
                },
                onSftpCancelTransfer = { tid ->
                    scope.launch { withContext(Dispatchers.IO) { TerAppNative.nativeSftpCancelTransfer(tid) } }
                },
                onRequestStoragePermission = { requestStoragePermission() },
                modifier = Modifier.padding(padding)
            )
            2 -> Column(modifier = Modifier.padding(padding).fillMaxSize()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(TerAppColors.Surface)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    listOf("Mesin VM", "Base Image").forEachIndexed { idx, label ->
                        val selected = vmSubTab == idx
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (selected) TerAppColors.Cyan.copy(alpha = 0.16f) else TerAppColors.SurfaceElevated)
                                .border(1.dp, if (selected) TerAppColors.Cyan else TerAppColors.Border, RoundedCornerShape(8.dp))
                                .clickable {
                                    reloadLists()
                                    vmSubTab = idx
                                }
                                .padding(vertical = 8.dp),
                            contentAlignment = Alignment.Center
                        ) {
                            Text(
                                text = label,
                                color = if (selected) TerAppColors.Cyan else TerAppColors.TextMuted,
                                fontSize = 12.sp,
                                fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                                maxLines = 1,
                                softWrap = false
                            )
                        }
                    }
                }
                HorizontalDivider(color = TerAppColors.Border)
                if (vmSubTab == 0) {
                    VmManagerScreen(
                vms = vms,
                catalog = catalog,
                activeState = activeState,
                runningVmIds = terminalTabs.filter { it.kind == "vm" && it.running }.map { it.id }.toSet(),
                downloadState = downloadState,
                storageState = storageState,
                recommendedBackend = probe?.recommendedBackend ?: "uml_arm64",
                preselectedBaseId = preselectedBaseId,
                onClearPreselectedBase = { preselectedBaseId = null },
                onOpenBaseTab = {
                    reloadLists()
                    vmSubTab = 1
                },
                onRequestStoragePermission = { requestStoragePermission() },
                onCreateVm = { name, distroId, backend, vcpus, memMb, diskMb, cloneBaseImage, initMode ->
                    scope.launch {
                        downloadState = DownloadProgressState(
                            activeLabel = if (cloneBaseImage) {
                                "Menyalin image dasar untuk VM '$name'..."
                            } else {
                                "Menyiapkan VM '$name'..."
                            }
                        )
                        val raw = withContext(Dispatchers.IO) {
                            runCatching {
                                TerAppNative.nativeCreateVm(
                                    name,
                                    distroId,
                                    backend,
                                    vcpus,
                                    memMb,
                                    diskMb,
                                    cloneBaseImage
                                )
                            }.getOrElse { err ->
                                Log.e(TAG, "nativeCreateVm failed", err)
                                "{\"ok\":false,\"error\":\"${err.message ?: "unknown error"}\"}"
                            }
                        }
                        val createdObj = runCatching { JSONObject(raw) }.getOrNull()
                        val ok = createdObj?.optBoolean("ok", false) ?: false
                        if (ok) {
                            val createdVm = createdObj?.optJSONObject("vm")
                            val createdId = createdVm?.optString("id").orEmpty()
                            val createdInitMode = createdVm?.optString("init_mode").orEmpty()
                            if (createdId.isNotEmpty() && createdInitMode != initMode) {
                                withContext(Dispatchers.IO) {
                                    runCatching {
                                        TerAppNative.nativeUpdateVmSettings(
                                            createdId,
                                            JSONObject().put("init_mode", initMode).toString()
                                        )
                                    }
                                }
                            }
                        }
                        reloadLists()
                        if (ok) {
                            downloadState = DownloadProgressState(statusMessage = "VM '$name' dibuat")
                            Toast.makeText(context, "VM '$name' dibuat", Toast.LENGTH_SHORT).show()
                        } else {
                            val errMsg = runCatching { JSONObject(raw).optString("error") }
                                .getOrDefault("Gagal membuat VM")
                            downloadState = DownloadProgressState(statusMessage = "Gagal: $errMsg")
                            Toast.makeText(context, "Gagal membuat VM: $errMsg", Toast.LENGTH_LONG).show()
                        }
                    }
                },
                onStartVm = { vm -> startVmProfile(vm.id, vm.name) },
                onOpenVmTab = { vmId ->
                    runCatching { TerAppNative.nativeSelectTerminalTab("vm:$vmId") }
                    reloadLists()
                    tab = 0
                },
                onStopVm = { vmId ->
                    if (terminalTabs.any { it.kind == "vm" && it.id == vmId && it.backend == "avf" }) {
                        AvfBackendBridge.stop()
                    }
                    runCatching { TerAppNative.nativeStopVmById(vmId) }
                    reloadLists()
                    syncForegroundServiceForRunningVms(terminalTabs)
                },
                onDeleteVm = { vmId ->
                    if (terminalTabs.any { it.kind == "vm" && it.id == vmId && it.backend == "avf" }) {
                        AvfBackendBridge.stop()
                    }
                    TerAppNative.nativeDeleteVm(vmId)
                    reloadLists()
                    syncForegroundServiceForRunningVms(terminalTabs)
                },
                onToggleNet = { vmId, enabled ->
                    TerAppNative.nativeSetVmNetworking(vmId, enabled)
                    reloadLists()
                },
                onUpdateVmSettings = { vmId, settingsJson ->
                    val raw = runCatching {
                        TerAppNative.nativeUpdateVmSettings(vmId, settingsJson)
                    }.getOrElse { err ->
                        Log.e(TAG, "nativeUpdateVmSettings failed", err)
                        return@VmManagerScreen (err.message ?: "Gagal menyimpan pengaturan VM.")
                    }
                    val obj = runCatching { JSONObject(raw) }.getOrNull()
                    if (obj?.optBoolean("ok", false) == true) {
                        reloadLists()
                        val msg = if (activeState.vmId == vmId && activeState.status == "running") {
                            "Pengaturan tersimpan. Restart VM agar aktif."
                        } else {
                            "Pengaturan VM tersimpan"
                        }
                        Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()
                        null
                    } else {
                        obj?.optString("error")?.takeIf { it.isNotBlank() }
                            ?: "Pengaturan tidak valid."
                    }
                },
                onResizeVmDisk = { vmId, newSizeMb ->
                    val raw = runCatching {
                        TerAppNative.nativeResizeVmDisk(vmId, newSizeMb)
                    }.getOrElse { err ->
                        Log.e(TAG, "nativeResizeVmDisk failed", err)
                        return@VmManagerScreen (err.message ?: "Gagal memperbesar disk.")
                    }
                    val obj = runCatching { JSONObject(raw) }.getOrNull()
                    if (obj?.optBoolean("ok", false) == true) {
                        reloadLists()
                        Toast.makeText(context, "Disk diperbesar ke $newSizeMb MiB", Toast.LENGTH_SHORT).show()
                        null
                    } else {
                        obj?.optString("error")?.takeIf { it.isNotBlank() }
                            ?: "Gagal memperbesar disk."
                    }
                },
                onImportDisk = { vmId ->
                    pendingImportVmId = vmId
                    pendingImportKind = "disk"
                    documentPicker.launch(arrayOf("*/*"))
                },
                onImportKernel = { vmId ->
                    pendingImportVmId = vmId
                    pendingImportKind = "kernel"
                    documentPicker.launch(arrayOf("*/*"))
                },
                onOpenUrl = { url ->
                    runCatching {
                        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
                    }.onFailure {
                        Toast.makeText(context, "Tidak ada browser untuk membuka $url", Toast.LENGTH_LONG).show()
                    }
                },
                modifier = Modifier.fillMaxSize()
            )
                } else {
                    BaseImagesScreen(
                catalog = catalog,
                downloadState = downloadState,
                onCreateVmFromBase = { entry ->
                    preselectedBaseId = entry.id
                    vmSubTab = 0
                },
                onDownloadBase = { entry ->
                    val url = entry.downloadUrl ?: return@BaseImagesScreen
                    scope.launch {
                        val dlDir = File(context.filesDir, "cinux/downloads").apply { mkdirs() }
                        val dest = File(dlDir, entry.fileName)
                        val partFile = File(dlDir, "${entry.fileName}.part")
                        downloadState = DownloadProgressState(activeLabel = "Mengunduh ${entry.fileName}...")
                        val ok = withContext(Dispatchers.IO) {
                            val dlOk = downloadFile(url, partFile) { got, total ->
                                scope.launch(Dispatchers.Main) {
                                    downloadState = DownloadProgressState(
                                        activeLabel = "Mengunduh ${entry.fileName}",
                                        downloadedBytes = got,
                                        totalBytes = total
                                    )
                                }
                            }
                            if (dlOk) {
                                if (dest.exists()) dest.delete()
                                partFile.renameTo(dest)
                            } else {
                                partFile.delete()
                                false
                            }
                        }
                        if (!ok) {
                            downloadState = DownloadProgressState(statusMessage = "Unduhan gagal. Periksa koneksi internet.")
                            return@launch
                        }

                        if (entry.fileName.endsWith(".gz")) {
                            downloadState = DownloadProgressState(activeLabel = "Mengekstrak base ${entry.fileName} (Rust flate2)...")
                            val extractJson = withContext(Dispatchers.IO) {
                                TerAppNative.nativeExtractBaseGzip(entry.id, dest.absolutePath)
                            }
                            dest.delete()
                            val extractOk = runCatching { JSONObject(extractJson).optBoolean("ok", false) }.getOrDefault(false)
                            reloadLists()
                            if (extractOk) {
                                downloadState = DownloadProgressState(statusMessage = "Base siap: ${entry.name}")
                                Toast.makeText(
                                    context,
                                    "Base ${entry.name} siap! Buat VM lewat tab VM (+ Baru).",
                                    Toast.LENGTH_LONG
                                ).show()
                            } else {
                                val errMsg = runCatching { JSONObject(extractJson).optString("error") }.getOrDefault("unknown error")
                                downloadState = DownloadProgressState(statusMessage = "Gagal ekstrak: $errMsg")
                            }
                        } else {
                            downloadState = DownloadProgressState(activeLabel = "Menyimpan base ${entry.fileName}...")
                            val regJson = withContext(Dispatchers.IO) {
                                TerAppNative.nativeRegisterBaseImage(entry.id, dest.absolutePath)
                            }
                            val regOk = runCatching { JSONObject(regJson).optBoolean("ok", false) }.getOrDefault(false)
                            reloadLists()
                            if (regOk) {
                                downloadState = DownloadProgressState(statusMessage = "Base siap: ${entry.name}")
                                Toast.makeText(
                                    context,
                                    "Base ${entry.name} siap! Buat VM lewat tab VM (+ Baru).",
                                    Toast.LENGTH_LONG
                                ).show()
                            } else {
                                val errMsg = runCatching { JSONObject(regJson).optString("error") }.getOrDefault("unknown error")
                                downloadState = DownloadProgressState(statusMessage = "Gagal menyimpan base: $errMsg")
                            }
                        }
                    }
                },
                onImportBase = {
                    baseImportPicker.launch(arrayOf("*/*"))
                },
                onOpenExternalUrl = { url ->
                    runCatching {
                        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
                    }.onFailure {
                        Toast.makeText(context, "Tidak ada browser untuk membuka $url", Toast.LENGTH_LONG).show()
                    }
                },
                onDeleteBase = { entry ->
                    scope.launch {
                        val resJson = withContext(Dispatchers.IO) {
                            TerAppNative.nativeDeleteBaseImage(entry.id)
                        }
                        val ok = runCatching { JSONObject(resJson).optBoolean("ok", false) }.getOrDefault(false)
                        reloadLists()
                        if (ok) {
                            downloadState = DownloadProgressState(statusMessage = "Base '${entry.name}' dihapus.")
                            Toast.makeText(
                                context,
                                "Base dihapus (VM yang sudah ada tetap aman).",
                                Toast.LENGTH_LONG
                            ).show()
                        } else {
                            val errMsg = runCatching { JSONObject(resJson).optString("error") }.getOrDefault("Gagal menghapus base.")
                            Toast.makeText(context, errMsg, Toast.LENGTH_LONG).show()
                        }
                    }
                },
                modifier = Modifier.fillMaxSize()
            )
                }
            }
            3 -> ProbeScreen(
                probe = probe,
                modifier = Modifier.padding(padding)
            )
        }
    }

    hostKeyPrompt?.let { prompt ->
        AlertDialog(
            onDismissRequest = { hostKeyPrompt = null },
            containerColor = TerAppColors.Surface,
            title = {
                Text(
                    if (prompt.isMismatch) "PERINGATAN MITM: Host Key Berubah!" else "Verifikasi Host Key Baru",
                    color = if (prompt.isMismatch) TerAppColors.Error else TerAppColors.Amber,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Bold
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        if (prompt.isMismatch) {
                            "Fingerprint server ${prompt.hostPort} BERBEDA dari yang tersimpan. Ini bisa berarti server di-reinstall atau ada serangan MITM."
                        } else {
                            "Pertama kali terhubung ke ${prompt.hostPort}. Pastikan fingerprint berikut cocok dengan server Anda:"
                        },
                        color = TerAppColors.TextPrimary,
                        fontSize = 12.sp
                    )
                    Text(
                        "Algoritma: ${prompt.algorithm}\nDiterima:\n${prompt.fingerprint}",
                        color = TerAppColors.Cyan,
                        fontSize = 10.sp,
                        fontFamily = MonoFont
                    )
                    if (prompt.expectedFingerprint != null) {
                        Text(
                            "Tersimpan sebelumnya:\n${prompt.expectedFingerprint}",
                            color = TerAppColors.TextMuted,
                            fontSize = 10.sp,
                            fontFamily = MonoFont
                        )
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = { prompt.onConfirm(if (prompt.isMismatch) "replace" else "trust") },
                    colors = ButtonDefaults.buttonColors(
                        containerColor = if (prompt.isMismatch) TerAppColors.Error else TerAppColors.Emerald
                    )
                ) {
                    Text(
                        if (prompt.isMismatch) "Ganti & Lanjut" else "Percaya & Simpan",
                        color = TerAppColors.Background,
                        fontWeight = FontWeight.Bold
                    )
                }
            },
            dismissButton = {
                TextButton(onClick = { hostKeyPrompt = null }) {
                    Text("Batal", color = TerAppColors.TextMuted)
                }
            }
        )
    }

    credentialPrompt?.let { prompt ->
        var secret by remember(prompt) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { credentialPrompt = null },
            containerColor = TerAppColors.Surface,
            title = { Text(prompt.title, color = TerAppColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(prompt.subtitle, color = TerAppColors.TextMuted, fontSize = 11.sp, fontFamily = MonoFont)
                    OutlinedTextField(
                        value = secret,
                        onValueChange = { secret = it },
                        label = { Text("Password") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            },
            confirmButton = {
                Button(
                    enabled = secret.isNotEmpty(),
                    onClick = { prompt.onSubmit(secret) },
                    colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Emerald)
                ) {
                    Text("Lanjut", color = TerAppColors.Background, fontWeight = FontWeight.Bold)
                }
            },
            dismissButton = {
                TextButton(onClick = { credentialPrompt = null }) {
                    Text("Batal", color = TerAppColors.TextMuted)
                }
            }
        )
    }
}

private fun prepareBundledAlpineAsset(context: Context, dataDir: File): String {
    val imagesDir = File(dataDir, "images").apply { mkdirs() }
    val outDisk = File(imagesDir, BUNDLED_ALPINE_DISK_FILE)
    val verFile = File(imagesDir, ".alpine-openrc-arm64.ver")
    if (outDisk.exists() &&
        outDisk.length() >= 16L * 1024L * 1024L &&
        verFile.exists() &&
        runCatching { verFile.readText().trim() == BUNDLED_ALPINE_VERSION }.getOrDefault(false)
    ) {
        return outDisk.absolutePath
    }
    val stagedXz = File(File(dataDir, "cache").apply { mkdirs() }, BUNDLED_ALPINE_DISK_ASSET)
    return runCatching {
        context.assets.open(BUNDLED_ALPINE_DISK_ASSET).use { input ->
            FileOutputStream(stagedXz).use { output ->
                input.copyTo(output, bufferSize = 64 * 1024)
            }
        }
        Log.i(TAG, "Staged bundled Alpine disk archive -> ${stagedXz.absolutePath} (${stagedXz.length()} bytes)")
        stagedXz.absolutePath
    }.onFailure { err ->
        Log.e(TAG, "Failed staging bundled Alpine disk '$BUNDLED_ALPINE_DISK_ASSET'", err)
    }.getOrDefault("")
}

private fun cleanBaseDisplayName(rawName: String): String {
    var s = rawName.trim()
    val suffixes = listOf(
        ".img.xz", ".raw.xz", ".ext4.xz",
        ".img.gz", ".raw.gz", ".ext4.gz",
        ".xz", ".gz", ".img", ".raw", ".ext4"
    )
    for (suf in suffixes) {
        if (s.lowercase().endsWith(suf)) {
            s = s.dropLast(suf.length)
            break
        }
    }
    return s.trim().ifBlank { "Custom ARM64 Base" }
}

private fun resolveDisplayName(context: Context, uri: Uri): String = runCatching {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getString(0)?.takeIf { it.isNotBlank() } else null
    }
}.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/') ?: "custom-arm64.raw"

private fun copyUriToFile(context: Context, uri: Uri, dest: File): Boolean = runCatching {
    context.contentResolver.openInputStream(uri)?.use { input ->
        FileOutputStream(dest).use { output ->
            input.copyTo(output, bufferSize = 64 * 1024)
        }
    } ?: return false
    true
}.getOrDefault(false)

private fun downloadFile(
    urlStr: String,
    dest: File,
    onProgress: (Long, Long) -> Unit
): Boolean = runCatching {
    val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
        connectTimeout = 15_000
        readTimeout = 30_000
        instanceFollowRedirects = true
    }
    conn.connect()
    if (conn.responseCode !in 200..299) return false
    val total = conn.contentLengthLong.coerceAtLeast(0L)
    var copied = 0L
    var lastReport = 0L
    conn.inputStream.use { input ->
        FileOutputStream(dest).use { output ->
            val buf = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                output.write(buf, 0, n)
                copied += n
                val now = System.currentTimeMillis()
                if (now - lastReport > 250) {
                    lastReport = now
                    onProgress(copied, total)
                }
            }
        }
    }
    onProgress(copied, total)
    true
}.getOrDefault(false)

@Suppress("DEPRECATION")
private fun resolveExternalCinuxDir(): File = File(Environment.getExternalStorageDirectory(), "cinux")

private fun hasAllFilesAccess(context: Context): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        Environment.isExternalStorageManager()
    } else {
        ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.WRITE_EXTERNAL_STORAGE
        ) == PackageManager.PERMISSION_GRANTED
    }
