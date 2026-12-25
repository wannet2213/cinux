package com.cinux.linux.ui.terminal

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.util.TypedValue
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.ViewConfiguration
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import com.cinux.linux.bridge.TerminalSnapshot
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max

fun formatImeCommitPayload(
    suffix: String,
    keepComposing: Boolean,
    backspaces: Int,
    bracketedPaste: Boolean
): ByteArray {
    if (!keepComposing && (suffix == "\n" || suffix == "\r" || suffix == "\r\n")) {
        return byteArrayOf(0x0D)
    }
    if (!keepComposing && backspaces == 0 && bracketedPaste && suffix.contains('\n')) {
        val safe = suffix.replace("\u001b[201~", "")
        return "\u001b[200~$safe\u001b[201~".toByteArray(Charsets.UTF_8)
    }
    return suffix.toByteArray(Charsets.UTF_8)
}

class ImeComposingTracker {
    var composing: String = ""
        private set

    fun reset() {
        composing = ""
    }

    fun apply(nextText: String, keepComposing: Boolean): Pair<Int, String> {
        val oldCps = composing.codePoints().toArray()
        val newCps = nextText.codePoints().toArray()
        val minLen = minOf(oldCps.size, newCps.size)
        var common = 0
        while (common < minLen && oldCps[common] == newCps[common]) {
            common++
        }
        val backspaces = oldCps.size - common
        val suffix = if (common < newCps.size) {
            String(newCps, common, newCps.size - common)
        } else {
            ""
        }
        composing = if (keepComposing) nextText else ""
        return backspaces to suffix
    }

    fun applyDeleteBefore(beforeLength: Int): Int {
        val count = beforeLength.coerceAtLeast(0)
        if (count == 0) return 0
        if (composing.isNotEmpty()) {
            val cps = composing.codePoints().toArray()
            val remain = (cps.size - count).coerceAtLeast(0)
            composing = if (remain == 0) "" else String(cps, 0, remain)
        }
        return count
    }
}

data class TerminalSelection(
    val startRow: Int,
    val startCol: Int,
    val endRow: Int,
    val endCol: Int
) {
    fun normalized(): TerminalSelection {
        return if (startRow > endRow || (startRow == endRow && startCol > endCol)) {
            TerminalSelection(endRow, endCol, startRow, startCol)
        } else {
            this
        }
    }

    fun contains(row: Int, col: Int): Boolean {
        val n = normalized()
        if (row < n.startRow || row > n.endRow) return false
        if (n.startRow == n.endRow) return col in n.startCol..n.endCol
        return when (row) {
            n.startRow -> col >= n.startCol
            n.endRow -> col <= n.endCol
            else -> true
        }
    }
}

private fun isBlankCell(cp: Int): Boolean =
    cp == 0 || cp == 32 || Character.isWhitespace(cp)

fun selectTokenRange(
    codepoints: IntArray,
    cols: Int,
    rows: Int,
    row: Int,
    col: Int
): TerminalSelection? {
    if (cols <= 0 || rows <= 0 || codepoints.size < cols * rows) return null
    val r = row.coerceIn(0, rows - 1)
    val c = col.coerceIn(0, cols - 1)
    val rowOff = r * cols
    if (!isBlankCell(codepoints[rowOff + c])) {
        var left = c
        while (left > 0 && !isBlankCell(codepoints[rowOff + left - 1])) {
            left--
        }
        var right = c
        while (right + 1 < cols && !isBlankCell(codepoints[rowOff + right + 1])) {
            right++
        }
        return TerminalSelection(r, left, r, right)
    }

    var first = -1
    var last = -1
    for (i in 0 until cols) {
        if (!isBlankCell(codepoints[rowOff + i])) {
            if (first == -1) first = i
            last = i
        }
    }
    return if (first != -1) {
        TerminalSelection(r, first, r, last)
    } else {
        TerminalSelection(r, c, r, c)
    }
}

fun selectAllNonBlankRange(
    codepoints: IntArray,
    cols: Int,
    rows: Int
): TerminalSelection? {
    if (cols <= 0 || rows <= 0 || codepoints.size < cols * rows) return null
    var firstIdx = -1
    var lastIdx = -1
    val total = cols * rows
    for (i in 0 until total) {
        if (!isBlankCell(codepoints[i])) {
            if (firstIdx == -1) firstIdx = i
            lastIdx = i
        }
    }
    return if (firstIdx != -1) {
        TerminalSelection(
            startRow = firstIdx / cols,
            startCol = firstIdx % cols,
            endRow = lastIdx / cols,
            endCol = lastIdx % cols
        )
    } else {
        TerminalSelection(0, 0, rows - 1, cols - 1)
    }
}

