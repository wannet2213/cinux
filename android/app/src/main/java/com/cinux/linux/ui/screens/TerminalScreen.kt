package com.cinux.linux.ui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.cinux.linux.bridge.ActiveVmState
import com.cinux.linux.bridge.TerAppNative
import com.cinux.linux.bridge.TerminalSnapshot
import com.cinux.linux.ui.terminal.ExtraKeysBar
import com.cinux.linux.ui.terminal.TerminalCanvasView
import com.cinux.linux.ui.terminal.TerminalSelection
import com.cinux.linux.ui.theme.MonoFont
import com.cinux.linux.ui.theme.TerAppColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext

private fun readAndroidClipboard(context: Context): String = runCatching {
    val mgr = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    val clip: ClipData? = mgr.primaryClip
    clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString() ?: ""
}.getOrDefault("")

private fun writeAndroidClipboard(context: Context, text: String) {
    runCatching {
        val mgr = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        mgr.setPrimaryClip(ClipData.newPlainText("Cinux", text))
    }
}

private fun pasteTextToTerminal(text: String, bracketedPaste: Boolean) {
    if (text.isEmpty()) return
    val payload = if (bracketedPaste) {
        val safe = text.replace("\u001b[201~", "")
        "\u001b[200~$safe\u001b[201~"
    } else {
        text
    }
    TerAppNative.nativeWriteInput(payload.toByteArray(Charsets.UTF_8))
}

