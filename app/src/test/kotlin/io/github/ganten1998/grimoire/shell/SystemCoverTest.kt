package io.github.ganten1998.grimoire.shell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * What the shell knows of the system's window over the app, what the core is told of it, and when
 * the firmware's flash is not asked for (SystemCover.kt; ShellActivity, flash). The moments are port
 * issue #10's: the launcher's broadcast that its side bar shows comes about a tenth of a second
 * before its window takes the focus (117 ms at 12:23:21 on 2026-12-01).
 */
class SystemCoverTest {
    private val told = mutableListOf<Int>()
    private val notes = mutableListOf<String>()
    private val cover = SystemCover({ told += it }, { notes += it })

    /** `noFlash` as the shell asks it, with the window's focus given. */
    private fun noFlash(focused: Boolean, lostFocus: Boolean) = SystemCover.noFlash(focused, lostFocus, cover.over)

    @Test
    fun aSideMenuHoldsTheFlashFromTheBroadcastToTheFocusBack() {
        assertNull("nothing over the app", noFlash(focused = true, lostFocus = false))
        // the broadcast: the core is told at once, and a word read before the focus goes is declined
        cover.barsShow()
        assertEquals(listOf(Wire.LIFE_COVERED), told)
        assertEquals("the system's window is over the app", noFlash(focused = true, lostFocus = false))
        // a pen over the part of the app the menu leaves free is not its going
        cover.exposed("input is the app's again", focused = true)
        assertEquals(listOf(Wire.LIFE_COVERED), told)
        // the focus goes: told once only, and declined for that
        cover.covers("the window lost the focus")
        assertEquals(listOf(Wire.LIFE_COVERED), told)
        assertEquals("the window has no focus", noFlash(focused = false, lostFocus = true))
        // the bar's "gone" before the focus is back: still over the app
        cover.barsGone(focused = false)
        assertEquals("the system's window is over the app", noFlash(focused = true, lostFocus = false))
        assertEquals(listOf(Wire.LIFE_COVERED), told)
        // the focus back: the exposure, and the flash may be asked for again
        cover.gaveBack()
        assertEquals(listOf(Wire.LIFE_COVERED, Wire.LIFE_EXPOSED), told)
        assertNull(noFlash(focused = true, lostFocus = false))
        assertEquals(
            listOf(
                "shell: the system's side bar or status bar shows; the core is told the system's window is over the app",
                "shell: the focus is back; asking the core for a clean picture",
            ),
            notes,
        )
    }

    @Test
    fun aCoverWithNoFocusLossEndsAtTheNextInputThatIsTheApps() {
        // two fingers from the top: the toolbar never takes the focus
        cover.covers("two fingers from the top")
        assertEquals("the system's window is over the app", noFlash(focused = true, lostFocus = false))
        cover.exposed("input is the app's again", focused = false)
        assertEquals(listOf(Wire.LIFE_COVERED), told)
        cover.exposed("input is the app's again", focused = true)
        assertEquals(listOf(Wire.LIFE_COVERED, Wire.LIFE_EXPOSED), told)
        assertNull(noFlash(focused = true, lostFocus = false))
        // the bar's own "gone" ends its cover when the window has the focus
        cover.barsShow()
        cover.barsGone(focused = true)
        assertEquals(listOf(Wire.LIFE_COVERED, Wire.LIFE_EXPOSED, Wire.LIFE_COVERED, Wire.LIFE_EXPOSED), told)
        assertNull(noFlash(focused = true, lostFocus = false))
    }

    @Test
    fun aBarsWordNotHeardHoldsNothingAfterThePauseOrTheFocusBack() {
        // a "shows" and no "gone" before a pause: forgotten there; the cover the core was told of
        // stays until the focus is back
        cover.barsShow()
        cover.barsForgotten()
        assertEquals("the system's window is over the app", noFlash(focused = true, lostFocus = false))
        cover.gaveBack()
        assertNull(noFlash(focused = true, lostFocus = false))
        // a "gone" missed: the focus back clears the bar too, so input ends a later cover
        cover.barsShow()
        cover.gaveBack()
        cover.covers("two fingers from the top")
        cover.exposed("input is the app's again", focused = true)
        assertEquals(false, cover.over)
        // no focus, or the focus lost and not back: declined whatever the cover says
        assertEquals("the window has no focus", noFlash(focused = false, lostFocus = false))
        assertEquals("the window has no focus", noFlash(focused = true, lostFocus = true))
    }
}
