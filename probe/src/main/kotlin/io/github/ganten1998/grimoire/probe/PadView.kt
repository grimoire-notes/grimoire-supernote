package io.github.ganten1998.grimoire.probe

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.view.MotionEvent
import android.view.Surface
import android.view.View
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/**
 * The probe's drawing area. It records what the pen and fingers deliver, and can show ink two
 * ways for the camera test: through ordinary Android drawing, or through the e-ink driver's
 * region updates (fast binary while the pen moves, a gray settle when it lifts).
 *
 * Nothing reaches the driver unless the owner picked a driver mode or tapped a driver button.
 */
class PadView(context: Context, private val log: ProbeLog) : View(context) {
    /** CHILD: a separate native program draws the line from samples sent to it over a pipe. */
    enum class Ink { OFF, ANDROID, FAST, CHILD }

    var ink = Ink.OFF
    var logSamples = false
    var unbuffered = true
    var settle = true
    /**
     * Keep-warm: a tiny forced update every 150 ms while the pen hovers, so the panel is awake when
     * the tip lands. (Build 0.3 sent one at the start of a hover only; that is the moment the pen
     * lifts, too early to help the next stroke.)
     */
    var prewarm = false
    /** False draws plain white instead of the bitmap: what survives on the panel is the driver's. */
    var showBitmap = true
        set(value) { field = value; invalidate() }

    private var bitmap: Bitmap = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
    private var canvas = Canvas(bitmap)
    private var gray = 0L
    private var binary = 0L

    private val inkPaint = Paint().apply {
        color = Color.BLACK; isAntiAlias = false; style = Paint.Style.STROKE
        strokeWidth = INK_WIDTH.toFloat(); strokeCap = Paint.Cap.ROUND
    }
    private val fill = Paint().apply { isAntiAlias = false; style = Paint.Style.FILL }
    private val label = Paint().apply {
        color = Color.BLACK; isAntiAlias = false; isSubpixelText = false; isLinearText = false
        textSize = 30f
    }

