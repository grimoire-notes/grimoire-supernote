package io.github.ganten1998.grimoire.shell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Which picture Android's frames of the window show, and which of them the core hears of
 * (LayerFrames.kt). No Android runs here. `Window` below is a model of the one thing the fault hung on,
 * the order of the calls in Android 11's own source (ViewRootImpl.performTraversals and draw,
 * ThreadedRenderer.updateRootDisplayList, View.updateDisplayListIfDirty, hwui's RenderNode::prepareTreeImpl
 * and CanvasContext::draw): pre-draw listeners, then only the views that were invalidated record themselves
 * again, then the frame is put together from every recording there is, unless nothing changed and the
 * surface is the same.
 */
class LayerFramesTest {
    /** The core: its picture in the shared screen and the counter behind it; and on the panel, past Android. */
    private class Core {
        var shared = ""
        var count = 0
        fun draws(picture: String, on: Window) { count++; shared = picture; count++; on.glass = picture }
    }

    /** The window as Android 11 draws it: `preDraw`, and `onDraw` for a view that was invalidated. */
    private class Window(private val preDraw: () -> Unit, private val onDraw: () -> Unit, private val recorded: () -> String) {
        /** What the panel shows. */
        var glass = ""
        /** The window's last frame that went out: what the system has of it when a window of its own comes over the app. */
        var last = ""
        private var invalid = true
        /** A node under the view's was recorded anew since the last frame. */
        var damaged = false
        /** Frames asked for, and frames that went out. */
        var asks = 0
        var frames = 0
        fun invalidate() { invalid = true; asks++ }
        /** A traversal: `surface`, the window's surface was made anew and the whole window is to be drawn. */
        fun traversal(surface: Boolean): Boolean {
            preDraw()
            if (!invalid && !surface) return false
            if (invalid) { invalid = false; onDraw(); damaged = true }
            if (!damaged && !surface) return false
            damaged = false
            frames++
            last = recorded()
            glass = last
            return true
        }
    }

    private val told = mutableListOf<Long>()
    private val notes = mutableListOf<String>()

    /** Two fingers at the top edge in an app, back to the main menu, and a keyboard that comes and goes: what is on the panel after each step. */
    private fun keyboard(core: Core, window: Window, sync: () -> Unit): List<String> {
        val glass = mutableListOf<String>()
        core.draws("an app", window)
        sync(); window.traversal(false)
        glass += window.glass
        core.draws("the main menu", window)
        glass += window.glass
        // the keyboard connects: two changes of the configuration, the surface made anew three times
        repeat(3) { window.traversal(true) }
        glass += window.glass
        // the core's refresh of the screen, and the keyboard goes: two more
        core.draws("the main menu", window)
        repeat(2) { window.traversal(true) }
        glass += window.glass
        return glass
    }

    @Test
    fun aFrameThatNobodyAskedForShowsTheCoresPictureAndNoLongerTheOneOfTheLastAsk() {
        // as it was through 2.4.0-beta.1: the pixels were copied in onDraw alone
        run {
            val core = Core()
            var bitmap = ""
            val window = Window({ }, { bitmap = core.shared }, { bitmap })
            assertEquals(listOf("an app", "the main menu", "an app", "an app"), keyboard(core, window) { window.invalidate() })
        }
        // and as it is
        val core = Core()
        var node = ""
        lateinit var window: Window
        val frames = LayerFrames({ core.count }, { node = core.shared; window.damaged = true }, { told += 0L }, { notes += it })
        window = Window({ frames.fresh(0, true) }, { frames.shows(0, true) }, { node })
        assertEquals(listOf("an app", "the main menu", "the main menu", "the main menu"), keyboard(core, window) { window.invalidate() })
        assertEquals("no frame was asked for but the one two fingers brought", 1, window.asks)
        assertEquals(6, window.frames)
    }

