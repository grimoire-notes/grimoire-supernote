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
     * Today's display (the first option of each), and the experimental modes' first values, from
     * probe 0.9: live ink in gray in mode 12 with flags 0 (it kept the pen's grays; 8 is black and
     * white only on this firmware, 14 flashes); cleaning in mode 3 with flags 0 (it flashed only its
     * own region and fully replaced the old picture, grays kept; 14 did the same).
     */
    val TODAY: IntArray get() = intArrayOf(LIVE_FAST_BINARY, 12, 0, CLEAN_FLASH, 3, 0, TONE_OFF)

    private val KEYS = arrayOf("live", "live_mode", "live_flags", "clean", "clean_mode", "clean_flags", "tone")
    private const val BOOT_COUNT = "boot_count"
    /**
     * Which first values the kept numbers were saved under: whatever a 0.29 build kept (its first
     * values were 8, 1 and 4, 0, and it took modes 0, 22 and 23) gives way to today's display and
     * today's first values.
     */
    private const val DEFAULTS = "defaults"
    private const val DEFAULTS_NOW = 3
    private const val BOOT_AT = "boot_at"
    /** Two readings of when this boot began differ by less than this within one boot (ms). */
    private const val BOOT_SLACK_MS = 10_000L

    /**
     * A driver mode the lab may send: 1 to 15. Never 16 to 21 (A2 enter, reset, suspend, resume,
     * power off, force full), which change the driver's state; nor 0, 22 and 23, which the driver
     * refused in probe 0.9 (EINVAL); nor any above 23. The platform refuses them again
     * (crates/platform/src/lab.rs, mode_allowed).
     */
    fun modeAllowed(mode: Int): Boolean = mode in 1..15

    /** The modes the driver itself refused in probe 0.9 (EINVAL). */
    val DRIVER_REFUSES = intArrayOf(0, 22, 23)

    /**
     * Flags the lab may send: the ones the firmware's own display library sends (0, 1, 5, 9 and
     * 16). No other bit has been seen, and what one would do is unknown; the platform refuses
     * the others again.
     */
    val FLAGS_SEEN = intArrayOf(0, 1, 5, 9, 16)
    fun flagsAllowed(flags: Int): Boolean = flags in FLAGS_SEEN

    /** Why a mode is refused, in the Lab's words. */
    fun refusedWhy(mode: Int): String = when {
        mode in 16..21 -> "modes 16 to 21 change the driver's state (A2 enter, reset, suspend, resume, power off, force full)"
        mode in DRIVER_REFUSES -> "the driver refuses modes 0, 22 and 23 (probe 0.9: refused, nothing drawn)"
        else -> "only modes 1 to 15 draw a picture on this driver"
    }

    /**
     * A warning for a mode and flags the Lab takes but probe 0.9 saw blacken or blank the area,
     * null for the others: they are his to try, and Restore or a reboot undoes them.
     */
    fun caution(mode: Int, flags: Int): String? = when {
        mode == 13 -> "probe 0.9 saw mode 13 turn the area black"
        mode == 1 -> "probe 0.9 saw mode 1 flash the area to blank"
        mode == 8 && flags == 9 -> "probe 0.9 saw mode 8 with flags 9 turn the area black"
        else -> null
    }

    /**
     * The warnings (`caution`) for the experimental options in use in `n`, as what and why: live ink
     * while it is fast gray, cleaning while it is a region clean (alone or with the flash). None for
     * an option not in use, whatever its mode and flags fields hold: nothing is sent in them, and the
     * platform warns the same way (crates/platform/src/lab.rs, `ok`).
     */
    fun cautions(n: IntArray): List<Pair<String, String>> = listOfNotNull(
        if (n[LIVE] == LIVE_FAST_GRAY) caution(n[LIVE_MODE], n[LIVE_FLAGS])?.let { "live ink" to it } else null,
        if (n[CLEAN] == CLEAN_REGION || n[CLEAN] == CLEAN_BOTH) caution(n[CLEAN_MODE], n[CLEAN_FLAGS])?.let { "cleaning" to it } else null,
    )

    /** What probe 0.9 saw, one line per mode (16 to 21 as one), as the Lab's help text lists it. */
    val PROBE_09 = listOf(
        "0: refused by the driver (EINVAL); refused here",
        "1: flashes the area to blank (warned)",
        "2: like mode 7 (sweep A)",
        "3: flashes only its own region and fully replaces the old picture, grays kept: the region clean to try first (a second white cleans the faint ghost)",
        "4: like mode 7 (sweep A)",
        "5: like mode 7 (sweep A)",
        "6: like mode 7 (sweep A)",
        "7: today's gray update: grays kept",
        "8: sweep A like 7; sweep B black and white only, like 9 (flags 0, 1); flags 9 turns the area black (warned)",
        "9: today's live ink, black and white dots",
        "10: like mode 7 (sweep A)",
        "11: like mode 7 (sweep A)",
        "12: sweep A like 7; grays kept in sweep B (flags 0, 1): the fast gray to try",
        "13: turns the area black (warned)",
        "14: flashes only its own region, grays kept: a region clean like 3",
        "15: accepted, no visible change",
        "16 to 21: change the driver's state; refused here",
        "22: refused by the driver (EINVAL); refused here",
        "23: refused by the driver (EINVAL); refused here",
    )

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
     * (the system's boot count differs, or when the boot began does), all today's when a 0.29
     * build kept them (DEFAULTS), and today's for any number the platform would not take.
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
            if (p.getInt(DEFAULTS, 0) < DEFAULTS_NOW) today else kept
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
            e.putInt(DEFAULTS, DEFAULTS_NOW)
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