@Composable
fun TerminalScreen(
    activeState: ActiveVmState,
    onBootLinux: () -> Unit,
    onStopVm: () -> Unit,
    @Suppress("UNUSED_PARAMETER") onRefreshState: () -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var ctrlActive by remember { mutableStateOf(false) }
    var altActive by remember { mutableStateOf(false) }
    var appCursorKeys by remember { mutableStateOf(false) }
    var bracketedPaste by remember { mutableStateOf(false) }
    var canvasViewRef by remember { mutableStateOf<TerminalCanvasView?>(null) }
    var selection by remember { mutableStateOf<TerminalSelection?>(null) }
    var showClipboardDialog by remember { mutableStateOf(false) }
    var statusBanner by remember { mutableStateOf<String?>(null) }

    fun copyCurrentSelection(): Boolean {
        val sel = (canvasViewRef?.currentSelection() ?: selection)?.normalized() ?: return false
        val copied = TerAppNative.nativeExtractText(sel.startRow, sel.startCol, sel.endRow, sel.endCol)
        writeAndroidClipboard(context, copied)
        statusBanner = if (copied.isEmpty()) {
            "Tidak ada teks dipilih"
        } else {
            "Tersalin (${copied.length} kar)"
        }
        canvasViewRef?.clearSelection()
        return true
    }

    fun copySelectionOrVisible() {
        if (copyCurrentSelection()) return
        val visible = TerAppNative.nativeVisibleText().trimEnd()
        writeAndroidClipboard(context, visible)
        statusBanner = if (visible.isEmpty()) {
            "Layar kosong"
        } else {
            "Layar tersalin (${visible.length} kar)"
        }
    }

    fun pasteFromAndroidClipboard() {
        val pasted = readAndroidClipboard(context)
        if (pasted.isEmpty()) {
            statusBanner = "Clipboard kosong"
            return
        }
        canvasViewRef?.clearSelection()
        pasteTextToTerminal(pasted, bracketedPaste)
    }

    LaunchedEffect(statusBanner) {
        if (statusBanner != null) {
            delay(2200L)
            statusBanner = null
        }
    }

    LaunchedEffect(canvasViewRef, lifecycleOwner) {
        val view = canvasViewRef ?: return@LaunchedEffect
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            withContext(Dispatchers.IO) {
                val slots = arrayOfNulls<TerminalSnapshot>(2)
                var slotIdx = 0
                var lastRev = 0L
                var lastDrawNs = 0L
                while (isActive) {
                    if (lastDrawNs != 0L) {
                        val elapsedMs = (System.nanoTime() - lastDrawNs) / 1_000_000L
                        if (elapsedMs < 8L) {
                            delay(8L - elapsedMs)
                        }
                    }
                    val raw = TerAppNative.nativePollSnapshot(lastRev)
                    if (raw != null) {
                        val snap = TerminalSnapshot.decodeInto(raw, slots[slotIdx])
                        if (snap != null) {
                            slots[slotIdx] = snap
                            slotIdx = slotIdx xor 1
                            lastRev = snap.revision
                            lastDrawNs = System.nanoTime()
                            withContext(Dispatchers.Main.immediate) {
                                appCursorKeys = snap.appCursorKeys
                                bracketedPaste = snap.bracketedPaste
                                view.updateSnapshot(snap)
                            }
                        }
                    }

                    var drained = 0
                    while (drained < 8 && isActive) {
                        val evRaw = TerAppNative.nativePollClipboardEvent() ?: break
                        val ev = TerAppNative.parseClipboardEvent(evRaw)
                        if (ev != null) {
                            if (ev.op == "write") {
                                withContext(Dispatchers.Main.immediate) {
                                    writeAndroidClipboard(context, ev.text)
                                    statusBanner = if (ev.text.isEmpty()) {
                                        "Clipboard dibersihkan"
                                    } else {
                                        "Disalin dari Linux (${ev.text.length} kar)"
                                    }
                                }
                            } else if (ev.op == "read") {
                                val clip = withContext(Dispatchers.Main.immediate) {
                                    readAndroidClipboard(context)
                                }
                                TerAppNative.nativeRespondClipboardRead(ev.selection, clip)
                            }
                        }
                        drained++
                    }

                    TerAppNative.nativeWaitForUpdate(lastRev, 1000)
                }
            }
        }
    }

    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) {
                TerAppNative.nativeWakeWaiter()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            canvasViewRef = null
            TerAppNative.nativeWakeWaiter()
        }
    }

    Column(modifier = modifier.fillMaxSize().background(TerAppColors.Background)) {
        // Fixed-height top bar swaps in-place between VM Header and Selection Action Bar
        // so entering/exiting selection never resizes the terminal canvas.
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(46.dp)
                .background(if (selection != null) TerAppColors.SurfaceElevated else TerAppColors.Surface),
            contentAlignment = Alignment.Center
        ) {
            if (selection != null) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .fillMaxHeight()
                        .padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Row(
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(TerAppColors.Cyan)
                            .clickable { copyCurrentSelection() }
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        Icon(
                            Icons.Default.ContentCopy,
                            contentDescription = "Salin",
                            tint = TerAppColors.Background,
                            modifier = Modifier.size(13.dp)
                        )
                        Text(
                            "Salin",
                            color = TerAppColors.Background,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Bold,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                    SelectionChip("Baris") { canvasViewRef?.expandSelectionToFullLines() }
                    SelectionChip("Semua") { canvasViewRef?.selectAllVisible() }
                    Box(modifier = Modifier.weight(1f))
                    Text(
                        "Geser pin biru",
                        color = TerAppColors.TextMuted,
                        fontSize = 10.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    IconButton(
                        onClick = { canvasViewRef?.clearSelection() },
                        modifier = Modifier.size(30.dp)
                    ) {
                        Icon(
                            Icons.Default.Close,
                            contentDescription = "Batal pilih",
                            tint = TerAppColors.TextMuted,
                            modifier = Modifier.size(16.dp)
                        )
                    }
                }
            } else {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .fillMaxHeight()
                        .padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(7.dp),
                        modifier = Modifier.weight(1f).padding(end = 6.dp)
                    ) {
                        val dotColor = if (activeState.status == "running") TerAppColors.Emerald else TerAppColors.Amber
                        Box(
                            modifier = Modifier
                                .size(8.dp)
                                .clip(CircleShape)
                                .background(dotColor)
                        )
                        Text(
                            text = activeState.vmName ?: "cinux-sh",
                            color = TerAppColors.TextPrimary,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false)
                        )
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(4.dp))
                                .background(TerAppColors.SurfaceElevated)
                                .border(1.dp, TerAppColors.Border, RoundedCornerShape(4.dp))
                                .padding(horizontal = 5.dp, vertical = 2.dp)
                        ) {
                            Text(
                                text = backendShortLabel(activeState.backend),
                                color = TerAppColors.Cyan,
                                fontSize = 10.sp,
                                fontFamily = MonoFont,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                softWrap = false
                            )
                        }
                    }

                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        if (activeState.vmId == null || activeState.vmId == "diag") {
                            Row(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .background(TerAppColors.Emerald.copy(alpha = 0.16f))
                                    .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.5f), RoundedCornerShape(6.dp))
                                    .clickable(onClick = onBootLinux)
                                    .padding(horizontal = 7.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(2.dp)
                            ) {
                                Icon(
                                    Icons.Default.PlayArrow,
                                    contentDescription = "Boot",
                                    tint = TerAppColors.Emerald,
                                    modifier = Modifier.size(14.dp)
                                )
                                Text(
                                    "Boot",
                                    color = TerAppColors.Emerald,
                                    fontSize = 10.sp,
                                    fontFamily = MonoFont,
                                    fontWeight = FontWeight.Bold,
                                    maxLines = 1,
                                    softWrap = false
                                )
                            }
                        } else {
                            IconButton(
                                onClick = onStopVm,
                                modifier = Modifier.size(32.dp)
                            ) {
                                Icon(
                                    Icons.Default.Stop,
                                    contentDescription = "Stop VM",
                                    tint = TerAppColors.Error,
                                    modifier = Modifier.size(20.dp)
                                )
                            }
                        }
                        Box(
                            modifier = Modifier
                                .size(width = 30.dp, height = 32.dp)
                                .clip(RoundedCornerShape(6.dp))
                                .background(TerAppColors.SurfaceElevated)
                                .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
                                .clickable { canvasViewRef?.adjustFontSize(-1f) },
                            contentAlignment = Alignment.Center
                        ) {
                            Text("A-", color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
                        }
                        Box(
                            modifier = Modifier
                                .size(width = 30.dp, height = 32.dp)
                                .clip(RoundedCornerShape(6.dp))
                                .background(TerAppColors.SurfaceElevated)
                                .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
                                .clickable { canvasViewRef?.adjustFontSize(1f) },
                            contentAlignment = Alignment.Center
                        ) {
                            Text("A+", color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
                        }
                        Box(
                            modifier = Modifier
                                .size(32.dp)
                                .clip(RoundedCornerShape(6.dp))
                                .background(TerAppColors.SurfaceElevated)
                                .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
                                .clickable { showClipboardDialog = true },
                            contentAlignment = Alignment.Center
                        ) {
                            Icon(
                                Icons.Default.ContentPaste,
                                contentDescription = "Clipboard",
                                tint = TerAppColors.Cyan,
                                modifier = Modifier.size(16.dp)
                            )
                        }
                        IconButton(
                            onClick = { canvasViewRef?.showKeyboard() },
                            modifier = Modifier.size(32.dp)
                        ) {
                            Icon(
                                Icons.Default.Keyboard,
                                contentDescription = "Keyboard",
                                tint = TerAppColors.TextMuted,
                                modifier = Modifier.size(19.dp)
                            )
                        }
                    }
                }
            }
        }
        HorizontalDivider(color = TerAppColors.Border)

        // Hardware-accelerated Rust-backed terminal canvas with floating status pill overlay
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
        ) {
            AndroidView(
                modifier = Modifier
                    .fillMaxSize()
                    .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal))
                    .clipToBounds(),
                factory = { ctx ->
                    TerminalCanvasView(ctx).apply {
                        onSendBytes = { bytes ->
                            if (currentSelection() != null) clearSelection()
                            TerAppNative.nativeWriteInput(bytes)
                        }
                        onResizeGrid = { cols, rows -> TerAppNative.nativeResizeTerminal(cols, rows) }
                        onScrollLines = { delta -> TerAppNative.nativeScrollViewport(delta) }
                        onSelectionChanged = { sel -> selection = sel }
                        onRequestCopy = { copySelectionOrVisible() }
                        onRequestPaste = { pasteFromAndroidClipboard() }
                        onConsumeModifiers = {
                            val state = ctrlActive to altActive
                            ctrlActive = false
                            altActive = false
                            state
                        }
                        canvasViewRef = this
                    }
                },
                update = { view ->
                    view.onSelectionChanged = { sel -> selection = sel }
                    view.onRequestCopy = { copySelectionOrVisible() }
                    view.onRequestPaste = { pasteFromAndroidClipboard() }
                    view.onConsumeModifiers = {
                        val state = ctrlActive to altActive
                        ctrlActive = false
                        altActive = false
                        state
                    }
                    canvasViewRef = view
                }
            )

            if (statusBanner != null) {
                Box(
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(top = 8.dp, start = 16.dp, end = 16.dp)
                        .clip(RoundedCornerShape(20.dp))
                        .background(TerAppColors.SurfaceElevated.copy(alpha = 0.94f))
                        .border(1.dp, TerAppColors.Emerald.copy(alpha = 0.55f), RoundedCornerShape(20.dp))
                        .padding(horizontal = 12.dp, vertical = 5.dp)
                ) {
                    Text(
                        text = statusBanner ?: "",
                        color = TerAppColors.Emerald,
                        fontSize = 11.sp,
                        fontFamily = MonoFont,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }

        ExtraKeysBar(
            ctrlActive = ctrlActive,
            altActive = altActive,
            appCursorKeys = appCursorKeys,
            onToggleCtrl = {
                canvasViewRef?.resetImeComposing()
                ctrlActive = !ctrlActive
            },
            onToggleAlt = {
                canvasViewRef?.resetImeComposing()
                altActive = !altActive
            },
            onClearModifiers = {
                ctrlActive = false
                altActive = false
            },
            onPaste = {
                canvasViewRef?.resetImeComposing()
                pasteFromAndroidClipboard()
            },
            hasSelection = selection != null,
            onCopy = { copyCurrentSelection() },
            onSendBytes = { bytes ->
                canvasViewRef?.resetImeComposing()
                if (selection != null) canvasViewRef?.clearSelection()
                TerAppNative.nativeWriteInput(bytes)
            }
        )
    }

    if (showClipboardDialog) {
        ClipboardDialog(
            context = context,
            onDismiss = { showClipboardDialog = false },
            onPasteText = { text ->
                canvasViewRef?.clearSelection()
                pasteTextToTerminal(text, bracketedPaste)
                showClipboardDialog = false
            },
            onStartSelection = {
                showClipboardDialog = false
                canvasViewRef?.startDefaultSelection()
            },
            onStatus = { msg -> statusBanner = msg }
        )
    }
}