    @Test
    fun aPictureTakenAnewAsksForNoFrame() {
        val core = Core()
        var node = ""
        lateinit var window: Window
        var copies = 0
        val frames = LayerFrames({ core.count }, { copies++; node = core.shared; window.damaged = true }, { }, { })
        window = Window({ frames.fresh(0, true) }, { frames.shows(0, true) }, { node })
        window.traversal(true)
        core.draws("a page", window)
        // a traversal that draws nothing takes the picture, and stays one that draws nothing
        assertFalse(window.traversal(false))
        assertEquals(1, window.frames)
        // with nothing new it does not even do that
        val before = copies
        repeat(5) { window.traversal(true) }
        assertEquals(before, copies)
        assertEquals("a page", window.glass)
        assertEquals(0, window.asks)
    }

    /**
     * A change of the configuration can end in a traversal that draws nothing. The copy is the newest
     * then, and the window's last frame is not, and that frame is what comes under the tablet's toolbar,
     * its side menu or a sleep: the shell must still ask for a frame before they come.
     */
    @Test
    fun aCopyThatNoFrameTookOutIsNotWhatTheSystemHasOfTheWindow() {
        val core = Core()
        var node = ""
        lateinit var window: Window
        val frames = LayerFrames({ core.count }, { node = core.shared; window.damaged = true }, { }, { })
        window = Window({ frames.fresh(0, true) }, { frames.shows(0, true) }, { node })
        // (ShellActivity, syncLayer: before something of the system's comes over the app)
        fun sync() { if (frames.behind()) window.invalidate() }
        core.draws("an app", window)
        assertTrue(window.traversal(false))
        core.draws("the main menu", window)
        assertFalse("nothing is drawn", window.traversal(false))
        assertEquals("the copy is the newest", "the main menu", node)
        assertEquals("the window's last frame is not", "an app", window.last)
        sync()
        assertTrue("so a frame is asked for", window.traversal(false))
        assertEquals("the main menu", window.last)
        assertEquals(1, window.asks)
        // and once: the next of the system's windows finds that frame, however many traversals come between
        repeat(3) { assertFalse(window.traversal(false)); sync() }
        assertEquals(1, window.asks)
        // a frame of Android's own has the newest picture; the shell, which cannot tell it from a traversal
        // that drew nothing, asks once more
        core.draws("a page", window)
        assertTrue(window.traversal(true))
        assertEquals("a page", window.last)
        repeat(3) { sync(); window.traversal(false) }
        assertEquals(2, window.asks)
        assertEquals("a page", window.last)
    }

    // ---- behind ----

    private var count: Int? = 0
    private var copies = 0
    private val frames = LayerFrames({ count }, { copies++ }, { told += 1L }, { notes += it })

    @Test
    fun theLayerIsBehindFromTheFirstWriteAfterTheViewDrewItself() {
        assertTrue("no copy yet", frames.behind())
        assertTrue(frames.fresh(1000, held = true))
        assertTrue("a copy, and no frame", frames.behind())
        frames.shows(1000, held = true)
        assertFalse(frames.behind())
        assertEquals("the same copy", 1, copies)
        assertFalse(frames.fresh(1010, held = true))
        assertFalse(frames.behind())
        // two updates 10 ms apart, the layer brought up to date between them: the word "changed" that
        // there was before, at most one in 150 ms, never told of the second
        count = 2
        frames.shows(1020, held = true)
        assertFalse(frames.behind())
        count = 4
        assertTrue(frames.behind())
        frames.shows(1030, held = true)
        assertFalse(frames.behind())
        assertEquals(3, copies)
        // over the counter's wrap
        count = Int.MAX_VALUE - 1; frames.shows(1040, held = true)
        assertFalse(frames.behind())
        count = Int.MIN_VALUE
        assertTrue(frames.behind())
    }

    @Test
    fun aCopyTakenAcrossAWriteOrWithNoCounterIsNeverTheNewest() {
        // the write had begun
        count = 5
        frames.shows(0, held = true)
        assertTrue(frames.behind())
        assertTrue(frames.fresh(1, held = true))
        // it began while the pixels were copied
        var n = 6
        val across = LayerFrames({ n }, { n = 7 }, { }, { })
        across.shows(0, held = true)
        n = 6 // (whatever it says after: what was taken is not known)
        assertTrue(across.behind())
        // a file with no counter
        count = null
        repeat(3) { assertTrue(frames.fresh(2, held = true)); frames.shows(2, held = true); assertTrue(frames.behind()) }
    }

