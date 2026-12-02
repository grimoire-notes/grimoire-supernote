package io.github.ganten1998.grimoire.shell

import java.io.File
import java.nio.file.Files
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
 * connected, replayed with the timings seen on a Manta: the core's answer to the pause reached the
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
        c.host(true, PLUG)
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
        c.host(true, PLUG)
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
    fun withNoComputerConnectedTheCopyIsNotTouched() {
        // The sync's rule: a file that changes all the time makes it keep conflict copies.
        val c = logCopy()
        theSleep(c)
        theWake(c)
        assertEquals("no computer connected since the wake: no timer at all", LogCopy.NONE, c.nextDue())
        copy.setLastModified(OLD)
        c.lineAMinute(WAKE + 120_000, WAKE + 900_000)
        assertEquals("13 minutes of lines, in front", OLD, copy.lastModified())
        // A computer connected, the logs read, the cable pulled, and back to writing: left alone again.
        c.host(true, WAKE + 900_000)
        assertEquals("the connection's copy", live.readText(), copy.readText())
        c.timerUntil(WAKE + 960_000)
        c.host(false, WAKE + 960_000)
        assertEquals("no computer: no timer", LogCopy.NONE, c.nextDue())
        copy.setLastModified(OLD)
        c.lineAMinute(WAKE + 960_000, WAKE + 1_800_000)
        assertEquals("14 minutes of lines after the cable was pulled", OLD, copy.lastModified())
    }

    @Test
    fun withAComputerConnectedTheCopyIsWrittenOnlyWhenTheLogChanged() {
        val c = logCopy()
        theSleep(c)
        theWake(c)
        c.host(true, PLUG)
        assertEquals("the connection's copy", live.readText(), copy.readText())
        copy.setLastModified(OLD)
        c.timerUntil(PLUG + 120_000)
        assertEquals("two minutes without a line: not written", OLD, copy.lastModified())
        core(PLUG + 120_000, "graph: drawn in 21 ms")
        c.timerUntil(PLUG + 130_000)
        assertEquals("a line: written within 10 s", live.readText(), copy.readText())
        c.host(false, PLUG + 130_000)
        assertEquals("no computer: no timer", LogCopy.NONE, c.nextDue())
    }

    @Test
    fun aLateAnswerToThePauseReachesTheCopyWhileAComputerIsConnected() {
        // Home while the core is in long work (a large page opening, an import): it answers the pause only
        // when the work lets its main loop go round, seconds later, after both of the pause's copies. With
        // a computer connected the copies follow the log out of the front too.
        val c = logCopy()
        c.host(true, 0)
        live.appendText("shell: pause\n")
        c.paused(100_000)
        c.timerUntil(102_000)
        core(102_000, "sleep: mode 0")
        c.timerUntil(102_000 + LogCopy.HOST_EVERY_MS)
        val text = copy.readText()
        assertTrue(text, text.endsWith("${stamp(102_000)} sleep: mode 0\n"))
    }

    @Test
    fun aCopyThatCannotBeWrittenIsReportedOnce() {
        val c = logCopy()
        copy.mkdirs() // (a folder where the copy goes: every copy of it fails)
        live.appendText("shell: pause\n"); c.paused(0)
        core(1, "sleep: mode 0"); c.timerUntil(5_000)
        live.appendText("shell: resume (window focus false)\n")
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
        // A computer connected: the copy follows the log as its tail, growing at its end.
        live.appendText("shell: resume (window focus false)\n")
        c.host(true, PLUG)
        core(PLUG + 5_000, "graph: drawn in 20 ms")
        c.timerUntil(PLUG + 10_000)
        assertTail("with a computer connected")
        assertTrue(copy.readText().endsWith("${stamp(PLUG + 5_000)} graph: drawn in 20 ms\n"))
    }

    @Test
    fun pastTheWindowACopyOnlyGrowsAtItsEndUntilItIsCutBack() {
        // A run up for days, a computer connected, a line every 10 s. A reader takes the copy's size and then
        // reads it piece by piece (MTP, adb pull): what it has already must not change under it. So the copy
        // grows at its end, and is written from its start again only once it would pass PUBLISH_MAX.
        val c = logCopy()
        val filler = "display: a region clean, no flash, " + "x".repeat(60)
        live.appendText("${stamp(1)} $filler\n".repeat(12_000)) // ~1.3 MB
        c.host(true, 0)
        assertTail("the connection's copy")
        assertTrue("cut back to PUBLISH_KEEP", copy.length() <= LogCopy.PUBLISH_KEEP)
        var before = copy.readBytes()
        // An hour of it: each copy only adds at the end.
        var t = 0L
        repeat(360) {
            core(t + 5_000, "graph: drawn in 20 ms")
            t += LogCopy.HOST_EVERY_MS
            c.timerUntil(t)
            val now = copy.readBytes()
            assertTrue("the copy at ${t / 1000} s keeps what it had", now.size > before.size && now.copyOf(before.size).contentEquals(before))
            before = now
        }
        assertTail("after an hour")
        // Then some 11 KB every 10 s: cut back once it would pass PUBLISH_MAX, then growing at its end again.
        val more = "${stamp(1)} $filler\n".length * 100
        fun tenSecondsMore(): Boolean {
            live.appendText("${stamp(t + 5_000)} $filler\n".repeat(100))
            t += LogCopy.HOST_EVERY_MS
            c.timerUntil(t)
            val now = copy.readBytes()
            val cut = !(now.size > before.size && now.copyOf(before.size).contentEquals(before))
            if (cut) {
                assertTrue("only a copy that would pass PUBLISH_MAX", before.size + more > LogCopy.PUBLISH_MAX)
                assertTrue("cut back to PUBLISH_KEEP", now.size <= LogCopy.PUBLISH_KEEP)
            }
            assertTail("at ${t / 1000} s")
            before = now
            return cut
        }
        var ticks = 0
        while (!tenSecondsMore()) assertTrue("cut back by now", ++ticks < 100)
        repeat(20) { assertFalse("growing at its end again", tenSecondsMore()) }
    }

    /** The copy is the live log's tail, from the start of a line, no longer than a copy may be. */
    private fun assertTail(what: String) {
        val text = copy.readText()
        val whole = live.readText()
        assertTrue(what, text.length <= LogCopy.PUBLISH_MAX)
        assertTrue(what, whole.endsWith(text))
        val at = whole.length - text.length
        assertTrue("$what: from a line start", at == 0 || whole[at - 1] == '\n')
    }

    @Test
    fun theLastRunsCopyKeepsTheWholeWindow() {
        // A run that stayed up for a day and went wrong, its log some 1.7 MB. The tester opens Grimoire once
        // and copies grimoire.log.1 (docs/NOMAD-TEST.md). That log has stopped growing, but for a few late
        // lines of its run, so its copy keeps the last PUBLISH_MAX of it, as a Kindle keeps: the live log's
        // copy is cut back to PUBLISH_KEEP only so that it can grow at its end.
        val c = logCopy()
        val filler = "display: a region clean, no flash, " + "x".repeat(60)
        live.appendText("${stamp(1)} $filler\n".repeat(16_000))
        // Core.start: the live log set aside, a new one begun, and the start's copy after its first note.
        live.renameTo(last)
        c.begun()
        live.writeText("shell: the device note\n")
        c.copy()
        val lastCopy = File(root, "grimoire.log.1")
        assertEquals("the start's copy", windowOf(last), lastCopy.readText())
        // The run's late lines, once the start set its log aside: a note that fits on the copy's end, then its
        // program's last lines and its end, which do not.
        last.appendText("shell: the program did not leave in time; ending it\n")
        c.copy()
        assertEquals("with a late note", windowOf(last), lastCopy.readText())
        last.appendText("${stamp(2)} $filler\n".repeat(30) + "shell: the program ended with status 0\n")
        c.copy()
        assertEquals("with the run's end", windowOf(last), lastCopy.readText())
    }

    /** The last PUBLISH_MAX bytes of a log from the first line start in them (the whole log while it fits). */
    private fun windowOf(f: File): String {
        val whole = f.readText()
        val cut = whole.length - LogCopy.PUBLISH_MAX.toInt()
        return if (cut <= 0) whole else whole.substring(whole.indexOf('\n', cut) + 1)
    }

    @Test
    fun aNewRunsLogIsCopiedAfreshNotOntoTheLastOne() {
        val c = logCopy()
        live.appendText("shell: pause\n"); c.paused(0)
        c.timerUntil(5_000)
        // Core.start: the live log set aside and begun again, then the start's copy after its first note.
        live.renameTo(last)
        c.begun()
        live.writeText("shell: the device note\n${stamp(WAKE)} Grimoire 2.3.1 starting\n")
        c.copy()
        assertEquals(live.readText(), copy.readText())
        assertEquals(last.readText(), File(root, "grimoire.log.1").readText())
        // A computer connected (the system's first word after a start), the new run's copy follows its log.
        c.host(true, WAKE + 1_000)
        core(WAKE + 5_000, "graph: drawn in 20 ms")
        c.timerUntil(WAKE + 11_000)
        assertEquals(live.readText(), copy.readText())
        assertEquals(last.readText(), File(root, "grimoire.log.1").readText())
    }

    @Test
    fun aLastLogsRecordDoesNotOutliveAStart() {
        // A start renames the live log onto the last one, and the last one's file is gone: the file system can
        // give its identity (device, inode) to the next file made. A record of it kept past the start could
        // match a later run's log by that key alone, and append that log's later bytes to the older one's
        // copy. Here the copier is held from run 1's end until start 3, and run 2's live log has the inode run
        // 0's had (a link keeps it).
        val held = ArrayList<Runnable>()
        val c = logCopy(Executor { held.add(it) })
        fun copies() { while (held.isNotEmpty()) held.removeAt(0).run() }
        fun start() { live.renameTo(last); c.begun() }
        val keep = File(tmp.newFolder("keep"), "inode")
        val lastCopy = File(root, "grimoire.log.1")
        // Run 0's log, set aside by start 1 and copied whole as the last run's.
        live.writeText((1..50).joinToString("") { "${stamp(it * 1000L)} run 0, line $it\n" })
        start()
        Files.createLink(keep.toPath(), last.toPath())
        live.writeText("shell: the device note (run 1)\n")
        c.copy(); copies()
        assertEquals(last.readText(), lastCopy.readText())
        // Run 1's end, its copy held; start 2, and run 2's live log in run 0's old inode.
        c.copy()
        start()
        live.delete()
        Files.createLink(live.toPath(), keep.toPath())
        live.writeText("shell: the device note (run 2)\n")
        c.copy()
        live.appendText((1..60).joinToString("") { "${stamp(HOUR + it * 1000L)} run 2, line $it\n" })
        c.copy()
        // Start 3: run 2's log is the last run's now.
        start()
        live.writeText("shell: the device note (run 3)\n")
        c.copy(); copies()
        assertEquals("the last run's copy is run 2's log", last.readText(), lastCopy.readText())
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
        c.host(true, PLUG)
        // (cut short by the computer, say: no longer the tail of the live log, so the next copy is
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

    @Test
    fun anActivityThatIsGoneAndTheNextOneCopyOneAtATime() {
        // Each activity has a Core and a LogCopy of its own, and one that is gone can still ask for a copy
        // (its pause's second one, its program's end) while the next one's run. They share one copier: two
        // could write the copy at once, one adding past where the other had just cut it.
        val thread = Executors.newSingleThreadExecutor()
        val old = logCopy(thread)
        val newCopies = AtomicInteger()
        val new = LogCopy(live, last, root, { }, Executor { newCopies.incrementAndGet(); it.run() })
        val busy = CountDownLatch(1)
        thread.execute { busy.await() } // (the old activity's copy, under way)
        old.copy()
        core(1, "graph: drawn in 20 ms")
        new.copy()
        assertEquals("no copy beside the old activity's", 0, newCopies.get())
        busy.countDown()
        thread.submit { }.get(10, TimeUnit.SECONDS)
        assertEquals("one copy after it, with the new line", live.readText(), copy.readText())
        thread.shutdown()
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
