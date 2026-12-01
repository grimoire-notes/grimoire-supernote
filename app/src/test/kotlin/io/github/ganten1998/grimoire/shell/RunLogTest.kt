package io.github.ganten1998.grimoire.shell

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.OutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * A run's log file (RunLog.kt): its own after a later start set it aside, a start that fails, and a file
 * that fails for a while.
 */
class RunLogTest {
    @get:Rule val tmp = TemporaryFolder()

    private val reports = ArrayList<String>()
    private var now = 0L
    private val live: File get() = File(tmp.root, "grimoire.log")

    private fun runLog(open: () -> OutputStream = { FileOutputStream(live, true) }) = RunLog(open, { reports.add(it) }, { now })

    @Test
    fun aRunsLateNotesLandInItsOwnLogAfterALaterStartSetItAside() {
        // An activity that is gone can still be ending its program when the next one's Core starts, and that
        // start sets the log aside (grimoire.log becomes grimoire.log.1) before the old program has left.
        val log = runLog()
        log.line("09:00:00.000 Grimoire 2.3.1 starting")
        live.renameTo(File(tmp.root, "grimoire.log.1"))
        live.writeText("shell: the device note\n") // (the next run's log)
        log.note("shell: the program did not leave in time; ending it")
        log.done() // (its program's output ended)
        log.note("shell: the program ended with status 0")
        log.done() // (its end)
        log.note("shell: after both: nowhere")
        assertEquals(
            "09:00:00.000 Grimoire 2.3.1 starting\n" +
                "shell: the program did not leave in time; ending it\n" +
                "shell: the program ended with status 0\n",
            File(tmp.root, "grimoire.log.1").readText(),
        )
        assertEquals("the next run's log as it was", "shell: the device note\n", live.readText())
        assertEquals(reports.toString(), 0, reports.size)
    }

    private val last: File get() = File(tmp.root, "grimoire.log.1")

    /** A start's log, as Core.start opens it. */
    private fun start() = RunLog.begin(live, last, { reports.add(it) }, { now })

    @Test
    fun aStartThatFailsNeverCostsTheLastRunsLog() {
        // Run 0 crashed, and its log is the live one. "Start again" sets it aside and then cannot start the
        // program (a fork refused under memory pressure): the notice says to try again. The next start has a
        // note of its own before an exec is refused, the one after gets the program going but cannot serve
        // it (a thread that will not start), and the last one works. Each calls RunLog as Core.start does.
        // Run 0's log, the one a report needs, stays the last run's throughout.
        last.writeText("the run before run 0\n")
        live.writeText("09:00:00.000 Grimoire 2.3.1 starting\n09:20:00.000 core: a crash\nshell: the program ended with status 139\n")
        val crash = live.readText()
        start().failed()
        assertEquals("run 0's log is the last run's", crash, last.readText())
        start().apply {
            note("shell: the widgets' fetcher could not be linked: java.io.IOException: EACCES")
            failed()
        }
        assertEquals("still, after a second start that failed", crash, last.readText())
        start().apply {
            line("09:30:00.000 Grimoire 2.3.1 starting")
            failed()
            line("09:30:00.001 core: a line the log thread read after the start failed")
        }
        assertEquals("and a third", crash, last.readText())
        assertFalse("no live log after a start that failed", live.exists())
        start().note("shell: the device note")
        assertEquals("and after the start that works", crash, last.readText())
        assertEquals("shell: the device note\n", live.readText())
    }

    @Test
    fun aStartThatFailsTakesAwayOnlyALogItMade() {
        // (the last run's name taken by a folder with something in it: the rename fails, and the live log is
        // still run 0's)
        live.writeText("09:20:00.000 core: a crash\n")
        last.mkdirs()
        File(last, "x").writeText("x\n")
        start().failed()
        assertEquals("run 0's log, where it was", "09:20:00.000 core: a crash\n", live.readText())
    }

    /** The log file's stream on a disk that fills while `full`: a write lands its first half and then fails. */
    private class Filling(file: File) : OutputStream() {
        private val real = FileOutputStream(file, true)
        var full = false
        override fun write(b: Int) = write(byteArrayOf(b.toByte()), 0, 1)
        override fun write(b: ByteArray, off: Int, len: Int) {
            if (full) {
                real.write(b, off, len / 2)
                throw IOException("write failed: ENOSPC (No space left on device)")
            }
            real.write(b, off, len)
        }
        override fun close() = real.close()
    }

    @Test
    fun aFileThatFailsForAMomentTakesLinesAgainAndSaysWhatItMissed() {
        // (the app's storage full for a moment: a sync or a download on the same partition)
        val stream = Filling(live)
        val log = runLog { stream }
        log.line("09:00:00.000 core: line 1")
        stream.full = true
        now = 1_000; log.line("09:00:01.000 core: line 2")
        stream.full = false
        now = 2_000; log.line("09:00:02.000 core: line 3") // (a line of the program's waits for RETRY_MS)
        now = 3_000; log.note("shell: pause") // (a note tries at once)
        now = 4_000; log.line("09:00:04.000 core: line 4")
        log.note("shell: resume")
        val cut = "09:00:01.000 core: line 2\n".let { it.substring(0, it.length / 2) }
        assertEquals(
            listOf(
                "09:00:00.000 core: line 1",
                cut,
                "shell: the log file took no lines for 2 s (java.io.IOException: write failed: ENOSPC (No space left on device)): " +
                    "2 lines went to the system's log only",
                "shell: pause",
                "09:00:04.000 core: line 4",
                "shell: resume",
            ),
            live.readLines(),
        )
        assertEquals(reports.toString(), 2, reports.size)
        assertTrue(reports[0], reports[0].contains("took no more lines"))
        assertTrue(reports[1], reports[1].contains("takes lines again"))
    }

    @Test
    fun aFileThatCouldNotBeOpenedIsTriedAgain() {
        var refusals = 2
        val log = runLog { if (refusals-- > 0) throw IOException("open failed: EACCES (Permission denied)") else FileOutputStream(live, true) }
        now = 1_000; log.line("09:00:01.000 core: line 1") // (not tried: within RETRY_MS of the refusal)
        now = RunLog.RETRY_MS; log.line("09:00:05.000 core: line 2") // (tried, refused again)
        now = 2 * RunLog.RETRY_MS - 1; log.line("09:00:09.999 core: line 3")
        now = 2 * RunLog.RETRY_MS; log.line("09:00:10.000 core: line 4")
        log.line("09:00:10.000 core: line 5")
        assertEquals(
            listOf(
                "shell: the log file took no lines for 10 s (java.io.IOException: open failed: EACCES (Permission denied)): " +
                    "3 lines went to the system's log only",
                "09:00:10.000 core: line 4",
                "09:00:10.000 core: line 5",
            ),
            live.readLines(),
        )
        assertEquals(reports.toString(), 2, reports.size)
        assertTrue(reports[0], reports[0].contains("could not be opened"))
    }
}
