package com.cinux.linux.bridge

import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.nio.ByteBuffer
import java.nio.ByteOrder

data class BackendStatusInfo(
    val kind: String,
    val available: Boolean,
    val permissionGranted: Boolean,
    val reason: String,
    val hint: String
)

data class DeviceProbeInfo(
    val arch: String,
    val cpuCores: Int,
    val totalRamMb: Long,
    val hostKernel: String,
    val androidSdk: Int,
    val deviceModel: String,
    val kvmKernelConfig: String,
    val recommendedBackend: String,
    val adbGrantCmd: String,
    val avf: BackendStatusInfo,
    val kvm: BackendStatusInfo,
    val uml: BackendStatusInfo,
    val qemu: BackendStatusInfo
)

data class DistroEntry(
    val id: String,
    val name: String,
    val family: String,
    val arch: String,
    val version: String,
    val downloadUrl: String?,
    val fileName: String,
    val defaultCmdline: String,
    val defaultMemoryMb: Long,
    val defaultDiskMb: Long,
    val notes: String,
    val downloaded: Boolean = false,
    val localPath: String? = null,
    val sizeBytes: Long = 0L,
    val allocatedBytes: Long = 0L,
    val diskFormat: String = "",
    val builtin: Boolean = false,
    val custom: Boolean = false
)

data class VmProfileInfo(
    val id: String,
    val name: String,
    val distroId: String,
    val backend: String,
    val vcpus: Int,
    val memoryMb: Long,
    val diskSizeMb: Long,
    val diskPath: String,
    val kernelPath: String?,
    val initrdPath: String?,
    val cmdline: String,
    val netEnabled: Boolean,
    val portForwards: String = "3000,5173,8000,8080",
    val lanExpose: Boolean = false,
    val hostname: String = "cinux",
    val guestIp: String = "10.0.2.15",
    val gatewayIp: String = "10.0.2.2",
    val dnsServers: String = "1.1.1.1,8.8.8.8",
    val macAddress: String = "02:00:00:00:00:01",
    val isolateHostLoopback: Boolean = false,
    val diskReadonly: Boolean = false,
    val sharedFolderEnabled: Boolean = true,
    val autoBootstrap: Boolean = true,
    val initMode: String = "fast_shell",
    val extraEnv: String = "",
    val startupCmd: String = "",
    val status: String
)

data class StartVmResult(
    val ok: Boolean,
    val vmId: String,
    val activeBackend: String,
    val message: String,
    val avfLaunchSpec: String?
)

data class ActiveVmState(
    val vmId: String?,
    val vmName: String?,
    val backend: String,
    val status: String,
    val detail: String?,
    val cols: Int,
    val rows: Int
)

data class ClipboardEventInfo(
    val op: String,
    val selection: String,
    val text: String
)

data class LocalSessionInfo(
    val id: Int,
    val title: String,
    val running: Boolean,
    val active: Boolean
)

data class TerminalTabInfo(
    val key: String,
    val kind: String,
    val id: String,
    val title: String,
    val backend: String,
    val running: Boolean,
    val active: Boolean,
    val hostId: String? = null
)

data class RemoteHostInfo(
    val id: String,
    val name: String,
    val group: String = "",
    val protocol: String = "ssh",
    val host: String,
    val port: Int = 22,
    val username: String = "root",
    val authType: String = "password",
    val sshKeyId: String? = null,
    val startupSnippetId: String? = null,
    val keepaliveSecs: Int = 20,
    val moshServerPath: String = "",
    val moshUdpPort: String = "",
    val moshFallbackSsh: Boolean = true,
    val createdAtEpoch: Long = 0L
)

data class SshKeyMetaInfo(
    val id: String,
    val name: String,
    val algorithm: String,
    val publicKey: String,
    val fingerprint: String,
    val hasPassphrase: Boolean = false,
    val createdAtEpoch: Long = 0L
)

data class SnippetInfo(
    val id: String,
    val name: String,
    val category: String = "General",
    val command: String,
    val autoEnter: Boolean = true,
    val createdAtEpoch: Long = 0L
)

data class KnownHostInfo(
    val hostPort: String,
    val algorithm: String,
    val fingerprintSha256: String,
    val firstSeenEpoch: Long = 0L,
    val lastSeenEpoch: Long = 0L
)

