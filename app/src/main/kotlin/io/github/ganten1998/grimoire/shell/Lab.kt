package io.github.ganten1998.grimoire.shell

import android.content.Context
import android.os.SystemClock
import android.provider.Settings
import kotlin.math.abs

/**
 * The display lab's settings, as the "Grimoire Lab" screen (LabActivity) keeps them in the app's
 * own storage: nine numbers, in the order of the platform's crates/platform/src/lab.rs, which says
 * what each does. The program is told them at its start (GRIMOIRE_LAB, Core.start) and at every
 * resume (Wire.lab, before the resume), so a change made on the Lab is in force when Grimoire is
 * back, without a restart. Restore puts the defaults back (DEFAULT).
 *
 * The options hold for one boot of the tablet only: after a reboot they are the defaults again
 * (the region clean's mode and flags too, since the default cleaning uses them), so a reboot
 * undoes whatever the Lab chose, also when Grimoire is the first app opened after it.
 */
object Lab {
    /** The pen's rect in black and white dots (fast binary): the default until 0.32. */
    const val LIVE_FAST_BINARY = 0
    /** Live ink in gray until 0.30: gone (the driver refused it with ENOMEM at every pen update). */
    const val LIVE_FAST_GRAY_GONE = 1
    const val LIVE_SPLIT = 2
    /**
     * By the core's rule across the whole width: only the pixels the pen changed move, toward what
     * the panel shows (the default since 0.33). It was live ink Solid in 0.32, whose own threshold
     * is gone: the core's Ink edges setting draws the solid pens black itself now.
     */
    const val LIVE_RULE = 3
    const val CLEAN_FLASH = 0
    const val CLEAN_REGION = 1
    const val CLEAN_BOTH = 2
    const val TONE_OFF = 0
    const val TONES = 4

    /**
     * Where each number is: live ink, two not used any more (live ink in gray's mode and flags
     * until 0.30: always 0), cleaning, its mode, its flags, tone, one not used any more (the Ink of
     * 0.31 and 0.32, retired in 0.33: always 0), live ink's flags.
     */
    const val LIVE = 0
    const val CLEAN = 3
    const val CLEAN_MODE = 4
    const val CLEAN_FLAGS = 5
    const val TONE = 6
    const val LIVE_FLAGS = 8
    const val COUNT = 9
    /** The numbers not used any more. */
    val UNUSED = intArrayOf(1, 2, 7)

    /** The three options (the others are the cleaning's mode and flags, and live ink's flags). */
    val OPTIONS = intArrayOf(LIVE, CLEAN, TONE)

    /** The live ink options there are, in the Lab's order (the default first). */
    val LIVES = intArrayOf(LIVE_RULE, LIVE_FAST_BINARY, LIVE_SPLIT)

    /**
     * Live ink's flags (its mode 9 requests): 1, as ever, or 5, which the notes app's pen also
     * sends (it looked blacker than 1 in one photo of probe 0.9's). The platform refuses others
     * (crates/platform/src/lab.rs, live_flags_allowed).
     */
    val LIVE_FLAGS_SEEN = intArrayOf(1, 5)
    fun liveFlagsAllowed(flags: Int): Boolean = flags in LIVE_FLAGS_SEEN

    /** Why live ink's flags are refused, in the Lab's words. */
    const val LIVE_FLAGS_WHY = "live ink takes flags 1 or 5 only (5 is the notes app's other flags for its pen)"

    /** Where the pens' look is set now, in the Lab's words (the core's own setting since 0.33). */
    const val INK_EDGES_NOTE =
        "Ink edges (Smooth or Solid) is Grimoire's own setting now: Settings > Pen > Ink edges."

    /**
     * The defaults (the platform's DEFAULT_NUMBERS): live ink by the rule; a region clean in mode
     * 3 with flags 0 (in probe 0.9 it flashed only its own region and fully replaced the old
     * picture, grays kept; in the 0.30 Lab it left no ghosts, as the flash leaves none); no tone.
     */
    val DEFAULT: IntArray get() = intArrayOf(LIVE_RULE, 0, 0, CLEAN_REGION, 3, 0, TONE_OFF, 0, 1)

