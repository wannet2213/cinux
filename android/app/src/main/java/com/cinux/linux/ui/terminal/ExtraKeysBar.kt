package com.cinux.linux.ui.terminal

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
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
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
import com.cinux.linux.ui.theme.MonoFont
import com.cinux.linux.ui.theme.TerAppColors

private data class ExtraKey(
    val label: String,
    val bytes: ByteArray? = null,
    val action: String? = null,
    val isAccentDanger: Boolean = false
)

private val MAIN_KEY_ROWS: List<List<ExtraKey>> = listOf(
    listOf(
        ExtraKey("ESC", byteArrayOf(0x1B)),
        ExtraKey("/", "/".toByteArray()),
        ExtraKey("-", "-".toByteArray()),
        ExtraKey("~", "~".toByteArray()),
        ExtraKey("HOME", "\u001b[H".toByteArray()),
        ExtraKey("↑", "\u001b[A".toByteArray()),
        ExtraKey("END", "\u001b[F".toByteArray()),
        ExtraKey("PASTE", action = "paste")
    ),
    listOf(
        ExtraKey("TAB", byteArrayOf(0x09)),
        ExtraKey("CTRL", action = "ctrl"),
        ExtraKey("^C", byteArrayOf(0x03), isAccentDanger = true),
        ExtraKey("ALT", action = "alt"),
        ExtraKey("←", "\u001b[D".toByteArray()),
        ExtraKey("↓", "\u001b[B".toByteArray()),
        ExtraKey("→", "\u001b[C".toByteArray()),
        ExtraKey("FN", action = "fn")
    )
)

private val FN_KEY_ROWS: List<List<ExtraKey>> = listOf(
    listOf(
        ExtraKey("|", "|".toByteArray()),
        ExtraKey("\\", "\\".toByteArray()),
        ExtraKey("PGUP", "\u001b[5~".toByteArray()),
        ExtraKey("PGDN", "\u001b[6~".toByteArray()),
        ExtraKey("DEL", "\u001b[3~".toByteArray()),
        ExtraKey("INS", "\u001b[2~".toByteArray()),
        ExtraKey("^Z", byteArrayOf(0x1A)),
        ExtraKey("^D", byteArrayOf(0x04))
    ),
    listOf(
        ExtraKey("^L", byteArrayOf(0x0C)),
        ExtraKey("F1", "\u001bOP".toByteArray()),
        ExtraKey("F2", "\u001bOQ".toByteArray()),
        ExtraKey("F3", "\u001bOR".toByteArray()),
        ExtraKey("F4", "\u001bOS".toByteArray()),
        ExtraKey("F10", "\u001b[21~".toByteArray()),
        ExtraKey("F12", "\u001b[24~".toByteArray()),
        ExtraKey("FN", action = "fn")
    )
)

private fun applyModifiersToExtraKey(
    raw: ByteArray,
    ctrlActive: Boolean,
    altActive: Boolean,
    appCursorKeys: Boolean
): ByteArray {
    // Unmodified arrow / home / end respect DECCKM (?1h)
    if (!ctrlActive && !altActive) {
        if (appCursorKeys && raw.size == 3 && raw[0] == 0x1B.toByte() && raw[1] == '['.code.toByte()) {
            val finalChar = raw[2].toInt().toChar()
            if (finalChar in "ABCDHF") {
                return "\u001bO$finalChar".toByteArray(Charsets.UTF_8)
            }
        }
        return raw
    }

    // Control characters (^C, ^Z, ^D, ^L, ESC) pass through directly
    if (raw.size == 1 && (raw[0].toInt() and 0xFF) < 0x20 && raw[0] != 0x09.toByte()) {
        return raw
    }

    val mod = 1 + (if (altActive) 2 else 0) + (if (ctrlActive) 4 else 0)

    // Arrow / Home / End CSI sequences -> ESC [ 1 ; <mod> <final>
    if (raw.size == 3 && raw[0] == 0x1B.toByte() && raw[1] == '['.code.toByte()) {
        val finalChar = raw[2].toInt().toChar()
        if (finalChar in "ABCDHF") {
            return "\u001b[1;${mod}$finalChar".toByteArray(Charsets.UTF_8)
        }
    }

    // Tilde CSI sequences (PGUP/PGDN/DEL/INS/F10/F12) -> ESC [ <num> ; <mod> ~
    if (raw.size >= 4 && raw[0] == 0x1B.toByte() && raw[1] == '['.code.toByte() && raw.last() == '~'.code.toByte()) {
        val num = String(raw, 2, raw.size - 3, Charsets.UTF_8)
        if (num.all { it.isDigit() }) {
            return "\u001b[$num;${mod}~".toByteArray(Charsets.UTF_8)
        }
    }

    // Single-byte keys
    if (raw.size == 1) {
        val out = mutableListOf<Byte>()
        if (altActive) out.add(0x1B)
        when {
            ctrlActive && raw[0] == '/'.code.toByte() -> out.add(0x1F)
            ctrlActive && raw[0] == '\\'.code.toByte() -> out.add(0x1C)
            else -> out.add(raw[0])
        }
        return out.toByteArray()
    }
    return raw
}

