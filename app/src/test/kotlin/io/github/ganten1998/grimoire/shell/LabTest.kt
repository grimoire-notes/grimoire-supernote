package io.github.ganten1998.grimoire.shell

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The display lab's refusal lists, defaults and what older builds kept (Lab.kt), and that they are
 * the platform's (crates/platform/src/lab.rs), which refuses again before every request.
 */
class LabTest {
    @Test
    fun onlyModes1To15AreTaken() {
        for (mode in -300..300) assertEquals("mode $mode", mode in 1..15, Lab.modeAllowed(mode))
        for (mode in listOf(0, 22, 23)) assertFalse("mode $mode: the driver refuses it", Lab.modeAllowed(mode))
        for (mode in 16..21) assertFalse("mode $mode: changes the driver's state", Lab.modeAllowed(mode))
        assertEquals(listOf(0, 22, 23), Lab.DRIVER_REFUSES.toList())
    }

    @Test
    fun eachRefusalSaysWhy() {
        for (mode in Lab.DRIVER_REFUSES) assertTrue(Lab.refusedWhy(mode), Lab.refusedWhy(mode).startsWith("the driver refuses modes 0, 22 and 23"))
        for (mode in 16..21) assertTrue(Lab.refusedWhy(mode).startsWith("modes 16 to 21 change the driver's state"))
        for (mode in listOf(24, 99, 255, -1)) assertEquals("only modes 1 to 15 draw a picture on this driver", Lab.refusedWhy(mode))
    }

    @Test
    fun onlyTheFirmwaresFlagsAreTaken() {
        for (flags in -300..300) assertEquals("flags $flags", flags in setOf(0, 1, 5, 9, 16), Lab.flagsAllowed(flags))
    }

    @Test
    fun theModesThatBlackenOrBlankTheAreaAreTakenWithAWarning() {
        for ((mode, flags) in listOf(13 to 0, 13 to 1, 1 to 0, 1 to 16, 8 to 9)) {
            assertTrue("$mode/$flags", Lab.modeAllowed(mode) && Lab.flagsAllowed(flags))
            assertNotNull("$mode/$flags", Lab.caution(mode, flags))
        }
        assertTrue(Lab.caution(13, 0)!!.endsWith("turn the area black"))
        assertTrue(Lab.caution(1, 0)!!.endsWith("flash the area to blank"))
        for ((mode, flags) in listOf(12 to 0, 12 to 1, 3 to 0, 14 to 0, 8 to 0, 8 to 1, 7 to 0, 9 to 1, 15 to 0)) {
            assertNull("$mode/$flags", Lab.caution(mode, flags))
        }
    }

    /** As the platform's `ok`: a warning only for the region clean in use, whatever its fields hold otherwise. */
    @Test
    fun aWarningIsOnlyForAnOptionInUse() {
        val n = Lab.DEFAULT
        n[Lab.CLEAN_MODE] = 1
        val clean = "cleaning" to Lab.caution(1, 0)!!
        assertEquals("the default region clean, in mode 1", listOf(clean), Lab.cautions(n))
        n[Lab.CLEAN] = Lab.CLEAN_BOTH
        assertEquals(listOf(clean), Lab.cautions(n))
        n[Lab.CLEAN] = Lab.CLEAN_FLASH
        assertEquals("the flash sends no mode of his", emptyList<Pair<String, String>>(), Lab.cautions(n))
        // in use, with a mode probe 0.9 saw draw a picture: no warning
        n[Lab.CLEAN] = Lab.CLEAN_REGION; n[Lab.CLEAN_MODE] = 3
        assertEquals(emptyList<Pair<String, String>>(), Lab.cautions(n))
        n[Lab.CLEAN_MODE] = 8; n[Lab.CLEAN_FLAGS] = 9
        assertEquals(listOf("cleaning" to Lab.caution(8, 9)!!), Lab.cautions(n))
        // live ink and tone send no mode of his
        for (live in Lab.LIVES) {
            val m = Lab.DEFAULT
            m[Lab.LIVE] = live; m[Lab.TONE] = 3
            assertEquals(emptyList<Pair<String, String>>(), Lab.cautions(m))
        }
    }

