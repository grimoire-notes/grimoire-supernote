package io.github.ganten1998.grimoire.shell

/**
 * The frames Android draws of the shell's window: that each shows the core's picture of its moment,
 * and which of them the core must hear of (ScreenView keeps one; LayerFramesTest walks it).
 *
 * The core draws on the panel past Android. What Android draws of the window is the layer: a copy of
 * the shared screen. Android draws it when it likes, and it does not say why. Through 2.4.0-beta.1 the
 * copy was taken only when the view was asked to draw itself, and most of Android's own frames do not
 * ask: they are put together from what each view recorded last. A Bluetooth keyboard that connects
 * changes the configuration twice, and each change can make Android remake the window's surface and draw
 * the window whole from those recordings: the screen of an app that was closed since the copy was last
 * taken went onto the panel over the main menu.
 *
 * So the copy is looked at in the one place every such frame passes, just before it is drawn
 * (`fresh`): Android 11's ViewRootImpl calls the window's pre-draw listeners in performTraversals, and
 * its drawing, performDraw, comes nowhere but right after them. Nothing here asks Android for a frame.
 *
 * The listeners are called for a traversal that then draws nothing, too. The copy taken there goes out
 * with the next frame, whenever that is, and until then the window's last frame is an older picture. That
 * frame is what the system has of the window when something of its own comes over the app. So whether the
 * shell must ask for a frame first (`behind`) goes by the last frame known to hold the copy (`shows`), and
 * not by the copy.
 *
 * `count` is the shared screen's counter of writes (crates/platform/src/screen.rs, `Shared`), null
 * where there is none; `copy` takes the pixels into the layer; `tell` tells the core
 * (Wire.LIFE_REDRAWN); `note` writes a line for the log.
 */
