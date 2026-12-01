package io.github.ganten1998.grimoire.shell

import java.io.File
import java.io.FileWriter
import java.io.IOException
import java.io.Writer
import java.util.Collections
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * The log thread (LogPump.kt) with a real program on the other end of the pipe: a stand-in that
 * writes its log as the core does (one write per line to its standard error, util.rs qlog_str) with
 * SIGPIPE at its default, as the core puts it back (mainloop.rs). Its 4000 lines are some 400 KB,
 * several times what a pipe holds.
 */
class LogPumpTest {
    @get:Rule val tmp = TemporaryFolder()

    private val reports = Collections.synchronizedList(ArrayList<String>())

    private fun standIn(lines: Int): Process = ProcessBuilder(
        "/usr/bin/perl", "-e",
        "\$SIG{PIPE} = 'DEFAULT'; for my \$i (1..$lines) { syswrite(STDERR, sprintf(\"09:00:00.%03d display: a region clean, no flash, line %05d ................................\\n\", \$i % 1000, \$i)) } exit 0",
    ).start()

    /** The stand-in's exit status (null: it had not ended after 10 s, and was killed) and the lines the system's log got. */
    private fun run(lines: Int, open: () -> Writer): Pair<Int?, Int> {
        val p = standIn(lines)
        val seen = AtomicInteger()
        val t = Thread { LogPump.pump(p.errorStream, open, { seen.incrementAndGet() }, { reports.add(it) }) }.apply { isDaemon = true; start() }
        val ended = p.waitFor(10, TimeUnit.SECONDS)
        if (!ended) p.destroyForcibly()
        t.join(2000)
        return (if (ended) p.exitValue() else null) to seen.get()
    }

    @Test
    fun everyLineGoesToTheSystemsLogAndTheFileInOrder() {
        val file = File(tmp.root, "grimoire.log")
        val (status, seen) = run(4000) { FileWriter(file, true) }
        assertEquals(0, status)
        assertEquals(4000, seen)
        val got = file.readLines()
        assertEquals(4000, got.size)
        got.forEachIndexed { i, line -> assertTrue(line, line.contains("line %05d ".format(i + 1))) }
        assertEquals(reports.toString(), 0, reports.size)
    }

    @Test
    fun aLogFileThatCannotBeOpenedStillDrainsTheProgram() {
        // (the app's storage full, or a folder where grimoire.log goes)
        val (status, seen) = run(4000) { throw IOException("ENOSPC (No space left on device)") }
        assertEquals("the program ends by itself, with its own status (null: it hung on a full pipe)", 0, status)
        assertEquals("every line still reaches the system's log", 4000, seen)
        assertEquals(reports.toString(), 1, reports.size)
        assertTrue(reports.toString(), reports[0].contains("could not be opened"))
    }

    @Test
    fun aLogFileThatStopsTakingLinesDoesNotKillTheProgram() {
        // (a write fails: closing the pipe for it would end the program at its next line, by SIGPIPE:
        // status 141, 128 + 13)
        var n = 0
        val failing = object : Writer() {
            override fun write(cbuf: CharArray, off: Int, len: Int) { if (++n > 10) throw IOException("EIO") }
            override fun flush() {}
            override fun close() {}
        }
        val (status, seen) = run(4000) { failing }
        assertEquals("the program is not killed by the log", 0, status)
        assertEquals("every line still reaches the system's log", 4000, seen)
        assertEquals(reports.toString(), 1, reports.size)
        assertTrue(reports.toString(), reports[0].contains("took no more lines"))
    }
}
