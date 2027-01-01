package io.github.ganten1998.grimoire.shell

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RenderNode
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import java.io.File
import java.io.RandomAccessFile
import java.lang.reflect.Method
import java.nio.Buffer
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.channels.FileChannel
import java.util.concurrent.atomic.AtomicInteger

/**
 * The shell's one view. It forwards every pen and touch event to the core, and it paints the
 * core's screen (the file both processes map) whenever the system asks for a redraw.
 *
 * It never redraws on its own while the core draws through the e-ink driver: the panel is the
 * core's then. But a system redraw replaces the panel's gray pixels with this layer's content, so
 * what it paints must always be the core's latest picture. Most of those redraws never come to
 * onDraw: Android puts the frame together from what each view recorded last. So the picture is a
 * recording of its own (`node`), which is made anew just before Android draws the window, whatever
 * for, if the core drew since (`layerFrames`).
 */
class ScreenView(context: Context, private val sink: (Wire) -> Unit, private val onSystemGesture: () -> Unit) : View(context) {
    private val wire = Wire()
    /** Where the first finger of the touch under way landed. */
    private var firstY = 0f
    /** The touch under way became the system's (two fingers from the top): the core hears no more of it. */
    private var systems = false
    /** Whether something of the system's is over the app, and what the core is told of it (SystemCover.kt). */
    private val cover = SystemCover({ life -> wire.life(life); sink(wire) }, { line -> android.util.Log.i(Core.TAG, line) })

