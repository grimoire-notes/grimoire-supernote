package io.github.ganten1998.grimoire.shell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What each pause of the activity is, and what the shell does of it (Pauses.kt; ShellActivity, the
 * pause): port issue #29. A keyboard's Windows key with Enter is Android's Home, whose window is
 * see-through on this tablet, so the app is paused with its own picture still on the panel. The times
 * are the uptime clock's (ms), with the Home key's word and the pause some 20 ms apart, as on a Manta.
 */
class PausesTest {
    private val notes = mutableListOf<String>()
    private val pauses = Pauses { notes += it }

    /** What the activity was told to do, each with its time; HOLD, which is nothing, is left out. */
    private val done = mutableListOf<String>()

    /** Whether Grimoire's program runs, as the activity says it at each tick. */
    private var running = true

    private fun did(at: Long, what: Pauses.Do) { if (what != Pauses.Do.HOLD) done += "$at $what" }

    /** The activity's timer up to `at`, as the main looper runs it: at each due time, never before one. */
    private fun until(at: Long) {
        while (pauses.nextDue() <= at) {
            val due = pauses.nextDue()
            did(due, pauses.tick(due, running))
        }
    }

    private fun pause(at: Long, screenOn: Boolean = true) { until(at); did(at, pauses.paused(at, screenOn)) }
    private fun home(at: Long) { until(at); did(at, pauses.homeKey(at)) }
    private fun stop(at: Long) { until(at); did(at, pauses.stopped(at)) }
    private fun screenOff(at: Long) { until(at); did(at, pauses.screenOff(at)) }
    private fun resume(at: Long) { until(at); did(at, pauses.resumed(at)) }

    /** In front from the start, with what that answered forgotten. */
    private fun front() { resume(0); done.clear(); notes.clear() }

    @Test
    fun theFirstResumeIsAWakeAsEveryResumeWasBefore() {
        resume(0)
        assertEquals(listOf("0 WAKE"), done)
        assertEquals(Pauses.NONE, pauses.nextDue())
        assertEquals("nothing to say of it", emptyList<String>(), notes)
    }

    @Test
    fun aPauseWithTheScreenOffIsASleepAtOnce() {
        front()
        pause(10_000, screenOn = false)
        assertEquals(listOf("10000 SLEEP"), done)
        assertEquals("nothing is waited for", Pauses.NONE, pauses.nextDue())
        // the stop and the system's word that follow it say nothing new
        stop(10_120)
        screenOff(10_150)
        until(60_000)
        assertEquals(listOf("10000 SLEEP"), done)
        resume(60_000)
        assertEquals(listOf("10000 SLEEP", "60000 WAKE"), done)
        assertEquals(listOf("shell: the pause is a sleep: the screen is off"), notes)
    }

    @Test
    fun aDarkScreenIsASleepWhateverTheHomeKeySaid() {
        // (Home, and the power button a moment later)
        front()
        home(10_000)
        pause(10_020, screenOn = false)
        until(60_000)
        assertEquals("at the pause, and nothing is asked back in the dark", listOf("10020 SLEEP"), done)
    }

    @Test
    fun aLeaveWithNoHomeKeyReachesTheCoreWithin150Ms() {
        front()
        pause(10_000)
        assertEquals("not at once: Home's word may still come", emptyList<String>(), done)
        assertTrue("due ${pauses.nextDue()}", pauses.nextDue() in 10_050..10_150)
        until(10_150)
        assertEquals(listOf("10100 SLEEP"), done)
        assertEquals(listOf("shell: the pause is no Home key's (no word of one in 100 ms): the core is told it sleeps"), notes)
        // the Home key in the other app is not this pause's: never asked to come back over it
        home(11_000)
        stop(11_500)
        until(60_000)
        resume(60_000)
        assertEquals(listOf("10100 SLEEP", "60000 WAKE"), done)
    }