    @Test
    fun theDefaultsAreTheRegionCleanTheRuleAndNoTone() {
        val d = Lab.DEFAULT
        assertEquals(listOf(Lab.LIVE_RULE, 0, 0, Lab.CLEAN_REGION, 3, 0, Lab.TONE_OFF, 0, 1), d.toList())
        assertEquals(Lab.COUNT, d.size)
        assertEquals(9, Lab.COUNT)
        assertTrue(Lab.modeAllowed(d[Lab.CLEAN_MODE]))
        assertTrue(Lab.flagsAllowed(d[Lab.CLEAN_FLAGS]))
        assertNull(Lab.caution(d[Lab.CLEAN_MODE], d[Lab.CLEAN_FLAGS]))
        assertEquals("3,0,0,1,3,0,0,0,1", Lab.envText(d))
        assertEquals("live ink by the rule (default); cleaning region clean in mode 3, flags 0 (default); tone off (default)", Lab.describe(d))
        // the region clean in another mode is not the default
        d[Lab.CLEAN_MODE] = 14
        assertEquals("live ink by the rule (default); cleaning region clean in mode 14, flags 0; tone off (default)", Lab.describe(d))
        assertFalse(Lab.sameDisplay(d, Lab.DEFAULT))
        // the cleaning's fields count only under it
        val a = Lab.DEFAULT.also { it[Lab.CLEAN] = Lab.CLEAN_FLASH; it[Lab.CLEAN_MODE] = 7 }
        val b = Lab.DEFAULT.also { it[Lab.CLEAN] = Lab.CLEAN_FLASH; it[Lab.CLEAN_MODE] = 9 }
        assertTrue(Lab.sameDisplay(a, b))
    }

    /** The Ink (0.31 and 0.32) is retired: the core's Ink edges does it. Its number is 0, whatever was kept. */
    @Test
    fun theRetiredInksNumberIsZeroAndChangesNothing() {
        assertEquals(listOf(1, 2, 7), Lab.UNUSED.toList())
        assertEquals(listOf(Lab.LIVE, Lab.CLEAN, Lab.TONE), Lab.OPTIONS.toList())
        for (ink in 0..9) {
            val kept = Lab.DEFAULT.also { it[7] = ink; it[Lab.LIVE] = Lab.LIVE_SPLIT }
            val n = Lab.fromKept(kept, 5, sameBoot = true)
            assertEquals("ink $ink", Lab.DEFAULT.also { it[Lab.LIVE] = Lab.LIVE_SPLIT }.toList(), n.toList())
            assertTrue("ink $ink", Lab.sameDisplay(kept, n))
        }
        assertFalse(Lab.describe(Lab.DEFAULT).contains("; ink"))
        assertEquals("Ink edges (Smooth or Solid) is Grimoire's own setting now: Settings > Pen > Ink edges.", Lab.INK_EDGES_NOTE)
    }

    @Test
    fun eachLiveInkHasItsWordsAndItsFlagsShowWhenNotTheDefault() {
        fun live(n: IntArray) = Lab.describe(n).substringAfter("live ink ").substringBefore(";")
        assertEquals(listOf("by the rule (default)", "dots", "split"),
            Lab.LIVES.map { way -> live(Lab.DEFAULT.also { it[Lab.LIVE] = way }) })
        val dots5 = Lab.DEFAULT.also { it[Lab.LIVE] = Lab.LIVE_FAST_BINARY; it[Lab.LIVE_FLAGS] = 5 }
        assertEquals("live ink dots, flags 5; cleaning region clean in mode 3, flags 0 (default); tone off (default)", Lab.describe(dots5))
        assertEquals("0,0,0,1,3,0,0,0,5", Lab.envText(dots5))
        // flags 5 on the default live ink: not the default any more, and not the same display
        val five = Lab.DEFAULT.also { it[Lab.LIVE_FLAGS] = 5 }
        assertEquals("by the rule, flags 5", live(five))
        assertFalse(Lab.sameDisplay(five, Lab.DEFAULT))
    }

    @Test
    fun liveInksFlagsAreOneOrTheNotesAppsFive() {
        for (flags in -300..300) assertEquals("flags $flags", flags == 1 || flags == 5, Lab.liveFlagsAllowed(flags))
        assertEquals(listOf(1, 5), Lab.LIVE_FLAGS_SEEN.toList())
        // both are flags the firmware sends (the region clean's list has them)
        for (flags in Lab.LIVE_FLAGS_SEEN) assertTrue(Lab.flagsAllowed(flags))
        assertTrue(Lab.LIVE_FLAGS_WHY.contains("1 or 5"))
        for (line in listOf(Lab.INK_EDGES_NOTE, Lab.LIVE_FLAGS_WHY)) assertFalse(line, line.contains(0x2014.toChar()))
    }