@Composable
private fun SelectionChip(label: String, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(TerAppColors.Surface)
            .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 9.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = TerAppColors.TextPrimary,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            softWrap = false
        )
    }
}

@Composable
private fun ClipboardDialog(
    context: Context,
    onDismiss: () -> Unit,
    onPasteText: (String) -> Unit,
    onStartSelection: () -> Unit,
    onStatus: (String) -> Unit
) {
    var draft by remember { mutableStateOf(readAndroidClipboard(context)) }
    var dialogNote by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = TerAppColors.Surface,
        titleContentColor = TerAppColors.TextPrimary,
        textContentColor = TerAppColors.TextPrimary,
        title = {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Text(
                    "Clipboard & Salin",
                    fontSize = 16.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                IconButton(
                    onClick = {
                        draft = readAndroidClipboard(context)
                        dialogNote = "Clipboard dimuat ulang"
                    },
                    modifier = Modifier.size(30.dp)
                ) {
                    Icon(
                        Icons.Default.Refresh,
                        contentDescription = "Muat ulang",
                        tint = TerAppColors.Cyan,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
        },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(
                    value = draft,
                    onValueChange = { draft = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Isi Clipboard Android", fontSize = 11.sp) },
                    placeholder = { Text("Clipboard kosong...", fontSize = 12.sp) },
                    textStyle = TextStyle(
                        fontFamily = MonoFont,
                        fontSize = 12.sp,
                        color = TerAppColors.TextPrimary
                    ),
                    maxLines = 6,
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = TerAppColors.Cyan,
                        unfocusedBorderColor = TerAppColors.Border,
                        focusedLabelColor = TerAppColors.Cyan,
                        unfocusedLabelColor = TerAppColors.TextMuted,
                        cursorColor = TerAppColors.Cyan
                    )
                )

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        "${draft.length} karakter",
                        color = TerAppColors.TextMuted,
                        fontSize = 11.sp,
                        fontFamily = MonoFont
                    )
                    if (dialogNote != null) {
                        Text(
                            dialogNote ?: "",
                            color = TerAppColors.Emerald,
                            fontSize = 11.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }

                // Row 1: Clipboard actions
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    DialogActionChip(
                        label = "Tempel",
                        primary = true,
                        modifier = Modifier.weight(1f)
                    ) {
                        if (draft.isEmpty()) {
                            dialogNote = "Tidak ada teks untuk ditempel"
                        } else {
                            onPasteText(draft)
                        }
                    }
                    DialogActionChip(
                        label = "Simpan",
                        modifier = Modifier.weight(1f)
                    ) {
                        writeAndroidClipboard(context, draft)
                        dialogNote = "Disimpan ke clipboard"
                        onStatus("Clipboard diperbarui (${draft.length} kar)")
                    }
                    DialogActionChip(
                        label = "Hapus",
                        danger = true,
                        modifier = Modifier.weight(1f)
                    ) {
                        draft = ""
                        writeAndroidClipboard(context, "")
                        dialogNote = "Clipboard dibersihkan"
                        onStatus("Clipboard dibersihkan")
                    }
                }

                // Row 2: Terminal copy actions
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    DialogActionChip(
                        label = "Pilih Teks",
                        modifier = Modifier.weight(1f),
                        onClick = onStartSelection
                    )
                    DialogActionChip(
                        label = "Salin Layar",
                        modifier = Modifier.weight(1f)
                    ) {
                        val visible = TerAppNative.nativeVisibleText().trimEnd()
                        writeAndroidClipboard(context, visible)
                        draft = visible
                        dialogNote = "Layar disalin (${visible.length} kar)"
                        onStatus("Layar tersalin (${visible.length} kar)")
                    }
                }

                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(TerAppColors.SurfaceElevated)
                        .border(1.dp, TerAppColors.Border, RoundedCornerShape(8.dp))
                        .padding(10.dp)
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            "Akses dari Linux VM (OSC 52):",
                            color = TerAppColors.Cyan,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Text(
                            "echo hai | pbcopy\npbpaste\ncinux-clip set|get\ntermux-clipboard-set|get",
                            color = TerAppColors.TextPrimary,
                            fontSize = 10.sp,
                            fontFamily = MonoFont,
                            lineHeight = 14.sp
                        )
                        Text(
                            "Otomatis sinkron OSC 52 (Vim/Neovim/tmux).\nTip: Tekan lama layar terminal untuk memilih teks.",
                            color = TerAppColors.TextMuted,
                            fontSize = 10.sp,
                            lineHeight = 13.sp
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("Tutup", color = TerAppColors.TextMuted)
            }
        }
    )
}

@Composable
private fun DialogActionChip(
    label: String,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    danger: Boolean = false,
    onClick: () -> Unit
) {
    val bg = when {
        primary -> TerAppColors.Cyan
        danger -> TerAppColors.Error.copy(alpha = 0.12f)
        else -> TerAppColors.SurfaceElevated
    }
    val borderColor = when {
        primary -> TerAppColors.Cyan
        danger -> TerAppColors.Error.copy(alpha = 0.45f)
        else -> TerAppColors.Border
    }
    val fg = when {
        primary -> TerAppColors.Background
        danger -> TerAppColors.Error
        else -> TerAppColors.TextPrimary
    }
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .background(bg)
            .border(1.dp, borderColor, RoundedCornerShape(6.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 8.dp, horizontal = 6.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = fg,
            fontSize = 11.sp,
            fontWeight = if (primary) FontWeight.Bold else FontWeight.Medium,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Ellipsis
        )
    }
}

private fun backendShortLabel(kind: String): String = when (kind) {
    "avf" -> "AVF"
    "kvm_rust_vmm" -> "KVM"
    "uml_arm64" -> "UML"
    "qemu_aarch64" -> "QEMU"
    else -> "SH"
}
