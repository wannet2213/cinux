package com.terapp.linux.ui.terminal

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.InputType
import android.util.TypedValue
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import com.terapp.linux.bridge.TerminalSnapshot
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max

class TerminalCanvasView(context: Context) : View(context) {
    var onSendBytes: ((ByteArray) -> Unit)? = null
    var onResizeGrid: ((Int, Int) -> Unit)? = null
    var onScrollLines: ((Int) -> Unit)? = null
    var onConsumeModifiers: (() -> Pair<Boolean, Boolean>)? = null

    private var snapshot: TerminalSnapshot? = null
    private var appCursorKeys = false
    private val density = context.resources.displayMetrics.density
    private var fontSizeSp = 11.5f
    private val terminalBgColor = 0xFF0B0E14.toInt()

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
    private val linePaint = Paint().apply {
        strokeWidth = 1.2f * density
    }

    private var cellWidth = 8f * density
    private var cellHeight = 16f * density
    private var baselineOffset = 13f * density
    private var contentStartX = 0f
    private var lastCols = 0
    private var lastRows = 0
    private var lastTouchY = 0f
    private var scrollAccum = 0f
    private var movedDuringTouch = false
    private var isScaling = false

    private val charBuf = CharArray(2)
    private val scaleDetector = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
                isScaling = true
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

    private fun recomputeMetrics() {
        textPaint.textSize = spToPx(fontSizeSp)
        textPaint.isFakeBoldText = false
        val normalW = max(textPaint.measureText("M"), textPaint.measureText("W"))
        textPaint.isFakeBoldText = true
        val boldW = max(textPaint.measureText("M"), textPaint.measureText("W"))
        textPaint.isFakeBoldText = false

        val fm = textPaint.fontMetrics
        cellWidth = max(6f, ceil(max(normalW, boldW)))
        cellHeight = max(12f, ceil(fm.descent - fm.ascent + fm.leading + 2f * density))
        baselineOffset = -fm.ascent + density
    }

    fun setFontSizeSp(sp: Float) {
        val clamped = sp.coerceIn(8f, 20f)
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
        invalidate()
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
            onResizeGrid?.invoke(cols, rows)
        }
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
        canvas.clipRect(paddingLeft.toFloat(), startY, innerRight, innerBottom)

        for (r in 0 until snap.rows) {
            val top = startY + r * cellHeight
            if (top >= innerBottom) break
            val bottom = top + cellHeight
            val baseline = top + baselineOffset
            val rowOffset = r * snap.cols

            for (c in 0 until snap.cols) {
                val left = startX + c * cellWidth
                if (left >= innerRight) break
                val idx = rowOffset + c
                val right = left + cellWidth
                val bg = snap.bgColors[idx]
                if (bg != terminalBgColor) {
                    bgPaint.color = bg
                    canvas.drawRect(left, top, right + 0.5f, bottom + 0.5f, bgPaint)
                }

                val cp = snap.codepoints[idx]
                if (cp != 0 && cp != 32) {
                    val fl = snap.flags[idx].toInt()
                    textPaint.color = snap.fgColors[idx]
                    textPaint.isFakeBoldText = (fl and TerminalSnapshot.FLAG_BOLD) != 0
                    textPaint.textSkewX = if ((fl and TerminalSnapshot.FLAG_ITALIC) != 0) -0.22f else 0f
                    val len = Character.toChars(cp, charBuf, 0)
                    canvas.drawText(charBuf, 0, len, left, baseline, textPaint)
                    if ((fl and TerminalSnapshot.FLAG_UNDERLINE) != 0) {
                        linePaint.color = snap.fgColors[idx]
                        canvas.drawLine(left, bottom - 2f * density, right, bottom - 2f * density, linePaint)
                    }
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

        canvas.restoreToCount(save)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        scaleDetector.onTouchEvent(event)
        if (isScaling || event.pointerCount > 1) {
            movedDuringTouch = true
            return true
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                lastTouchY = event.y
                scrollAccum = 0f
                movedDuringTouch = false
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val dy = event.y - lastTouchY
                lastTouchY = event.y
                scrollAccum += dy
                val lines = (scrollAccum / cellHeight).toInt()
                if (lines != 0) {
                    movedDuringTouch = true
                    scrollAccum -= lines * cellHeight
                    onScrollLines?.invoke(lines)
                }
                return true
            }
            MotionEvent.ACTION_UP -> {
                if (!movedDuringTouch) {
                    showKeyboard()
                }
                performClick()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean = super.performClick()

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType =
            InputType.TYPE_CLASS_TEXT or
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or
                InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        return object : BaseInputConnection(this, false) {
            override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
                if (!text.isNullOrEmpty()) {
                    emitTextWithModifiers(text.toString())
                }
                return true
            }

            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                if (!text.isNullOrEmpty()) {
                    emitTextWithModifiers(text.toString())
                }
                return true
            }

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                if (beforeLength > 0) {
                    onSendBytes?.invoke(ByteArray(beforeLength) { 0x7F })
                }
                return true
            }

            override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
                if (beforeLength > 0) {
                    onSendBytes?.invoke(ByteArray(beforeLength) { 0x7F })
                }
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action == KeyEvent.ACTION_DOWN) {
                    handleKeyDown(event)
                }
                return true
            }

            override fun performEditorAction(actionCode: Int): Boolean {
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
        if (event.isCtrlPressed && event.keyCode in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z) {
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
            emitTextWithModifiers(String(Character.toChars(uni)), event.isAltPressed)
            return true
        }
        return false
    }

    private fun emitTextWithModifiers(text: String, forceAlt: Boolean = false) {
        val (swCtrl, swAlt) = onConsumeModifiers?.invoke() ?: (false to false)
        val ctrl = swCtrl
        val alt = swAlt || forceAlt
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
