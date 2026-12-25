package com.terapp.linux.ui.screens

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
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.terapp.linux.bridge.ActiveVmState
import com.terapp.linux.bridge.TerAppNative
import com.terapp.linux.bridge.TerminalSnapshot
import com.terapp.linux.ui.terminal.ExtraKeysBar
import com.terapp.linux.ui.terminal.TerminalCanvasView
import com.terapp.linux.ui.theme.MonoFont
import com.terapp.linux.ui.theme.TerAppColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext

@Composable
fun TerminalScreen(
    activeState: ActiveVmState,
    onBootLinux: () -> Unit,
    onStopVm: () -> Unit,
    @Suppress("UNUSED_PARAMETER") onRefreshState: () -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    var ctrlActive by remember { mutableStateOf(false) }
    var altActive by remember { mutableStateOf(false) }
    var appCursorKeys by remember { mutableStateOf(false) }
    var bracketedPaste by remember { mutableStateOf(false) }
    var canvasViewRef by remember { mutableStateOf<TerminalCanvasView?>(null) }

    LaunchedEffect(canvasViewRef) {
        val view = canvasViewRef ?: return@LaunchedEffect
        var lastRev = 0L
        while (isActive) {
            val raw = withContext(Dispatchers.Default) {
                TerAppNative.nativePollSnapshot(lastRev)
            }
            if (raw != null) {
                val snap = TerminalSnapshot.decode(raw)
                if (snap != null) {
                    lastRev = snap.revision
                    appCursorKeys = snap.appCursorKeys
                    bracketedPaste = snap.bracketedPaste
                    view.updateSnapshot(snap)
                }
            }
            delay(16L)
        }
    }

    DisposableEffect(Unit) {
        onDispose { canvasViewRef = null }
    }

    Column(modifier = modifier.fillMaxSize().background(TerAppColors.Background)) {
        // Header status bar
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(TerAppColors.Surface)
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.weight(1f).padding(end = 8.dp)
            ) {
                val dotColor = if (activeState.status == "running") TerAppColors.Emerald else TerAppColors.Amber
                Box(
                    modifier = Modifier
                        .size(8.dp)
                        .clip(CircleShape)
                        .background(dotColor)
                )
                Text(
                    text = activeState.vmName ?: "terapp-sh",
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
                        .padding(horizontal = 6.dp, vertical = 2.dp)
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
                            .padding(horizontal = 8.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp)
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
                            fontSize = 11.sp,
                            fontFamily = MonoFont,
                            fontWeight = FontWeight.Bold,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                } else {
                    IconButton(
                        onClick = onStopVm,
                        modifier = Modifier.size(36.dp)
                    ) {
                        Icon(Icons.Default.Stop, contentDescription = "Stop VM", tint = TerAppColors.Error)
                    }
                }
                Box(
                    modifier = Modifier
                        .size(width = 34.dp, height = 32.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(TerAppColors.SurfaceElevated)
                        .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
                        .clickable { canvasViewRef?.adjustFontSize(-1f) },
                    contentAlignment = Alignment.Center
                ) {
                    Text("A-", color = TerAppColors.TextMuted, fontSize = 11.sp, fontFamily = MonoFont, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
                }
                Box(
                    modifier = Modifier
                        .size(width = 34.dp, height = 32.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(TerAppColors.SurfaceElevated)
                        .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
                        .clickable { canvasViewRef?.adjustFontSize(1f) },
                    contentAlignment = Alignment.Center
                ) {
                    Text("A+", color = TerAppColors.TextMuted, fontSize = 11.sp, fontFamily = MonoFont, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
                }
                IconButton(
                    onClick = { canvasViewRef?.showKeyboard() },
                    modifier = Modifier.size(36.dp)
                ) {
                    Icon(Icons.Default.Keyboard, contentDescription = "Keyboard", tint = TerAppColors.TextMuted)
                }
            }
        }
        HorizontalDivider(color = TerAppColors.Border)

        // Hardware-accelerated Rust-backed terminal canvas
        AndroidView(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal))
                .clipToBounds(),
            factory = { ctx ->
                TerminalCanvasView(ctx).apply {
                    onSendBytes = { bytes -> TerAppNative.nativeWriteInput(bytes) }
                    onResizeGrid = { cols, rows -> TerAppNative.nativeResizeTerminal(cols, rows) }
                    onScrollLines = { delta -> TerAppNative.nativeScrollViewport(delta) }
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
                view.onConsumeModifiers = {
                    val state = ctrlActive to altActive
                    ctrlActive = false
                    altActive = false
                    state
                }
                canvasViewRef = view
            }
        )

        ExtraKeysBar(
            ctrlActive = ctrlActive,
            altActive = altActive,
            appCursorKeys = appCursorKeys,
            onToggleCtrl = { ctrlActive = !ctrlActive },
            onToggleAlt = { altActive = !altActive },
            onClearModifiers = {
                ctrlActive = false
                altActive = false
            },
            onPaste = {
                val mgr = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                val clip: ClipData? = mgr.primaryClip
                val pasted = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()
                if (!pasted.isNullOrEmpty()) {
                    val payload = if (bracketedPaste) {
                        val safe = pasted.replace("\u001b[201~", "")
                        "\u001b[200~$safe\u001b[201~"
                    } else {
                        pasted
                    }
                    TerAppNative.nativeWriteInput(payload.toByteArray(Charsets.UTF_8))
                }
            },
            onSendBytes = { bytes -> TerAppNative.nativeWriteInput(bytes) }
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
