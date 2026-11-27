package io.github.ganten1998.grimoire.shell

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The display lab's refusal lists and first values (Lab.kt), and that they are the platform's
 * (crates/platform/src/lab.rs), which refuses again before every request.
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

    /** As the platform's `ok`: a warning only for an option in use, whatever the other's fields hold. */
    @Test
    fun aWarningIsOnlyForAnOptionInUse() {
        val n = Lab.TODAY
        n[Lab.LIVE_MODE] = 13
        n[Lab.CLEAN_MODE] = 1
        val live = "live ink" to Lab.caution(13, 0)!!
        val clean = "cleaning" to Lab.caution(1, 0)!!
        assertEquals("today's: neither in use", emptyList<Pair<String, String>>(), Lab.cautions(n))
        n[Lab.LIVE] = Lab.LIVE_SPLIT
        assertEquals("the split sends no mode of his", emptyList<Pair<String, String>>(), Lab.cautions(n))
        n[Lab.LIVE] = Lab.LIVE_FAST_GRAY
        assertEquals(listOf(live), Lab.cautions(n))
        n[Lab.CLEAN] = Lab.CLEAN_REGION
        assertEquals(listOf(live, clean), Lab.cautions(n))
        n[Lab.CLEAN] = Lab.CLEAN_BOTH
        assertEquals(listOf(live, clean), Lab.cautions(n))
        n[Lab.LIVE] = Lab.LIVE_FAST_BINARY
        assertEquals(listOf(clean), Lab.cautions(n))
        n[Lab.CLEAN] = Lab.CLEAN_FLASH
        assertEquals(emptyList<Pair<String, String>>(), Lab.cautions(n))
        // in use, with a mode probe 0.9 saw draw a picture: no warning
        n[Lab.LIVE] = Lab.LIVE_FAST_GRAY; n[Lab.LIVE_MODE] = 12
        n[Lab.CLEAN] = Lab.CLEAN_REGION; n[Lab.CLEAN_MODE] = 3
        assertEquals(emptyList<Pair<String, String>>(), Lab.cautions(n))
        n[Lab.CLEAN_MODE] = 8; n[Lab.CLEAN_FLAGS] = 9
        assertEquals(listOf("cleaning" to Lab.caution(8, 9)!!), Lab.cautions(n))
    }

    @Test
    fun todayIsTheFirstOptionOfEachWithProbe09sFirstValues() {
        val t = Lab.TODAY
        assertEquals(listOf(Lab.LIVE_FAST_BINARY, 12, 0, Lab.CLEAN_FLASH, 3, 0, Lab.TONE_OFF), t.toList())
        for (at in Lab.OPTIONS) assertEquals("option $at is today's", 0, t[at])
        for (at in listOf(Lab.LIVE_MODE, Lab.CLEAN_MODE)) assertTrue(Lab.modeAllowed(t[at]))
        for (at in listOf(Lab.LIVE_FLAGS, Lab.CLEAN_FLAGS)) assertTrue(Lab.flagsAllowed(t[at]))
        assertNull(Lab.caution(t[Lab.LIVE_MODE], t[Lab.LIVE_FLAGS]))
        assertNull(Lab.caution(t[Lab.CLEAN_MODE], t[Lab.CLEAN_FLAGS]))
        assertEquals("0,12,0,0,3,0,0", Lab.envText(t))
    }

    @Test
    fun theHelpTextHasOneLinePerMode() {
        val heads = Lab.PROBE_09.map { it.substringBefore(":") }
        val want = (0..15).map { "$it" } + "16 to 21" + listOf("22", "23")
        assertEquals(want, heads)
        for (line in Lab.PROBE_09) assertFalse(line, line.contains(0x2014.toChar()))
        for (mode in Lab.DRIVER_REFUSES) assertTrue(Lab.PROBE_09[if (mode == 0) 0 else mode - 5].contains("refused"))
    }

    /** The platform's lists, read from its source: the same modes, flags and first values. */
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
        fun list(name: String) = Regex("""pub const $name: \[u8; \d+] = \[([^\]]*)]""").find(rs)!!.groupValues[1]
            .split(",").map { it.trim().toInt() }
        assertEquals(Lab.DRIVER_REFUSES.toList(), list("DRIVER_REFUSES"))
        assertEquals(Lab.FLAGS_SEEN.toList(), list("FLAGS_SEEN"))
        fun first(name: String) = Regex("""pub const $name: u8 = (\d+);""").find(rs)!!.groupValues[1].toInt()
        val t = Lab.TODAY
        assertEquals(t[Lab.LIVE_MODE], first("LIVE_MODE_FIRST"))
        assertEquals(t[Lab.LIVE_FLAGS], first("LIVE_FLAGS_FIRST"))
        assertEquals(t[Lab.CLEAN_MODE], first("CLEAN_MODE_FIRST"))
        assertEquals(t[Lab.CLEAN_FLAGS], first("CLEAN_FLAGS_FIRST"))
    }

    /** The repository's root, from the module's folder (Gradle's working folder for unit tests). */
    private fun rootDir(): File {
        var dir: File? = File("").absoluteFile
        while (dir != null && !File(dir, "crates/platform/src/lab.rs").isFile) dir = dir.parentFile
        return dir ?: error("crates/platform/src/lab.rs not found above ${File("").absolutePath}")
    }
}
