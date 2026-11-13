package io.github.ganten1998.grimoire.probe

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.graphics.Point
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.SystemClock
import android.provider.Settings
import android.util.DisplayMetrics
import android.view.Gravity
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import java.io.File
import java.io.FileOutputStream
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * The Phase 0 probe: one screen of buttons, a status box and a drawing pad.
 *
 * Starting it only reads (build facts, the screen, the input devices) and writes its own log in
 * its private folder. Everything else waits for a tap: opening the display node, drawing through
 * the driver, the full-frame call, and the storage test (the only thing that writes outside the
 * app's own folder).
 */
class ProbeActivity : Activity() {
    private lateinit var log: ProbeLog
    private lateinit var status: TextView
    private lateinit var pad: PadView

    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            log.line("broadcast ${intent.action} ${now()}"); log.flush()
        }
    }

    private fun now(): String =
        "up=${SystemClock.uptimeMillis()}ms wall=" + SimpleDateFormat("HH:mm:ss.SSS", Locale.US).format(Date())

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        log = ProbeLog(this)
        log.line("== Grimoire probe ${packageManager.getPackageInfo(packageName, 0).versionName} started ${now()} ==")
        pad = PadView(this, log)
        status = TextView(this).apply {
            typeface = Typeface.MONOSPACE; textSize = 9f; setTextColor(Color.BLACK)
            setBackgroundColor(Color.WHITE); setLines(STATUS_LINES); gravity = Gravity.BOTTOM
            setPadding(12, 4, 12, 4)
        }
        setContentView(buildUi())
        try {
            registerReceiver(screenReceiver, IntentFilter().apply {
                addAction(Intent.ACTION_SCREEN_OFF); addAction(Intent.ACTION_SCREEN_ON)
                addAction(Intent.ACTION_USER_PRESENT)
            })
        } catch (t: Throwable) { log.line("screen receiver: $t") }
        facts()
        show()
    }

    // ---- the screen -----------------------------------------------------------------------

    private fun button(text: String, onTap: (Button) -> Unit): Button = Button(this).apply {
        this.text = text; isAllCaps = false; textSize = 11f; setTextColor(Color.BLACK)
        // No ripple, no elevation change: both smear on an e-ink panel.
        stateListAnimator = null
        background = GradientDrawable().apply { setColor(Color.WHITE); setStroke(3, Color.BLACK) }
        setPadding(4, 18, 4, 18)
        setOnClickListener { onTap(this); log.flush(); show() }
    }

    private fun row(vararg buttons: Button): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        for (b in buttons) addView(b, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { setMargins(4, 4, 4, 4) })
    }

    private fun buildUi(): View = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        setBackgroundColor(Color.WHITE)
        addView(row(
            button("Nodes + display info") { nodes() },
            button("Input devices") { inputDevices() },
            button("Samples: off") { b -> pad.logSamples = !pad.logSamples; b.text = "Samples: " + onOff(pad.logSamples)
                log.line("per-sample log ${onOff(pad.logSamples)}") },
            button("Unbuffered: on") { b -> pad.unbuffered = !pad.unbuffered; b.text = "Unbuffered: " + onOff(pad.unbuffered)
                log.line("unbuffered dispatch ${onOff(pad.unbuffered)}") },
        ))
        addView(row(
            button("Ink: off") { b -> nextInk(); b.text = "Ink: " + pad.ink.name.lowercase(Locale.US) },
            button("Settle: on") { b -> pad.settle = !pad.settle; b.text = "Settle: " + onOff(pad.settle)
                log.line("gray settle at pen-up ${onOff(pad.settle)}") },
            button("Clear pad") { log.line(pad.clear()) },
            button("Keep warm: off") { b -> pad.prewarm = !pad.prewarm; b.text = "Keep warm: " + onOff(pad.prewarm)
                log.line("keep-warm while hovering ${onOff(pad.prewarm)}") },
        ))
        addView(row(
            button("Gray ramp: driver") { log.line(pad.grayRampDriver()) },
            button("Gray ramp: Android") { log.line(pad.grayRampAndroid()) },
            button("Binary patch") { log.line(pad.binaryPatch()) },
            button("Binary erase") { log.line(pad.binaryErase()) },
        ))
        addView(row(
            button("Android layer: bitmap") { b -> pad.showBitmap = !pad.showBitmap
                b.text = "Android layer: " + if (pad.showBitmap) "bitmap" else "white"
                log.line("Android layer draws ${if (pad.showBitmap) "the bitmap" else "plain white"}") }.also { layerButton = it },
            button("Full frame") { fullFrame() },
            button("Close sessions") { pad.closeSessions(); log.line("sessions closed") },
            button("Lifecycle mark") { log.line("mark ${now()} focus=${hasWindowFocus()} ${pad.sessions}") },
        ))
        addView(row(
            button("All-files access") { allFilesAccess() },
            button("Storage: write") { storageWrite() },
            button("Storage: delete") { storageDelete() },
            button("Driver matrix") { log.line(pad.matrix()) },
        ))
        addView(row(
            button("Refresh: picture") { refreshTest('P') },
            button("Refresh A: no data") { refreshTest('A') },
            button("Refresh B: with data") { refreshTest('B') },
        ))
        addView(row(
            button("Refresh A, timed") { timedRefresh() },
            button("Driver flash: mode 2") { driverFlash(2) },
        ))
        addView(status, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        addView(View(this@ProbeActivity).apply { setBackgroundColor(Color.BLACK) },
            LinearLayout.LayoutParams(MATCH_PARENT, 3))
        addView(pad, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
    }

    private fun onOff(value: Boolean) = if (value) "on" else "off"

    private fun show() { status.text = log.tail(STATUS_LINES) }

    private fun nextInk() {
        var next = when (pad.ink) {
            PadView.Ink.OFF -> PadView.Ink.ANDROID
            PadView.Ink.ANDROID -> PadView.Ink.FAST
            PadView.Ink.FAST -> PadView.Ink.CHILD
            PadView.Ink.CHILD -> PadView.Ink.OFF
        }
        if (pad.ink == PadView.Ink.CHILD) pad.stopChild()
        if (next == PadView.Ink.CHILD && !pad.startChild()) {
            log.line("child ink unavailable; ink is off")
            next = PadView.Ink.OFF
        }
        if (next == PadView.Ink.FAST) {
            // Fast ink needs both sessions: binary while the pen moves, gray for the settle and as its fallback.
            val ok = pad.openGray() && pad.openBinary()
            if (!ok) { log.line("fast ink unavailable (${pad.sessions}); staying on Android ink"); return }
        }
        pad.ink = next
        log.line("ink mode ${next.name}")
    }

    // ---- read-only facts --------------------------------------------------------------------

    private fun facts() {
        log.line("-- facts ${now()} --")
        log.line("build display=${Build.DISPLAY} id=${Build.ID} release=${Build.VERSION.RELEASE} sdk=${Build.VERSION.SDK_INT} " +
            "patch=${Build.VERSION.SECURITY_PATCH}")
        log.line("model='${Build.MODEL}' device=${Build.DEVICE} product=${Build.PRODUCT} board=${Build.BOARD} " +
            "hardware=${Build.HARDWARE} abis=${Build.SUPPORTED_ABIS.joinToString(",")}")
        try {
            @Suppress("DEPRECATION") val d = windowManager.defaultDisplay
            val real = Point(); @Suppress("DEPRECATION") d.getRealSize(real)
            val m = DisplayMetrics(); @Suppress("DEPRECATION") d.getRealMetrics(m)
            log.line("display real=${real.x}x${real.y} rotation=${d.rotation} refresh=${d.refreshRate}Hz " +
                "densityDpi=${m.densityDpi} xdpi=${m.xdpi} ydpi=${m.ydpi}")
            log.line("display modes=" + d.supportedModes.joinToString { "${it.physicalWidth}x${it.physicalHeight}@${it.refreshRate}" })
        } catch (t: Throwable) { log.line("display: $t") }
        try {
            val context = File("/proc/self/attr/current").readText().trim { it <= ' ' }
            log.line("app selinux context=$context uid=${android.os.Process.myUid()} targetSdk=${applicationInfo.targetSdkVersion}")
        } catch (t: Throwable) { log.line("selinux context: $t") }
        log.line("all-files access=${Environment.isExternalStorageManager()} shared root=${Environment.getExternalStorageDirectory()}")
        log.line("log file=${log.file}")
        log.line("sample time source: ${Events.nanoSource}")
        services()
    }

    /** Looks the vendor's display and pen classes up by name. Lists methods; calls none of them. */
    private fun services() {
        try {
            val eink = getSystemService("eink")
            log.line("service 'eink': ${eink?.javaClass?.name ?: "null"}")
            eink?.javaClass?.let { listMembers(it) }
        } catch (t: Throwable) { log.line("service 'eink': $t") }
        for (name in listOf("android.os.EinkManager", "htfyun.penwrite.ctrl.PWCoreCtrl")) {
            try { val c = Class.forName(name); log.line("class $name: present"); listMembers(c) }
            catch (t: Throwable) { log.line("class $name: ${t.javaClass.simpleName}") }
        }
        try {
            val m = View::class.java.getMethod("getPWInterFace")
            log.line("View.getPWInterFace(): present, returns ${m.returnType.name}")
        } catch (t: Throwable) { log.line("View.getPWInterFace(): ${t.javaClass.simpleName}") }
    }

    private fun listMembers(c: Class<*>) {
        try {
            for (m in c.declaredMethods.sortedBy { it.name }) log.quiet("   method ${c.simpleName}: ${m.toGenericString()}")
            for (f in c.declaredFields.sortedBy { it.name }) {
                var value = ""
                if (java.lang.reflect.Modifier.isStatic(f.modifiers) && f.type.isPrimitive) {
                    try { f.isAccessible = true; value = " = ${f.get(null)}" } catch (_: Throwable) { }
                }
                log.quiet("   field ${c.simpleName}: ${f.toGenericString()}$value")
            }
            log.line("   (${c.declaredMethods.size} methods and ${c.declaredFields.size} fields of ${c.simpleName} listed in the log file)")
        } catch (t: Throwable) { log.line("   members of ${c.name}: $t") }
    }

    private fun inputDevices() {
        log.line("-- input devices --")
        for (id in InputDevice.getDeviceIds()) {
            val dev = InputDevice.getDevice(id) ?: continue
            log.line("input id=$id '${dev.name}' sources=${Events.sources(dev.sources)} external=${dev.isExternal} " +
                "virtual=${dev.isVirtual} keyboardType=${dev.keyboardType}")
            for (r in dev.motionRanges) log.line("   ${MotionEvent.axisToString(r.axis)} src=0x${Integer.toHexString(r.source)} " +
                "min=${r.min} max=${r.max} flat=${r.flat} fuzz=${r.fuzz} resolution=${r.resolution}")
        }
    }

    // ---- on a tap: device nodes ---------------------------------------------------------------

    private fun nodes() {
        log.line("-- device nodes --")
        try { log.line(Native.describe(Build.DISPLAY)) } catch (t: Throwable) { log.line("display node: $t") }
        val names = try { File("/dev/input").list()?.sorted() } catch (_: Throwable) { null }
        log.line("/dev/input listing: ${names ?: "refused"}")
        val paths = if (!names.isNullOrEmpty()) names.map { "/dev/input/$it" } else (0..7).map { "/dev/input/event$it" }
        for (p in paths) openCheck(p)
        for (p in listOf("/proc/bus/input/devices", "/sys/class/input", "/dev/graphics/fb0", "/dev/fb0")) openCheck(p)
    }

    private fun openCheck(path: String) {
        val e = try { Native.tryOpen(path, false) } catch (t: Throwable) { log.line("open $path: $t"); return }
        log.line("open $path read-only: " + if (e == 0) "OK" else "errno $e (${Native.strerror(e)})")
    }

    // ---- on a tap: a child process ---------------------------------------------------------------

    /**
     * Two ways the core could run beside the screen code, both tried with a read-only query of the
     * display node: a separate native program started from the app's library folder, and a child
     * forked from this process without exec (how the core makes its background workers).
     */
    private fun processProbe() {
        log.line("-- process probe --")
        val program = File(applicationInfo.nativeLibraryDir, "libprobechild.so")
        log.line("program ${program.path} exists=${program.exists()} canExecute=${program.canExecute()}")
        try {
            val p = ProcessBuilder(program.path, Build.DISPLAY).redirectErrorStream(true).start()
            val text = p.inputStream.bufferedReader().readText().trim()
            val code = p.waitFor()
            for (line in text.split('\n')) if (line.isNotEmpty()) log.line(line)
            log.line("program exit code $code")
        } catch (t: Throwable) { log.line("program start FAILED: ${t.javaClass.simpleName}: ${t.message}") }
        try { log.line(Native.forkProbe()) } catch (t: Throwable) { log.line("fork probe: $t") }
    }

    // ---- on a tap: the vendor's full-frame call -------------------------------------------------

    private fun fullFrame() {
        try {
            val eink = getSystemService("eink") ?: run { log.line("full frame: no 'eink' service"); return }
            val r = eink.javaClass.getMethod("sendOneFullFrame").invoke(eink)
            // (the call only marks the next frame the system draws as a full one: give it that frame)
            pad.redrawLayer()
            log.line("eink.sendOneFullFrame() returned $r; the pad's layer was redrawn for it")
        } catch (t: Throwable) { log.line("eink.sendOneFullFrame() failed: $t cause=${t.cause}") }
    }

    // ---- on a tap: the firmware's own screen refresh --------------------------------------------

    private var layerButton: Button? = null

    /** The picture through the driver, then (A, B) `EinkManager.screenRefresh(withData, 1)`. */
    private fun refreshTest(variant: Char) {
        layerButton?.text = "Android layer: white"
        log.line(pad.refreshTest(variant) { withData -> screenRefresh(withData) })
    }

    /** The picture, the refresh "no data", then a square a second: when does the flash come, and by itself? */
    private fun timedRefresh() {
        layerButton?.text = "Android layer: white"
        log.line(pad.timedRefreshTest({ screenRefresh(false) }) { log.line("timed refresh: an Android frame now"); log.flush(); show() })
    }

    /** The picture, then its top part again as one driver update in another mode. */
    private fun driverFlash(mode: Int) {
        layerButton?.text = "Android layer: white"
        log.line(pad.driverFlashTest(mode))
    }

    private fun screenRefresh(withData: Boolean): String = try {
        val eink = getSystemService("eink")
        if (eink == null) "no 'eink' service" else {
            val m = eink.javaClass.getMethod("screenRefresh", Boolean::class.javaPrimitiveType, Int::class.javaPrimitiveType)
            m.invoke(eink, withData, 1)
            "eink.screenRefresh($withData, 1) returned"
        }
    } catch (t: Throwable) { "eink.screenRefresh($withData, 1) failed: $t cause=${t.cause}" }

    // ---- on a tap: shared storage ---------------------------------------------------------------

    private fun probeFolder() = File(Environment.getExternalStorageDirectory(), "Document/GrimoireProbe")

    private fun allFilesAccess() {
        log.line("all-files access now=${Environment.isExternalStorageManager()}; opening its settings page")
        try {
            startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")))
        } catch (t: Throwable) {
            log.line("app page failed (${t.javaClass.simpleName}); trying the general page")
            try { startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)) }
            catch (t2: Throwable) { log.line("general page failed: $t2") }
        }
    }

    /** Writes one small file the way the app saves a page: temp file, fsync, rename. */
    private fun storageWrite() {
        val dir = probeFolder()
        log.line("storage write: all-files access=${Environment.isExternalStorageManager()} folder=$dir")
        try {
            val made = dir.mkdirs() || dir.isDirectory
            log.line("storage write: folder ready=$made")
            val tmp = File(dir, "probe.txt.tmp")
            val file = File(dir, "probe.txt")
            FileOutputStream(tmp).use { it.write("Grimoire probe ${now()}\n".toByteArray()); it.fd.sync() }
            val renamed = tmp.renameTo(file)
            log.line("storage write: temp written and synced, rename=$renamed, read back='${file.readText().trim()}'")
            log.line("storage write: folder now holds ${dir.list()?.sorted()}")
        } catch (t: Throwable) { log.line("storage write FAILED: ${t.javaClass.simpleName}: ${t.message}") }
    }

    private fun storageDelete() {
        val dir = probeFolder()
        try {
            val existed = dir.exists()
            val gone = dir.deleteRecursively()
            log.line("storage delete: existed=$existed deleted=$gone still there=${dir.exists()}")
        } catch (t: Throwable) { log.line("storage delete FAILED: ${t.javaClass.simpleName}: ${t.message}") }
    }

    // ---- keys and lifecycle ---------------------------------------------------------------------

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        log.line("KEY ${KeyEvent.keyCodeToString(event.keyCode)} action=${event.action} scan=${event.scanCode} " +
            "src=${Events.sources(event.source)} dev=${event.deviceId} repeat=${event.repeatCount} flags=0x${Integer.toHexString(event.flags)}")
        return super.dispatchKeyEvent(event)
    }

    private fun life(what: String) { log.line("lifecycle $what ${now()}"); log.flush() }

    override fun onStart() { super.onStart(); life("onStart") }
    override fun onResume() { super.onResume(); life("onResume"); show() }
    override fun onPause() {
        // Another screen may take the panel now: leave no driver session behind.
        pad.closeSessions()
        pad.stopChild()
        if (pad.ink == PadView.Ink.FAST || pad.ink == PadView.Ink.CHILD) pad.ink = PadView.Ink.OFF
        life("onPause (sessions closed)")
        super.onPause()
    }
    override fun onStop() { life("onStop"); super.onStop() }
    override fun onDestroy() {
        try { unregisterReceiver(screenReceiver) } catch (_: Throwable) { }
        life("onDestroy")
        super.onDestroy()
    }
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        life("windowFocus=$hasFocus")
    }

    companion object {
        private const val STATUS_LINES = 12
    }
}
