package com.cinux.linux

import com.cinux.linux.bridge.TerminalSnapshot
import com.cinux.linux.ui.terminal.ImeComposingTracker
import com.cinux.linux.ui.terminal.TerminalSelection
import com.cinux.linux.ui.terminal.formatImeCommitPayload
import com.cinux.linux.ui.terminal.selectAllNonBlankRange
import com.cinux.linux.ui.terminal.selectTokenRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

class TerminalSnapshotTest {
    @Test
    fun decodesValidRustSnapshot() {
        val cols = 2
        val rows = 1
        val buf = ByteBuffer.allocate(TerminalSnapshot.HEADER_SIZE + cols * rows * TerminalSnapshot.CELL_SIZE)
            .order(ByteOrder.LITTLE_ENDIAN)
        buf.put('T'.code.toByte())
        buf.put('E'.code.toByte())
        buf.put('R'.code.toByte())
        buf.put('M'.code.toByte())
        buf.putShort(1) // version
        buf.putShort(cols.toShort())
        buf.putShort(rows.toShort())
        buf.putShort(1) // cursorCol
        buf.putShort(0) // cursorRow
        buf.put(1) // cursorVisible
        buf.put(0) // altScreen
        buf.putLong(42L) // revision

        // Cell 0: 'A', bold, emerald fg, obsidian bg
        buf.putInt('A'.code)
        buf.put(0x34.toByte()); buf.put(0xD3.toByte()); buf.put(0x99.toByte())
        buf.put(0x0B.toByte()); buf.put(0x0E.toByte()); buf.put(0x14.toByte())
        buf.put(TerminalSnapshot.FLAG_BOLD.toByte()); buf.put(0)

        // Cell 1: 'B'
        buf.putInt('B'.code)
        buf.put(0xD8.toByte()); buf.put(0xDE.toByte()); buf.put(0xE9.toByte())
        buf.put(0x0B.toByte()); buf.put(0x0E.toByte()); buf.put(0x14.toByte())
        buf.put(0); buf.put(0)

        val snap = TerminalSnapshot.decode(buf.array())
        assertNotNull(snap)
        snap!!
        assertEquals(2, snap.cols)
        assertEquals(1, snap.rows)
        assertEquals(1, snap.cursorCol)
        assertTrue(snap.cursorVisible)
        assertEquals(42L, snap.revision)
        assertEquals('A'.code, snap.codepoints[0])
        assertEquals(0xFF34D399.toInt(), snap.fgColors[0])
        assertEquals(TerminalSnapshot.FLAG_BOLD, snap.flags[0].toInt())
        assertEquals('B'.code, snap.codepoints[1])
    }

    @Test
    fun rejectsBadMagicOrTruncatedPayload() {
        assertNull(TerminalSnapshot.decode(ByteArray(10)))
        val bad = ByteArray(TerminalSnapshot.HEADER_SIZE) { 0 }
        assertNull(TerminalSnapshot.decode(bad))
    }

    @Test
    fun decodesTerminalModeFlags() {
        val buf = ByteBuffer.allocate(TerminalSnapshot.HEADER_SIZE)
            .order(ByteOrder.LITTLE_ENDIAN)
        buf.put('T'.code.toByte())
        buf.put('E'.code.toByte())
        buf.put('R'.code.toByte())
        buf.put('M'.code.toByte())
        buf.putShort(1)
        buf.putShort(0)
        buf.putShort(0)
        buf.putShort(0)
        buf.putShort(0)
        buf.put(1) // cursorVisible
        val modes = TerminalSnapshot.MODE_ALT_SCREEN or
            TerminalSnapshot.MODE_APP_CURSOR or
            TerminalSnapshot.MODE_BRACKETED_PASTE
        buf.put(modes.toByte())
        buf.putLong(7L)

        val snap = TerminalSnapshot.decode(buf.array())
        assertNotNull(snap)
        snap!!
        assertTrue(snap.altScreen)
        assertTrue(snap.appCursorKeys)
        assertTrue(snap.bracketedPaste)
    }

    @Test
    fun selectionNormalizationAndRangeHelpers() {
        val reversed = TerminalSelection(3, 5, 1, 2).normalized()
        assertEquals(TerminalSelection(1, 2, 3, 5), reversed)
        assertTrue(reversed.contains(2, 0))
        assertTrue(!reversed.contains(1, 1))
        assertTrue(!reversed.contains(3, 6))

        // Grid 10x3:
        // row 0: "  hi url  "
        // row 1: "          "
        // row 2: "alpha beta"
        val text = "  hi url  " + "          " + "alpha beta"
        val cps = IntArray(text.length) { text[it].code }

        // Token selection on "url"
        assertEquals(TerminalSelection(0, 5, 0, 7), selectTokenRange(cps, 10, 3, 0, 6))
        // Blank cell on non-empty row selects trimmed line
        assertEquals(TerminalSelection(0, 2, 0, 7), selectTokenRange(cps, 10, 3, 0, 0))
        // Blank cell on all-blank row selects that single cell
        assertEquals(TerminalSelection(1, 4, 1, 4), selectTokenRange(cps, 10, 3, 1, 4))
        // Select all non-blank range
        assertEquals(TerminalSelection(0, 2, 2, 9), selectAllNonBlankRange(cps, 10, 3))
    }