    /** What an older build kept is in force as far as the platform takes it; its removed option is the default. */
    @Test
    fun settingsKeptByOlderBuildsMapToTheDefaultsWhereTheyNamedARemovedOption() {
        // a 0.30 build's: fast gray in mode 12, the flash, darker B (seven numbers, no ink)
        // (load() reads the live ink flags a build before 0.32 did not keep as their default, 1)
        val kept030 = intArrayOf(Lab.LIVE_FAST_GRAY_GONE, 12, 0, Lab.CLEAN_FLASH, 3, 0, 2, 0, 1)
        val n = Lab.fromKept(kept030, 3, sameBoot = true)
        assertEquals(listOf(Lab.LIVE_RULE, 0, 0, Lab.CLEAN_FLASH, 3, 0, 2, 0, 1), n.toList())
        // its split and its region clean in mode 14 stay
        val split = Lab.fromKept(intArrayOf(Lab.LIVE_SPLIT, 12, 0, Lab.CLEAN_REGION, 14, 16, 1, 0, 1), 3, sameBoot = true)
        assertEquals(listOf(Lab.LIVE_SPLIT, 0, 0, Lab.CLEAN_REGION, 14, 16, 1, 0, 1), split.toList())
        // a 0.29 build's, or any from another boot: the defaults
        assertEquals(Lab.DEFAULT.toList(), Lab.fromKept(intArrayOf(2, 8, 1, 2, 4, 0, 3, 0, 1), 0, sameBoot = true).toList())
        assertEquals(Lab.DEFAULT.toList(), Lab.fromKept(intArrayOf(2, 0, 0, 2, 4, 0, 3, 2, 5), 5, sameBoot = false).toList())
        // a 0.31 build's (eight numbers, no live ink flags): kept, flags 1, its Ink (crisp + extrude) 0
        val kept031 = intArrayOf(Lab.LIVE_SPLIT, 0, 0, Lab.CLEAN_BOTH, 14, 0, 3, 2)
        assertEquals(listOf(Lab.LIVE_SPLIT, 0, 0, Lab.CLEAN_BOTH, 14, 0, 3, 0, 1), Lab.fromKept(kept031, 4, sameBoot = true).toList())
        // a 0.32 build's notes app's way (Solid, binary with no second pass, flags 5): the rule in
        // flags 5 (Solid's number), its Ink 0
        val kept032 = intArrayOf(3, 0, 0, Lab.CLEAN_REGION, 3, 0, 0, 4, 5)
        assertEquals(listOf(Lab.LIVE_RULE, 0, 0, Lab.CLEAN_REGION, 3, 0, 0, 0, 5), Lab.fromKept(kept032, 5, sameBoot = true).toList())
        // the dots of a build before 0.33, its default, which Done, Back and Restore saved whether
        // he chose them or not: the default now, the rule (a 0.32 build's defaults, a 0.31 build's
        // dots in flags 5, a 0.30 build's)
        assertEquals(Lab.DEFAULT.toList(), Lab.fromKept(intArrayOf(0, 0, 0, 1, 3, 0, 0, 0, 1), 5, sameBoot = true).toList())
        assertEquals(listOf(Lab.LIVE_RULE, 0, 0, Lab.CLEAN_FLASH, 3, 0, 1, 0, 5), Lab.fromKept(intArrayOf(0, 0, 0, Lab.CLEAN_FLASH, 3, 0, 1, 2, 5), 4, sameBoot = true).toList())
        assertEquals(Lab.LIVE_RULE, Lab.fromKept(intArrayOf(0, 0, 0, Lab.CLEAN_FLASH, 3, 0, 0), 3, sameBoot = true)[Lab.LIVE])
        // this build's own, kept as they are, the dots and flags 5 included
        val own = intArrayOf(Lab.LIVE_FAST_BINARY, 0, 0, Lab.CLEAN_BOTH, 14, 16, 2, 0, 5)
        assertEquals(own.toList(), Lab.fromKept(own, 6, sameBoot = true).toList())
        // numbers the platform would not take: the default for each
        val bad = Lab.fromKept(intArrayOf(9, 7, 7, 5, 17, 2, 9, 5, 7), 5, sameBoot = true)
        assertEquals(Lab.DEFAULT.toList(), bad.toList())
        for (flags in listOf(0, 2, 9, 16)) {
            val m = Lab.fromKept(intArrayOf(Lab.LIVE_SPLIT, 0, 0, Lab.CLEAN_REGION, 3, 0, 0, 0, flags), 5, sameBoot = true)
            assertEquals("flags $flags", 1, m[Lab.LIVE_FLAGS])
            assertEquals(Lab.LIVE_SPLIT, m[Lab.LIVE])
        }
    }