    /**
     * (live ink's flags are kept as "live_ink_flags": "live_flags" was live ink in gray's until 0.30;
     * "ink" is the retired Ink's, removed at the next save)
     */
    private val KEYS = arrayOf("live", "live_mode", "live_flags", "clean", "clean_mode", "clean_flags", "tone", "ink", "live_ink_flags")
    private const val BOOT_COUNT = "boot_count"
    /**
     * Which build the kept numbers were saved by: what a 0.29 build kept (below SAVED_BY_030; its
     * first values were 8, 1 and 4, 0, and it took modes 0, 22 and 23) gives way to the defaults; a
     * 0.30 build's (SAVED_BY_030) are kept, but for its live ink in gray, which is the default live
     * ink now; a 0.31 build's (4) are kept, with live ink's flags it did not have at 1; a 0.32
     * build's (5) are kept, its live ink Solid as the rule (the same number). Before 0.33 (below
     * SAVED_BY_RULE) the dots were the default live ink, and Done, Back and Restore saved them
     * whether or not he chose them: kept dots from such a build are the default now, the rule. The
     * Ink (0.31 and 0.32) is not read from any: it is a number not used any more.
     */
    private const val SAVED_BY = "defaults"
    private const val SAVED_BY_NOW = 6
    private const val SAVED_BY_RULE = 6
    private const val SAVED_BY_030 = 3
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
     * The warnings (`caution`) for the options in use in `n`, as what and why: cleaning while it is
     * a region clean (alone or with the flash). None while it is the flash alone, whatever its mode
     * and flags fields hold: nothing is sent in them, and the platform warns the same way
     * (crates/platform/src/lab.rs, `ok`).
     */
    fun cautions(n: IntArray): List<Pair<String, String>> = listOfNotNull(
        if (n[CLEAN] == CLEAN_REGION || n[CLEAN] == CLEAN_BOTH) caution(n[CLEAN_MODE], n[CLEAN_FLAGS])?.let { "cleaning" to it } else null,
    )

    /** What probe 0.9 saw, one line per mode (16 to 21 as one), as the Lab's help text lists it. */
    val PROBE_09 = listOf(
        "0: refused by the driver (EINVAL); refused here",
        "1: flashes the area to blank (warned)",
        "2: like mode 7 (sweep A)",
        "3: flashes only its own region and fully replaces the old picture, grays kept: the region clean (the default since 0.31; no ghosts in the 0.30 Lab)",
        "4: like mode 7 (sweep A)",
        "5: like mode 7 (sweep A)",
        "6: like mode 7 (sweep A)",
        "7: the gray update: grays kept",
        "8: sweep A like 7; sweep B black and white only, like 9 (flags 0, 1); flags 9 turns the area black (warned)",
        "9: live ink, black and white dots",
        "10: like mode 7 (sweep A)",
        "11: like mode 7 (sweep A)",
        "12: sweep A like 7; grays kept in sweep B (flags 0, 1); refused as live ink (ENOMEM)",
        "13: turns the area black (warned)",
        "14: flashes only its own region, grays kept: a region clean like 3",
        "15: accepted, no visible change",
        "16 to 21: change the driver's state; refused here",
        "22: refused by the driver (EINVAL); refused here",
        "23: refused by the driver (EINVAL); refused here",
    )

    /** The probe section's note on the option that is gone. */
    const val FAST_GRAY_GONE =
        "Fast gray live ink is gone: in the 0.30 Lab the driver refused mode 12 with ENOMEM at every pen update."

    /** Why flags are refused, in the Lab's words. */
    const val FLAGS_WHY = "the firmware only ever sends flags 0, 1, 5, 9 and 16"

    private fun prefs(context: Context) = context.getSharedPreferences("lab", Context.MODE_PRIVATE)