    @Test
    fun imeComposingTrackerDiffsWithoutDuplication() {
        val tracker = ImeComposingTracker()

        // Progressive typing
        assertEquals(0 to "l", tracker.apply("l", keepComposing = true))
        assertEquals(0 to "s", tracker.apply("ls", keepComposing = true))
        assertEquals(0 to " ", tracker.apply("ls ", keepComposing = false))
        assertEquals("", tracker.composing)

        // Backspace inside composing
        assertEquals(0 to "lsx", tracker.apply("lsx", keepComposing = true))
        assertEquals(1 to "", tracker.apply("ls", keepComposing = true))
        assertEquals(2 to "", tracker.apply("", keepComposing = true))

        // Autocorrect replacement
        assertEquals(0 to "teh", tracker.apply("teh", keepComposing = true))
        assertEquals(2 to "he", tracker.apply("the", keepComposing = false))
        assertEquals("", tracker.composing)

        // finishComposingText (reset) followed by commitText
        assertEquals(0 to "pwd", tracker.apply("pwd", keepComposing = true))
        tracker.reset()
        assertEquals(0 to " ", tracker.apply(" ", keepComposing = false))

        // Multi-item clipboard paste with empty composing
        assertEquals(0 to "echo 1\necho 2", tracker.apply("echo 1\necho 2", keepComposing = false))

        // Emoji surrogate pair counts as 1 code point backspace
        assertEquals(0 to "a\uD83D\uDE80", tracker.apply("a\uD83D\uDE80", keepComposing = true))
        assertEquals(1 to "", tracker.apply("a", keepComposing = true))

        // applyDeleteBefore trims composing and returns requested count
        assertEquals(1, tracker.applyDeleteBefore(1))
        assertEquals("", tracker.composing)
    }

    @Test
    fun enterKeySendsRawCrEvenWithBracketedPaste() {
        assertEquals(
            listOf(0x0D.toByte()),
            formatImeCommitPayload("\n", keepComposing = false, backspaces = 0, bracketedPaste = true).toList()
        )
        assertEquals(
            listOf(0x0D.toByte()),
            formatImeCommitPayload("\r\n", keepComposing = false, backspaces = 0, bracketedPaste = true).toList()
        )
        assertEquals(
            "\u001b[200~echo 1\necho 2\u001b[201~",
            String(
                formatImeCommitPayload("echo 1\necho 2", keepComposing = false, backspaces = 0, bracketedPaste = true),
                Charsets.UTF_8
            )
        )
        assertEquals(
            "ls",
            String(
                formatImeCommitPayload("ls", keepComposing = false, backspaces = 0, bracketedPaste = true),
                Charsets.UTF_8
            )
        )
    }

    @Test
    fun decodeIntoReusesBuffersWhenDimensionsMatch() {
        fun makeSnapshot(cols: Int, rows: Int, rev: Long, ch: Char): ByteArray {
            val buf = ByteBuffer.allocate(TerminalSnapshot.HEADER_SIZE + cols * rows * TerminalSnapshot.CELL_SIZE)
                .order(ByteOrder.LITTLE_ENDIAN)
            buf.put('T'.code.toByte())
            buf.put('E'.code.toByte())
            buf.put('R'.code.toByte())
            buf.put('M'.code.toByte())
            buf.putShort(1)
            buf.putShort(cols.toShort())
            buf.putShort(rows.toShort())
            buf.putShort(0)
            buf.putShort(0)
            buf.put(1)
            buf.put(0)
            buf.putLong(rev)
            repeat(cols * rows) {
                buf.putInt(ch.code)
                buf.put(0xD8.toByte()); buf.put(0xDE.toByte()); buf.put(0xE9.toByte())
                buf.put(0x0B.toByte()); buf.put(0x0E.toByte()); buf.put(0x14.toByte())
                buf.put(0); buf.put(0)
            }
            return buf.array()
        }

        val first = TerminalSnapshot.decodeInto(makeSnapshot(2, 1, 1L, 'A'), null)!!
        val reused = TerminalSnapshot.decodeInto(makeSnapshot(2, 1, 2L, 'Z'), first)!!
        assertTrue(first === reused)
        assertTrue(first.codepoints === reused.codepoints)
        assertEquals(2L, reused.revision)
        assertEquals('Z'.code, reused.codepoints[0])

        val resized = TerminalSnapshot.decodeInto(makeSnapshot(3, 1, 3L, 'Q'), reused)!!
        assertTrue(resized !== reused)
        assertEquals(3, resized.cols)
        assertEquals(3L, resized.revision)
        assertEquals('Q'.code, resized.codepoints[0])
    }
}