data class SftpEntryInfo(
    val name: String,
    val path: String,
    val isDir: Boolean,
    val isSymlink: Boolean,
    val size: Long,
    val permissions: Int,
    val modifiedEpoch: Long
)

data class SftpTransferInfo(
    val id: String,
    val direction: String,
    val localPath: String,
    val remotePath: String,
    val bytesDone: Long,
    val totalBytes: Long,
    val status: String,
    val error: String? = null
)

class TerminalSnapshot(
    val cols: Int,
    val rows: Int,
    var cursorCol: Int,
    var cursorRow: Int,
    var cursorVisible: Boolean,
    var altScreen: Boolean,
    var appCursorKeys: Boolean = false,
    var bracketedPaste: Boolean = false,
    var revision: Long,
    val codepoints: IntArray,
    val fgColors: IntArray,
    val bgColors: IntArray,
    val flags: ByteArray
) {
    companion object {
        const val HEADER_SIZE = 24
        const val CELL_SIZE = 12
        const val FLAG_BOLD = 1
        const val FLAG_ITALIC = 2
        const val FLAG_UNDERLINE = 4
        const val MODE_ALT_SCREEN = 1
        const val MODE_APP_CURSOR = 2
        const val MODE_BRACKETED_PASTE = 4

        fun decode(bytes: ByteArray): TerminalSnapshot? = decodeInto(bytes, null)

        fun decodeInto(bytes: ByteArray, reuse: TerminalSnapshot?): TerminalSnapshot? {
            if (bytes.size < HEADER_SIZE) return null
            if (bytes[0] != 'T'.code.toByte() ||
                bytes[1] != 'E'.code.toByte() ||
                bytes[2] != 'R'.code.toByte() ||
                bytes[3] != 'M'.code.toByte()
            ) {
                return null
            }
            val buf = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
            buf.position(4)
            val version = buf.short.toInt() and 0xFFFF
            if (version != 1) return null
            val cols = buf.short.toInt() and 0xFFFF
            val rows = buf.short.toInt() and 0xFFFF
            val cursorCol = buf.short.toInt() and 0xFFFF
            val cursorRow = buf.short.toInt() and 0xFFFF
            val cursorVisible = buf.get().toInt() != 0
            val modeFlags = buf.get().toInt() and 0xFF
            val altScreen = (modeFlags and MODE_ALT_SCREEN) != 0
            val appCursorKeys = (modeFlags and MODE_APP_CURSOR) != 0
            val bracketedPaste = (modeFlags and MODE_BRACKETED_PASTE) != 0
            val revision = buf.long

            val count = cols * rows
            if (bytes.size != HEADER_SIZE + count * CELL_SIZE) return null

            val target = if (
                reuse != null &&
                reuse.cols == cols &&
                reuse.rows == rows &&
                reuse.codepoints.size == count
            ) {
                reuse.cursorCol = cursorCol
                reuse.cursorRow = cursorRow
                reuse.cursorVisible = cursorVisible
                reuse.altScreen = altScreen
                reuse.appCursorKeys = appCursorKeys
                reuse.bracketedPaste = bracketedPaste
                reuse.revision = revision
                reuse
            } else {
                TerminalSnapshot(
                    cols = cols,
                    rows = rows,
                    cursorCol = cursorCol,
                    cursorRow = cursorRow,
                    cursorVisible = cursorVisible,
                    altScreen = altScreen,
                    appCursorKeys = appCursorKeys,
                    bracketedPaste = bracketedPaste,
                    revision = revision,
                    codepoints = IntArray(count),
                    fgColors = IntArray(count),
                    bgColors = IntArray(count),
                    flags = ByteArray(count)
                )
            }

            val cps = target.codepoints
            val fgs = target.fgColors
            val bgs = target.bgColors
            val fls = target.flags

            var off = HEADER_SIZE
            for (i in 0 until count) {
                val cp =
                    (bytes[off].toInt() and 0xFF) or
                        ((bytes[off + 1].toInt() and 0xFF) shl 8) or
                        ((bytes[off + 2].toInt() and 0xFF) shl 16) or
                        ((bytes[off + 3].toInt() and 0xFF) shl 24)
                val fr = bytes[off + 4].toInt() and 0xFF
                val fg = bytes[off + 5].toInt() and 0xFF
                val fb = bytes[off + 6].toInt() and 0xFF
                val br = bytes[off + 7].toInt() and 0xFF
                val bg = bytes[off + 8].toInt() and 0xFF
                val bb = bytes[off + 9].toInt() and 0xFF
                cps[i] = cp
                fgs[i] = (0xFF shl 24) or (fr shl 16) or (fg shl 8) or fb
                bgs[i] = (0xFF shl 24) or (br shl 16) or (bg shl 8) or bb
                fls[i] = bytes[off + 10]
                off += CELL_SIZE
            }

            return target
        }
    }
}