    @Test
    fun aRecordingAndroidLetGoOfOrAnotherScreenIsTakenAnew() {
        frames.shows(0, held = true)
        assertTrue("the window was stopped", frames.fresh(1, held = false))
        assertFalse(frames.fresh(2, held = true))
        assertFalse(frames.behind())
        frames.anew()
        assertTrue(frames.behind())
        assertTrue(frames.fresh(3, held = true))
    }

    // ---- the frames the core hears of ----

    @Test
    fun theCoreHearsOfAFrameOfAndroidsOwnAndTheLineSaysWhyAndHowOldTheCopyWas() {
        count = 100
        frames.fresh(1000, held = true)
        count = 524
        frames.because("a configuration change (keyboard, keyboard hidden)", 21_000)
        frames.fresh(21_050, held = true)
        frames.drawn(21_070, null)
        assertEquals(1, told.size)
        assertEquals(listOf("shell: Android drew the window by itself (a configuration change (keyboard, keyboard hidden) 70 ms before); " +
            "the copy it draws was 20050 ms old and 212 writes of the core's behind, and was taken anew for it; the core draws its picture again"), notes)
        // the next frame, with nothing new and no cause seen lately
        frames.drawn(23_000, null)
        assertEquals("shell: Android drew the window by itself (nothing seen that explains it); the copy it draws was the core's newest picture; " +
            "the core draws its picture again", notes[1])
        assertEquals(2, told.size)
    }

    @Test
    fun theShellsOwnFramesAndThoseUnderTheSystemsWindowAreNoWordForTheCore() {
        frames.asked(1000)
        frames.drawn(1030, null)
        assertEquals(0, told.size + notes.size)
        // one ask is one frame: the next is Android's
        frames.drawn(1060, null)
        assertEquals(1, told.size)
        // an ask that made no frame does not hide one much later
        frames.asked(2000)
        frames.drawn(2000 + LayerFrames.ASKED_MS + 1, null)
        assertEquals(2, told.size)
        frames.drawn(9000, "the window has no focus")
        assertEquals(2, told.size)
        assertTrue(notes.last().endsWith("; the core is not told: the window has no focus"))
    }

    @Test
    fun aFrameWhileThePanelIsNotTheAppsIsNoWordAndTheLineNamesTheOutermostReason() {
        assertEquals(null, LayerFrames.elsewhere(inFront = true, focused = true, over = false, notice = false))
        val away = "the app is not in front, and the return brings the picture"
        val focus = "the window has no focus, and the picture comes with it"
        val over = "the system's window is over the app, and the picture comes after it"
        for (bits in 1 until 16) {
            val (inFront, focused) = Pair(bits and 8 == 0, bits and 4 == 0)
            val why = LayerFrames.elsewhere(inFront, focused, bits and 2 != 0, bits and 1 != 0)
            assertEquals("$bits", if (!inFront) away else if (!focused) focus else if (bits and 2 != 0) over else "a notice of the shell's is up", why)
        }
    }

