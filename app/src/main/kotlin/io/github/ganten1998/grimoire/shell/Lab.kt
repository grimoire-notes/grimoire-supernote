package io.github.ganten1998.grimoire.shell

import android.content.Context

/**
 * The display lab's settings, as the "Grimoire Lab" screen (LabActivity) keeps them in the app's
 * own storage: seven numbers, in the order of the platform's crates/platform/src/lab.rs, which says
 * what each does. The program is told them at its start (GRIMOIRE_LAB, Core.start) and at every
 * resume (Wire.lab, before the resume), so a change made on the Lab is in force when Grimoire is
 * back, without a restart. The first option of each is Grimoire as it was: Restore is the first of
 * each.
 */
object Lab {
    const val LIVE_FAST_BINARY = 0
    const val LIVE_FAST_GRAY = 1
    const val LIVE_SPLIT = 2
    const val CLEAN_FLASH = 0
    const val CLEAN_REGION = 1
    const val CLEAN_BOTH = 2
    const val TONE_OFF = 0
    const val TONES = 4

    /** Where each number is: live ink, its mode, its flags, cleaning, its mode, its flags, tone. */
    const val LIVE = 0
    const val LIVE_MODE = 1
    const val LIVE_FLAGS = 2
    const val CLEAN = 3
    const val CLEAN_MODE = 4
    const val CLEAN_FLAGS = 5
    const val TONE = 6

    /**
     * Today's display, and the experimental modes' first values: the driver modes inventory's best
     * candidates (live ink in mode 8 with flags 1, the firmware's own highlighter pen, which draws
     * gray; cleaning in mode 4 with flags 0, what the firmware sends for its GL).
     */
    val TODAY: IntArray get() = intArrayOf(LIVE_FAST_BINARY, 8, 1, CLEAN_FLASH, 4, 0, TONE_OFF)

    private val KEYS = arrayOf("live", "live_mode", "live_flags", "clean", "clean_mode", "clean_flags", "tone")

    /**
     * A driver mode the lab may send: one the firmware lists as a picture, 0 to 15, 22 and 23.
     * Never 16 to 21 (A2 enter, reset, suspend, resume, power off, force full), which change the
     * driver's state; the platform refuses them again.
     */
    fun modeAllowed(mode: Int): Boolean = mode in 0..15 || mode == 22 || mode == 23

    fun flagsAllowed(flags: Int): Boolean = flags in 0..255

    /** Why a mode is refused, in the Lab's words. */
    fun refusedWhy(mode: Int): String =
        if (mode in 16..21) "modes 16 to 21 change the driver's state (A2 enter, reset, suspend, resume, power off, force full)"
        else "only 0 to 15, 22 and 23 are in the firmware's list"

    private fun prefs(context: Context) = context.getSharedPreferences("lab", Context.MODE_PRIVATE)

    /** The numbers as kept; today's for any the platform would not take. */
    fun load(context: Context): IntArray {
        val today = TODAY
        val n = try {
            val p = prefs(context)
            IntArray(KEYS.size) { p.getInt(KEYS[it], today[it]) }
        } catch (_: Throwable) { return today }
        if (n[LIVE] !in 0..2) n[LIVE] = today[LIVE]
        if (n[CLEAN] !in 0..2) n[CLEAN] = today[CLEAN]
        if (n[TONE] !in 0 until TONES) n[TONE] = today[TONE]
        for (at in intArrayOf(LIVE_MODE, CLEAN_MODE)) if (!modeAllowed(n[at])) n[at] = today[at]
        for (at in intArrayOf(LIVE_FLAGS, CLEAN_FLAGS)) if (!flagsAllowed(n[at])) n[at] = today[at]
        return n
    }

    fun save(context: Context, n: IntArray) {
        try {
            val e = prefs(context).edit()
            for (i in KEYS.indices) e.putInt(KEYS[i], n[i])
            e.apply()
        } catch (_: Throwable) { }
    }

    /** GRIMOIRE_LAB: the numbers split by commas. */
    fun envText(n: IntArray): String = n.joinToString(",")
}