object TerAppNative {
    private const val TAG = "TerApp"

    init {
        System.loadLibrary("terapp_core")
        Log.i(TAG, "libterapp_core.so loaded successfully")
    }

    external fun nativeInit(
        dataDir: String,
        nativeLibDir: String,
        sdkInt: Int,
        deviceModel: String,
        avfAvailable: Boolean,
        avfPermGranted: Boolean,
        avfReason: String,
        bundledInitrdPath: String
    ): String

    external fun nativeProbeJson(): String
    external fun nativeDistroCatalogJson(): String
    external fun nativeListVmsJson(): String

    external fun nativeCreateVm(
        name: String,
        distroId: String,
        backend: String,
        vcpus: Int,
        memoryMb: Int,
        diskMb: Int,
        cloneBaseImage: Boolean
    ): String

    external fun nativeDeleteVm(vmId: String): String
    external fun nativeAttachImage(vmId: String, diskPath: String, kernelPath: String): String
    external fun nativeRegisterBaseImage(distroId: String, filePath: String): String
    external fun nativeExtractBaseGzip(distroId: String, gzPath: String): String
    external fun nativeImportCustomBase(name: String, filePath: String): String
    external fun nativeDeleteBaseImage(baseId: String): String
    external fun nativeSetVmNetworking(vmId: String, enabled: Boolean): String
    external fun nativeSetVmPortForwards(vmId: String, portForwards: String, lanExpose: Boolean): String
    external fun nativeUpdateVmSettings(vmId: String, settingsJson: String): String
    external fun nativeResizeVmDisk(vmId: String, newSizeMb: Int): String
    external fun nativeVisibleText(): String
    external fun nativePollClipboardEvent(): String?
    external fun nativeRespondClipboardRead(selection: String, text: String)
    external fun nativeExtractText(startRow: Int, startCol: Int, endRow: Int, endCol: Int): String
    external fun nativeStartVm(vmId: String, backendOverride: String): String
    external fun nativeStopVm(): String
    external fun nativeActiveStateJson(): String
    external fun nativeWriteInput(bytes: ByteArray)
    external fun nativeResizeTerminal(cols: Int, rows: Int)
    external fun nativeScrollViewport(deltaLines: Int)
    external fun nativePollSnapshot(lastRevision: Long): ByteArray?
    external fun nativeWaitForUpdate(lastRevision: Long, timeoutMs: Int): Boolean
    external fun nativeWakeWaiter()
    external fun nativeSetSharedStorageDir(path: String)
    external fun nativeNotifyNetworkChanged()
    external fun nativeListLocalSessionsJson(): String
    external fun nativeNewLocalSession(): String
    external fun nativeSelectLocalSession(sessionId: Int): String
    external fun nativeCloseLocalSession(sessionId: Int): String
    external fun nativeListTerminalTabsJson(): String
    external fun nativeSelectTerminalTab(tabKey: String): String
    external fun nativeStopVmById(vmId: String): String
    external fun nativeStopAllVms(): String
    external fun nativeSendBytesToTab(tabKey: String, bytes: ByteArray): String
    external fun nativeListRemoteHostsJson(): String
    external fun nativeSaveRemoteHost(hostJson: String): String
    external fun nativeDeleteRemoteHost(hostId: String): String
    external fun nativeListSshKeysJson(): String
    external fun nativeGenerateSshKey(name: String, algorithm: String, passphrase: String): String
    external fun nativeImportSshKey(name: String, privateKeyPem: String, passphrase: String): String
    external fun nativeDeleteSshKey(keyId: String): String
    external fun nativeDeploySshPublicKey(
        hostId: String,
        password: String,
        privateKeyPem: String,
        passphrase: String,
        hostKeyPolicy: String,
        publicKeyLine: String
    ): String
    external fun nativeListKnownHostsJson(): String
    external fun nativeTrustKnownHost(hostPort: String, algorithm: String, fingerprint: String): String
    external fun nativeDeleteKnownHost(hostPort: String): String
    external fun nativeListSnippetsJson(): String
    external fun nativeSaveSnippet(snippetJson: String): String
    external fun nativeDeleteSnippet(snippetId: String): String
    external fun nativeConnectRemoteHost(
        hostId: String,
        password: String,
        privateKeyPem: String,
        passphrase: String,
        hostKeyPolicy: String
    ): String
    external fun nativeDisconnectRemoteSession(sessionId: String): String
    external fun nativeDisconnectAllRemoteSessions(): String
    external fun nativeSftpConnect(
        hostId: String,
        password: String,
        privateKeyPem: String,
        passphrase: String,
        hostKeyPolicy: String
    ): String
    external fun nativeSftpDisconnect(sessionId: String): String
    external fun nativeSftpListDir(sessionId: String, path: String): String
    external fun nativeSftpMkdir(sessionId: String, path: String): String
    external fun nativeSftpRename(sessionId: String, oldPath: String, newPath: String): String
    external fun nativeSftpDelete(sessionId: String, path: String, isDir: Boolean): String
    external fun nativeSftpChmod(sessionId: String, path: String, mode: Int): String
    external fun nativeSftpReadText(sessionId: String, path: String, maxBytes: Int): String
    external fun nativeSftpWriteText(sessionId: String, path: String, content: String): String
    external fun nativeSftpStartUpload(sessionId: String, localPath: String, remotePath: String): String
    external fun nativeSftpStartDownload(sessionId: String, remotePath: String, localPath: String): String
    external fun nativeSftpTransferStatus(transferId: String): String
    external fun nativeSftpCancelTransfer(transferId: String): String
    external fun nativeAvfPushOutput(bytes: ByteArray)
    external fun nativeAvfPollInput(): ByteArray?