    @Test
    fun aTimerThatComesLateStillTellsTheLeave() {
        front()
        pauses.paused(10_000, screenOn = true)
        assertEquals("early: nothing", Pauses.Do.HOLD, pauses.tick(10_099, running = true))
        assertEquals(Pauses.Do.SLEEP, pauses.tick(10_700, running = true))
        assertEquals("told once", Pauses.Do.HOLD, pauses.tick(10_800, running = true))
    }

    @Test
    fun anAppThatCoversThePanelBeforeTheWaitIsOverIsToldThen() {
        front()
        pause(10_000)
        stop(10_040)
        until(60_000)
        assertEquals(listOf("10040 SLEEP"), done)
        assertEquals(listOf("shell: stopped 40 ms after the pause, so covered or asleep: the core is told it sleeps"), notes)
    }

    @Test
    fun theScreenGoingOffBeforeTheWaitIsOverIsToldThen() {
        front()
        pause(10_000)
        screenOff(10_050)
        until(60_000)
        assertEquals(listOf("10050 SLEEP"), done)
    }

    @Test
    fun aSeeThroughHomeIsNoSleepAndTheShellAsksOnceForTheFront() {
        front()
        // the word first, as the system sends it
        home(10_000)
        pause(10_020)
        until(15_099)
        assertEquals("the core goes on, and nothing is asked before Android would run it", emptyList<String>(), done)
        until(15_100)
        assertEquals(listOf("15100 RETURN"), done)
        resume(15_160)
        until(60_000)
        assertEquals(listOf("15100 RETURN", "15160 SHOWN"), done)
        assertEquals(
            listOf(
                "shell: the pause is the Home key's, with the screen on: held, the core goes on while nothing covers the panel",
                "shell: 5100 ms after Home nothing covers the panel, it is no sleep: asking for the front again",
                "shell: resume 5140 ms after the pause; the core never slept, so no wake",
            ),
            notes,
        )
    }

    @Test
    fun theWordMayComeAfterThePause() {
        front()
        pause(10_000)
        home(10_022)
        until(15_121)
        assertEquals(emptyList<String>(), done)
        until(15_122)
        assertEquals("Android's five seconds count from Home, not from the pause", listOf("15122 RETURN"), done)
    }

    @Test
    fun aTouchBringsItBackSoonerAndNothingIsAskedAfterIt() {
        front()
        home(10_000)
        pause(10_020)
        resume(12_000)
        assertEquals(Pauses.NONE, pauses.nextDue())
        until(60_000)
        assertEquals("no wake for a core that never slept, and no return over whatever comes next", listOf("12000 SHOWN"), done)
    }

    @Test
    fun aHomeThatCoversThePanelIsASleepWhenItDoes() {
        front()
        home(10_000)
        pause(10_020)
        stop(10_400)
        until(60_000)
        resume(60_000)
        assertEquals("told at the stop, and never asked back from it", listOf("10400 SLEEP", "60000 WAKE"), done)
        assertEquals("shell: stopped 380 ms after the pause, so covered or asleep: the core is told it sleeps", notes[1])
    }

    @Test
    fun anAppThatCoversThePanelAfterTheAskIsToldThen() {
        front()
        home(10_000)
        pause(10_020)
        stop(15_300)
        until(60_000)
        assertEquals("at the stop, not eight seconds after Home, and once", listOf("15100 RETURN", "15300 SLEEP"), done)
    }

    @Test
    fun theScreenGoingOffEndsAHeldPause() {
        front()
        home(10_000)
        pause(10_020)
        screenOff(12_000)
        stop(12_050)
        until(60_000)
        assertEquals(listOf("12000 SLEEP"), done)
        assertEquals("shell: the screen went off 1980 ms after the pause: the core is told it sleeps", notes[1])
        // after the ask too
        resume(60_000)
        done.clear()
        home(70_000)
        pause(70_020)
        screenOff(75_200)
        until(90_000)
        assertEquals(listOf("75100 RETURN", "75200 SLEEP"), done)
    }