    private var stroke: StrokeStats? = null
    private var hover: StrokeStats? = null
    private var lastX = 0f
    private var lastY = 0f
    private val dirty = Rect()
    private val strokeBounds = Rect()
    private var lastPresentMs = 0L
    private var presents = 0
    private var busy = 0
    private var fastFailed = 0
    private var presentNsMax = 0L
    private var presentNsSum = 0L
    private var firstPresentNs = -1L
    private var slowestAt = 0
    private var lastWarmMs = 0L
    private var warmCount = 0
    private var warmMaxUs = 0L
    private var newestSampleNs = 0L
    private val agesUs = ArrayList<Long>()
    private var child: Process? = null
    private var childIn: java.io.OutputStream? = null
    private val record = java.nio.ByteBuffer.allocate(24 * 64).order(java.nio.ByteOrder.LITTLE_ENDIAN)
    private var strokeNumber = 0

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        closeSessions()
        if (w <= 0 || h <= 0) return
        bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        bitmap.eraseColor(Color.WHITE)
        canvas = Canvas(bitmap)
        val at = IntArray(2); getLocationOnScreen(at)
        log.line("pad: ${w}x$h at screen (${at[0]},${at[1]})")
        // The sessions were for the old rectangle. Fast ink needs them again, or every update of the
        // next strokes is refused (the stall test of 2026-11-13 lost two of its four rounds to that,
        // when a button's new label moved the pad).
        if (ink == Ink.FAST) post { log.line("pad: sessions again for fast ink: gray=${openGray()} binary=${openBinary()}") }
    }

    override fun onDraw(c: Canvas) {
        if (showBitmap) c.drawBitmap(bitmap, 0f, 0f, null) else c.drawColor(Color.WHITE)
    }

    // ---- driver sessions ------------------------------------------------------------------

    private fun open(mode: Int): Long {
        val d = display ?: run { log.line("session: no display"); return 0 }
        if (d.rotation != Surface.ROTATION_0) {
            log.line("session: display rotation is ${d.rotation}, the probe only handles 0"); return 0
        }
        val at = IntArray(2); getLocationOnScreen(at)
        val handle = Native.open(bitmap, at[0], at[1], mode, Build.DISPLAY)
        if (handle == 0L) log.line("session mode $mode at (${at[0]},${at[1]}): FAILED: ${Native.lastError()}")
        else log.line("session mode $mode at (${at[0]},${at[1]}) ${bitmap.width}x${bitmap.height}: open")
        return handle
    }

    /** Opens the gray (mode 7) session; false when the driver or layout refuses. */
    fun openGray(): Boolean { if (gray == 0L) gray = open(Native.GRAY); return gray != 0L }

    /** Opens the fast binary (mode 9) session; false when the driver or layout refuses. */
    fun openBinary(): Boolean { if (binary == 0L) binary = open(Native.FAST_BINARY); return binary != 0L }

    fun closeSessions() {
        if (gray != 0L) { Native.close(gray); gray = 0 }
        if (binary != 0L) { Native.close(binary); binary = 0 }
    }

    val sessions: String get() = "gray=${if (gray != 0L) "open" else "closed"} binary=${if (binary != 0L) "open" else "closed"}"

    private fun result(code: Int): String = when (code) {
        Native.PRESENTED -> "PRESENTED"
        Native.UNCHANGED -> "UNCHANGED"
        Native.BUSY -> "BUSY"
        else -> "FAILED(${Native.lastError()})"
    }

    private fun present(handle: Long, r: Rect, force: Boolean): Int =
        Native.present(handle, bitmap, r.left, r.top, r.right, r.bottom, force)

    // ---- test patterns --------------------------------------------------------------------

    private fun ramp(top: Int, text: String): Rect {
        val step = min(60, (bitmap.width - 80) / 16)
        val r = Rect(40, top, 40 + step * 16, top + 200)
        fill.color = Color.WHITE
        canvas.drawRect(r, fill)
        for (i in 0 until 16) {
            // 0x00, 0x11 .. 0xff: the driver keeps the top four bits, so these are its 16 levels.
            val v = i * 17
            fill.color = Color.rgb(v, v, v)
            canvas.drawRect((r.left + i * step).toFloat(), r.top.toFloat(),
                (r.left + (i + 1) * step).toFloat(), (r.bottom - 50).toFloat(), fill)
        }
        canvas.drawText(text, r.left.toFloat(), (r.bottom - 12).toFloat(), label)
        return r
    }

    /** The 16 gray levels through the driver's gray region update (mode 7). */
    fun grayRampDriver(): String {
        val r = ramp(40, "driver mode 7: levels 0 to 15")
        if (!openGray()) return "gray ramp (driver): no gray session"
        return "gray ramp (driver mode 7) ${r.toShortString()}: ${result(present(gray, r, true))}"
    }

    /** The same 16 levels through ordinary Android drawing, to compare side by side. */
    fun grayRampAndroid(): String {
        val r = ramp(280, "Android drawing: same 16 levels")
        invalidate()
        return "gray ramp (Android drawing) ${r.toShortString()}: invalidated"
    }

    private fun binaryRect(): Rect = Rect(40, 520, min(1000, bitmap.width - 40), 720)

    /** Solid black, a 1 px checkerboard and 4 px stripes through fast binary (mode 9). */
    fun binaryPatch(): String {
        val r = binaryRect()
        val w = r.width(); val h = r.height()
        val px = IntArray(w * h)
        for (y in 0 until h) for (x in 0 until w) {
            val black = when {
                x < w / 3 -> true
                x < 2 * w / 3 -> (x + y) and 1 == 0
                else -> (y / 4) and 1 == 0
            }
            px[y * w + x] = if (black) Color.BLACK else Color.WHITE
        }
        bitmap.setPixels(px, 0, w, r.left, r.top, w, h)
        if (!openBinary()) return "binary patch: no fast binary session"
        return "binary patch (driver mode 9) ${r.toShortString()}: ${result(present(binary, r, true))}"
    }

    /** White over the binary patch, through fast binary again (the way its pixels must be removed). */
    fun binaryErase(): String {
        val r = binaryRect()
        fill.color = Color.WHITE
        canvas.drawRect(r, fill)
        if (!openBinary()) return "binary erase: no fast binary session"
        return "binary erase (driver mode 9) ${r.toShortString()}: ${result(present(binary, r, true))}"
    }

    // ---- the driver's rules, in ten squares ---------------------------------------------------

    private fun cell(i: Int): Rect {
        val col = i % 5
        val row = i / 5
        val left = 40 + col * 370
        val top = 60 + row * 330
        return Rect(left, top, left + 320, top + 200)
    }

    private fun fillCell(r: Rect, color: Int) {
        fill.color = color
        canvas.drawRect(r, fill)
    }

    private fun checkerCell(r: Rect) {
        val w = r.width(); val h = r.height()
        val px = IntArray(w * h) { i -> if (((i % w) + (i / w)) and 1 == 0) Color.BLACK else Color.WHITE }
        bitmap.setPixels(px, 0, w, r.left, r.top, w, h)
    }

    private fun rampCell(r: Rect) {
        val step = r.width() / 8
        for (i in 0 until 8) {
            val v = i * 36
            fill.color = Color.rgb(v, v, v)
            canvas.drawRect((r.left + i * step).toFloat(), r.top.toFloat(), (r.left + (i + 1) * step).toFloat(), r.bottom.toFloat(), fill)
        }
    }

    /**
     * Ten squares, each one sequence of two updates, to learn what the driver keeps and what
     * erases it. "fast" is the fast binary update (driver mode 9), "gray" the gray one (mode 7).
     * Top row: the second update 1.5 s after the first. Bottom row: at once, or a variant.
     * The log has each step's answer; the panel has the truth, for a photo.
     */
    fun matrix(): String {
        if (!openGray() || !openBinary()) return "matrix: the driver sessions did not open"
        val names = listOf(
            "A1 fast black, then gray white", "A2 fast black, then fast white", "A3 fast black, then gray ramp",
            "A4 gray black, then gray white", "A5 fast dots, then gray mid",
            "B1 fast black + gray white at once", "B2 fast black + fast white at once", "B3 gray black, then fast white",
            "B4 gray black + gray white at once", "B5 fast black, left alone")
        // A clean start: white through both, then the labels in gray.
        bitmap.eraseColor(Color.WHITE)
        val all = Rect(0, 0, bitmap.width, bitmap.height)
        log.line("matrix: clear fast=${result(present(binary, all, true))} gray=${result(present(gray, all, true))}")
        label.textSize = 24f
        for (i in 0 until 10) { val r = cell(i); canvas.drawText(names[i], r.left.toFloat(), (r.bottom + 34).toFloat(), label) }
        label.textSize = 30f
        val labels = Rect(0, 0, bitmap.width, 760)
        postDelayed({
            log.line("matrix: labels gray=${result(present(gray, labels, true))}")
        }, 700)
        // First updates.
        postDelayed({
            val out = StringBuilder("matrix step 1:")
            for (i in listOf(0, 1, 2, 9)) { val r = cell(i); fillCell(r, Color.BLACK); out.append(" ${names[i].take(2)}=${result(present(binary, r, true))}") }
            run { val r = cell(3); fillCell(r, Color.BLACK); out.append(" A4=${result(present(gray, r, true))}") }
            run { val r = cell(4); checkerCell(r); out.append(" A5=${result(present(binary, r, true))}") }
            run { val r = cell(7); fillCell(r, Color.BLACK); out.append(" B3=${result(present(gray, r, true))}") }
            // The "at once" squares: the second update straight after the first's call returns.
            run { val r = cell(5); fillCell(r, Color.BLACK); val a = present(binary, r, true)
                fillCell(r, Color.WHITE); val b = present(gray, r, true); out.append(" B1=${result(a)}/${result(b)}") }
            run { val r = cell(6); fillCell(r, Color.BLACK); val a = present(binary, r, true)
                fillCell(r, Color.WHITE); val b = present(binary, r, true); out.append(" B2=${result(a)}/${result(b)}") }
            run { val r = cell(8); fillCell(r, Color.BLACK); val a = present(gray, r, true)
                fillCell(r, Color.WHITE); val b = present(gray, r, true); out.append(" B4=${result(a)}/${result(b)}") }
            log.line(out.toString()); log.flush()
        }, 2200)
        // Second updates, 1.5 s later.
        postDelayed({
            val out = StringBuilder("matrix step 2:")
            run { val r = cell(0); fillCell(r, Color.WHITE); out.append(" A1=${result(present(gray, r, true))}") }
            run { val r = cell(1); fillCell(r, Color.WHITE); out.append(" A2=${result(present(binary, r, true))}") }
            run { val r = cell(2); rampCell(r); out.append(" A3=${result(present(gray, r, true))}") }
            run { val r = cell(3); fillCell(r, Color.WHITE); out.append(" A4=${result(present(gray, r, true))}") }
            run { val r = cell(4); fillCell(r, Color.rgb(136, 136, 136)); out.append(" A5=${result(present(gray, r, true))}") }
            run { val r = cell(7); fillCell(r, Color.WHITE); out.append(" B3=${result(present(binary, r, true))}") }
            log.line(out.toString())
            log.line("matrix: done. What the app last asked for: A1 white, A2 white, A3 ramp, A4 white, A5 mid gray, " +
                "B1 white, B2 white, B3 white, B4 white, B5 black")
            log.flush()
        }, 3700)
        return "matrix: started (about 4 s)"
    }

    /**
     * The flash tests' picture: drawn through the driver only, over an Android layer that is plain
     * white. A ramp of the 16 grays, four squares (two stay black, two are turned white again, the
     * places a ghost would show) and a title. Complete 4.2 s after the call; `extra` adds to it
     * before it goes out, down to `bottom`. No button is touched afterwards: a tap is an Android
     * frame, and an Android frame replaces the driver's grays.
     */
    private fun picture(tag: String, title: String, bottom: Int = 800, extra: () -> Unit = {}) {
        val all = Rect(0, 0, bitmap.width, bitmap.height)
        val s = listOf(cell(5), cell(6), cell(7), cell(8))
        val names = listOf("S1 gray black, stays", "S2 gray black, then gray white",
            "S3 fast black, then gray white", "S4 fast black, stays")
        // The layer first: plain white, and time for that frame to reach the panel.
        postDelayed({
            bitmap.eraseColor(Color.WHITE)
            showBitmap = false
        }, 700)
        postDelayed({
            log.line("$tag: clear fast=${result(present(binary, all, true))} gray=${result(present(gray, all, true))}")
        }, 1500)
        postDelayed({
            ramp(40, "driver mode 7: levels 0 to 15")
            label.textSize = 24f
            for (i in 0 until 4) canvas.drawText(names[i], s[i].left.toFloat(), (s[i].bottom + 34).toFloat(), label)
            label.textSize = 34f
            canvas.drawText(title, 40f, 700f, label)
            canvas.drawText("Under this picture the Android layer is plain white.", 40f, 750f, label)
            label.textSize = 30f
            fillCell(s[0], Color.BLACK); fillCell(s[1], Color.BLACK)
            extra()
            val a = present(gray, Rect(0, 0, bitmap.width, min(bottom, bitmap.height)), true)
            fillCell(s[2], Color.BLACK); fillCell(s[3], Color.BLACK)
            val b = present(binary, s[2], true); val c = present(binary, s[3], true)
            log.line("$tag step 1: picture gray=${result(a)} S3 fast=${result(b)} S4 fast=${result(c)}")
        }, 2400)
        postDelayed({
            fillCell(s[1], Color.WHITE); val a = present(gray, s[1], true)
            fillCell(s[2], Color.WHITE); val b = present(gray, s[2], true)
            log.line("$tag step 2: S2 gray white=${result(a)} S3 gray white=${result(b)}; the picture is done")
            log.flush()
        }, 4200)
    }

    /**
     * The picture, and then (variants A and B) the firmware's own screen refresh, 3 s later. What
     * it answers: does that refresh flash, does it keep the driver's picture (or bring back the
     * layer's white), and are the two "ghost" squares clean after it. Variant P draws the picture
     * and stops, for the "before" photo.
     */
    fun refreshTest(variant: Char, refresh: (Boolean) -> String): String {
        if (!openGray() || !openBinary()) return "refresh test: the driver sessions did not open"
        picture("refresh test $variant", when (variant) {
            'A' -> "Refresh test A: the firmware's refresh, no data, 3 s after this picture"
            'B' -> "Refresh test B: the firmware's refresh, with data, 3 s after this picture"
            else -> "Refresh test P: the picture alone (for the photo before)"
        })
        if (variant != 'P') postDelayed({
            log.line("refresh test $variant: ${refresh(variant == 'B')}")
            log.flush()
        }, 7200)
        return "refresh test $variant: started (about ${if (variant == 'P') 4 else 8} s); do not touch the screen until it is over"
    }

    /**
     * When does the firmware's refresh ("no data") come, and does it come by itself? The picture,
     * the refresh asked for 3 s later, then one small square a second through the driver (ten of
     * them), four quiet seconds, and at last one frame of ordinary Android drawing (`androidFrame`,
     * announced by a bar just before). Read off the panel: the flash came at square N, in the quiet
     * after them, or only with the Android frame.
     */
    fun timedRefreshTest(refresh: () -> String, androidFrame: () -> Unit): String {
        if (!openGray() || !openBinary()) return "timed refresh: the driver sessions did not open"
        picture("timed refresh", "Timed refresh: asked for 3 s after this picture. Count the squares.", 1000) {
            label.textSize = 24f
            canvas.drawText("One square a second from the moment the refresh was asked for (ten in all).", 40f, 880f, label)
            label.textSize = 30f
        }
        postDelayed({ log.line("timed refresh: ${refresh()}"); log.flush() }, 7200)
        for (k in 1..10) postDelayed({
            val r = Rect(40 + (k - 1) * 70, 790, 80 + (k - 1) * 70, 830)
            fillCell(r, Color.BLACK)
            val a = present(binary, r, true)
            if (a != Native.PRESENTED) log.line("timed refresh: square $k ${result(a)}")
        }, 7200L + k * 1000L)
        postDelayed({
            val r = Rect(40, 910, bitmap.width - 40, 990)
            fillCell(r, Color.BLACK)
            fill.color = Color.WHITE
            canvas.drawRect((r.left + 6).toFloat(), (r.top + 6).toFloat(), (r.right - 6).toFloat(), (r.bottom - 6).toFloat(), fill)
            canvas.drawText("Now: one frame of Android drawing (the log above changes).", (r.left + 24).toFloat(), (r.bottom - 26).toFloat(), label)
            log.line("timed refresh: the bar gray=${result(present(gray, r, true))}; an Android frame follows")
            log.flush()
        }, 21200)
        postDelayed({ androidFrame() }, 21700)
        return "timed refresh: started (about 22 s); do not touch the screen until the bar at the end"
    }

    /**
     * A flash from the driver itself: the top part of the picture sent again as one region update
     * with driver mode `mode` (the firmware's own tables name 2 the full gray update, the kind
     * that flashes; the vendored core only ever sends 7 and 9). Below a line, a second ramp that
     * the request does not cover. Read off the panel: did it flash, at once, only above the line,
     * and are the picture and its tones as before.
     */
    fun driverFlashTest(mode: Int): String {
        if (!openGray() || !openBinary()) return "driver flash: the driver sessions did not open"
        val edge = 800
        picture("driver flash (mode $mode)", "Driver flash: mode $mode over the part above the line, 3 s after this picture", 1160) {
            fillCell(Rect(0, edge, bitmap.width, edge + 4), Color.BLACK)
            label.textSize = 24f
            canvas.drawText("Below the line: not in the request. This part must not flash or change.", 40f, (edge + 50).toFloat(), label)
            label.textSize = 30f
            ramp(edge + 90, "driver mode 7 again, outside the request")
        }
        postDelayed({
            val at = IntArray(2); getLocationOnScreen(at)
            val code = Native.rawUpdate(bitmap, at[0], at[1], 0, 0, bitmap.width, edge, mode, 0, Build.DISPLAY)
            log.line("driver flash: mode $mode over (0,0)-(${bitmap.width},$edge): " +
                if (code == 0) "the driver took it" else "refused, errno $code (${Native.strerror(code)})")
            log.flush()
        }, 7200)
        return "driver flash (mode $mode): started (about 8 s); do not touch the screen until it is over"
    }

    /** The app's own layer redrawn now (what "Full frame" flashes is this). */
    fun redrawLayer() { invalidate() }

    // ---- the child process ----------------------------------------------------------------

    /** Starts the child program over the pad's rectangle; its lines come back into the log. */
    fun startChild(): Boolean {
        stopChild()
        closeSessions()
        val d = display ?: return false
        if (d.rotation != Surface.ROTATION_0) { log.line("child: display rotation is ${d.rotation}, expected 0"); return false }
        val at = IntArray(2); getLocationOnScreen(at)
        val program = java.io.File(context.applicationInfo.nativeLibraryDir, "libinkchild.so")
        return try {
            val p = ProcessBuilder(program.path, at[0].toString(), at[1].toString(), bitmap.width.toString(),
                bitmap.height.toString(), Build.DISPLAY).redirectErrorStream(true).start()
            child = p
            childIn = p.outputStream
            Thread({
                try { p.inputStream.bufferedReader().forEachLine { log.line(it); log.flush() } } catch (_: Throwable) { }
                log.line("child: output closed, exit code ${try { p.waitFor() } catch (_: Throwable) { -1 }}"); log.flush()
            }, "inkchild-output").start()
            log.line("child: started ${program.name} for ${bitmap.width}x${bitmap.height} at (${at[0]},${at[1]})")
            true
        } catch (t: Throwable) {
            log.line("child: start FAILED: ${t.javaClass.simpleName}: ${t.message}")
            child = null; childIn = null
            false
        }
    }

    fun stopChild() {
        val p = child ?: return
        try { writeRecord(5, 0f, 0f, 0f, 0L, true); flushRecords() } catch (_: Throwable) { }
        try { childIn?.close() } catch (_: Throwable) { }
        child = null; childIn = null
        // It leaves by itself when its input closes; make sure of it a little later.
        postDelayed({ try { p.destroy() } catch (_: Throwable) { } }, 500)
    }

    private fun writeRecord(kind: Int, x: Float, y: Float, pressure: Float, timeNs: Long, last: Boolean) {
        if (record.remaining() < 24) flushRecords()
        record.putInt(if (last) kind or 0x100 else kind).putFloat(x).putFloat(y).putFloat(pressure).putLong(timeNs)
    }

    private fun flushRecords() {
        val out = childIn ?: run { record.clear(); return }
        try { out.write(record.array(), 0, record.position()); out.flush() }
        catch (t: Throwable) { log.line("child: write failed: ${t.message}"); childIn = null }
        record.clear()
    }

    /** One input event's samples to the child, in one write. */
    private fun sendToChild(e: MotionEvent) {
        val action = e.actionMasked
        val kind = when (action) {
            MotionEvent.ACTION_DOWN -> 1
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> 3
            else -> 2
        }
        for (h in 0 until e.historySize)
            writeRecord(2, e.getHistoricalX(h), e.getHistoricalY(h), e.getHistoricalPressure(h), Events.timeNs(e, h), false)
        writeRecord(kind, e.x, e.y, e.pressure, Events.timeNs(e, -1), true)
        flushRecords()
    }

    /** White everywhere: through each open session first, then through Android. */
    fun clear(): String {
        bitmap.eraseColor(Color.WHITE)
        if (child != null) { writeRecord(4, 0f, 0f, 0f, 0L, true); flushRecords() }
        val all = Rect(0, 0, bitmap.width, bitmap.height)
        var note = "clear:"
        if (binary != 0L) note += " mode9=" + result(present(binary, all, true))
        if (gray != 0L) note += " mode7=" + result(present(gray, all, true))
        invalidate()
        return "$note android=invalidated"
    }

    // ---- input ----------------------------------------------------------------------------

    private fun isPen(e: MotionEvent): Boolean {
        val t = e.getToolType(0)
        return t == MotionEvent.TOOL_TYPE_STYLUS || t == MotionEvent.TOOL_TYPE_ERASER
    }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        val action = e.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            if (unbuffered) requestUnbufferedDispatch(e)
            strokeNumber++
            stroke = StrokeStats("stroke $strokeNumber")
            presents = 0; busy = 0; fastFailed = 0; presentNsMax = 0; presentNsSum = 0; firstPresentNs = -1
            agesUs.clear(); slowestAt = 0
            dirty.setEmpty(); strokeBounds.setEmpty()
            lastX = e.x; lastY = e.y
        }
        // The first and last events of a contact, and anything unusual, are recorded in full.
        if (action != MotionEvent.ACTION_MOVE) log.line("EV " + Events.describe(e))
        else if (logSamples) log.quiet("EV " + Events.describe(e))

        val s = stroke
        if (s != null) {
            s.event(e)
            val pen = isPen(e)
            if (pen && ink == Ink.CHILD) sendToChild(e)
            newestSampleNs = Events.timeNs(e, -1)
            for (h in 0 until e.historySize) {
                val t = Events.timeNs(e, h)
                val p = e.getHistoricalPressure(h)
                val tilt = e.getHistoricalAxisValue(MotionEvent.AXIS_TILT, h)
                val orient = e.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, h)
                val dist = e.getHistoricalAxisValue(MotionEvent.AXIS_DISTANCE, h)
                s.sample(t, p, tilt, orient, dist)
                if (logSamples) log.quiet("S $t ${e.getHistoricalX(h)} ${e.getHistoricalY(h)} $p $tilt $orient $dist h")
                if (pen) inkTo(e.getHistoricalX(h), e.getHistoricalY(h))
            }
            val t = Events.timeNs(e, -1)
            s.sample(t, e.pressure, e.getAxisValue(MotionEvent.AXIS_TILT),
                e.getAxisValue(MotionEvent.AXIS_ORIENTATION), e.getAxisValue(MotionEvent.AXIS_DISTANCE))
            if (logSamples) log.quiet("S $t ${e.x} ${e.y} ${e.pressure} ${e.getAxisValue(MotionEvent.AXIS_TILT)} " +
                "${e.getAxisValue(MotionEvent.AXIS_ORIENTATION)} ${e.getAxisValue(MotionEvent.AXIS_DISTANCE)}")
            if (pen) { inkTo(e.x, e.y); showInk(false) }
        }

        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            val done = stroke
            stroke = null
            if (done != null) finishStroke(done, 0)
        }
        return true
    }

    override fun onHoverEvent(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_HOVER_ENTER -> {
                hover = StrokeStats("hover")
                log.line("EV " + Events.describe(e))
            }
            MotionEvent.ACTION_HOVER_EXIT -> log.line("EV " + Events.describe(e))
            else -> if (logSamples) log.quiet("EV " + Events.describe(e))
        }
        val h = hover
        if (h != null) {
            h.event(e)
            for (i in 0 until e.historySize) h.sample(Events.timeNs(e, i), e.getHistoricalPressure(i),
                e.getHistoricalAxisValue(MotionEvent.AXIS_TILT, i),
                e.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, i),
                e.getHistoricalAxisValue(MotionEvent.AXIS_DISTANCE, i))
            h.sample(Events.timeNs(e, -1), e.pressure, e.getAxisValue(MotionEvent.AXIS_TILT),
                e.getAxisValue(MotionEvent.AXIS_ORIENTATION), e.getAxisValue(MotionEvent.AXIS_DISTANCE))
        }
        if (e.actionMasked == MotionEvent.ACTION_HOVER_EXIT) {
            if (warmCount > 0) log.line("keep-warm during this hover: updates=$warmCount max_us=$warmMaxUs")
            warmCount = 0; warmMaxUs = 0
        } else keepWarm()
        if (e.actionMasked == MotionEvent.ACTION_HOVER_EXIT && h != null) {
            log.line(h.summary()); hover = null; log.flush()
        }
        return true
    }

    /** Two white pixels in the pad's far corner, sent although unchanged: nothing to see. */
    private fun keepWarm() {
        if (!prewarm) return
        val now = SystemClock.uptimeMillis()
        if (now - lastWarmMs < WARM_GAP_MS) return
        lastWarmMs = now
        if (ink == Ink.FAST && binary != 0L && bitmap.width > 4 && bitmap.height > 4) {
            val corner = Rect(bitmap.width - 2, bitmap.height - 2, bitmap.width, bitmap.height)
            val t0 = System.nanoTime()
            present(binary, corner, true)
            val took = (System.nanoTime() - t0) / 1000
            warmCount++
            if (took > warmMaxUs) warmMaxUs = took
        } else if (ink == Ink.CHILD && child != null) {
            writeRecord(6, 0f, 0f, 0f, 0L, true); flushRecords()
            warmCount++
        }
    }

    override fun onGenericMotionEvent(e: MotionEvent): Boolean {
        // Button presses while hovering, scrolls and anything else that is not a touch or a hover.
        log.line("GEN " + Events.describe(e))
        return super.onGenericMotionEvent(e)
    }

    // ---- ink ------------------------------------------------------------------------------

    private fun inkTo(x: Float, y: Float) {
        if (ink == Ink.OFF || ink == Ink.CHILD) { lastX = x; lastY = y; return }
        if (x == lastX && y == lastY) canvas.drawPoint(x, y, inkPaint)
        else canvas.drawLine(lastX, lastY, x, y, inkPaint)
        val m = INK_WIDTH / 2 + 2
        dirty.union(floor(min(lastX, x)).toInt() - m, floor(min(lastY, y)).toInt() - m,
            ceil(max(lastX, x)).toInt() + m, ceil(max(lastY, y)).toInt() + m)
        lastX = x; lastY = y
    }

    /** Shows what inkTo drew since the last call. Fast ink keeps what the driver could not take yet. */
    private fun showInk(force: Boolean) {
        if (dirty.isEmpty) return
        if (!dirty.intersect(0, 0, bitmap.width, bitmap.height)) { dirty.setEmpty(); return }
        when (ink) {
            Ink.OFF, Ink.CHILD -> dirty.setEmpty()
            Ink.ANDROID -> { strokeBounds.union(dirty); dirty.setEmpty(); invalidate() }
            Ink.FAST -> {
                val now = SystemClock.uptimeMillis()
                // The reference app's pace: at most one request per 8 ms, never a sleep on the pen's thread.
                if (!force && now - lastPresentMs < MIN_PRESENT_GAP_MS) return
                val t0 = System.nanoTime()
                val r = present(binary, dirty, false)
                val took = System.nanoTime() - t0
                if (presents == 0) firstPresentNs = took
                presents++
                presentNsSum += took
                if (took > presentNsMax) { presentNsMax = took; slowestAt = presents }
                when (r) {
                    Native.PRESENTED, Native.UNCHANGED -> {
                        // How old the newest sample in this request is now that the driver has it.
                        agesUs.add((System.nanoTime() - newestSampleNs) / 1000)
                        strokeBounds.union(dirty); dirty.setEmpty(); lastPresentMs = now
                    }
                    Native.BUSY -> busy++
                    else -> {
                        // Refused (gray pixels under the pen, or the driver said no): show it the gray way.
                        if (fastFailed == 0) log.line("fast binary present refused: ${Native.lastError()}")
                        fastFailed++
                        if (gray != 0L) present(gray, dirty, false)
                        strokeBounds.union(dirty); dirty.setEmpty(); lastPresentMs = now
                    }
                }
            }
        }
    }

    private fun finishStroke(done: StrokeStats, attempt: Int) {
        if (ink == Ink.FAST) {
            showInk(true)
            // A busy queue at pen-up: try again shortly, off the input path.
            if (!dirty.isEmpty && attempt < 60) { postDelayed({ finishStroke(done, attempt + 1) }, 8); return }
        } else showInk(true)
        var note = done.summary() + " ink=$ink"
        if (ink == Ink.FAST) {
            note += " presents=$presents busy=$busy refused=$fastFailed leftover=${!dirty.isEmpty} " +
                "present_us[first/avg/max]=${firstPresentNs / 1000}/${if (presents > 0) presentNsSum / presents / 1000 else 0}/${presentNsMax / 1000} slowest=#$slowestAt"
            agesUs.sort()
            if (agesUs.isNotEmpty()) note += " age_at_present_us[min/med/p95/max]=${agesUs[0]}/${agesUs[agesUs.size / 2]}/" +
                "${agesUs[(agesUs.size * 95 / 100).coerceAtMost(agesUs.size - 1)]}/${agesUs[agesUs.size - 1]}"
            if (settle && gray != 0L && !strokeBounds.isEmpty) {
                val r = present(gray, strokeBounds, true)
                note += " settle(mode7 ${strokeBounds.toShortString()})=${result(r)}"
            }
        }
        log.line(note)
        log.flush()
    }

    companion object {
        private const val INK_WIDTH = 4
        private const val MIN_PRESENT_GAP_MS = 8L
        private const val WARM_GAP_MS = 150L
    }
}