    private fun parseBackendStatus(obj: JSONObject): BackendStatusInfo = BackendStatusInfo(
        kind = obj.optString("kind"),
        available = obj.optBoolean("available"),
        permissionGranted = obj.optBoolean("permission_granted"),
        reason = obj.optString("reason"),
        hint = obj.optString("hint")
    )

    fun parseProbe(json: String): DeviceProbeInfo {
        val o = JSONObject(json)
        return DeviceProbeInfo(
            arch = o.optString("arch", "unknown"),
            cpuCores = o.optInt("cpu_cores", 1),
            totalRamMb = o.optLong("total_ram_mb", 0),
            hostKernel = o.optString("host_kernel", "unknown"),
            androidSdk = o.optInt("android_sdk", 0),
            deviceModel = o.optString("device_model", "unknown"),
            kvmKernelConfig = o.optString("kvm_kernel_config", "unknown"),
            recommendedBackend = o.optString("recommended_backend", "diagnostic_shell"),
            adbGrantCmd = o.optString("adb_grant_cmd"),
            avf = parseBackendStatus(o.getJSONObject("avf")),
            kvm = parseBackendStatus(o.getJSONObject("kvm")),
            uml = parseBackendStatus(o.getJSONObject("uml")),
            qemu = parseBackendStatus(o.getJSONObject("qemu"))
        )
    }