    /**
     * The tests above walk a model of the window. What ties the rule to the real one is these few lines of
     * the view and the activity, which no test here can start: without the first the old screen comes back
     * over the menu when a keyboard connects, without the second the panel keeps the system's grays.
     */
    @Test
    fun theWindowIsTiedToTheRule() {
        val shell = "src/main/kotlin/io/github/ganten1998/grimoire/shell"
        val view = File("$shell/ScreenView.kt").readText()
        fun body(text: String, head: String) = text.substringAfter(head, "").substringBefore("\n    }\n")
        assertTrue("just before every frame of the window", body(view, "override fun onAttachedToWindow() {").contains("\n        viewTreeObserver.addOnPreDrawListener(beforeDraw)\n"))
        assertTrue("which it lets through", view.contains("\n    private val beforeDraw = ViewTreeObserver.OnPreDrawListener { fresh(); true }\n"))
        assertTrue("the picture is looked at", view.contains("\n    private fun fresh() = layerFrames.fresh(SystemClock.uptimeMillis(), node.hasDisplayList())\n"))
        assertTrue("with the shared screen's counter and pixels", view.contains("\n    val layerFrames = LayerFrames(::written, ::take, { wire.life(Wire.LIFE_REDRAWN); sink(wire) }, "))
        val draw = body(view, "override fun onDraw(canvas: Canvas) {")
        assertTrue("and the view shows that recording, in a frame that goes out", draw.startsWith("\n        if (canvas.isHardwareAccelerated) {\n" +
            "            layerFrames.shows(SystemClock.uptimeMillis(), node.hasDisplayList())\n            canvas.drawRenderNode(node)\n"))
        val activity = File("$shell/ShellActivity.kt").readText()
        assertTrue("after every frame that went out", body(activity, "override fun onCreate(saved: Bundle?) {").contains("\n        window.addOnFrameMetricsAvailableListener({ _, _, _ -> windowDrawn() }, main)\n"))
        val drawn = body(activity, "private fun windowDrawn() {")
        assertTrue(drawn, drawn.trimStart().startsWith("if (!core.running || !driver) return\n"))
        assertTrue(drawn, drawn.contains("LayerFrames.elsewhere(inFront, hasWindowFocus() && !screen.focusLost, screen.systemOver, notice != null)"))
        assertTrue("in front from every resume, whatever it does then", body(activity, "override fun onResume() {").startsWith("\n        super.onResume()\n        inFront = true\n"))
        assertTrue("to the next pause", body(activity, "override fun onPause() {").startsWith("\n        inFront = false\n"))
        assertTrue("the shell's own frames are told apart", body(activity, "private fun askFrame() {").contains("screen.layerFrames.asked(SystemClock.uptimeMillis())\n        screen.invalidate()"))
        assertTrue("one of them before each of the system's windows, by what the last frame holds", activity.contains("\n    private fun syncLayer() { if (screen.layerFrames.behind()) askFrame() }\n"))
        assertEquals("and no other is asked for", 1, Regex("""screen\.(postI|i)nvalidate""").findAll(activity).count())
    }

    @Test
    fun theLinesOfARunAreFewAndTheWordsAreNot() {
        repeat(500) { frames.drawn(it * 10_000L, null); frames.drawn(it * 10_000L + 5, "the app is away") }
        assertEquals(500, told.size)
        assertEquals(LayerFrames.NOTES.sum(), notes.size)
        assertEquals(2, notes.count { it.endsWith(" (the last such line of this run)") })
        frames.anew()
        frames.drawn(9_000_000, null)
        assertEquals(LayerFrames.NOTES.sum() + 1, notes.size)
        // four causes at most, each once, the newest last
        for (i in 1..6) frames.because("cause $i", 10_000_000L + i)
        frames.because("cause 4", 10_000_010)
        frames.drawn(10_000_020, null)
        assertTrue(notes.last(), notes.last().contains("(cause 3 17 ms before, cause 5 15 ms before, cause 6 14 ms before, cause 4 10 ms before)"))
    }

    @Test
    fun aConfigurationChangeIsNamedByItsParts() {
        // a keyboard's two, as Android's log has them ("Config changes=30", "60")
        assertEquals("keyboard, keyboard hidden", LayerFrames.parts(0x30))
        assertEquals("keyboard hidden, navigation", LayerFrames.parts(0x60))
        assertEquals("screen size, 0x2000", LayerFrames.parts(0x2400))
        assertEquals("0x0", LayerFrames.parts(0))
    }

    @Test
    fun theCounterAndTheWordAreWhereThePlatformHasThem() {
        // (screen.rs, every_write_into_the_shared_screen_moves_its_counter_and_no_reading_does)
        assertEquals(listOf(0, 64, 64, 128, 4915200, 2628288), listOf(0, 1, 64, 65, 1920 * 2560, 1872 * 1404).map { LayerFrames.countAt(it) })
        val wire = generateSequence(File("").absoluteFile) { it.parentFile }.map { File(it, "crates/platform/src/wire.rs") }.first { it.isFile }.readText()
        assertTrue(wire.contains("pub const LIFE_REDRAWN: u8 = ${Wire.LIFE_REDRAWN};"))
    }
}