@Composable
fun ExtraKeysBar(
    ctrlActive: Boolean,
    altActive: Boolean,
    appCursorKeys: Boolean,
    onToggleCtrl: () -> Unit,
    onToggleAlt: () -> Unit,
    onClearModifiers: () -> Unit,
    onPaste: () -> Unit,
    onSendBytes: (ByteArray) -> Unit,
    modifier: Modifier = Modifier,
    hasSelection: Boolean = false,
    onCopy: () -> Unit = {}
) {
    var fnPage by remember { mutableStateOf(false) }
    val rows = if (fnPage) FN_KEY_ROWS else MAIN_KEY_ROWS

    Column(modifier = modifier.fillMaxWidth().background(TerAppColors.Surface)) {
        HorizontalDivider(color = TerAppColors.Border)
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal))
                .padding(horizontal = 5.dp, vertical = 5.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            rows.forEach { rowKeys ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    rowKeys.forEach { key ->
                        val isCopySlot = key.action == "paste" && hasSelection
                        val displayLabel = if (isCopySlot) "COPY" else key.label
                        val active = (key.action == "ctrl" && ctrlActive) ||
                            (key.action == "alt" && altActive) ||
                            (key.action == "fn" && fnPage)
                        val bg = when {
                            active -> TerAppColors.Cyan
                            isCopySlot -> TerAppColors.Emerald.copy(alpha = 0.16f)
                            key.isAccentDanger -> TerAppColors.Error.copy(alpha = 0.12f)
                            else -> TerAppColors.SurfaceElevated
                        }
                        val borderColor = when {
                            active -> TerAppColors.Cyan
                            isCopySlot -> TerAppColors.Emerald.copy(alpha = 0.55f)
                            key.isAccentDanger -> TerAppColors.Error.copy(alpha = 0.45f)
                            else -> TerAppColors.Border
                        }
                        val fg = when {
                            active -> TerAppColors.Background
                            isCopySlot -> TerAppColors.Emerald
                            key.isAccentDanger -> TerAppColors.Error
                            else -> TerAppColors.TextPrimary
                        }

                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .height(34.dp)
                                .clip(RoundedCornerShape(6.dp))
                                .background(bg)
                                .border(
                                    width = 1.dp,
                                    color = borderColor,
                                    shape = RoundedCornerShape(6.dp)
                                )
                                .clickable {
                                    when (key.action) {
                                        "ctrl" -> onToggleCtrl()
                                        "alt" -> onToggleAlt()
                                        "fn" -> fnPage = !fnPage
                                        "paste" -> if (isCopySlot) onCopy() else onPaste()
                                        else -> key.bytes?.let { raw ->
                                            val payload = applyModifiersToExtraKey(
                                                raw = raw,
                                                ctrlActive = ctrlActive,
                                                altActive = altActive,
                                                appCursorKeys = appCursorKeys
                                            )
                                            if (ctrlActive || altActive) {
                                                onClearModifiers()
                                            }
                                            onSendBytes(payload)
                                        }
                                    }
                                }
                                .padding(horizontal = 2.dp),
                            contentAlignment = Alignment.Center
                        ) {
                            Text(
                                text = displayLabel,
                                color = fg,
                                fontSize = 10.sp,
                                fontFamily = MonoFont,
                                fontWeight = if (active || isCopySlot || key.isAccentDanger) FontWeight.Bold else FontWeight.Medium,
                                maxLines = 1,
                                softWrap = false,
                                overflow = TextOverflow.Clip
                            )
                        }
                    }
                }
            }
        }
    }
}
