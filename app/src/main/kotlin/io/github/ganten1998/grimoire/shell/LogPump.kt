package io.github.ganten1998.grimoire.shell

import java.io.BufferedWriter
import java.io.InputStream
import java.io.Writer

/**
 * The program's log thread (Core.log): each line of its standard error to the system's log, then
 * into the log file. The file is the log's second home, never a reason to stop reading: a file that
 * cannot be opened, or that stops taking lines, is said once to `report` and given up for the run,
 * and the pipe is still read to its end. Left unread, the pipe would fill and the program block in
 * its next log write until the watchdog ends it; closed, it would kill the program at its next line,
 * by SIGPIPE, which the core puts back to its default (mainloop.rs).
 *
 * Context-free: the tests run it against a stand-in program.
 */
object LogPump {
    fun pump(stream: InputStream, open: () -> Writer, logcat: (String) -> Unit, report: (String) -> Unit) {
        var out: BufferedWriter? = try { BufferedWriter(open()) } catch (t: Throwable) {
            report("shell: the log file could not be opened ($t): the program's lines go to the system's log only")
            null
        }
        try {
            stream.bufferedReader().forEachLine { line ->
                try { logcat(line) } catch (_: Throwable) { }
                val o = out ?: return@forEachLine
                try {
                    o.write(line); o.write('\n'.code); o.flush()
                } catch (t: Throwable) {
                    report("shell: the log file took no more lines ($t): the rest go to the system's log only")
                    try { o.close() } catch (_: Throwable) { }
                    out = null
                }
            }
        } catch (_: Throwable) { }
        try { out?.close() } catch (_: Throwable) { }
    }
}