    /** The system's count of boots, -1 where it keeps none. */
    private fun bootCount(context: Context): Int =
        try { Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, -1) } catch (_: Throwable) { -1 }

    /** When this boot began, on the wall clock (ms). */
    private fun bootAt(): Long = System.currentTimeMillis() - SystemClock.elapsedRealtime()

    /**
     * The numbers in force: as kept (`fromKept`), the defaults when they were kept in another boot
     * (the system's boot count differs, or when the boot began does).
     */
    fun load(context: Context): IntArray {
        val n = try {
            val p = prefs(context)
            val d = DEFAULT
            val kept = IntArray(COUNT) { if (it in UNUSED) 0 else p.getInt(KEYS[it], d[it]) }
            val count = bootCount(context)
            val keptCount = p.getInt(BOOT_COUNT, -1)
            val sameCount = count < 0 || keptCount < 0 || count == keptCount
            val sameAt = abs(p.getLong(BOOT_AT, Long.MIN_VALUE / 2) - bootAt()) < BOOT_SLACK_MS
            fromKept(kept, p.getInt(SAVED_BY, 0), sameCount && sameAt)
        } catch (_: Throwable) { DEFAULT }
        return n
    }

    /**
     * The numbers kept (`kept`, by the build `savedBy` names, in this boot or not) as the ones in
     * force: the defaults for a 0.29 build's, and for any kept in another boot; else as kept, but
     * the default for any number the platform would not take, live ink in gray included (an older
     * build's), the default live ink for the dots of a build before 0.33 (its default), and 0 for
     * the numbers not used any more (the retired Ink's included).
     */
    fun fromKept(kept: IntArray, savedBy: Int, sameBoot: Boolean): IntArray {
        val d = DEFAULT
        if (savedBy < SAVED_BY_030 || !sameBoot) return d
        val n = kept.copyOf(COUNT)
        for (at in UNUSED) n[at] = 0
        if (n[LIVE] !in LIVES || (savedBy < SAVED_BY_RULE && n[LIVE] == LIVE_FAST_BINARY)) n[LIVE] = d[LIVE]
        if (n[CLEAN] !in 0..2) n[CLEAN] = d[CLEAN]
        if (n[TONE] !in 0 until TONES) n[TONE] = d[TONE]
        if (!liveFlagsAllowed(n[LIVE_FLAGS])) n[LIVE_FLAGS] = d[LIVE_FLAGS]
        if (!modeAllowed(n[CLEAN_MODE])) n[CLEAN_MODE] = d[CLEAN_MODE]
        if (!flagsAllowed(n[CLEAN_FLAGS])) n[CLEAN_FLAGS] = d[CLEAN_FLAGS]
        return n
    }

    /** Keeps the numbers for this boot, at once (commit: Grimoire reads them as it comes back). */
    fun save(context: Context, n: IntArray) {
        try {
            val e = prefs(context).edit()
            for (i in KEYS.indices) if (i in UNUSED) e.remove(KEYS[i]) else e.putInt(KEYS[i], n[i])
            e.putInt(BOOT_COUNT, bootCount(context))
            e.putLong(BOOT_AT, bootAt())
            e.putInt(SAVED_BY, SAVED_BY_NOW)
            e.commit()
        } catch (_: Throwable) { }
    }

    /** Whether two sets of numbers show the same display (the cleaning's mode and flags count only under it). */
    fun sameDisplay(a: IntArray, b: IntArray): Boolean = describe(a) == describe(b)

    /** The settings in words, as the Lab's status line has them. */
    fun describe(n: IntArray): String {
        val d = DEFAULT
        fun mark(at: Int) = if (n[at] == d[at] &&
            (at != CLEAN || (n[CLEAN_MODE] == d[CLEAN_MODE] && n[CLEAN_FLAGS] == d[CLEAN_FLAGS])) &&
            (at != LIVE || n[LIVE_FLAGS] == d[LIVE_FLAGS])) " (default)" else ""
        val way = when (n[LIVE]) {
            LIVE_FAST_BINARY -> "dots"
            LIVE_SPLIT -> "split"
            else -> "by the rule"
        }
        val live = if (n[LIVE_FLAGS] != d[LIVE_FLAGS]) "$way, flags ${n[LIVE_FLAGS]}" else way
        val clean = when (n[CLEAN]) {
            CLEAN_REGION -> "region clean in mode ${n[CLEAN_MODE]}, flags ${n[CLEAN_FLAGS]}"
            CLEAN_BOTH -> "region clean in mode ${n[CLEAN_MODE]}, flags ${n[CLEAN_FLAGS]}, then the flash"
            else -> "firmware flash"
        }
        val tone = when (n[TONE]) { 1 -> "darker A"; 2 -> "darker B"; 3 -> "darker C"; else -> "off" }
        return "live ink $live${mark(LIVE)}; cleaning $clean${mark(CLEAN)}; tone $tone${mark(TONE)}"
    }

    /** GRIMOIRE_LAB: the numbers split by commas. */
    fun envText(n: IntArray): String = n.joinToString(",")
}