    fun parseCatalog(json: String): List<DistroEntry> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    DistroEntry(
                        id = o.optString("id"),
                        name = o.optString("name"),
                        family = o.optString("family"),
                        arch = o.optString("arch"),
                        version = o.optString("version"),
                        downloadUrl = if (o.isNull("download_url")) null else o.optString("download_url"),
                        fileName = o.optString("file_name"),
                        defaultCmdline = o.optString("default_cmdline"),
                        defaultMemoryMb = o.optLong("default_memory_mb", 1024),
                        defaultDiskMb = o.optLong("default_disk_mb", 4096),
                        notes = o.optString("notes"),
                        downloaded = o.optBoolean("downloaded", false),
                        localPath = if (o.isNull("local_path")) null else o.optString("local_path"),
                        sizeBytes = o.optLong("size_bytes", 0L),
                        allocatedBytes = o.optLong("allocated_bytes", 0L),
                        diskFormat = o.optString("disk_format", ""),
                        builtin = o.optBoolean("builtin", false),
                        custom = o.optBoolean("custom", false)
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun parseVms(json: String): List<VmProfileInfo> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    VmProfileInfo(
                        id = o.optString("id"),
                        name = o.optString("name"),
                        distroId = o.optString("distro_id"),
                        backend = o.optString("backend"),
                        vcpus = o.optInt("vcpus", 2),
                        memoryMb = o.optLong("memory_mb", 1024),
                        diskSizeMb = o.optLong("disk_size_mb", 64),
                        diskPath = o.optString("disk_path"),
                        kernelPath = if (o.isNull("kernel_path")) null else o.optString("kernel_path"),
                        initrdPath = if (o.isNull("initrd_path")) null else o.optString("initrd_path"),
                        cmdline = o.optString("cmdline"),
                        netEnabled = o.optBoolean("net_enabled", true),
                        portForwards = o.optString("port_forwards", "3000,5173,8000,8080"),
                        lanExpose = o.optBoolean("lan_expose", false),
                        hostname = o.optString("hostname", "cinux"),
                        guestIp = o.optString("guest_ip", "10.0.2.15"),
                        gatewayIp = o.optString("gateway_ip", "10.0.2.2"),
                        dnsServers = o.optString("dns_servers", "1.1.1.1,8.8.8.8"),
                        macAddress = o.optString("mac_address", "02:00:00:00:00:01"),
                        isolateHostLoopback = o.optBoolean("isolate_host_loopback", false),
                        diskReadonly = o.optBoolean("disk_readonly", false),
                        sharedFolderEnabled = o.optBoolean("shared_folder_enabled", true),
                        autoBootstrap = o.optBoolean("auto_bootstrap", true),
                        initMode = o.optString("init_mode", "fast_shell"),
                        extraEnv = o.optString("extra_env", ""),
                        startupCmd = o.optString("startup_cmd", ""),
                        status = o.optString("status", "stopped")
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun parseStartResult(json: String): StartVmResult = runCatching {
        val o = JSONObject(json)
        StartVmResult(
            ok = o.optBoolean("ok"),
            vmId = o.optString("vm_id"),
            activeBackend = o.optString("active_backend", "diagnostic_shell"),
            message = o.optString("message", o.optString("error")),
            avfLaunchSpec = if (o.isNull("avf_launch_spec")) null else o.optString("avf_launch_spec")
        )
    }.getOrElse {
        StartVmResult(false, "", "diagnostic_shell", it.message ?: "invalid start response", null)
    }

    fun parseActiveState(json: String): ActiveVmState = runCatching {
        val o = JSONObject(json)
        val st = o.optJSONObject("state")
        ActiveVmState(
            vmId = if (o.isNull("vm_id")) null else o.optString("vm_id"),
            vmName = if (o.isNull("vm_name")) null else o.optString("vm_name"),
            backend = o.optString("backend", "diagnostic_shell"),
            status = st?.optString("status") ?: "stopped",
            detail = st?.let { if (it.isNull("detail")) null else it.optString("detail") },
            cols = o.optInt("terminal_cols", 60),
            rows = o.optInt("terminal_rows", 24)
        )
    }.getOrElse {
        ActiveVmState("local:1", "Android Terminal", "diagnostic_shell", "stopped", it.message, 60, 24)
    }

    fun parseLocalSessions(json: String): List<LocalSessionInfo> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    LocalSessionInfo(
                        id = o.optInt("id", i + 1),
                        title = o.optString("title", "#${i + 1} sh"),
                        running = o.optBoolean("running", false),
                        active = o.optBoolean("active", false)
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun parseTerminalTabs(json: String): List<TerminalTabInfo> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    TerminalTabInfo(
                        key = o.optString("key"),
                        kind = o.optString("kind", "local"),
                        id = o.optString("id"),
                        title = o.optString("title"),
                        backend = o.optString("backend", "diagnostic_shell"),
                        running = o.optBoolean("running", false),
                        active = o.optBoolean("active", false),
                        hostId = if (o.isNull("host_id")) null else o.optString("host_id").takeIf { it.isNotBlank() }
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun parseRemoteHosts(json: String): List<RemoteHostInfo> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    RemoteHostInfo(
                        id = o.optString("id"),
                        name = o.optString("name"),
                        group = o.optString("group", ""),
                        protocol = o.optString("protocol", "ssh"),
                        host = o.optString("host"),
                        port = o.optInt("port", 22),
                        username = o.optString("username", "root"),
                        authType = o.optString("auth_type", "password"),
                        sshKeyId = if (o.isNull("ssh_key_id")) null else o.optString("ssh_key_id").takeIf { it.isNotBlank() },
                        startupSnippetId = if (o.isNull("startup_snippet_id")) null else o.optString("startup_snippet_id").takeIf { it.isNotBlank() },
                        keepaliveSecs = o.optInt("keepalive_secs", 20),
                        moshServerPath = o.optString("mosh_server_path", ""),
                        moshUdpPort = o.optString("mosh_udp_port", ""),
                        moshFallbackSsh = o.optBoolean("mosh_fallback_ssh", true),
                        createdAtEpoch = o.optLong("created_at_epoch", 0L)
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun remoteHostToJson(h: RemoteHostInfo): String = JSONObject()
        .put("id", h.id)
        .put("name", h.name)
        .put("group", h.group)
        .put("protocol", h.protocol)
        .put("host", h.host)
        .put("port", h.port)
        .put("username", h.username)
        .put("auth_type", h.authType)
        .put("ssh_key_id", h.sshKeyId ?: JSONObject.NULL)
        .put("startup_snippet_id", h.startupSnippetId ?: JSONObject.NULL)
        .put("keepalive_secs", h.keepaliveSecs)
        .put("mosh_server_path", h.moshServerPath)
        .put("mosh_udp_port", h.moshUdpPort)
        .put("mosh_fallback_ssh", h.moshFallbackSsh)
        .put("created_at_epoch", h.createdAtEpoch)
        .toString()

    fun parseSshKeys(json: String): List<SshKeyMetaInfo> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    SshKeyMetaInfo(
                        id = o.optString("id"),
                        name = o.optString("name"),
                        algorithm = o.optString("algorithm"),
                        publicKey = o.optString("public_key"),
                        fingerprint = o.optString("fingerprint"),
                        hasPassphrase = o.optBoolean("has_passphrase", false),
                        createdAtEpoch = o.optLong("created_at_epoch", 0L)
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun parseSnippets(json: String): List<SnippetInfo> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    SnippetInfo(
                        id = o.optString("id"),
                        name = o.optString("name"),
                        category = o.optString("category", "General"),
                        command = o.optString("command"),
                        autoEnter = o.optBoolean("auto_enter", true),
                        createdAtEpoch = o.optLong("created_at_epoch", 0L)
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun snippetToJson(s: SnippetInfo): String = JSONObject()
        .put("id", s.id)
        .put("name", s.name)
        .put("category", s.category)
        .put("command", s.command)
        .put("auto_enter", s.autoEnter)
        .put("created_at_epoch", s.createdAtEpoch)
        .toString()

    fun parseKnownHosts(json: String): List<KnownHostInfo> = runCatching {
        val arr = JSONArray(json)
        buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                add(
                    KnownHostInfo(
                        hostPort = o.optString("host_port"),
                        algorithm = o.optString("algorithm"),
                        fingerprintSha256 = o.optString("fingerprint_sha256"),
                        firstSeenEpoch = o.optLong("first_seen_epoch", 0L),
                        lastSeenEpoch = o.optLong("last_seen_epoch", 0L)
                    )
                )
            }
        }
    }.getOrDefault(emptyList())

    fun parseSftpEntries(arr: JSONArray): List<SftpEntryInfo> = buildList(arr.length()) {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                SftpEntryInfo(
                    name = o.optString("name"),
                    path = o.optString("path"),
                    isDir = o.optBoolean("is_dir", false),
                    isSymlink = o.optBoolean("is_symlink", false),
                    size = o.optLong("size", 0L),
                    permissions = o.optInt("permissions", 0),
                    modifiedEpoch = o.optLong("modified_epoch", 0L)
                )
            )
        }
    }

    fun parseSftpTransfer(o: JSONObject): SftpTransferInfo = SftpTransferInfo(
        id = o.optString("id"),
        direction = o.optString("direction"),
        localPath = o.optString("local_path"),
        remotePath = o.optString("remote_path"),
        bytesDone = o.optLong("bytes_done", 0L),
        totalBytes = o.optLong("total_bytes", 0L),
        status = o.optString("status"),
        error = if (o.isNull("error")) null else o.optString("error").takeIf { it.isNotBlank() }
    )

    fun parseClipboardEvent(json: String): ClipboardEventInfo? = runCatching {
        val o = JSONObject(json)
        val op = o.optString("op")
        if (op != "write" && op != "read") return@runCatching null
        ClipboardEventInfo(
            op = op,
            selection = o.optString("selection", "c"),
            text = o.optString("text", "")
        )
    }.getOrNull()
}
