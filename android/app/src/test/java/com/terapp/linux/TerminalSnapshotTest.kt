package com.terapp.linux

import com.terapp.linux.bridge.TerminalSnapshot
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
}
