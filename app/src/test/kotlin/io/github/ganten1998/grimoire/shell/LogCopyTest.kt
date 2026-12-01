package io.github.ganten1998.grimoire.shell

import java.io.File
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * The log's copies in the notebooks' folder (LogCopy.kt) through a sleep, a wake and a computer
 * plugged in, replayed with the timings seen on a Manta: the core's answer to the pause reached the
 * log 22 ms after the shell's own note; the tablet slept 5 s after the pause and woke 17 minutes
 * later; the core went on logging for minutes after the wake; the cable came 151 s after the wake,
 * and the copy was read over USB 24 s later and twice more over the next four minutes, with Grimoire
 * in front throughout. Times are ms after the pause. The timer runs as Core runs it, at each
 * nextDue(); the copies run at once unless a test gives them a thread.
 */
class LogCopyTest {
    @get:Rule val tmp = TemporaryFolder()

    private lateinit var files: File
    private lateinit var root: File
    private lateinit var live: File
    private val last: File get() = File(files, "grimoire.log.1")
    private val copy: File get() = File(root, "grimoire.log")
    private val reports = ArrayList<String>()

    private fun logCopy(copier: Executor = Executor { it.run() }): LogCopy {
        files = tmp.newFolder("files"); root = tmp.newFolder("Grimoire")
        live = File(files, "grimoire.log")
        live.writeText("${stamp(-HOUR)} Grimoire 2.3.1 starting\n")
        return LogCopy(live, last, root, { synchronized(reports) { reports.add(it) } }, copier)
    }

