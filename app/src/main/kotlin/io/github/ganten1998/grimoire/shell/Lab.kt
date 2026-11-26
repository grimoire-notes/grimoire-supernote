package io.github.ganten1998.grimoire.shell

import android.content.Context
import android.os.SystemClock
import android.provider.Settings
import kotlin.math.abs

/**
 * The display lab's settings, as the "Grimoire Lab" screen (LabActivity) keeps them in the app's
 * own storage: seven numbers, in the order of the platform's crates/platform/src/lab.rs, which says
 * what each does. The program is told them at its start (GRIMOIRE_LAB, Core.start) and at every
 * resume (Wire.lab, before the resume), so a change made on the Lab is in force when Grimoire is
 * back, without a restart. The first option of each is Grimoire as it was: Restore is the first of
 * each.
 *
 * The options hold for one boot of the tablet only: after a reboot they are today's again (the
 * driver mode and flags typed in stay in their fields), so a reboot undoes whatever the Lab chose,
 * also when Grimoire is the first app opened after it.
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

    /** The three options (the others are an option's mode and flags). */
    val OPTIONS = intArrayOf(LIVE, CLEAN, TONE)

    /**
     * Today's display, and the experimental modes' first values: the driver modes inventory's best
     * candidates (live ink in mode 8 with flags 1, the firmware's own highlighter pen, which draws
     * gray; cleaning in mode 4 with flags 0, what the firmware sends for its GL).
     */
    val TODAY: IntArray get() = intArrayOf(LIVE_FAST_BINARY, 8, 1, CLEAN_FLASH, 4, 0, TONE_OFF)

    private val KEYS = arrayOf("live", "live_mode", "live_flags", "clean", "clean_mode", "clean_flags", "tone")
    private const val BOOT_COUNT = "boot_count"
    private const val BOOT_AT = "boot_at"
    /** Two readings of when this boot began differ by less than this within one boot (ms). */
    private const val BOOT_SLACK_MS = 10_000L

    /**
     * A driver mode the lab may send: one the firmware lists as a picture, 0 to 15, 22 and 23.
     * Never 16 to 21 (A2 enter, reset, suspend, resume, power off, force full), which change the
     * driver's state; the platform refuses them again.
     */
    fun modeAllowed(mode: Int): Boolean = mode in 0..15 || mode == 22 || mode == 23

    /**
     * Flags the lab may send: the ones the firmware's own display library sends (0, 1, 5, 9 and
     * 16). No other bit has been seen, and what one would do is unknown; the platform refuses
     * the others again.
     */
    val FLAGS_SEEN = intArrayOf(0, 1, 5, 9, 16)
    fun flagsAllowed(flags: Int): Boolean = flags in FLAGS_SEEN

    /** Why a mode is refused, in the Lab's words. */
    fun refusedWhy(mode: Int): String =
        if (mode in 16..21) "modes 16 to 21 change the driver's state (A2 enter, reset, suspend, resume, power off, force full)"
        else "only 0 to 15, 22 and 23 are in the firmware's list"

    /** Why flags are refused, in the Lab's words. */
    const val FLAGS_WHY = "the firmware only ever sends flags 0, 1, 5, 9 and 16"

    private fun prefs(context: Context) = context.getSharedPreferences("lab", Context.MODE_PRIVATE)

    /** The system's count of boots, -1 where it keeps none. */
    private fun bootCount(context: Context): Int =
        try { Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, -1) } catch (_: Throwable) { -1 }

    /** When this boot began, on the wall clock (ms). */
    private fun bootAt(): Long = System.currentTimeMillis() - SystemClock.elapsedRealtime()

    /**
     * The numbers in force: as kept, but the options today's when they were kept in another boot
     * (the system's boot count differs, or when the boot began does), and today's for any number
     * the platform would not take.
     */
    fun load(context: Context): IntArray {
        val today = TODAY
        val n = try {
            val p = prefs(context)
            val kept = IntArray(KEYS.size) { p.getInt(KEYS[it], today[it]) }
            val count = bootCount(context)
            val keptCount = p.getInt(BOOT_COUNT, -1)
            val sameCount = count < 0 || keptCount < 0 || count == keptCount
            val sameAt = abs(p.getLong(BOOT_AT, Long.MIN_VALUE / 2) - bootAt()) < BOOT_SLACK_MS
            if (!sameCount || !sameAt) for (at in OPTIONS) kept[at] = today[at]
            kept
        } catch (_: Throwable) { return today }
        if (n[LIVE] !in 0..2) n[LIVE] = today[LIVE]
        if (n[CLEAN] !in 0..2) n[CLEAN] = today[CLEAN]
        if (n[TONE] !in 0 until TONES) n[TONE] = today[TONE]
        for (at in intArrayOf(LIVE_MODE, CLEAN_MODE)) if (!modeAllowed(n[at])) n[at] = today[at]
        for (at in intArrayOf(LIVE_FLAGS, CLEAN_FLAGS)) if (!flagsAllowed(n[at])) n[at] = today[at]
        return n
    }

    /** Keeps the numbers for this boot, at once (commit: Grimoire reads them as it comes back). */
    fun save(context: Context, n: IntArray) {
        try {
            val e = prefs(context).edit()
            for (i in KEYS.indices) e.putInt(KEYS[i], n[i])
            e.putInt(BOOT_COUNT, bootCount(context))
            e.putLong(BOOT_AT, bootAt())
            e.commit()
        } catch (_: Throwable) { }
    }

    /** Whether two sets of numbers show the same display (an option's mode and flags count only under it). */
    fun sameDisplay(a: IntArray, b: IntArray): Boolean = describe(a) == describe(b)

    /** The settings in words, as the Lab's status line has them. */
    fun describe(n: IntArray): String {
        val live = when (n[LIVE]) {
            LIVE_FAST_GRAY -> "fast gray in mode ${n[LIVE_MODE]}, flags ${n[LIVE_FLAGS]}"
            LIVE_SPLIT -> "split"
            else -> "fast binary (today)"
        }
        val clean = when (n[CLEAN]) {
            CLEAN_REGION -> "region clean in mode ${n[CLEAN_MODE]}, flags ${n[CLEAN_FLAGS]}"
            CLEAN_BOTH -> "region clean in mode ${n[CLEAN_MODE]}, flags ${n[CLEAN_FLAGS]}, then the flash"
            else -> "firmware flash (today)"
        }
        val tone = when (n[TONE]) { 1 -> "darker A"; 2 -> "darker B"; 3 -> "darker C"; else -> "off (today)" }
        return "live ink $live; cleaning $clean; tone $tone"
    }

    /** GRIMOIRE_LAB: the numbers split by commas. */
    fun envText(n: IntArray): String = n.joinToString(",")
}