    @Test
    fun aReturnThatDoesNotComeIsASleepAfterEightSeconds() {
        front()
        home(10_000)
        pause(10_020)
        until(17_999)
        assertEquals(listOf("15100 RETURN"), done)
        until(60_000)
        assertEquals("asked once a pause", listOf("15100 RETURN", "18000 SLEEP"), done)
        assertEquals("shell: not in front again 2900 ms after asking: the core is told it sleeps", notes[2])
        resume(60_000)
        assertEquals("60000 WAKE", done.last())
    }

    @Test
    fun homePressedAgainMovesTheReturnAsItMovesAndroidsFiveSeconds() {
        front()
        home(10_000)
        pause(10_020)
        home(13_000)
        until(18_099)
        assertEquals(emptyList<String>(), done)
        until(60_000)
        assertEquals("one return, five seconds after the last Home", listOf("18100 RETURN", "21000 SLEEP"), done)
        assertEquals("shell: Home again: the return waits for it afresh", notes[1])
    }

    @Test
    fun homePressedAfterTheAskIsNotAskedAgain() {
        front()
        home(10_000)
        pause(10_020)
        home(15_110)
        until(60_000)
        assertEquals(listOf("15100 RETURN", "18000 SLEEP"), done)
    }

    @Test
    fun aHomeKeysWordHoldsItsOwnPauseOnly() {
        front()
        // one that brought no pause (Home refused): too old for a pause a second later
        home(10_000)
        pause(11_001)
        until(20_000)
        resume(20_000)
        assertEquals(listOf("11101 SLEEP", "20000 WAKE"), done)
        done.clear()
        // one heard while away is not the next pause's, however soon that comes
        pause(30_000, screenOn = false)
        home(30_100)
        resume(30_200)
        pause(30_300)
        until(40_000)
        assertEquals(listOf("30000 SLEEP", "30200 WAKE", "30400 SLEEP"), done)
        resume(40_000)
        done.clear()
        // nor is one that held a pause already the one after it
        home(50_000)
        pause(50_020)
        resume(50_200)
        pause(50_300)
        until(60_000)
        assertEquals(listOf("50200 SHOWN", "50400 SLEEP"), done)
    }

    @Test
    fun aPauseAndAResumeInOneGoTellTheCoreNothing() {
        // (Android's way of handing an activity in front a new intent)
        front()
        pause(10_000)
        resume(10_000)
        until(60_000)
        assertEquals(listOf("10000 SHOWN"), done)
        assertEquals(listOf("shell: resume 0 ms after the pause; the core never slept, so no wake"), notes)
    }

    @Test
    fun aMainThreadHeldUpPastTheReturnStillGivesItItsTime() {
        front()
        pauses.homeKey(10_000)
        pauses.paused(10_020, screenOn = true)
        assertEquals(Pauses.Do.RETURN, pauses.tick(19_000, running = true))
        assertEquals("the wait for it starts at the ask", 21_900L, pauses.nextDue())
        assertEquals(Pauses.Do.SHOWN, pauses.resumed(19_060))
    }

    // ---- no program ----------------------------------------------------------------------------------

    @Test
    fun aProgramThatHasEndedIsNotBroughtBack() {
        // (a resume would start it again and set the ended run's log aside: the user's to ask for)
        front()
        running = false
        home(10_000)
        pause(10_020)
        until(60_000)
        assertEquals("no return", listOf("15100 SLEEP"), done)
        assertEquals("shell: Grimoire's program does not run, so the front is not asked for", notes[1])
        // one that ends while its pause is held
        running = true
        resume(60_000)
        assertEquals("the touch that brings it back is a wake, as ever", "60000 WAKE", done.last())
        done.clear()
        home(70_000)
        pause(70_020)
        until(72_000)
        running = false
        until(90_000)
        assertEquals(listOf("75100 SLEEP"), done)
    }
}