    @Test
    fun theHelpTextHasOneLinePerModeAndSaysFastGrayIsGone() {
        val heads = Lab.PROBE_09.map { it.substringBefore(":") }
        val want = (0..15).map { "$it" } + "16 to 21" + listOf("22", "23")
        assertEquals(want, heads)
        for (line in Lab.PROBE_09 + Lab.FAST_GRAY_GONE) assertFalse(line, line.contains(0x2014.toChar()))
        for (mode in Lab.DRIVER_REFUSES) assertTrue(Lab.PROBE_09[if (mode == 0) 0 else mode - 5].contains("refused"))
        assertTrue(Lab.FAST_GRAY_GONE.contains("ENOMEM"))
        assertTrue(Lab.PROBE_09[12].contains("ENOMEM"))
    }

    /** The platform's lists, read from its source: the same modes, flags, defaults and order. */
    @Test
    fun theListsAreThePlatforms() {
        val rs = File(rootDir(), "crates/platform/src/lab.rs").readText()
        val pattern = Regex("""matches!\(mode, ([^)]*)\)""").find(rs)!!.groupValues[1]
        val platformModes = (0..255).filter { mode ->
            pattern.split("|").map { it.trim() }.any { part ->
                if ("..=" in part) part.substringBefore("..=").toInt() <= mode && mode <= part.substringAfter("..=").toInt()
                else part.toInt() == mode
            }
        }
        assertEquals((0..255).filter { Lab.modeAllowed(it) }, platformModes)
        fun list(name: String) = Regex("""pub const $name: \[u8; \w+] = \[([^\]]*)]""").find(rs)!!.groupValues[1]
            .split(",").map { it.trim().toInt() }
        assertEquals(Lab.DRIVER_REFUSES.toList(), list("DRIVER_REFUSES"))
        assertEquals(Lab.FLAGS_SEEN.toList(), list("FLAGS_SEEN"))
        assertEquals(Lab.LIVE_FLAGS_SEEN.toList(), list("LIVE_FLAGS_SEEN"))
        assertEquals(Lab.DEFAULT.toList(), list("DEFAULT_NUMBERS"))
        fun constOf(name: String) = Regex("""pub const $name: \w+ = (\d+);""").find(rs)!!.groupValues[1].toInt()
        assertEquals(Lab.COUNT, constOf("NUMBERS"))
        assertEquals(Lab.DEFAULT[Lab.CLEAN_MODE], constOf("CLEAN_MODE_FIRST"))
        assertEquals(Lab.DEFAULT[Lab.CLEAN_FLAGS], constOf("CLEAN_FLAGS_FIRST"))
        assertEquals(Lab.DEFAULT[Lab.LIVE_FLAGS], constOf("LIVE_FLAGS_FIRST"))
        for ((kt, name) in listOf(Lab.LIVE_FAST_BINARY to "LIVE_FAST_BINARY", Lab.LIVE_FAST_GRAY_GONE to "LIVE_FAST_GRAY_GONE",
                Lab.LIVE_SPLIT to "LIVE_SPLIT", Lab.LIVE_RULE to "LIVE_RULE", Lab.CLEAN_FLASH to "CLEAN_FLASH", Lab.CLEAN_REGION to "CLEAN_REGION",
                Lab.CLEAN_BOTH to "CLEAN_BOTH", Lab.TONE_OFF to "TONE_OFF")) {
            assertEquals(name, kt, constOf(name))
        }
        // the Ink's constants are gone from the platform too (retired in 0.33)
        assertFalse(Regex("""pub const INK_\w+""").containsMatchIn(rs))
    }

    /** The repository's root, from the module's folder (Gradle's working folder for unit tests). */
    private fun rootDir(): File {
        var dir: File? = File("").absoluteFile
        while (dir != null && !File(dir, "crates/platform/src/lab.rs").isFile) dir = dir.parentFile
        return dir ?: error("crates/platform/src/lab.rs not found above ${File("").absolutePath}")
    }
}