class TerminalCanvasView(context: Context) : View(context) {
    var onSendBytes: ((ByteArray) -> Unit)? = null
    var onResizeGrid: ((Int, Int) -> Unit)? = null
    var onScrollLines: ((Int) -> Unit)? = null
    var onConsumeModifiers: (() -> Pair<Boolean, Boolean>)? = null
    var onSelectionChanged: ((TerminalSelection?) -> Unit)? = null
    var onRequestCopy: (() -> Unit)? = null
    var onRequestPaste: (() -> Unit)? = null

    private enum class DragMode {
        NONE,
        SCROLL,
        LONG_PRESS_HOLD,
        SELECT_SWEEP,
        HANDLE_START,
        HANDLE_END
    }

    private var snapshot: TerminalSnapshot? = null
    private var appCursorKeys = false
    private var bracketedPaste = false
    private val composingTracker = ImeComposingTracker()
    private var selection: TerminalSelection? = null
    private val density = context.resources.displayMetrics.density
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val longPressTimeoutMs = ViewConfiguration.getLongPressTimeout().toLong()
    private val longPressHandler = Handler(Looper.getMainLooper())
    private var longPressPending = false
    private var fontSizeSp = 11.5f
    private val terminalBgColor = 0xFF0B0E14.toInt()
    private val selectionAccentColor = 0xFF38BDF8.toInt()
    private val handleRadius = 9f * density
    private val handleStemWidth = 2f * density
    private val handleHitRadius = 30f * density