    /** The core's time in front of its lines, for a moment of the replay: the pause at 09:00:00.000. */
    private fun stamp(t: Long): String {
        val ms = 9 * HOUR + t
        return String.format(Locale.ROOT, "%02d:%02d:%02d.%03d", ms / HOUR, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    }

    /** A line of the core's, at `t`. */
    private fun core(t: Long, text: String) = live.appendText("${stamp(t)} $text\n")

    /** The main thread's timer as Core runs it: tick() at each nextDue() up to `end`. */
    private fun LogCopy.timerUntil(end: Long) {
        while (true) {
            val due = nextDue()
            if (due > end) return
            tick(due)
        }
    }

    /** The core logging a line a minute from `from` until `until`, and the timer between. */
    private fun LogCopy.lineAMinute(from: Long, until: Long) {
        var t = from
        while (t < until) {
            core(t, "graph: drawn in 20 ms")
            timerUntil(t + 59_999)
            t += 60_000
        }
    }

    /** The pause: the shell's note and the copy, then the core's answer 22 ms later, then the timer until the tablet sleeps. */
    private fun theSleep(c: LogCopy) {
        live.appendText("shell: pause\n")
        c.paused(0)
        c.timerUntil(21)
        core(1, "display: 500 strokes so far")
        core(1, "sleep: mode 0")
        c.timerUntil(83)
        live.appendText("shell: window focus false\n")
        c.timerUntil(5_000)
    }

    /** The wake (the shell's note, then the core's), and the core's next line 113.6 s later. */
    private fun theWake(c: LogCopy) {
        live.appendText("shell: resume (window focus false)\n")
        c.resumed(WAKE)
        core(WAKE + 1, "wake")
        c.timerUntil(WAKE + 113_600)
        core(WAKE + 113_600, "graph: drawn in 20 ms")
    }

    @Test
    fun thePauseCopyHasTheCoresOwnPauseLines() {
        val c = logCopy()
        theSleep(c)
        // (copied only at the pause, it would end at "shell: pause": the core's lines came 22 ms after it)
        val text = copy.readText()
        assertTrue(text, text.endsWith("${stamp(1)} sleep: mode 0\nshell: window focus false\n"))
    }

    @Test
    fun theWakeIsInTheCopyOnceAUsbHostIsPluggedIn() {
        val c = logCopy()
        theSleep(c)
        theWake(c)
        c.plugged(true, PLUG)
        c.timerUntil(FIRST_READ)
        val text = copy.readText()
        assertTrue(text, text.contains("${stamp(WAKE + 1)} wake\n"))
        assertTrue(text, text.contains("${stamp(WAKE + 113_600)} graph: drawn in 20 ms\n"))
    }

    @Test
    fun whileTheHostStaysTheCopyFollowsTheLog() {
        val c = logCopy()
        theSleep(c)
        theWake(c)
        c.plugged(true, PLUG)
        c.timerUntil(WAKE + 209_300)
        core(WAKE + 209_300, "graph: drawn in 24 ms")
        c.timerUntil(WAKE + 245_700)
        assertTrue("the second read", copy.readText().contains("${stamp(WAKE + 209_300)} graph: drawn in 24 ms\n"))
        c.timerUntil(WAKE + 410_900)
        core(WAKE + 410_900, "graph: drawn in 22 ms")
        c.timerUntil(WAKE + 424_700)
        assertTrue("the third read", copy.readText().contains("${stamp(WAKE + 410_900)} graph: drawn in 22 ms\n"))
        assertEquals("the copy is the live log, byte for byte", live.readText(), copy.readText())
    }

    @Test
    fun unpluggedAndInFrontTheCopyIsNotTouched() {
        // The sync's rule: a file that changes all the time makes it keep conflict copies.
        val c = logCopy()
        theSleep(c)
        theWake(c)
        assertEquals("not plugged in since the wake: no timer at all", LogCopy.NONE, c.nextDue())
        copy.setLastModified(OLD)
        c.lineAMinute(WAKE + 120_000, WAKE + 900_000)
        assertEquals("13 minutes of lines, in front", OLD, copy.lastModified())
        // Plugged in, the logs read, the cable pulled, and back to writing: left alone again.
        c.plugged(true, WAKE + 900_000)
        assertEquals("the plug-in's copy", live.readText(), copy.readText())
        c.timerUntil(WAKE + 960_000)
        c.plugged(false, WAKE + 960_000)
        assertEquals("unplugged: no timer", LogCopy.NONE, c.nextDue())
        copy.setLastModified(OLD)
        c.lineAMinute(WAKE + 960_000, WAKE + 1_800_000)
        assertEquals("14 minutes of lines after the cable was pulled", OLD, copy.lastModified())
    }

    @Test
    fun pluggedInTheCopyIsWrittenOnlyWhenTheLogChanged() {
        val c = logCopy()
        theSleep(c)
        theWake(c)
        c.plugged(true, PLUG)
        assertEquals("the plug-in's copy", live.readText(), copy.readText())
        copy.setLastModified(OLD)
        c.timerUntil(PLUG + 120_000)
        assertEquals("two minutes without a line: not written", OLD, copy.lastModified())
        core(PLUG + 120_000, "graph: drawn in 21 ms")
        c.timerUntil(PLUG + 130_000)
        assertEquals("a line: written within 10 s", live.readText(), copy.readText())
        c.plugged(false, PLUG + 130_000)
        assertEquals("unplugged: no timer", LogCopy.NONE, c.nextDue())
    }

    @Test
    fun aCopyThatCannotBeWrittenIsReportedOnce() {
        val c = logCopy()
        copy.mkdirs() // (a folder where the copy goes: every copy of it fails)
        live.appendText("shell: pause\n"); c.paused(0)
        core(1, "sleep: mode 0"); c.timerUntil(5_000)
        live.appendText("shell: resume (window focus false)\n"); c.resumed(WAKE)
        live.appendText("shell: pause\n"); c.paused(WAKE + 60_000)
        c.timerUntil(WAKE + 65_000)
        assertEquals(reports.toString(), 1, reports.count { it.contains("grimoire.log could not be written") })
        assertEquals(reports.toString(), 1, reports.size)
    }

    @Test
    fun pastTheWindowTheCopyIsTheTailFromALineStart() {
        val c = logCopy()
        live.appendText(("${stamp(1)} display: a region clean, no flash, " + "x".repeat(60) + "\n").repeat(10_000)) // ~1.2 MB
        live.appendText("shell: pause\n"); c.paused(0)
        assertTail("the pause's copy")
        c.timerUntil(5_000)
        // Plugged in and in front, the copy follows the log as its tail, written whole each time.
        live.appendText("shell: resume (window focus false)\n"); c.resumed(WAKE)
        c.plugged(true, PLUG)
        core(PLUG + 5_000, "graph: drawn in 20 ms")
        c.timerUntil(PLUG + 10_000)
        assertTail("plugged in")
        assertTrue(copy.readText().endsWith("${stamp(PLUG + 5_000)} graph: drawn in 20 ms\n"))
    }

    /** The copy is the live log's tail, from the start of a line, no longer than a copy may be. */
    private fun assertTail(what: String) {
        val text = copy.readText()
        assertTrue(what, text.length <= LogCopy.PUBLISH_MAX)
        assertTrue(what, text.startsWith(stamp(1)))
        assertTrue(what, live.readText().endsWith(text))
    }

    @Test
    fun aNewRunsLogIsCopiedAfreshNotOntoTheLastOne() {
        val c = logCopy()
        live.appendText("shell: pause\n"); c.paused(0)
        c.timerUntil(5_000)
        c.resumed(WAKE)
        // Core.start: the live log set aside and begun again, then the start's copy after its first note.
        live.renameTo(last)
        c.begun()
        live.writeText("shell: the device note\n${stamp(WAKE)} Grimoire 2.3.1 starting\n")
        c.copy()
        assertEquals(live.readText(), copy.readText())
        assertEquals(last.readText(), File(root, "grimoire.log.1").readText())
        // Plugged in (the battery's first word after a start), the new run's copy follows its log.
        c.plugged(true, WAKE + 1_000)
        core(WAKE + 5_000, "graph: drawn in 20 ms")
        c.timerUntil(WAKE + 11_000)
        assertEquals(live.readText(), copy.readText())
        assertEquals(last.readText(), File(root, "grimoire.log.1").readText())
    }

    @Test
    fun anEmptyLiveLogNeverEmptiesTheCopy() {
        val c = logCopy()
        live.appendText("shell: pause\n"); c.paused(0)
        val before = copy.readText()
        // A start, before its first line: the new live log is there and empty.
        live.renameTo(last)
        c.begun()
        live.writeText("")
        c.copy()
        assertEquals("the copy as it was", before, copy.readText())
        assertEquals(last.readText(), File(root, "grimoire.log.1").readText())
        live.appendText("shell: the device note\n"); c.copy()
        assertEquals(live.readText(), copy.readText())
    }

    @Test
    fun aCopyChangedFromOutsideIsWrittenWholeAgain() {
        val c = logCopy()
        theSleep(c)
        theWake(c)
        c.plugged(true, PLUG)
        // (cut short by the computer, say: no longer the whole of the live log, so the next copy is
        // written whole, not added onto it)
        copy.writeText("x\n")
        core(PLUG + 5_000, "graph: drawn in 20 ms")
        c.timerUntil(PLUG + 10_000)
        assertEquals(live.readText(), copy.readText())
    }

    @Test
    fun aReaderNeverFindsTheCopyEmpty() {
        val c = logCopy()
        repeat(600) { core(it.toLong(), "display: a region clean, no flash, " + "x".repeat(60)) }
        c.copy()
        val stop = AtomicBoolean(false)
        val sawEmpty = AtomicBoolean(false)
        val reader = Thread { while (!stop.get()) if (copy.length() == 0L) sawEmpty.set(true) }.apply { start() }
        // Each copy written over the last (a new run each time), while the reader looks.
        repeat(400) {
            core(10_000L + it, "line $it")
            c.begun()
            c.copy()
        }
        stop.set(true)
        reader.join()
        assertFalse("the copy was empty for a moment", sawEmpty.get())
        assertEquals(live.readText(), copy.readText())
    }

    @Test
    fun copiesAskedForWhileOneWaitsAreThatOneAndNoneIsLost() {
        val thread = Executors.newSingleThreadExecutor()
        val copies = AtomicInteger()
        val c = logCopy { r -> copies.incrementAndGet(); thread.execute(r) }
        // The copy thread busy: a hundred requests meanwhile wait as one copy.
        val busy = CountDownLatch(1)
        thread.execute { busy.await() }
        repeat(100) { core(it.toLong(), "line $it"); c.copy() }
        busy.countDown()
        thread.submit { }.get(10, TimeUnit.SECONDS)
        assertEquals(1, copies.get())
        assertEquals(live.readText(), copy.readText())
        // Once it has run, the next request is a copy of its own; and requests as fast as they come
        // always end with a copy that has the last line.
        repeat(2000) { core(1000L + it, "line $it"); c.copy() }
        thread.shutdown()
        assertTrue(thread.awaitTermination(30, TimeUnit.SECONDS))
        assertTrue("${copies.get()} copies", copies.get() >= 2)
        assertEquals(live.readText(), copy.readText())
    }

    private companion object {
        const val HOUR = 3_600_000L
        const val WAKE = 17 * 60_000L
        const val PLUG = WAKE + 151_200L
        const val FIRST_READ = PLUG + 24_000L
        /** A time long ago, put on the copy to see whether anything wrote it since. */
        const val OLD = 1_000_000_000_000L
    }
}
