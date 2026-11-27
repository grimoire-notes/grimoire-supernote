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
        // live ink, tone and ink send no mode of his
        for (live in Lab.LIVES) for (ink in 0 until Lab.INKS) {
            val m = Lab.DEFAULT
            m[Lab.LIVE] = live; m[Lab.INK] = ink; m[Lab.TONE] = 3
            assertEquals(emptyList<Pair<String, String>>(), Lab.cautions(m))
        }
    }

    @Test
    fun theDefaultsAreTheRegionCleanTheDotsNoToneAndNoInk() {
        val d = Lab.DEFAULT
        assertEquals(listOf(Lab.LIVE_FAST_BINARY, 0, 0, Lab.CLEAN_REGION, 3, 0, Lab.TONE_OFF, Lab.INK_OFF), d.toList())
        assertEquals(Lab.COUNT, d.size)
        assertTrue(Lab.modeAllowed(d[Lab.CLEAN_MODE]))
        assertTrue(Lab.flagsAllowed(d[Lab.CLEAN_FLAGS]))
        assertNull(Lab.caution(d[Lab.CLEAN_MODE], d[Lab.CLEAN_FLAGS]))
        assertEquals("0,0,0,1,3,0,0,0", Lab.envText(d))
        assertEquals("live ink fast binary (default); cleaning region clean in mode 3, flags 0 (default); tone off (default); ink off (default)", Lab.describe(d))
        // the region clean in another mode is not the default
        d[Lab.CLEAN_MODE] = 14
        assertEquals("live ink fast binary (default); cleaning region clean in mode 14, flags 0; tone off (default); ink off (default)", Lab.describe(d))
        assertFalse(Lab.sameDisplay(d, Lab.DEFAULT))
        // the cleaning's fields count only under it
        val a = Lab.DEFAULT.also { it[Lab.CLEAN] = Lab.CLEAN_FLASH; it[Lab.CLEAN_MODE] = 7 }
        val b = Lab.DEFAULT.also { it[Lab.CLEAN] = Lab.CLEAN_FLASH; it[Lab.CLEAN_MODE] = 9 }
        assertTrue(Lab.sameDisplay(a, b))
    }

    @Test
    fun eachInkHasItsWords() {
        val words = (0 until Lab.INKS).map { ink -> Lab.describe(Lab.DEFAULT.also { it[Lab.INK] = ink }).substringAfter("; ink ") }
        assertEquals(listOf("off (default)", "crisp", "crisp + extrude", "binary"), words)
    }

    /** What an older build kept is in force as far as the platform takes it; its removed option is the default. */
    @Test
    fun settingsKeptByOlderBuildsMapToTheDefaultsWhereTheyNamedARemovedOption() {
        // a 0.30 build's: fast gray in mode 12, the flash, darker B (seven numbers, no ink)
        val kept030 = intArrayOf(Lab.LIVE_FAST_GRAY_GONE, 12, 0, Lab.CLEAN_FLASH, 3, 0, 2, 0)
        val n = Lab.fromKept(kept030, 3, sameBoot = true)
        assertEquals(listOf(Lab.LIVE_FAST_BINARY, 0, 0, Lab.CLEAN_FLASH, 3, 0, 2, Lab.INK_OFF), n.toList())
        // its split and its region clean in mode 14 stay
        val split = Lab.fromKept(intArrayOf(Lab.LIVE_SPLIT, 12, 0, Lab.CLEAN_REGION, 14, 16, 1, 0), 3, sameBoot = true)
        assertEquals(listOf(Lab.LIVE_SPLIT, 0, 0, Lab.CLEAN_REGION, 14, 16, 1, 0), split.toList())
        // a 0.29 build's, or any from another boot: the defaults
        assertEquals(Lab.DEFAULT.toList(), Lab.fromKept(intArrayOf(2, 8, 1, 2, 4, 0, 3, 0), 0, sameBoot = true).toList())
        assertEquals(Lab.DEFAULT.toList(), Lab.fromKept(intArrayOf(2, 0, 0, 2, 4, 0, 3, 2), 4, sameBoot = false).toList())
        // this build's own, kept as they are
        val own = intArrayOf(Lab.LIVE_SPLIT, 0, 0, Lab.CLEAN_BOTH, 14, 0, 3, Lab.INK_CRISP_EXTRUDE)
        assertEquals(own.toList(), Lab.fromKept(own, 4, sameBoot = true).toList())
        // numbers the platform would not take: the default for each
        val bad = Lab.fromKept(intArrayOf(9, 7, 7, 5, 17, 2, 9, 4), 4, sameBoot = true)
        assertEquals(Lab.DEFAULT.toList(), bad.toList())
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
        assertEquals(Lab.DEFAULT.toList(), list("DEFAULT_NUMBERS"))
        fun constOf(name: String) = Regex("""pub const $name: \w+ = (\d+);""").find(rs)!!.groupValues[1].toInt()
        assertEquals(Lab.COUNT, constOf("NUMBERS"))
        assertEquals(Lab.DEFAULT[Lab.CLEAN_MODE], constOf("CLEAN_MODE_FIRST"))
        assertEquals(Lab.DEFAULT[Lab.CLEAN_FLAGS], constOf("CLEAN_FLAGS_FIRST"))
        for ((kt, name) in listOf(Lab.LIVE_FAST_BINARY to "LIVE_FAST_BINARY", Lab.LIVE_FAST_GRAY_GONE to "LIVE_FAST_GRAY_GONE",
                Lab.LIVE_SPLIT to "LIVE_SPLIT", Lab.CLEAN_FLASH to "CLEAN_FLASH", Lab.CLEAN_REGION to "CLEAN_REGION",
                Lab.CLEAN_BOTH to "CLEAN_BOTH", Lab.TONE_OFF to "TONE_OFF", Lab.INK_OFF to "INK_OFF", Lab.INK_CRISP to "INK_CRISP",
                Lab.INK_CRISP_EXTRUDE to "INK_CRISP_EXTRUDE", Lab.INK_BINARY to "INK_BINARY")) {
            assertEquals(name, kt, constOf(name))
        }
    }

    /** The repository's root, from the module's folder (Gradle's working folder for unit tests). */
    private fun rootDir(): File {
        var dir: File? = File("").absoluteFile
        while (dir != null && !File(dir, "crates/platform/src/lab.rs").isFile) dir = dir.parentFile
        return dir ?: error("crates/platform/src/lab.rs not found above ${File("").absolutePath}")
    }
}