class LayerFrames(
    private val count: () -> Int?,
    private val copy: () -> Unit,
    private val tell: () -> Unit,
    private val note: (String) -> Unit,
) {
    /** The counter as the copy was taken, or null when it cannot be the newest: none yet, no counter, or a write went on under it. */
    private var taken: Int? = null
    /** When it was (uptime ms), and the counter then, for the log. */
    private var takenAt = NEVER
    private var takenCount: Int? = null
    /** `taken` as the view last drew itself: what the window's last frame holds, or something older than that. */
    private var shown: Int? = null

    /** What the copy was before the frame that is coming took it anew: how old (ms), and how many writes behind; null for a copy that was the newest. */
    private class Old(val ms: Long, val writes: Int?)
    private var old: Old? = null

    /** When the shell last asked for a frame itself (uptime ms). */
    private var askedAt = NEVER
    /** The last things seen that can make Android draw the window, each with its time, the newest last. */
    private val causes = ArrayDeque<Pair<String, Long>>()
    /** The lines written so far: of frames the core was told of, and of the others. */
    private val notes = IntArray(2)

    /**
     * The core drew since the view last drew itself, or may have: the window's last frame may be an
     * older picture. (After a frame of Android's own, which had the newest, this still says so: the shell
     * is told of that frame only once it is out, when another copy may have been taken. One frame more
     * under the system's window is what it costs.)
     */
    fun behind(): Boolean {
        val now = count()
        return now == null || now != shown
    }

    /** Another shared screen, or a program started anew: no copy of it is taken yet, and its log counts afresh. */
    fun anew() { taken = null; shown = null; takenAt = NEVER; takenCount = null; old = null; notes.fill(0) }

    /**
     * Android is about to draw the window: the copy is taken anew if the core drew since, or if Android
     * let go of what was recorded (`held` false: a window that was stopped). True when it was taken.
     *
     * The counter is read before the pixels and again after them. It is odd while the core writes. A
     * copy taken across a write is shown, as it is newer than the one before it, but it counts as
     * behind, so the next frame takes it again; and the core draws its picture after such a frame anyway.
     */
    fun fresh(now: Long, held: Boolean): Boolean {
        val before = count()
        if (held && before != null && before == taken) return false
        if (old == null && takenAt != NEVER && (before == null || before != takenCount)) {
            old = Old(now - takenAt, takenCount?.let { was -> before?.let { (it - was + 1) / 2 } })
        }
        copy()
        takenCount = before
        takenAt = now
        taken = if (before != null && before and 1 == 0 && count() == before) before else null
        return true
    }

    /**
     * The view draws itself (ScreenView, onDraw): it was marked for it, or Android let go of what it had
     * recorded. Either way this is a traversal that draws, so the frame goes out, with the newest copy.
     */
    fun shows(now: Long, held: Boolean) {
        fresh(now, held)
        shown = taken
    }

    /** The shell asks for a frame itself: it is no word for the core. */
    fun asked(now: Long) { askedAt = now }

    /** Something that can make Android draw the window (`what`, for the log). */
    fun because(what: String, now: Long) {
        causes.removeAll { it.first == what }
        causes.addLast(Pair(what, now))
        if (causes.size > CAUSES) causes.removeFirst()
    }

    /**
     * Android drew a frame of the window, and it went out. The core hears of it when nobody asked for
     * it and the panel is the app's: the panel holds that frame now, with its grays in the system's
     * tones, and the core draws its picture again (crates/platform/src/redrawn.rs, once for frames that
     * come together). `elsewhere`: why the core is not told otherwise, null when it is (the function of
     * that name, below).
     */
    fun drawn(now: Long, elsewhere: String?) {
        val was = old
        old = null
        if (askedAt != NEVER && now - askedAt <= ASKED_MS) { askedAt = NEVER; return }
        askedAt = NEVER
        val kind = if (elsewhere == null) 0 else 1
        if (notes[kind] < NOTES[kind]) {
            notes[kind]++
            val why = causes.filter { now - it.second <= CAUSE_MS }.joinToString(", ") { "${it.first} ${now - it.second} ms before" }
                .ifEmpty { "nothing seen that explains it" }
            val copy = if (was == null) "the copy it draws was the core's newest picture"
                else "the copy it draws was ${was.ms} ms old" + (was.writes?.let { " and $it writes of the core's behind" } ?: "") + ", and was taken anew for it"
            note("shell: Android drew the window by itself ($why); $copy; " + (elsewhere?.let { "the core is not told: $it" } ?: "the core draws its picture again") +
                if (notes[kind] == NOTES[kind]) " (the last such line of this run)" else "")
        }
        if (elsewhere == null) tell()
    }

    companion object {
        private const val NEVER = Long.MIN_VALUE
        /** A frame this long after the shell asked for one is Android's own again (ms). */
        const val ASKED_MS = 1000L
        /** A cause this long before a frame may explain it (ms). */
        const val CAUSE_MS = 1000L
        /** How many causes are kept. */
        private const val CAUSES = 4
        /** The lines a run of the program writes: of frames the core is told of, and of the others, which every sleep and side menu has. */
        val NOTES = intArrayOf(60, 40)

        /**
         * Why the core is not told of a frame (ShellActivity, windowDrawn), or null when it is: the
         * panel is not the app's then, and the picture comes again after each of these anyway. The
         * words go into the log, the outermost reason first: a sleep takes the focus too, and a window
         * that has taken the focus is also over the app. `focused`: the window has the focus, and had it
         * back if it was lost.
         */
        fun elsewhere(inFront: Boolean, focused: Boolean, over: Boolean, notice: Boolean): String? = when {
            !inFront -> "the app is not in front, and the return brings the picture"
            !focused -> "the window has no focus, and the picture comes with it"
            over -> "the system's window is over the app, and the picture comes after it"
            notice -> "a notice of the shell's is up"
            else -> null
        }

        /**
         * Where the counter lies behind the shared screen's `pixels`: the next multiple of 64
         * (screen.rs, `count_at`), a 32-bit number in the machine's own order.
         */
        fun countAt(pixels: Int): Int = (pixels + 63) / 64 * 64
        const val COUNT_BYTES = 4

        /** The parts of a configuration change (android.content.res.Configuration.diff) as the log names them. */
        fun parts(diff: Int): String {
            val names = PARTS.filter { diff and it.first != 0 }.map { it.second }
            val rest = diff and PARTS.fold(0) { all, it -> all or it.first }.inv()
            return (names + listOfNotNull(if (rest != 0 || diff == 0) "0x${Integer.toHexString(rest)}" else null)).joinToString(", ")
        }
        // (android.content.pm.ActivityInfo's CONFIG_ numbers)
        private val PARTS = listOf(0x10 to "keyboard", 0x20 to "keyboard hidden", 0x40 to "navigation", 0x80 to "orientation",
            0x200 to "ui mode", 0x4 to "locale", 0x400 to "screen size", 0x1000 to "density", 0x40000000 to "font scale")
    }
}