    /**
     * A key before the input method sees it (ShellActivity, takeKey): true if it was the core's, and then
     * the input method never gets it. The tablet's system keyboard takes every printable key of a
     * paired keyboard that reaches it, text field or none, so a keyboard's and a controller's keys are
     * taken here, in the focused view (the shell's one view holds the focus for that).
     */
    var keysBeforeIme: (KeyEvent) -> Boolean = { false }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        // (no gray over the whole view when the window leaves touch mode with the focus here)
        defaultFocusHighlightEnabled = false
    }

    override fun dispatchKeyEventPreIme(event: KeyEvent): Boolean = keysBeforeIme(event) || super.dispatchKeyEventPreIme(event)

    /** No text is edited here (the core draws its own keyboard): nothing for an input method. */
    override fun onCheckIsTextEditor(): Boolean = false
    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? = null

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        viewTreeObserver.addOnPreDrawListener(beforeDraw)
        viewTreeObserver.addOnTouchModeChangeListener(touchMode)
    }

    override fun onDetachedFromWindow() {
        viewTreeObserver.removeOnPreDrawListener(beforeDraw)
        viewTreeObserver.removeOnTouchModeChangeListener(touchMode)
        super.onDetachedFromWindow()
    }

    /** Something of the system's is coming over the app (`why`, for the log): the core is told once. */
    fun systemCovers(why: String) = cover.covers(why)

    /** The system's side bar or status bar shows, or is gone, by its own word (ShellActivity, systemBars). */
    fun systemBarsShow() = cover.barsShow()
    fun systemBarsGone() = cover.barsGone(hasWindowFocus())
    /** Its word is not heard (a pause). */
    fun barsForgotten() = cover.barsForgotten()

    /** Something of the system's is over the app as far as the shell knows (SystemCover, `over`). */
    val systemOver: Boolean get() = cover.over

    /** A pen or finger that is the app's. */
    private fun uncover() = cover.exposed("input is the app's again", hasWindowFocus())

    /**
     * The window lost the focus to something of the system's (its toolbar comes with a finger at
     * the very top edge, and takes the focus a tenth of a second later, without a lift or a cancel
     * for that finger; its side menu takes it too, as the system's log and the shell's lines of
     * 2026-11-26 show side by side): the finger is not the app's any more, and the system's window
     * is over the app.
     */
    fun systemTookOver() {
        if (fingerDown) {
            fingerDown = false
            systems = false
            wire.touch(Wire.TOUCH_CANCEL, 0, 0, System.nanoTime())
            sink(wire)
        }
        cover.lostFocus()
    }

    /** The window has the focus. True when the system's window had it and is gone: the core is asked for a clean picture. */
    fun systemGaveBack(): Boolean = cover.gotFocus()
    /** The window lost the focus and has not had it back (SystemCover, `focusLost`). */
    val focusLost: Boolean get() = cover.focusLost
    private var fingerDown = false
    /** The shared screen's pixels, and its counter of writes behind them (LayerFrames.countAt): null from a file that has none. */
    private var mapped: ByteBuffer? = null
    private var counter: ByteBuffer? = null
    private var ink: Bitmap? = null
    /** The shared screen onto this view: as it is, or turned where the panel is scanned sideways (Layer.kt). */
    private val layer = Matrix()
    private val black = Paint().apply { color = Color.BLACK; isAntiAlias = false; isFilterBitmap = false }
    private val leave = Runnable { sendLeave() }
    private var leaveAt = floatArrayOf(0f, 0f)
    private var leaveEraser = false

    /**
     * Maps the shared screen (one byte a pixel, as ink: 255 black) once the core has made it: w x h
     * pixels as the view has them, the panel's own, of which the view is a turn of `turn` quarters
     * (Layer.kt).
     */
    fun attach(file: File, w: Int, h: Int, turn: Int = 0) {
        layerFrames.anew()
        try {
            RandomAccessFile(file, "r").use { f ->
                val pixels = w * h
                val at = LayerFrames.countAt(pixels)
                val counted = f.length() >= at + LayerFrames.COUNT_BYTES
                val all: ByteBuffer = f.channel.map(FileChannel.MapMode.READ_ONLY, 0, if (counted) at.toLong() + LayerFrames.COUNT_BYTES else pixels.toLong())
                counter = if (counted) all.duplicate().order(ByteOrder.nativeOrder()) else null
                counterAt = at
                // (as Buffer: ByteBuffer's own limit and rewind are not in every Android's library)
                (all as Buffer).limit(pixels)
                mapped = all
            }
            val (bw, bh) = Layer.size(turn, w, h)
            ink = Bitmap.createBitmap(bw, bh, Bitmap.Config.ALPHA_8)
            layer.setValues(Layer.matrix(turn, w, h))
        } catch (t: Throwable) {
            android.util.Log.w(Core.TAG, "the shared screen could not be mapped: ${t.message}")
            mapped = null; counter = null; ink = null
        }
    }
    private var counterAt = 0

    fun detach() {
        mapped = null; counter = null
        node.discardDisplayList()
        ink?.recycle(); ink = null
        layerFrames.anew()
    }

    /** Which of Android's frames of the window the core hears of, and whether the picture in `node` is still the core's (LayerFrames.kt). */
    val layerFrames = LayerFrames(::written, ::take, { wire.life(Wire.LIFE_REDRAWN); sink(wire) }, { line -> onNote(line) })
    /** A line of `layerFrames`' for the log (ShellActivity). */
    var onNote: (String) -> Unit = { line -> android.util.Log.i(Core.TAG, line) }

    /**
     * What the window shows of the core: the picture, recorded apart from the view. Recording it anew
     * asks Android for nothing. If a frame is coming, its drawing takes the new recording with it
     * (hwui syncs every node under the window's at each frame, RenderNode::prepareTreeImpl); if none is,
     * the recording waits for the next one. Asking the view itself to draw (invalidate) is no way to do
     * it: that makes a frame where none was coming.
     */
    private val node = RenderNode("grimoire").apply { setForceDarkAllowed(false) }

    /** Just before Android draws the window, whatever for. */
    private val beforeDraw = ViewTreeObserver.OnPreDrawListener { fresh(); true }
    private val touchMode = ViewTreeObserver.OnTouchModeChangeListener { on ->
        layerFrames.because(if (on) "the window came into touch mode" else "the window left touch mode", SystemClock.uptimeMillis())
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        layerFrames.because("the window's insets were given again", SystemClock.uptimeMillis())
        return super.onApplyWindowInsets(insets)
    }

    private fun fresh() = layerFrames.fresh(SystemClock.uptimeMillis(), node.hasDisplayList())

    /**
     * The shared screen's counter now, null with none. The step between it and the pixels read after
     * it, or before it, keeps the processor from reading them in the other order.
     */
    private fun written(): Int? {
        val c = counter ?: return null
        order.incrementAndGet()
        val n = c.getInt(counterAt)
        order.incrementAndGet()
        return n
    }
    private val order = AtomicInteger()

    /** The shared screen's pixels into the bitmap, and the bitmap recorded anew. */
    private fun take() {
        val m = mapped
        if (m != null) { (m as Buffer).rewind(); ink?.copyPixelsFromBuffer(m) }
        node.setPosition(0, 0, width, height)
        val canvas = node.beginRecording(width, height)
        try { paint(canvas) } finally { node.endRecording() }
    }

    private fun paint(canvas: Canvas) {
        canvas.drawColor(Color.WHITE)
        if (mapped != null) ink?.let { canvas.drawBitmap(it, layer, black) }
    }

    override fun onDraw(canvas: Canvas) {
        if (canvas.isHardwareAccelerated) {
            layerFrames.shows(SystemClock.uptimeMillis(), node.hasDisplayList())
            canvas.drawRenderNode(node)
        } else {
            // (a canvas that is not the window's: a picture of the view into a bitmap)
            fresh()
            paint(canvas)
        }
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        // (recorded for the old size)
        node.discardDisplayList()
    }

    // ---- input ----------------------------------------------------------------------------

    private fun buttons(e: MotionEvent): Int {
        var b = 0
        if (e.buttonState and MotionEvent.BUTTON_STYLUS_PRIMARY != 0) b = b or Wire.BUTTON_FIRST
        if (e.buttonState and MotionEvent.BUTTON_STYLUS_SECONDARY != 0) b = b or Wire.BUTTON_SECOND
        return b
    }

    private fun isPen(e: MotionEvent): Boolean {
        val t = e.getToolType(0)
        return t == MotionEvent.TOOL_TYPE_STYLUS || t == MotionEvent.TOOL_TYPE_ERASER
    }

    /**
     * One pen event's samples, oldest first. The tablet reports tilt in degrees: the lean along x
     * in AXIS_ORIENTATION and along y in AXIS_TILT (not the system's usual meaning of those axes).
     */
    private fun pen(e: MotionEvent, last: Int) {
        val eraser = e.getToolType(0) == MotionEvent.TOOL_TYPE_ERASER
        val b = buttons(e)
        for (h in 0 until e.historySize) {
            if (!wire.room(64)) sink(wire)
            wire.pen(if (last == Wire.PEN_HOVER) Wire.PEN_HOVER else Wire.PEN_MOVE, eraser, b, e.getHistoricalX(h),
                e.getHistoricalY(h), e.getHistoricalPressure(h), e.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, h),
                e.getHistoricalAxisValue(MotionEvent.AXIS_TILT, h), Times.of(e, h))
        }
        if (!wire.room(64)) sink(wire)
        wire.pen(last, eraser, b, e.x, e.y, e.pressure, e.getAxisValue(MotionEvent.AXIS_ORIENTATION),
            e.getAxisValue(MotionEvent.AXIS_TILT), Times.of(e, -1))
        sink(wire)
    }

    private fun touch(e: MotionEvent, action: Int) {
        wire.touch(action, e.pointerCount, e.actionIndex, Times.of(e, -1))
        for (p in 0 until e.pointerCount)
            wire.finger(e.getPointerId(p), e.getX(p), e.getY(p), e.getTouchMajor(p), e.getPressure(p))
        sink(wire)
    }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        val action = e.actionMasked
        if (isPen(e)) {
            when (action) {
                MotionEvent.ACTION_DOWN -> {
                    uncover()
                    // (the system ends a hover just before the tip lands: that is no leaving)
                    removeCallbacks(leave)
                    requestUnbufferedDispatch(e)
                    pen(e, Wire.PEN_DOWN)
                }
                MotionEvent.ACTION_MOVE -> pen(e, Wire.PEN_MOVE)
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> pen(e, Wire.PEN_UP)
            }
            return true
        }
        when (action) {
            MotionEvent.ACTION_DOWN -> {
                android.util.Log.i(Core.TAG, "shell: finger down at ${e.x.toInt()},${e.y.toInt()}")
                uncover()
                systems = false; firstY = e.y; fingerDown = true; touch(e, Wire.TOUCH_DOWN)
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                // The tablet's own toolbar comes with two fingers pulled down from the top. A second
                // finger joining a touch that began in the top band (or landing there itself) is that
                // gesture: the core's touch ends as a cancel and hears nothing until the fingers lift,
                // so its own two-finger gestures answer only below the band. One finger at the top is
                // still the core's (its buttons are there).
                val band = height * TOP_BAND
                android.util.Log.i(Core.TAG, "shell: finger ${e.pointerCount} down at ${e.getX(e.actionIndex).toInt()}," +
                    "${e.getY(e.actionIndex).toInt()} (the first at y ${firstY.toInt()}, the band ends at ${band.toInt()})")
                if (!systems && (firstY < band || e.getY(e.actionIndex) < band)) {
                    systems = true
                    touch(e, Wire.TOUCH_CANCEL)
                    systemCovers("two fingers from the top")
                    onSystemGesture()
                } else if (!systems) touch(e, Wire.TOUCH_MORE)
            }
            MotionEvent.ACTION_MOVE -> if (!systems && fingerDown) touch(e, Wire.TOUCH_MOVE)
            MotionEvent.ACTION_POINTER_UP -> {
                // (the lifts beside the downs: the system's log times its gestures by both)
                android.util.Log.i(Core.TAG, "shell: finger ${e.actionIndex + 1} of ${e.pointerCount} up at " +
                    "${e.getX(e.actionIndex).toInt()},${e.getY(e.actionIndex).toInt()}")
                if (!systems && fingerDown) touch(e, Wire.TOUCH_LESS)
            }
            MotionEvent.ACTION_UP -> {
                android.util.Log.i(Core.TAG, "shell: finger up at ${e.x.toInt()},${e.y.toInt()}")
                if (!systems && fingerDown) touch(e, Wire.TOUCH_UP)
                systems = false; fingerDown = false
            }
            MotionEvent.ACTION_CANCEL -> {
                // The system took the fingers away: its own gesture (the toolbar), or the pen coming near.
                android.util.Log.i(Core.TAG, "shell: the system cancelled a touch of ${e.pointerCount} finger(s) at y ${e.y.toInt()}")
                if (!systems && fingerDown) touch(e, Wire.TOUCH_CANCEL)
                if (e.pointerCount >= 2) { systemCovers("the system took two fingers"); onSystemGesture() }
                systems = false; fingerDown = false
            }
        }
        return true
    }

    override fun onHoverEvent(e: MotionEvent): Boolean {
        if (!isPen(e)) return true
        when (e.actionMasked) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> {
                uncover()
                removeCallbacks(leave)
                pen(e, Wire.PEN_HOVER)
            }
            MotionEvent.ACTION_HOVER_EXIT -> {
                // Either the pen left, or its tip is about to land (the down comes right after and
                // takes this back).
                leaveAt[0] = e.x; leaveAt[1] = e.y
                leaveEraser = e.getToolType(0) == MotionEvent.TOOL_TYPE_ERASER
                removeCallbacks(leave)
                postDelayed(leave, 40)
            }
        }
        return true
    }

    private fun sendLeave() {
        wire.pen(Wire.PEN_LEAVE, leaveEraser, 0, leaveAt[0], leaveAt[1], 0f, 0f, 0f, System.nanoTime())
        sink(wire)
    }

    companion object {
        /** The share of the screen's height, from the top, where a two-finger touch is the system's. */
        const val TOP_BAND = 0.125f
    }

    /** A sample's time in nanoseconds, on the clock the system stamps input with. */
    private object Times {
        // The public names came with Android 14; Android 11 has the same calls hidden under the old ones.
        private val event: Method? = find("getEventTimeNanos") ?: find("getEventTimeNano")
        private val historical: Method? = find("getHistoricalEventTimeNanos", Int::class.javaPrimitiveType!!)
            ?: find("getHistoricalEventTimeNano", Int::class.javaPrimitiveType!!)

        private fun find(name: String, vararg args: Class<*>): Method? =
            try { MotionEvent::class.java.getMethod(name, *args) } catch (_: Throwable) { null }

        fun of(e: MotionEvent, history: Int): Long {
            try {
                if (history < 0) { (event?.invoke(e) as? Long)?.let { return it } }
                else { (historical?.invoke(e, history) as? Long)?.let { return it } }
            } catch (_: Throwable) { }
            return (if (history < 0) e.eventTime else e.getHistoricalEventTime(history)) * 1_000_000L
        }
    }
}