    private fun spToPx(sp: Float): Float =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, sp, context.resources.displayMetrics)

    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.MONOSPACE
        textSize = spToPx(fontSizeSp)
        color = 0xFFD8DEE9.toInt()
    }
    private val bgPaint = Paint()
    private val cursorPaint = Paint().apply {
        color = 0xB838BDF8.toInt()
    }
    private val selectionPaint = Paint().apply {
        color = 0x6638BDF8
    }
    private val handleFillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = selectionAccentColor
        style = Paint.Style.FILL
    }
    private val handleStrokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = terminalBgColor
        style = Paint.Style.STROKE
        strokeWidth = 1.5f * density
    }
    private val handleDotPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = terminalBgColor
        style = Paint.Style.FILL
    }
    private val linePaint = Paint().apply {
        strokeWidth = 1.2f * density
    }

    private var cellWidth = 8f * density
    private var cellHeight = 16f * density
    private var baselineOffset = 13f * density
    private var asciiBatchingSafe = false
    private var rowCharBuf = CharArray(128)
    private var contentStartX = 0f
    private var lastCols = 0
    private var lastRows = 0
    private var downX = 0f
    private var downY = 0f
    private var lastTouchY = 0f
    private var scrollAccum = 0f
    private var movedDuringTouch = false
    private var isScaling = false
    private var dragMode = DragMode.NONE
    private var anchorRow = 0
    private var anchorCol = 0
    private var handleGrabOffsetX = 0f
    private var handleGrabOffsetY = 0f
    private var startedInSelectionMode = false

    private val longPressRunnable = Runnable {
        longPressPending = false
        val snap = snapshot ?: return@Runnable
        if (isScaling || dragMode != DragMode.NONE) return@Runnable
        val (r, c) = pointToCell(downX, downY, snap)
        val next = selectTokenRange(snap.codepoints, snap.cols, snap.rows, r, c) ?: return@Runnable
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        parent?.requestDisallowInterceptTouchEvent(true)
        anchorRow = next.startRow
        anchorCol = next.startCol
        dragMode = DragMode.LONG_PRESS_HOLD
        movedDuringTouch = true
        setSelectionInternal(next)
    }

    private val charBuf = CharArray(2)
    private val scaleDetector = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
                isScaling = true
                cancelLongPressTimer()
                return true
            }

            override fun onScale(detector: ScaleGestureDetector): Boolean {
                val factor = detector.scaleFactor
                if (factor.isFinite() && factor > 0f) {
                    setFontSizeSp(fontSizeSp * factor)
                }
                return true
            }

            override fun onScaleEnd(detector: ScaleGestureDetector) {
                isScaling = false
            }
        }
    )

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        val padH = (10f * density).toInt()
        val padV = (6f * density).toInt()
        setPadding(padH, padV, padH, padV)
        setBackgroundColor(terminalBgColor)
        recomputeMetrics()
    }

    override fun onDetachedFromWindow() {
        cancelLongPressTimer()
        super.onDetachedFromWindow()
    }

    private fun cancelLongPressTimer() {
        if (longPressPending) {
            longPressHandler.removeCallbacks(longPressRunnable)
            longPressPending = false
        }
    }

    private fun setSelectionInternal(next: TerminalSelection?) {
        if (selection == next) return
        selection = next
        onSelectionChanged?.invoke(next)
        invalidate()
    }

    fun currentSelection(): TerminalSelection? = selection

    fun clearSelection() {
        cancelLongPressTimer()
        dragMode = DragMode.NONE
        setSelectionInternal(null)
    }

    fun startDefaultSelection() {
        val snap = snapshot ?: return
        if (snap.cols <= 0 || snap.rows <= 0) return
        var targetRow = -1
        for (r in snap.rows - 1 downTo 0) {
            val rowOff = r * snap.cols
            var hasText = false
            for (c in 0 until snap.cols) {
                if (!isBlankCell(snap.codepoints[rowOff + c])) {
                    hasText = true
                    break
                }
            }
            if (hasText) {
                targetRow = r
                break
            }
        }
        val sel = if (targetRow >= 0) {
            val rowOff = targetRow * snap.cols
            var first = -1
            var last = -1
            for (c in 0 until snap.cols) {
                if (!isBlankCell(snap.codepoints[rowOff + c])) {
                    if (first == -1) first = c
                    last = c
                }
            }
            if (first != -1) TerminalSelection(targetRow, first, targetRow, last)
            else TerminalSelection(targetRow, 0, targetRow, 0)
        } else {
            TerminalSelection(0, 0, 0, 0)
        }
        setSelectionInternal(sel)
    }

    fun selectAllVisible() {
        val snap = snapshot ?: return
        val sel = selectAllNonBlankRange(snap.codepoints, snap.cols, snap.rows) ?: return
        setSelectionInternal(sel)
    }

    fun expandSelectionToFullLines() {
        val snap = snapshot ?: return
        val cur = selection?.normalized() ?: return
        val maxCol = (snap.cols - 1).coerceAtLeast(0)
        setSelectionInternal(TerminalSelection(cur.startRow, 0, cur.endRow, maxCol))
    }

    fun hideKeyboard() {
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        imm.hideSoftInputFromWindow(windowToken, 0)
    }

    private fun recomputeMetrics() {
        textPaint.textSize = spToPx(fontSizeSp)
        textPaint.isFakeBoldText = false
        val normalW = textPaint.measureText("M")
        val w4M = textPaint.measureText("MMMM")
        val w4I = textPaint.measureText("iiii")
        val w4Sp = textPaint.measureText("    ")
        asciiBatchingSafe = normalW >= 4f &&
            abs(w4M - 4f * normalW) < 0.08f &&
            abs(w4I - 4f * normalW) < 0.08f &&
            abs(w4Sp - 4f * normalW) < 0.08f

        if (asciiBatchingSafe) {
            cellWidth = normalW
        } else {
            val wideNormal = max(normalW, textPaint.measureText("W"))
            textPaint.isFakeBoldText = true
            val boldW = max(textPaint.measureText("M"), textPaint.measureText("W"))
            textPaint.isFakeBoldText = false
            cellWidth = max(6f, ceil(max(wideNormal, boldW)))
        }

        val fm = textPaint.fontMetrics
        cellHeight = max(12f, ceil(fm.descent - fm.ascent + fm.leading + 2f * density))
        baselineOffset = -fm.ascent + density
    }

    fun setFontSizeSp(sp: Float) {
        val clamped = sp.coerceIn(6.5f, 20f)
        if (clamped == fontSizeSp) return
        fontSizeSp = clamped
        recomputeMetrics()
        notifyGridSize(width, height)
        invalidate()
    }

    fun adjustFontSize(deltaSp: Float) {
        setFontSizeSp(fontSizeSp + deltaSp)
    }

    fun updateSnapshot(next: TerminalSnapshot) {
        snapshot = next
        appCursorKeys = next.appCursorKeys
        bracketedPaste = next.bracketedPaste
        invalidate()
    }

    fun resetImeComposing() {
        if (composingTracker.composing.isNotEmpty()) {
            composingTracker.reset()
            val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
            imm.updateSelection(this, 0, 0, -1, -1)
        }
    }

    fun showKeyboard() {
        requestFocus()
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        imm.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
    }

    private fun notifyGridSize(w: Int, h: Int) {
        if (w <= 0 || h <= 0) return
        val availW = max(1f, (w - paddingLeft - paddingRight).toFloat())
        val availH = max(1f, (h - paddingTop - paddingBottom).toFloat())
        val cols = max(20, floor(availW / cellWidth).toInt())
        val rows = max(8, floor(availH / cellHeight).toInt())
        contentStartX = paddingLeft + max(0f, (availW - cols * cellWidth) / 2f)
        if (cols != lastCols || rows != lastRows) {
            lastCols = cols
            lastRows = rows
            selection?.let { sel ->
                setSelectionInternal(
                    TerminalSelection(
                        sel.startRow.coerceIn(0, rows - 1),
                        sel.startCol.coerceIn(0, cols - 1),
                        sel.endRow.coerceIn(0, rows - 1),
                        sel.endCol.coerceIn(0, cols - 1)
                    )
                )
            }
            onResizeGrid?.invoke(cols, rows)
        }
    }

    private fun pointToCell(x: Float, y: Float, snap: TerminalSnapshot): Pair<Int, Int> {
        val col = floor((x - contentStartX) / cellWidth).toInt()
            .coerceIn(0, (snap.cols - 1).coerceAtLeast(0))
        val row = floor((y - paddingTop.toFloat()) / cellHeight).toInt()
            .coerceIn(0, (snap.rows - 1).coerceAtLeast(0))
        return row to col
    }

    private fun handleCenter(stemX: Float, rowBottomY: Float): Pair<Float, Float> {
        val minX = handleRadius + 2f
        val maxX = max(minX, width.toFloat() - handleRadius - 2f)
        val minY = paddingTop.toFloat() + cellHeight
        val maxY = max(minY, height.toFloat() - handleRadius - 2f)
        val cx = stemX.coerceIn(minX, maxX)
        val cy = (rowBottomY + handleRadius * 0.9f).coerceIn(minY, maxY)
        return cx to cy
    }

    private fun cellCenter(row: Int, col: Int): Pair<Float, Float> {
        val cx = contentStartX + col * cellWidth + cellWidth * 0.5f
        val cy = paddingTop.toFloat() + row * cellHeight + cellHeight * 0.5f
        return cx to cy
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        recomputeMetrics()
        notifyGridSize(w, h)
    }

    override fun onDraw(canvas: Canvas) {
        val save = canvas.save()
        canvas.clipRect(0f, 0f, width.toFloat(), height.toFloat())
        bgPaint.color = terminalBgColor
        canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), bgPaint)

        val snap = snapshot
        if (snap == null) {
            canvas.restoreToCount(save)
            return
        }

        val startX = contentStartX
        val startY = paddingTop.toFloat()
        val innerRight = (width - paddingRight).toFloat()
        val innerBottom = (height - paddingBottom).toFloat()
        val normSel = selection?.normalized()

        val textSave = canvas.save()
        canvas.clipRect(paddingLeft.toFloat(), startY, innerRight, innerBottom)

        if (rowCharBuf.size < snap.cols) {
            rowCharBuf = CharArray(snap.cols)
        }

        for (r in 0 until snap.rows) {
            val top = startY + r * cellHeight
            if (top >= innerBottom) break
            val bottom = top + cellHeight
            val baseline = top + baselineOffset
            val rowOffset = r * snap.cols

            // 1. Batched non-default background runs
            var c = 0
            while (c < snap.cols) {
                val bg = snap.bgColors[rowOffset + c]
                if (bg == terminalBgColor) {
                    c++
                    continue
                }
                val runStart = c
                c++
                while (c < snap.cols && snap.bgColors[rowOffset + c] == bg) {
                    c++
                }
                val left = startX + runStart * cellWidth
                if (left >= innerRight) break
                val right = startX + c * cellWidth
                bgPaint.color = bg
                canvas.drawRect(left, top, right + 0.5f, bottom + 0.5f, bgPaint)
            }

            // 2. Single selection highlight rect per row
            if (normSel != null && r in normSel.startRow..normSel.endRow && snap.cols > 0) {
                val sc = if (r == normSel.startRow) normSel.startCol.coerceIn(0, snap.cols - 1) else 0
                val ec = if (r == normSel.endRow) normSel.endCol.coerceIn(0, snap.cols - 1) else snap.cols - 1
                if (sc <= ec) {
                    val left = startX + sc * cellWidth
                    if (left < innerRight) {
                        val right = startX + (ec + 1) * cellWidth
                        canvas.drawRect(left, top, right + 0.5f, bottom + 0.5f, selectionPaint)
                    }
                }
            }

            // 3. Run-length batched ASCII text runs (bold and non-ASCII keep exact per-cell placement)
            c = 0
            while (c < snap.cols) {
                val left = startX + c * cellWidth
                if (left >= innerRight) break
                val idx = rowOffset + c
                val cp = snap.codepoints[idx]
                if (cp == 0 || cp == 32) {
                    c++
                    continue
                }
                val fg = snap.fgColors[idx]
                val fl = snap.flags[idx].toInt()
                val isBold = (fl and TerminalSnapshot.FLAG_BOLD) != 0
                val isUnderline = (fl and TerminalSnapshot.FLAG_UNDERLINE) != 0
                if (asciiBatchingSafe && cp in 0x21..0x7E && !isBold) {
                    var runLen = 0
                    var lastNonSpaceLen = 0
                    while (c < snap.cols) {
                        val nIdx = rowOffset + c
                        val nCp = snap.codepoints[nIdx]
                        val nFl = snap.flags[nIdx].toInt()
                        val nFg = snap.fgColors[nIdx]
                        if (nCp !in 0x20..0x7E || nFl != fl || (nCp != 32 && nFg != fg)) {
                            break
                        }
                        if (nCp == 32 && isUnderline && nFg != fg) {
                            break
                        }
                        rowCharBuf[runLen++] = nCp.toChar()
                        if (nCp != 32) {
                            lastNonSpaceLen = runLen
                        }
                        c++
                    }
                    if (lastNonSpaceLen > 0) {
                        textPaint.color = fg
                        textPaint.isFakeBoldText = false
                        textPaint.textSkewX = if ((fl and TerminalSnapshot.FLAG_ITALIC) != 0) -0.22f else 0f
                        canvas.drawText(rowCharBuf, 0, lastNonSpaceLen, left, baseline, textPaint)
                        if (isUnderline) {
                            linePaint.color = fg
                            val ulRight = left + runLen * cellWidth
                            canvas.drawLine(left, bottom - 2f * density, ulRight, bottom - 2f * density, linePaint)
                        }
                    }
                } else {
                    textPaint.color = fg
                    textPaint.isFakeBoldText = isBold
                    textPaint.textSkewX = if ((fl and TerminalSnapshot.FLAG_ITALIC) != 0) -0.22f else 0f
                    val len = Character.toChars(cp, charBuf, 0)
                    canvas.drawText(charBuf, 0, len, left, baseline, textPaint)
                    if (isUnderline) {
                        linePaint.color = fg
                        canvas.drawLine(left, bottom - 2f * density, left + cellWidth, bottom - 2f * density, linePaint)
                    }
                    c++
                }
            }
        }
        textPaint.isFakeBoldText = false
        textPaint.textSkewX = 0f

        if (snap.cursorVisible && snap.cursorRow in 0 until snap.rows && snap.cursorCol in 0 until snap.cols) {
            val cx = startX + snap.cursorCol * cellWidth
            val cy = startY + snap.cursorRow * cellHeight
            if (cx < innerRight && cy < innerBottom) {
                canvas.drawRect(cx, cy + 1f, cx + cellWidth, cy + cellHeight - 1f, cursorPaint)
            }
        }

        canvas.restoreToCount(textSave)

        if (normSel != null && snap.cols > 0 && snap.rows > 0) {
            val sr = normSel.startRow.coerceIn(0, snap.rows - 1)
            val sc = normSel.startCol.coerceIn(0, snap.cols - 1)
            val er = normSel.endRow.coerceIn(0, snap.rows - 1)
            val ec = normSel.endCol.coerceIn(0, snap.cols - 1)

            drawSelectionHandle(
                canvas = canvas,
                stemX = startX + sc * cellWidth,
                cellTopY = startY + sr * cellHeight,
                cellBottomY = startY + (sr + 1) * cellHeight
            )
            drawSelectionHandle(
                canvas = canvas,
                stemX = startX + (ec + 1) * cellWidth,
                cellTopY = startY + er * cellHeight,
                cellBottomY = startY + (er + 1) * cellHeight
            )
        }

        canvas.restoreToCount(save)
    }

    private fun drawSelectionHandle(
        canvas: Canvas,
        stemX: Float,
        cellTopY: Float,
        cellBottomY: Float
    ) {
        val (cx, cy) = handleCenter(stemX, cellBottomY)
        val clampedStemX = stemX.coerceIn(handleStemWidth * 0.5f, width.toFloat() - handleStemWidth * 0.5f)
        canvas.drawRect(
            clampedStemX - handleStemWidth * 0.5f,
            cellTopY.coerceAtLeast(0f),
            clampedStemX + handleStemWidth * 0.5f,
            cy,
            handleFillPaint
        )
        canvas.drawCircle(cx, cy, handleRadius, handleFillPaint)
        canvas.drawCircle(cx, cy, handleRadius, handleStrokePaint)
        canvas.drawCircle(cx, cy, 2.5f * density, handleDotPaint)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        scaleDetector.onTouchEvent(event)
        if (isScaling || event.pointerCount > 1) {
            cancelLongPressTimer()
            dragMode = DragMode.NONE
            movedDuringTouch = true
            return true
        }
        val snap = snapshot
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                lastTouchY = event.y
                scrollAccum = 0f
                movedDuringTouch = false
                dragMode = DragMode.NONE
                val norm = selection?.normalized()
                startedInSelectionMode = norm != null

                if (norm != null && snap != null && snap.cols > 0 && snap.rows > 0) {
                    val startStemX = contentStartX + norm.startCol * cellWidth
                    val startBottomY = paddingTop.toFloat() + (norm.startRow + 1) * cellHeight
                    val (shx, shy) = handleCenter(startStemX, startBottomY)
                    val endStemX = contentStartX + (norm.endCol + 1) * cellWidth
                    val endBottomY = paddingTop.toFloat() + (norm.endRow + 1) * cellHeight
                    val (ehx, ehy) = handleCenter(endStemX, endBottomY)

                    val distStart = hypot(event.x - shx, event.y - shy)
                    val distEnd = hypot(event.x - ehx, event.y - ehy)
                    if (distStart <= handleHitRadius || distEnd <= handleHitRadius) {
                        parent?.requestDisallowInterceptTouchEvent(true)
                        if (distStart <= distEnd) {
                            dragMode = DragMode.HANDLE_START
                            anchorRow = norm.endRow
                            anchorCol = norm.endCol
                            val (ccx, ccy) = cellCenter(norm.startRow, norm.startCol)
                            handleGrabOffsetX = ccx - event.x
                            handleGrabOffsetY = ccy - event.y
                        } else {
                            dragMode = DragMode.HANDLE_END
                            anchorRow = norm.startRow
                            anchorCol = norm.startCol
                            val (ccx, ccy) = cellCenter(norm.endRow, norm.endCol)
                            handleGrabOffsetX = ccx - event.x
                            handleGrabOffsetY = ccy - event.y
                        }
                        movedDuringTouch = true
                        return true
                    }
                } else if (snap != null) {
                    longPressPending = true
                    longPressHandler.postDelayed(longPressRunnable, longPressTimeoutMs)
                }
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val movedDist = hypot(event.x - downX, event.y - downY)
                if (dragMode == DragMode.HANDLE_START || dragMode == DragMode.HANDLE_END) {
                    if (snap != null) {
                        val (r, c) = pointToCell(
                            event.x + handleGrabOffsetX,
                            event.y + handleGrabOffsetY,
                            snap
                        )
                        setSelectionInternal(TerminalSelection(anchorRow, anchorCol, r, c))
                    }
                    return true
                }
                if (dragMode == DragMode.LONG_PRESS_HOLD) {
                    if (snap != null && movedDist > touchSlop) {
                        dragMode = DragMode.SELECT_SWEEP
                        val (r, c) = pointToCell(event.x, event.y, snap)
                        setSelectionInternal(TerminalSelection(anchorRow, anchorCol, r, c))
                    }
                    return true
                }
                if (dragMode == DragMode.SELECT_SWEEP) {
                    if (snap != null) {
                        val (r, c) = pointToCell(event.x, event.y, snap)
                        setSelectionInternal(TerminalSelection(anchorRow, anchorCol, r, c))
                    }
                    return true
                }
                if (startedInSelectionMode && snap != null) {
                    if (movedDist > touchSlop) {
                        movedDuringTouch = true
                        dragMode = DragMode.SELECT_SWEEP
                        val (ar, ac) = pointToCell(downX, downY, snap)
                        val (cr, cc) = pointToCell(event.x, event.y, snap)
                        anchorRow = ar
                        anchorCol = ac
                        setSelectionInternal(TerminalSelection(ar, ac, cr, cc))
                    }
                    return true
                }
                if (movedDist > touchSlop) {
                    cancelLongPressTimer()
                    dragMode = DragMode.SCROLL
                }
                if (dragMode == DragMode.SCROLL) {
                    val dy = event.y - lastTouchY
                    lastTouchY = event.y
                    scrollAccum += dy
                    val lines = (scrollAccum / cellHeight).toInt()
                    if (lines != 0) {
                        movedDuringTouch = true
                        scrollAccum -= lines * cellHeight
                        onScrollLines?.invoke(lines)
                    }
                } else {
                    lastTouchY = event.y
                }
                return true
            }
            MotionEvent.ACTION_UP -> {
                cancelLongPressTimer()
                when (dragMode) {
                    DragMode.HANDLE_START,
                    DragMode.HANDLE_END,
                    DragMode.LONG_PRESS_HOLD,
                    DragMode.SELECT_SWEEP -> {
                        selection?.let { setSelectionInternal(it.normalized()) }
                    }
                    else -> {
                        if (!movedDuringTouch) {
                            if (startedInSelectionMode) {
                                clearSelection()
                            } else {
                                showKeyboard()
                            }
                        }
                    }
                }
                dragMode = DragMode.NONE
                startedInSelectionMode = false
                performClick()
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                cancelLongPressTimer()
                dragMode = DragMode.NONE
                startedInSelectionMode = false
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean = super.performClick()

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        composingTracker.reset()
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        outAttrs.initialSelStart = 0
        outAttrs.initialSelEnd = 0
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        return object : BaseInputConnection(this, false) {
            private fun handleImeText(rawText: String, keepComposing: Boolean) {
                val (swCtrl, swAlt) = onConsumeModifiers?.invoke() ?: (false to false)
                if ((swCtrl || swAlt) && rawText.isNotEmpty()) {
                    clearSelection()
                    sendModifiedBytes(rawText, swCtrl, swAlt)
                    composingTracker.reset()
                    imm.updateSelection(this@TerminalCanvasView, 0, 0, -1, -1)
                    return
                }
                val (bs, suffix) = composingTracker.apply(rawText, keepComposing)
                if (bs > 0 || suffix.isNotEmpty()) {
                    clearSelection()
                }
                if (bs > 0) {
                    onSendBytes?.invoke(ByteArray(bs) { 0x7F })
                }
                if (suffix.isNotEmpty()) {
                    onSendBytes?.invoke(
                        formatImeCommitPayload(suffix, keepComposing, bs, bracketedPaste)
                    )
                }
            }

            override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
                handleImeText(text?.toString().orEmpty(), keepComposing = true)
                return true
            }

            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                handleImeText(text?.toString().orEmpty(), keepComposing = false)
                return true
            }

            override fun finishComposingText(): Boolean {
                composingTracker.reset()
                return true
            }

            override fun setComposingRegion(start: Int, end: Int): Boolean = true

            override fun beginBatchEdit(): Boolean = true

            override fun endBatchEdit(): Boolean = true

            override fun getTextBeforeCursor(n: Int, flags: Int): CharSequence =
                composingTracker.composing.takeLast(n.coerceAtLeast(0))

            override fun getTextAfterCursor(n: Int, flags: Int): CharSequence = ""

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                val count = composingTracker.applyDeleteBefore(beforeLength)
                if (count > 0) {
                    clearSelection()
                    onSendBytes?.invoke(ByteArray(count) { 0x7F })
                }
                return true
            }

            override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
                val count = composingTracker.applyDeleteBefore(beforeLength)
                if (count > 0) {
                    clearSelection()
                    onSendBytes?.invoke(ByteArray(count) { 0x7F })
                }
                return true
            }

            override fun performContextMenuAction(id: Int): Boolean {
                return when (id) {
                    android.R.id.paste, android.R.id.pasteAsPlainText -> {
                        composingTracker.reset()
                        clearSelection()
                        onRequestPaste?.invoke()
                        true
                    }
                    android.R.id.copy -> {
                        onRequestCopy?.invoke()
                        true
                    }
                    android.R.id.selectAll -> {
                        selectAllVisible()
                        true
                    }
                    else -> super.performContextMenuAction(id)
                }
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action == KeyEvent.ACTION_DOWN) {
                    if (event.keyCode == KeyEvent.KEYCODE_DEL) {
                        composingTracker.applyDeleteBefore(1)
                    } else {
                        composingTracker.reset()
                    }
                    handleKeyDown(event)
                }
                return true
            }

            override fun performEditorAction(actionCode: Int): Boolean {
                composingTracker.reset()
                clearSelection()
                onSendBytes?.invoke(byteArrayOf('\r'.code.toByte()))
                return true
            }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (handleKeyDown(event)) return true
        return super.onKeyDown(keyCode, event)
    }

    private fun csiArrowOrHomeEnd(finalChar: Char, ctrl: Boolean, alt: Boolean): ByteArray {
        if (ctrl || alt) {
            val mod = 1 + (if (alt) 2 else 0) + (if (ctrl) 4 else 0)
            return "\u001b[1;${mod}$finalChar".toByteArray(Charsets.UTF_8)
        }
        return if (appCursorKeys) {
            "\u001bO$finalChar".toByteArray(Charsets.UTF_8)
        } else {
            "\u001b[$finalChar".toByteArray(Charsets.UTF_8)
        }
    }

    private fun csiTilde(code: Int, ctrl: Boolean, alt: Boolean): ByteArray {
        return if (ctrl || alt) {
            val mod = 1 + (if (alt) 2 else 0) + (if (ctrl) 4 else 0)
            "\u001b[$code;${mod}~".toByteArray(Charsets.UTF_8)
        } else {
            "\u001b[$code~".toByteArray(Charsets.UTF_8)
        }
    }

    private fun handleKeyDown(event: KeyEvent): Boolean {
        if (event.isCtrlPressed && event.isShiftPressed) {
            if (event.keyCode == KeyEvent.KEYCODE_C) {
                onRequestCopy?.invoke()
                return true
            }
            if (event.keyCode == KeyEvent.KEYCODE_V) {
                clearSelection()
                onRequestPaste?.invoke()
                return true
            }
        }
        if (event.isCtrlPressed && event.keyCode in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z) {
            clearSelection()
            onConsumeModifiers?.invoke()
            val out = if (event.isAltPressed) {
                byteArrayOf(0x1B, (event.keyCode - KeyEvent.KEYCODE_A + 1).toByte())
            } else {
                byteArrayOf((event.keyCode - KeyEvent.KEYCODE_A + 1).toByte())
            }
            onSendBytes?.invoke(out)
            return true
        }
        val fixedKey = when (event.keyCode) {
            KeyEvent.KEYCODE_ENTER -> "enter"
            KeyEvent.KEYCODE_DEL -> "del"
            KeyEvent.KEYCODE_FORWARD_DEL -> "fdel"
            KeyEvent.KEYCODE_INSERT -> "ins"
            KeyEvent.KEYCODE_PAGE_UP -> "pgup"
            KeyEvent.KEYCODE_PAGE_DOWN -> "pgdn"
            KeyEvent.KEYCODE_TAB -> "tab"
            KeyEvent.KEYCODE_ESCAPE -> "esc"
            KeyEvent.KEYCODE_DPAD_UP -> "up"
            KeyEvent.KEYCODE_DPAD_DOWN -> "down"
            KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
            KeyEvent.KEYCODE_DPAD_LEFT -> "left"
            KeyEvent.KEYCODE_MOVE_HOME -> "home"
            KeyEvent.KEYCODE_MOVE_END -> "end"
            KeyEvent.KEYCODE_F1 -> "f1"
            KeyEvent.KEYCODE_F2 -> "f2"
            KeyEvent.KEYCODE_F3 -> "f3"
            KeyEvent.KEYCODE_F4 -> "f4"
            KeyEvent.KEYCODE_F5 -> "f5"
            KeyEvent.KEYCODE_F6 -> "f6"
            KeyEvent.KEYCODE_F7 -> "f7"
            KeyEvent.KEYCODE_F8 -> "f8"
            KeyEvent.KEYCODE_F9 -> "f9"
            KeyEvent.KEYCODE_F10 -> "f10"
            KeyEvent.KEYCODE_F11 -> "f11"
            KeyEvent.KEYCODE_F12 -> "f12"
            else -> null
        }
        if (fixedKey != null) {
            clearSelection()
            val (swCtrl, swAlt) = onConsumeModifiers?.invoke() ?: (false to false)
            val ctrl = event.isCtrlPressed || swCtrl
            val alt = event.isAltPressed || swAlt
            val bytes: ByteArray = when (fixedKey) {
                "enter" -> byteArrayOf(0x0D)
                "del" -> if (alt) byteArrayOf(0x1B, 0x7F) else byteArrayOf(0x7F)
                "fdel" -> csiTilde(3, ctrl, alt)
                "ins" -> csiTilde(2, ctrl, alt)
                "pgup" -> csiTilde(5, ctrl, alt)
                "pgdn" -> csiTilde(6, ctrl, alt)
                "tab" -> if (event.isShiftPressed) "\u001b[Z".toByteArray() else byteArrayOf(0x09)
                "esc" -> byteArrayOf(0x1B)
                "up" -> csiArrowOrHomeEnd('A', ctrl, alt)
                "down" -> csiArrowOrHomeEnd('B', ctrl, alt)
                "right" -> csiArrowOrHomeEnd('C', ctrl, alt)
                "left" -> csiArrowOrHomeEnd('D', ctrl, alt)
                "home" -> csiArrowOrHomeEnd('H', ctrl, alt)
                "end" -> csiArrowOrHomeEnd('F', ctrl, alt)
                "f1" -> "\u001bOP".toByteArray()
                "f2" -> "\u001bOQ".toByteArray()
                "f3" -> "\u001bOR".toByteArray()
                "f4" -> "\u001bOS".toByteArray()
                "f5" -> "\u001b[15~".toByteArray()
                "f6" -> "\u001b[17~".toByteArray()
                "f7" -> "\u001b[18~".toByteArray()
                "f8" -> "\u001b[19~".toByteArray()
                "f9" -> "\u001b[20~".toByteArray()
                "f10" -> "\u001b[21~".toByteArray()
                "f11" -> "\u001b[23~".toByteArray()
                else -> "\u001b[24~".toByteArray()
            }
            onSendBytes?.invoke(bytes)
            return true
        }
        val uni = event.unicodeChar
        if (uni != 0) {
            clearSelection()
            emitTextWithModifiers(String(Character.toChars(uni)), event.isAltPressed)
            return true
        }
        return false
    }

    private fun emitTextWithModifiers(text: String, forceAlt: Boolean = false) {
        val (swCtrl, swAlt) = onConsumeModifiers?.invoke() ?: (false to false)
        sendModifiedBytes(text, swCtrl, swAlt || forceAlt)
    }

    private fun sendModifiedBytes(text: String, ctrl: Boolean, alt: Boolean) {
        if ((ctrl || alt) && text.isNotEmpty()) {
            val ch = text[0]
            val out = mutableListOf<Byte>()
            if (alt) out.add(0x1B)
            if (ctrl) {
                val ctrlByte: Byte? = when {
                    ch.lowercaseChar() in 'a'..'z' -> (ch.lowercaseChar().code - 'a'.code + 1).toByte()
                    ch == ' ' || ch == '@' -> 0x00
                    ch == '[' -> 0x1B
                    ch == '\\' -> 0x1C
                    ch == ']' -> 0x1D
                    ch == '^' -> 0x1E
                    ch == '_' || ch == '/' -> 0x1F
                    else -> null
                }
                if (ctrlByte != null) {
                    out.add(ctrlByte)
                } else {
                    out.addAll(ch.toString().toByteArray(Charsets.UTF_8).toList())
                }
            } else {
                out.addAll(ch.toString().toByteArray(Charsets.UTF_8).toList())
            }
            if (text.length > 1) {
                val rest = text.substring(1)
                if (rest.isNotBlank()) {
                    out.addAll(rest.toByteArray(Charsets.UTF_8).toList())
                }
            }
            onSendBytes?.invoke(out.toByteArray())
            return
        }
        onSendBytes?.invoke(text.toByteArray(Charsets.UTF_8))
    }
}
