package io.github.ganten1998.grimoire.shell

/**
 * Whether something of the system's is over the app, as the shell knows it, and what the core is
 * told of it (ScreenView keeps one; SystemCoverTest walks it). `tell` sends the core a LIFE record,
 * `note` writes a line for the log.
 */
class SystemCover(private val tell: (Int) -> Unit, private val note: (String) -> Unit) {
    /**
     * Something of the system's is over the app, or was since the core last had the whole panel
     * (its toolbar, its side menu): the core was told (LIFE_COVERED), and trusts nothing it knew
     * of the panel meanwhile. When the focus comes back, or at the next pen or finger that is the
     * app's, it is told the system's window is gone (LIFE_EXPOSED) and draws its picture again,
     * cleanly. Only what the system really shows counts: the side strip's keys, which a hand
     * resting on the strip sends too, are not a cover (crates/platform/src/pens.rs). (A pause and
     * a resume end the core's cover; this one stays until the focus is back, as before, and the
     * core lets that exposure go while the wake's own pictures are coming.)
     */
    var covered = false
        private set

    /**
     * The system's side bar or status bar shows, by its own word (ShellActivity, systemBars), and
     * has not said it is gone. Cleared at a pause, when its word is not heard, and when the focus
     * comes back (`gaveBack`).
     */
    var barsShowing = false
        private set

    /**
     * Something of the system's is over the app as far as the shell knows: the core was told
     * (`covered`), or the bar's own word says it shows. No flash is asked for then (`noFlash`):
     * the system's broadcast comes a moment before its window takes the focus, and a flash
     * between the two would meet the system's drawing (crates/platform/src/flash.rs, note 4).
     */
    val over: Boolean get() = covered || barsShowing

    /** The window lost the focus to something of the system's and has not had it back. */
    var focusLost = false
        private set

    /** Something of the system's is coming over the app (`why`, for the log): the core is told once. */
    fun covers(why: String) {
        if (covered) return
        covered = true
        note("shell: $why; the core is told the system's window is over the app")
        tell(Wire.LIFE_COVERED)
    }

    fun barsShow() {
        barsShowing = true
        covers("the system's side bar or status bar shows")
    }

    fun barsGone(focused: Boolean) {
        barsShowing = false
        exposed("the system's side bar or status bar is gone", focused)
    }

    fun barsForgotten() { barsShowing = false }

    /**
     * The system's window is gone (`why`, for the log), unless the focus is still away (`focused`
     * false) or the system's bar still shows: a pen over the part of the app the side menu leaves
     * free is not its going. The focus coming back is (`gaveBack`).
     */
    fun exposed(why: String, focused: Boolean) {
        if (!covered || barsShowing || !focused) return
        covered = false
        note("shell: $why; asking the core for a clean picture")
        tell(Wire.LIFE_EXPOSED)
    }

    /** The window lost the focus: the system's window is over the app. */
    fun lostFocus() {
        focusLost = true
        covers("the window lost the focus")
    }

    /**
     * The window has the focus. True when it had lost it, so the system's window is gone again and the
     * panel is owed the app's picture, cleanly (`gaveBack`). So it is whether or not a program runs to
     * be told. Through 2.4.0-beta.1 the shell passed over a focus that came back while none ran (behind
     * "Grimoire stopped", or from the files permission before the first start), and took the window for
     * one without the focus through the next run, until the focus went and came once more: no flash of
     * the firmware's was asked for, and no word of Android's own frames would have been told.
     */
    fun gotFocus(): Boolean {
        if (!focusLost) return false
        focusLost = false
        gaveBack()
        return true
    }

    /** The system's window is gone again: the panel is owed the app's picture, cleanly. */
    private fun gaveBack() {
        note("shell: the focus is back; asking the core for a clean picture")
        covered = false
        // (the system's window that had the focus is gone, whatever its bar last said: a "gone"
        // missed, from onPause to onResume or out of order, would otherwise hold off every later
        // exposure by input, including the one after a two-finger cover whose toolbar never takes
        // the focus)
        barsShowing = false
        tell(Wire.LIFE_EXPOSED)
    }

    companion object {
        /**
         * Why the firmware's flash is not asked for now (ShellActivity, flash), or null when it
         * may be: the window has no focus, or lost it and has not had it back (`focusLost`), or the
         * system's window or bar is over the app (`over`). Either way the repaint that follows the
         * system's window brings its own. The words go into the log.
         */
        fun noFlash(focused: Boolean, lostFocus: Boolean, over: Boolean): String? = when {
            !focused || lostFocus -> "the window has no focus"
            over -> "the system's window is over the app"
            else -> null
        }
    }
}
