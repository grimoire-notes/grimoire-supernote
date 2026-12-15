package io.github.ganten1998.grimoire.shell

import android.app.Activity
import android.bluetooth.BluetoothAdapter
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.graphics.Point
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.hardware.input.InputManager
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.SystemClock
import android.provider.Settings
import android.util.DisplayMetrics
import android.util.Log
import android.view.Gravity
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.OrientationEventListener
import android.view.Surface
import android.view.View
import android.view.WindowManager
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

    /**
     * The system's USB state: a computer has connected and configured the tablet ("connected" and
     * "configured"), so it can read the notebooks' folder (MTP, adb), and the log's copies there follow
     * the log meanwhile (Core.host). Not the battery's EXTRA_PLUGGED: a wall charger is plugged in too,
     * and a computer can come there as AC as well as USB.
     */
    private val usb = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            core.host(intent.getBooleanExtra("connected", false) && intent.getBooleanExtra("configured", false))
        }
    }

    // Wi-Fi and Bluetooth are the system's here: the status bar shows whether each is on, as the
    // system last said (Wire.RADIOS; RADIO_UNKNOWN until it says, and the bar then leaves it out).
    private var wifiOn = Wire.RADIO_UNKNOWN
    private var bluetoothOn = Wire.RADIO_UNKNOWN

    private val radios = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                WifiManager.WIFI_STATE_CHANGED_ACTION -> wifiOn = when (intent.getIntExtra(WifiManager.EXTRA_WIFI_STATE, -1)) {
                    WifiManager.WIFI_STATE_ENABLED -> Wire.RADIO_ON
                    WifiManager.WIFI_STATE_DISABLED -> Wire.RADIO_OFF
                    else -> return // (on its way on or off: the end says)
                }
                BluetoothAdapter.ACTION_STATE_CHANGED -> bluetoothOn = when (intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, -1)) {
                    BluetoothAdapter.STATE_ON -> Wire.RADIO_ON
                    BluetoothAdapter.STATE_OFF -> Wire.RADIO_OFF
                    else -> return
                }
                else -> return
            }
            sendRadios()
        }
    }

    private fun sendRadios() {
        if (core.running) { wire.radios(wifiOn, bluetoothOn); core.send(wire) }
    }

    /** Starts listening to the radios: Wi-Fi's broadcast is sticky (its state comes at once), Bluetooth's
     *  is not, so its state now is asked of the adapter (unknown where the system will not say). */
    private fun watchRadios() {
        bluetoothOn = try {
            @Suppress("DEPRECATION") val adapter = BluetoothAdapter.getDefaultAdapter()
            when {
                adapter == null -> Wire.RADIO_UNKNOWN
                adapter.isEnabled -> Wire.RADIO_ON
                else -> Wire.RADIO_OFF
            }
        } catch (_: Throwable) { Wire.RADIO_UNKNOWN }
        val filter = IntentFilter().apply {
            addAction(WifiManager.WIFI_STATE_CHANGED_ACTION)
            addAction(BluetoothAdapter.ACTION_STATE_CHANGED)
        }
        try { registerReceiver(radios, filter) } catch (_: Throwable) { }
        sendRadios()
    }

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        keepEdgeStrokes()
        core = Core(this, this, root)
        screen = ScreenView(this, { if (core.running) core.send(it) else it.clear() }) {
            // The system's toolbar is on its way: what shows under it is this layer.
            Log.i(Core.TAG, "shell: two fingers from the top (the system's gesture)")
            syncLayer()
        }
        screen.keysBeforeIme = { takeKey(it, Hids.PRE_IME) }
        frame = FrameLayout(this).apply { setBackgroundColor(Color.WHITE) }
        frame.addView(screen, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        // The window is no input method's target: nothing in it edits text (the core draws its own
        // keyboard), and the tablet's system keyboard, bound to whatever window has the focus, took
        // every printable key of a paired keyboard before the app saw it (the owner's test, 2026-12-08).
        window.addFlags(WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM)
        setContentView(frame)
        focusScreen("the window is made")
        fullScreen()
    }

    /**
     * The tablet's system has a back swipe of its own, and it takes strokes from an app it counts as third-party.
     * A pen or finger stroke that starts within 48 dp of the left or right edge, in the lowest quarter of the
     * screen, and runs 96 dp inward within 30 degrees of level is the system's from then on. The app gets a cancel
     * and none of the rest of the stroke, and the lift becomes the system's back key, which onBackPressed ignores.
     * The owner's report, 2026-12-14: the last lines of a page cut short at the bottom left and right (#21).
     *
     * The system tells a third-party app by the package name the focused window gives. That is the window's
     * WindowManager.LayoutParams.packageName, the app's own to set, which the system looks up in the package
     * manager. A name no installed package has is no app's to it, so a stroke in this window stays whole.
     *
     * The system takes the name once, when the first resume adds the window, so it is set here, before that.
     * A later change is kept nowhere. Only this window gives the name; the Lab's and any dialog keep the real
     * package. While no window has the focus (as the app starts, or just after a wake), the system goes by the
     * activity's real package, and a stroke in that moment can still be cut.
     */
    private fun keepEdgeStrokes() {
        window.attributes.packageName = WINDOW_PACKAGE
    }

    /**
     * The screen view holds the focus, so a key's stage before the input method reaches it (ScreenView,
     * keysBeforeIme): a window whose focus is on no view gives that stage to nobody. Asked again at each
     * resume and focus coming back, and said in the log at the start, and whenever it had to be taken back.
     */
    private fun focusScreen(why: String) {
        val had = screen.isFocused
        if (!had) screen.requestFocus()
        if (had && focusTold) return
        val flags = window.attributes.flags
        val ime = flags and (WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM) == 0
        val line = "shell: keys: the screen view ${if (had) "has" else if (screen.isFocused) "took" else "could not take"} the focus ($why); " +
            "the window is ${if (ime) "an" else "no"} input method's target"
        Log.i(Core.TAG, line)
        if (core.running) { core.note(line); focusTold = true }
    }
    /** focusScreen's line is in this run's log. */
    private var focusTold = false

    @Suppress("DEPRECATION")
    private fun fullScreen() {
        window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
            View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) { fullScreen(); focusScreen("the window has the focus") }
        // Something of the system's is coming over the app or has just gone (its toolbar, its side
        // menu, a dialog): what the panel shows under and after it is this layer, so make it
        // current.
        Log.i(Core.TAG, "shell: window focus $hasFocus")
        lifeNote("shell: window focus $hasFocus")
        if (!hasFocus) {
            // (the tablet's toolbar: the finger that pulled it is the system's now; and the core
            // is told the system's window is over the app, LIFE_COVERED)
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
     * The moments around a sleep and a wake, into the program's log: every pause and resume (two a
     * sleep, and a report needs each), the others the first LIFE_NOTES of each run, they are rare.
     * (Through 2.3.1+nomadtest.1 all of them counted, for the activity's life: an activity that
     * stayed up for a day and its sleeps used them up, and its later sleeps went unsaid.)
     */
    private fun lifeNote(line: String, always: Boolean = false) {
        if (core.running && (always || lifeNotes++ < LIFE_NOTES)) core.note(line)
    }
    /** The counted life notes of this run (start() counts afresh). */
    private var lifeNotes = 0

    /**
     * Redraws the shell's layer from the core's screen, if the core has drawn since the last time.
     * Only at the moments the layer is about to be shown (the system's toolbar, a focus change, a
     * sleep, a wake): a redraw of it is a second update of pixels the core already drew, which shows
     * as a flicker of fresh ink, so it never happens just because the core drew.
     */
    private fun syncLayer() {
        if (!behind) return
        behind = false
        screen.invalidate()
    }
    /** The core drew through the driver since the layer was last redrawn. */
    private var behind = true

    /**
     * Link to Napture's discovery (UDP 47823, broadcast): held while the app is in front, so the
     * Wi-Fi chip does not drop the broadcasts the core's link listens for. Never held while away.
     */
    private val discoveryLock: WifiManager.MulticastLock? by lazy {
        (applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager)
            ?.createMulticastLock("grimoire-link")?.apply { setReferenceCounted(false) }
    }
    private fun holdDiscovery(on: Boolean) {
        val lock = discoveryLock ?: return
        try { if (on) lock.acquire() else if (lock.isHeld) lock.release() } catch (e: RuntimeException) {
            if (core.running) core.note("shell: multicast lock ${if (on) "not taken" else "not let go"}: ${e.message}")
        }
    }

    override fun onResume() {
        super.onResume()
        holdDiscovery(true)
        // The core is judged by its heartbeat while the app is in front, from a fresh wait.
        core.judging = true
        if (!Environment.isExternalStorageManager()) { askForFiles(); return }
        if (!started && !notes.getBoolean(NOTE_ERASER, false)) { eraserNote(); return }
        clearNotice()
        syncLayer()
        focusScreen("resume")
        if (!started) {
            // (after the first layout: the program needs the view's place on the panel)
            screen.post { start() }
        } else if (core.running) {
            // The display lab's settings first (the Lab screen may have changed them meanwhile):
            // in force for the core's redraw at the resume, with no restart.
            val lab = Lab.load(this)
            lifeNote("shell: resume (window focus ${hasWindowFocus()}), display lab ${Lab.envText(lab)}", always = true)
            wire.lab(lab)
            // (the radios as last heard, in case the core missed a change while away)
            wire.radios(wifiOn, bluetoothOn)
            // (whether there is a browser for Settings > Updates' Open: one can only go while the app is away)
            wire.links(Links.browser(this))
            wire.life(Wire.LIFE_RESUME); core.send(wire)
        }
        watchTurn(true)
        watchSystemBars(true)
    }

    // ---- the system's side bar and status bar -------------------------------------------------------

    /**
     * The system's own word that its side bar (the side strip's slide down, the side menu) or its
     * status bar (the toolbar) shows, or is gone. Its launcher broadcasts it to whoever listens: the
     * system's notes app, which draws on the panel itself as Grimoire does, answers it, and so does
     * its keyboard (the system's log, 2026-11-25 and 26: "show:true" as the side menu's window is
     * added, "show:false" as it is removed). It comes before that window takes the focus, so the
     * core stops trusting the panel before the system draws there. "Gone" exposes the app only
     * where the window has the focus (a bar that never took it); else the focus coming back does,
     * as for the toolbar. Heard only while the app is in front (from onResume to onPause). The side
     * strip's keys say none of this: a hand resting on the strip sends them too.
     */
    private val systemBars = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (!core.running) return
            // Only a boolean "show" that says true is "shows". A word without it is not heard, and
            // one under another type reads as "gone" (which does nothing while nothing covers):
            // read as "shows", a "gone" sent that way would cover the app until the next pause.
            // (Today's firmware puts a boolean: services.jar's sender does.)
            if (!intent.hasExtra("show")) {
                barsNote("shell: the system's side bar or status bar said something without its \"show\"; not heard")
                return
            }
            val show = intent.getBooleanExtra("show", false)
            val from = intent.getStringExtra("from")?.let { ", from $it" } ?: ""
            barsNote("shell: the system's side bar or status bar ${if (show) "shows" else "is gone"} (its own word$from)")
            if (show) {
                // (the core first: it stops trusting the panel, and holds its flash, before anything else)
                screen.systemBarsShow()
                syncLayer()
            } else screen.systemBarsGone()
        }
    }
    private var barsWatched = false

    /**
     * The side bar's and status bar's words, into the program's log: the first BARS_NOTES of each
     * run (onReady counts afresh), apart from lifeNote's hundred, which were used up before two of
     * the slides of 2026-12-01 that port issue #10 needed them for.
     */
    private fun barsNote(line: String) {
        if (core.running && barsNotes++ < BARS_NOTES) core.note(line)
    }
    private var barsNotes = 0

    /**
     * A flash not asked for (`flash`), into the log: into logcat always, and into the program's log
     * for the first FLASH_NOTES of each run (onReady counts afresh), apart from lifeNote's hundred,
     * which a long run uses up before the moments a device check reads these for.
     */
    private fun flashNote(line: String) {
        if (core.running && flashNotes++ < FLASH_NOTES) core.note(line) else Log.i(Core.TAG, line)
    }
    private var flashNotes = 0

    private fun watchSystemBars(on: Boolean) {
        if (on == barsWatched) return
        try {
            if (on) {
                val filter = IntentFilter(SYSTEM_BARS)
                // (the system's own app sends it: received from outside the app)
                if (Build.VERSION.SDK_INT >= 33) registerReceiver(systemBars, filter, Context.RECEIVER_EXPORTED)
                else registerReceiver(systemBars, filter)
            } else unregisterReceiver(systemBars)
            barsWatched = on
        } catch (_: Throwable) { }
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
        // (away, the core may not be let run, and nobody waits on it)
        core.judging = false
        watchTurn(false)
        watchSystemBars(false)
        screen.barsForgotten()
        // What the system shows first at the wake is this layer as it is now: the core's picture
        // of this moment. (What the core draws once it is told of the sleep is the picture its own
        // devices sleep on, and its platform keeps that out of the shared screen.)
        syncLayer()
        lifeNote("shell: pause", always = true)
        if (core.running) { wire.life(Wire.LIFE_PAUSE); core.send(wire) }
        // A sleep, Home or another app: the moment USB or the tablet's own file manager may look at
        // the notebooks' folder, so its copy of the log is brought up to date, now and again 500 ms
        // later, which usually has the core's answer to the pause.
        core.paused()
        holdDiscovery(false)
        super.onPause()
    }

    override fun onDestroy() {
        watchTurn(false)
        watchSystemBars(false)
        if (watching) (getSystemService(Context.INPUT_SERVICE) as? InputManager)?.unregisterInputDeviceListener(deviceListener)
        try { unregisterReceiver(battery) } catch (_: Throwable) { }
        try { unregisterReceiver(usb) } catch (_: Throwable) { }
        try { unregisterReceiver(radios) } catch (_: Throwable) { }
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
        lifeNotes = 0
        // (what a report from a tablet needs first, in the log the notebooks' folder gets a copy of;
        // nothing that names the one tablet)
        core.note("shell: ${Build.MANUFACTURER} '${Build.MODEL}' board ${Build.BOARD}, firmware ${Build.DISPLAY}, " +
            "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}); screen ${real.x}x${real.y} at " +
            "${metrics.densityDpi} dpi; view ${w}x$h at (${at[0]},${at[1]}); app ${packageManager.getPackageInfo(packageName, 0).versionName}; " +
            "the window's package for the system ${window.attributes.packageName}")
        // (the run before this one, as its log was when it ended or the app was killed under it)
        core.publish()
        // (sticky: what it says now comes at once)
        try { registerReceiver(battery, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) } catch (_: Throwable) { }
        // (sticky too: a computer connected before the start is heard at once)
        try { registerReceiver(usb, IntentFilter(USB_STATE)) } catch (_: Throwable) { }
        watchRadios()
    }

    // ---- the core's words -------------------------------------------------------------------

    override fun onReady(w: Int, h: Int, layerTurn: Int) {
        barsNotes = 0
        flashNotes = 0
        if (layerTurn != 0) Log.i(Core.TAG, "shell: the shared screen is the panel's, turned $layerTurn quarter(s) under the view")
        screen.attach(screenFile, w, h, layerTurn)
        // A program just started knows nothing of how the tablet is held: the next reading tells it.
        turn = -1
        watchTurn(true)
        // Nor of the keyboards and controllers that are there.
        hids.clear()
        axes.clear()
        focusTold = false
        focusScreen("the core is ready")
        watchDevices()
    }

    override fun onAwake(keep: Boolean) {
        if (keep) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    // Settings > Updates' Open: the browser comes in front with the release's page, and the core hears
    // of the pause and the resume as of any other app's. When it did not open, the core hears there is no
    // browser, so the next Open falls to the address and its QR code; the card keeps them until Updates is
    // opened again, and offers Open then when a resume has found a browser since.
    override fun onOpen(url: String) {
        if (!Links.open(this, url) && core.running) { wire.links(false); core.send(wire) }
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

    /**
     * The core's first whole picture after a turn went out through the driver. A turn leaves an
     * afterimage of the old layout that neither the core's clean nor the firmware's flash takes away
     * (the launcher's own full refresh is that same flash): only the system's redraw of this layer
     * with the turned picture does, as the owner's tests showed (the system's status bar, and 0.37).
     * So the layer is redrawn from the turned picture now, and the core wants no clean of its own
     * for the turn's whole pictures (screen.rs, turn_quiet_until): the turn is the core's picture
     * and the system's redraw, two refreshes. The grays are the system's tones until the core next
     * draws there.
     */
    override fun onRelayer() {
        if (!core.running || !hasWindowFocus() || lostFocus) return
        lifeNote("shell: the tablet turned; the layer is redrawn from the turned picture (the turn's clean)")
        behind = false
        screen.invalidate()
    }

    override fun onFlash() {
        // At once: the core's platform has already waited for the burst to end and for the pen to
        // be out of the way (crates/platform/src/flash.rs). Through build 0.25 the wait was 300 ms
        // here, whatever the pen did, and the flash met the writer's next word.
        flash()
    }

    /**
     * The firmware's own screen refresh, "without data": it drives the panel again as it stands. The
     * driver's gray updates never flash, so pale ghosts of earlier pictures build up; this wipes
     * them. On the owner's tablet (the probe's refresh test, 2026-11-12) it flashed, late, with the
     * driver's picture and its tones on the panel after it; the same call "with data" put the
     * shell's layer there instead, which is why that one is not used. Found by name, since the
     * service is the firmware's own: where it is missing or refuses, nothing happens.
     *
     * Every call is written down with its time, so the log can set each one beside the platform's
     * lines of the same flash (when it was said, what writing met it): uptime is the clock those
     * use, CLOCK_MONOTONIC, which the platform keeps in 32 bits of milliseconds. The time is cut to
     * those bits too, or the two stop meeting after about 49.7 days of uptime.
     */
    private fun flash() {
        if (flashRefused || !core.running) return
        // (something of the system's is over the app, or the bar said it shows and its window has
        // not taken the focus yet: a word from the core read in that moment would flash over the
        // system's drawing, and the repaint that follows the system's window brings its own)
        val why = SystemCover.noFlash(hasWindowFocus(), lostFocus, screen.systemOver)
        if (why != null) {
            flashNote("shell: no flash asked for, $why")
            return
        }
        try {
            val eink = getSystemService("eink")
            if (eink == null) { flashRefused = true; core.note("shell: no 'eink' service, so no flash"); return }
            val at = SystemClock.uptimeMillis()
            eink.javaClass.getMethod("screenRefresh", Boolean::class.javaPrimitiveType, Int::class.javaPrimitiveType)
                .invoke(eink, false, 1)
            flashes++
            val took = SystemClock.uptimeMillis() - at
            core.note("shell: asked the firmware for a flash (#$flashes) at ${at and 0xFFFFFFFFL} ms" + if (took >= 20) " (the call took $took ms)" else "")
        } catch (t: Throwable) {
            flashRefused = true
            core.note("shell: the firmware's screen refresh is not there: $t cause=${t.cause}")
        }
    }
    private var flashes = 0
    private var flashRefused = false

    override fun onExit(status: Int) {
        started = false
        // (a crash's last lines too, where the notice's "see grimoire.log" can be followed)
        core.publish()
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

    private val notes by lazy { getSharedPreferences("notes", Context.MODE_PRIVATE) }

    /**
     * Once, before the first start: the one setting of the tablet's that Grimoire's pen handling
     * depends on and cannot see or change. (On the owner's tablet, 2026-11-11: with it off, a pen's
     * eraser end is reported as a plain tip; with it on, as an eraser, with pressure and tilt.)
     */
    private fun eraserNote() {
        say("If your pen has an eraser on its other end (the Kindle Scribe's pen does), the tablet reports it as " +
            "an eraser only with Compatibility Mode on:\n\n" +
            "Settings > Display & Input > Stylus > Stylus & Eraser > Compatibility Mode\n\n" +
            "Without it the eraser end writes like the tip. Supernote's own pens have no eraser end and need nothing.",
            "OK") {
            notes.edit().putBoolean(NOTE_ERASER, true).apply()
            clearNotice()
            syncLayer()
            screen.post { start() }
        }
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
        /**
         * The package name the window gives the system (keepEdgeStrokes): one no app may ever be installed under,
         * in this namespace too (.lab and .probe are installed apps). Never empty, "android" or "system": the
         * system would then go by the real package, or by its own, and count the app third-party again.
         */
        const val WINDOW_PACKAGE = "io.github.ganten1998.grimoire.window"
        const val NOTE_ERASER = "eraser-end-1"
        /** The life notes of a run other than its pauses and resumes (lifeNote). */
        const val LIFE_NOTES = 100
        /** A quarter turn counts within this many degrees of its middle. */
        const val TURN_WITHIN = 30
        /** The core's key number for a controller's left analog trigger; the right one is the next (hidkeys.rs). */
        const val TRIGGER_LEFT = 0x2fe
        /** The system launcher's word that its side bar or status bar shows (extra "show", a boolean). */
        const val SYSTEM_BARS = "com.ratta.supernote.launcher.slidebarstatusbarstate"
        /**
         * The system's sticky USB state (UsbManager.ACTION_USB_STATE, not in the public SDK), with the
         * booleans "connected" and "configured". A protected broadcast: only the system sends it.
         */
        const val USB_STATE = "android.hardware.usb.action.USB_STATE"
        /** The bars' words a run writes into the program's log (barsNote): two a slide. */
        const val BARS_NOTES = 200
        /** The flashes not asked for that a run writes into the program's log (flashNote). */
        const val FLASH_NOTES = 100
    }

    // ---- keyboards and controllers ------------------------------------------------------------------

    /**
     * The keyboards and controllers the core has been told of, and what each is (Hids.kt, the core's
     * own rule from the keys a device has: all the letters make a keyboard first, then a controller's
     * buttons or hat a controller, then any other key the core counts a keyboard, a page turner's
     * included). Each announcement goes into the log with what it was decided from.
     */
    private val hids = Hids({ id, came, controller, vendor, product, name ->
        wire.hid(id, came, controller, vendor, product, name)
        core.send(wire)
    }, { line -> Log.i(Core.TAG, line); core.note(line) })
    /** A controller's direction pad, triggers and left stick as last sent, by device: hat x, hat y, left, right, stick. */
    private val axes = HashMap<Int, IntArray>()
    private var watching = false

    private val deviceListener = object : InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(id: Int) { announce(InputDevice.getDevice(id)) }
        // (the system adds a device again as more of its nodes arrive, a keyboard after its mouse:
        // what it is is decided again each time)
        override fun onInputDeviceChanged(id: Int) {
            haves.remove(id)
            if (core.running && hids.changed(id, InputDevice.getDevice(id)?.let { described(it) })) axes.remove(id)
        }
        override fun onInputDeviceRemoved(id: Int) {
            haves.remove(id)
            if (core.running && hids.removed(id)) axes.remove(id)
        }
    }

    /**
     * What each device from outside has, as the system answered (Hids.Device: letters, buttons, hat,
     * keys): kept until the device changes or goes, or the devices are looked over again, as each
     * answer is a call to the system and a device not told to the core is looked up at each key.
     */
    private val haves = HashMap<Int, BooleanArray>()

    /** The device as Hids decides from it. */
    private fun described(d: InputDevice): Hids.Device {
        val outside = !d.isVirtual && d.isExternal
        val has = if (!outside) BooleanArray(4) else haves.getOrPut(d.id) {
            val k = d.hasKeys(*Hids.LETTERS, *Hids.BUTTONS, *Hids.KEYS)
            val letters = Hids.LETTERS.size
            val buttons = letters + Hids.BUTTONS.size
            booleanArrayOf(
                (0 until letters).all { k[it] },
                (letters until buttons).any { k[it] },
                d.getMotionRange(MotionEvent.AXIS_HAT_X) != null || d.getMotionRange(MotionEvent.AXIS_HAT_Y) != null,
                (buttons until k.size).any { k[it] },
            )
        }
        return Hids.Device(d.id, d.name ?: "", d.isVirtual, d.isExternal, d.sources, d.keyboardType, d.vendorId, d.productId,
            letters = has[0], buttons = has[1], hat = has[2], keys = has[3])
    }

    private fun announce(d: InputDevice?) {
        if (d == null || !core.running || hids[d.id] != null) return
        hids.announce(described(d))
    }

    private fun watchDevices() {
        if (!watching) {
            watching = true
            (getSystemService(Context.INPUT_SERVICE) as? InputManager)?.registerInputDeviceListener(deviceListener, null)
        }
        // (each known one decided again too: a change the listener did not hear of is caught here)
        haves.clear()
        for (id in InputDevice.getDeviceIds()) {
            val d = InputDevice.getDevice(id) ?: continue
            if (hids[id] == null) announce(d) else if (core.running && hids.changed(id, described(d))) axes.remove(id)
        }
    }

    /**
     * The system's back, if the tablet ever sends one (its side strip's menu, a gesture): nothing.
     * The core has no system back (a Kindle has none), so left to the system it would close Grimoire
     * outright, out of any sheet and past its own "Exit Grimoire?". Home still leaves, as a pause,
     * and Grimoire's own Exit quits.
     */
    @Suppress("OVERRIDE_DEPRECATION")
    override fun onBackPressed() { }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean = takeKey(event, Hids.POST_IME) || super.dispatchKeyEvent(event)

    /**
     * A key at `stage` (Hids: before the input method, in the screen view, or after it, here): true when
     * it was the core's alone. A keyboard's or controller's key is the core's and nobody else's: left to
     * the system, the system keyboard would type it nowhere, Esc would close the app as "back", and the
     * arrows would look for a focus. It is taken at the first stage that sees it; the stage after the
     * input method stays for anything the first one misses.
     */
    private fun takeKey(event: KeyEvent, stage: Int): Boolean {
        if (!core.running || (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP)) return false
        val device = event.device ?: return false
        val down = event.action == KeyEvent.ACTION_DOWN
        // (the tablet's side strip is an input device of its own, "ratta-slide" on the owner's.
        // Its keys go to the core, which only counts them: the system decides its slides from
        // the strip's own reports, and a hand resting on it sends these keys all the time.)
        val strip = device.name?.contains("slide", ignoreCase = true) == true
        if (!strip) announce(device)
        val route = Hids.route(stage, strip, if (strip) null else hids[device.id])
        if (!strip) hids.keyNote(device.id, !device.isVirtual && device.isExternal, stage, down, event.keyCode, event.scanCode, event.source, event.repeatCount, route)
        val from = when (route) {
            Hids.Route.STRIP -> Wire.FROM_STRIP
            Hids.Route.KEYBOARD -> Wire.FROM_KEYBOARD
            Hids.Route.CONTROLLER -> Wire.FROM_CONTROLLER
            Hids.Route.PASS -> return false
        }
        wire.key(down, from, event.repeatCount, event.keyCode, event.scanCode, event.eventTime * 1_000_000L, device.id)
        core.send(wire)
        return route != Hids.Route.STRIP
    }

    /**
     * A controller's direction pad and analog triggers come as axes. The pad goes on as it is; a
     * trigger is a button for the core, pressed past half its travel and let go at a quarter (the
     * core's own rule, hidkeys.rs), under the two key numbers the core keeps for them. The left
     * stick is the d-pad's buttons (Hids.stick, #23), as the core makes of a stick it reads itself.
     */
    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        val stick = InputDevice.SOURCE_JOYSTICK
        if (core.running && event.source and stick == stick && event.action == MotionEvent.ACTION_MOVE) {
            val device = event.device
            if (device != null) {
                announce(device)
                if (hids[device.id] == true) {
                    val was = axes.getOrPut(device.id) { IntArray(5) }
                    val hat = intArrayOf(Math.round(event.getAxisValue(MotionEvent.AXIS_HAT_X)), Math.round(event.getAxisValue(MotionEvent.AXIS_HAT_Y)))
                    for (axis in 0..1) if (hat[axis] != was[axis]) { was[axis] = hat[axis]; wire.hat(device.id, axis, hat[axis]) }
                    val pull = floatArrayOf(
                        maxOf(event.getAxisValue(MotionEvent.AXIS_LTRIGGER), event.getAxisValue(MotionEvent.AXIS_BRAKE)),
                        maxOf(event.getAxisValue(MotionEvent.AXIS_RTRIGGER), event.getAxisValue(MotionEvent.AXIS_GAS)))
                    for (side in 0..1) {
                        val held = if (was[2 + side] != 0) pull[side] > 0.25f else pull[side] > 0.5f
                        if (held != (was[2 + side] != 0)) {
                            was[2 + side] = if (held) 1 else 0
                            wire.key(held, Wire.FROM_CONTROLLER, 0, 0, TRIGGER_LEFT + side, event.eventTime * 1_000_000L, device.id)
                        }
                    }
                    val dir = Hids.stick(was[4], event.getAxisValue(MotionEvent.AXIS_X), event.getAxisValue(MotionEvent.AXIS_Y))
                    if (dir != was[4]) {
                        val t = event.eventTime * 1_000_000L
                        if (was[4] != 0) wire.key(false, Wire.FROM_CONTROLLER, 0, 0, was[4], t, device.id)
                        if (dir != 0) wire.key(true, Wire.FROM_CONTROLLER, 0, 0, dir, t, device.id)
                        was[4] = dir
                    }
                    if (!wire.isEmpty) core.send(wire)
                    return true
                }
            }
        }
        return super.dispatchGenericMotionEvent(event)
    }
}
