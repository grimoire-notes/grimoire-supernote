package io.github.ganten1998.grimoire.shell

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.graphics.Point
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.BatteryManager
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.util.DisplayMetrics
import android.util.Log
import android.view.Gravity
import android.view.InputDevice
import android.view.KeyEvent
import android.view.OrientationEventListener
import android.view.Surface
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import java.io.File

/**
 * The shell: a full-screen window around Grimoire's own program. It asks once for the files
 * permission the notebooks' folder needs, starts the program over its own rectangle of the panel,
 * forwards input and the screen's coming and going, and leaves when the program leaves.
 */
class ShellActivity : Activity(), Core.Listener {
    private lateinit var frame: FrameLayout
    private lateinit var screen: ScreenView
    private lateinit var core: Core
    private var notice: View? = null
    private val wire = Wire()
    private var started = false
    private var driver = true
    private var w = 0
    private var h = 0

    private val root: File get() = File(Environment.getExternalStorageDirectory(), "Document/Grimoire")
    private val screenFile: File get() = File(cacheDir, "screen.ink")

    private val battery = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
            val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
            val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
            val charging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL
            if (core.running) { wire.battery(if (level < 0 || scale <= 0) -1 else level * 100 / scale, charging); core.send(wire) }
        }
    }

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        core = Core(this, this)
        screen = ScreenView(this, { if (core.running) core.send(it) else it.clear() }) {
            // The system's toolbar is on its way: what shows under it is this layer.
            Log.i(Core.TAG, "shell: two fingers from the top (the system's gesture)")
            syncLayer()
        }
        frame = FrameLayout(this).apply { setBackgroundColor(Color.WHITE) }
        frame.addView(screen, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        setContentView(frame)
        fullScreen()
    }

    @Suppress("DEPRECATION")
    private fun fullScreen() {
        window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
            View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) fullScreen()
        // Something of the system's is coming over the app or has just gone (its toolbar, a
        // dialog): what the panel shows under and after it is this layer, so make it current.
        Log.i(Core.TAG, "shell: window focus $hasFocus")
        if (!hasFocus) {
            // (the tablet's toolbar: the finger that pulled it is the system's now)
            screen.systemTookOver()
            syncLayer()
            lostFocus = true
        } else if (lostFocus && core.running) {
            // The system's window is gone and has left its traces, and its own rendering of this
            // layer: the core's platform draws the whole picture again through the driver.
            lostFocus = false
            screen.systemGaveBack()
        } else syncLayer()
    }
    private var lostFocus = false

    /**
     * Redraws the shell's layer from the core's screen, if the core has drawn since the last time.
     * Only at the moments the layer is about to be shown (the system's toolbar, a focus change, a
     * wake): a redraw of it is a second update of pixels the core already drew, which shows as a
     * flicker of fresh ink, so it never happens just because the core drew.
     */
    private fun syncLayer() {
        if (!behind) return
        behind = false
        screen.invalidate()
    }
    /** The core drew through the driver since the layer was last redrawn. */
    private var behind = true

    override fun onResume() {
        super.onResume()
        if (!Environment.isExternalStorageManager()) { askForFiles(); return }
        clearNotice()
        syncLayer()
        if (!started) {
            // (after the first layout: the program needs the view's place on the panel)
            screen.post { start() }
        } else if (core.running) {
            wire.life(Wire.LIFE_RESUME); core.send(wire)
        }
        watchTurn(true)
    }

    // ---- how the tablet is held ---------------------------------------------------------------------

    /**
     * The window stays upright (the manifest locks it): the panel, the driver's rectangle and the
     * system's own gestures all are. What turns is the core's screen, which it lays out for the way
     * the tablet is held when its own setting says to follow that. The shell only reports it, from
     * the system's sensor: quarter turns clockwise, as the core counts them.
     */
    private var turnSensor: OrientationEventListener? = null
    /** What the core was last told, -1 for nothing yet. */
    private var turn = -1
    private var turnSaid = false
    private var turns = 0

    private fun watchTurn(on: Boolean) {
        if (!on) { turnSensor?.disable(); return }
        val sensor = turnSensor ?: object : OrientationEventListener(this) {
            override fun onOrientationChanged(degrees: Int) {
                // (lying flat the sensor cannot tell: it stays as it was)
                if (degrees == ORIENTATION_UNKNOWN || !core.running) return
                val quarter = ((degrees + 45) / 90) % 4
                // A new quarter only well inside it, so a tablet held between two does not flip back and forth.
                val off = (degrees - quarter * 90 + 360) % 360
                if (quarter == turn || minOf(off, 360 - off) > TURN_WITHIN) return
                turn = quarter
                if (turns++ < 40) core.note("shell: the tablet is held $quarter quarter(s) clockwise (the sensor says $degrees degrees)")
                wire.turn(quarter); core.send(wire)
            }
        }.also { turnSensor = it }
        if (sensor.canDetectOrientation()) sensor.enable()
        else if (!turnSaid && core.running) { turnSaid = true; core.note("shell: no rotation sensor: the screen stays upright") }
    }

    override fun onPause() {
        watchTurn(false)
        screen.removeCallbacks(flash)
        if (core.running) { wire.life(Wire.LIFE_PAUSE); core.send(wire) }
        super.onPause()
    }

    override fun onDestroy() {
        watchTurn(false)
        try { unregisterReceiver(battery) } catch (_: Throwable) { }
        core.stop(wire)
        screen.detach()
        super.onDestroy()
    }

    private fun start() {
        if (started || isFinishing) return
        @Suppress("DEPRECATION") val display = windowManager.defaultDisplay
        val at = IntArray(2); screen.getLocationOnScreen(at)
        val metrics = DisplayMetrics(); @Suppress("DEPRECATION") display.getRealMetrics(metrics)
        val real = Point(); @Suppress("DEPRECATION") display.getRealSize(real)
        if (display.rotation != Surface.ROTATION_0 || screen.width <= 0 || screen.height <= 0) {
            say("Grimoire needs the screen upright to start (rotation ${display.rotation}, view ${screen.width}x${screen.height}).", null)
            return
        }
        try { root.mkdirs() } catch (_: Throwable) { }
        if (!root.isDirectory) { say("The notebooks' folder could not be made:\n$root", null); return }
        w = screen.width; h = screen.height
        Log.i(Core.TAG, "view ${w}x$h at (${at[0]},${at[1]}) of a ${real.x}x${real.y} screen, ${metrics.densityDpi} dpi")
        started = core.start(at[0], at[1], w, h, metrics.densityDpi, root, screenFile)
        if (!started) { say("Grimoire's program could not be started.", "Try again") ; return }
        try { registerReceiver(battery, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) } catch (_: Throwable) { }
    }

    // ---- the core's words -------------------------------------------------------------------

    override fun onReady(w: Int, h: Int) {
        screen.attach(screenFile, w, h)
        // A program just started knows nothing of how the tablet is held: the next reading tells it.
        turn = -1
        watchTurn(true)
    }

    override fun onDamage(r: Rect) {
        // Only without the driver: the shell is the one that draws.
        driver = false
        screen.invalidate()
    }

    override fun onRefresh() {
        // Only without the driver. (The firmware's own full-frame flash was tried for this and
        // dropped: it redraws through the system's path, which renders grays in other tones.)
        if (!driver) screen.invalidate()
    }

    override fun onChanged() {
        // The core drew through the driver: the layer is behind until it is next needed (syncLayer).
        behind = true
    }

    override fun onFlash() {
        // One flash for a burst of redraws (pages turned quickly), a moment after the last of them,
        // so the gray update it is for is on the panel first.
        screen.removeCallbacks(flash)
        screen.postDelayed(flash, FLASH_AFTER_MS)
    }

    /**
     * The firmware's own screen refresh, "without data": it drives the panel again as it stands. The
     * driver's gray updates never flash, so pale ghosts of earlier pictures build up; this wipes
     * them. On the owner's tablet (the probe's refresh test, 2026-11-12) it flashed, late, with the
     * driver's picture and its tones on the panel after it; the same call "with data" put the
     * shell's layer there instead, which is why that one is not used. Found by name, since the
     * service is the firmware's own: where it is missing or refuses, nothing happens.
     */
    private val flash = Runnable {
        if (flashRefused || !core.running || !hasWindowFocus() || lostFocus) return@Runnable
        try {
            val eink = getSystemService("eink")
            if (eink == null) { flashRefused = true; core.note("shell: no 'eink' service, so no flash"); return@Runnable }
            eink.javaClass.getMethod("screenRefresh", Boolean::class.javaPrimitiveType, Int::class.javaPrimitiveType)
                .invoke(eink, false, 1)
            flashes++
            if (flashes <= 3 || flashes % 50 == 0) core.note("shell: asked the firmware for a flash (#$flashes)")
        } catch (t: Throwable) {
            flashRefused = true
            core.note("shell: the firmware's screen refresh is not there: $t cause=${t.cause}")
        }
    }
    private var flashes = 0
    private var flashRefused = false

    override fun onExit(status: Int) {
        started = false
        screen.removeCallbacks(flash)
        if (status == 0) { finish(); return }
        val tail = try { core.logFile.readLines().takeLast(12).joinToString("\n") } catch (_: Throwable) { "" }
        say("Grimoire stopped (status $status).\n\n$tail", "Start again")
    }

    // ---- plain notices (the files permission, a failed start) --------------------------------------

    private fun clearNotice() { notice?.let { frame.removeView(it) }; notice = null }

    private fun say(text: String, action: String?, onTap: (() -> Unit)? = null) {
        clearNotice()
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER; setBackgroundColor(Color.WHITE)
            setPadding(120, 120, 120, 120)
        }
        box.addView(TextView(this).apply {
            this.text = text; textSize = 18f; setTextColor(Color.BLACK); typeface = Typeface.MONOSPACE
        }, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        if (action != null) {
            box.addView(Button(this).apply {
                this.text = action; isAllCaps = false; textSize = 18f; setTextColor(Color.BLACK); stateListAnimator = null
                background = GradientDrawable().apply { setColor(Color.WHITE); setStroke(4, Color.BLACK) }
                setPadding(60, 40, 60, 40)
                setOnClickListener { if (onTap != null) onTap() else { clearNotice(); screen.post { start() } } }
            }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = 80 })
        }
        notice = box
        frame.addView(box, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
    }

    private fun askForFiles() {
        say("Grimoire keeps its notebooks in Document/Grimoire, where the Files app and USB can see them.\n\n" +
            "For that it needs the \"all files access\" permission. Turn it on for Grimoire on the next page, then come back.",
            "Open the permission page") {
            try {
                startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")))
            } catch (_: Throwable) {
                try { startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)) } catch (_: Throwable) { }
            }
        }
    }

    private companion object {
        /** From the core's last word for a flash to the call (ms). */
        const val FLASH_AFTER_MS = 300L
        /** A quarter turn counts within this many degrees of its middle. */
        const val TURN_WITHIN = 30
    }

    // ---- keys ---------------------------------------------------------------------------------------

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (core.running && (event.action == KeyEvent.ACTION_DOWN || event.action == KeyEvent.ACTION_UP)) {
            // (the tablet's side strip is an input device of its own, "ratta-slide" on the owner's)
            val from = when {
                event.device?.name?.contains("slide", ignoreCase = true) == true -> Wire.FROM_STRIP
                event.source and InputDevice.SOURCE_GAMEPAD == InputDevice.SOURCE_GAMEPAD -> Wire.FROM_CONTROLLER
                else -> Wire.FROM_KEYBOARD
            }
            wire.key(event.action == KeyEvent.ACTION_DOWN, from, event.repeatCount, event.keyCode, event.scanCode,
                event.eventTime * 1_000_000L)
            core.send(wire)
        }
        return super.dispatchKeyEvent(event)
    }
}
