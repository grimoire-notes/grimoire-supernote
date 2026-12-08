package io.github.ganten1998.grimoire.shell

import java.io.InputStream

/**
 * The program's log thread (Core.start): each line of its standard error to the system's log, then
 * into the run's log file (RunLog). The pipe is read to its end whatever the file does: left unread,
 * it would fill and the program block in its next log write until the watchdog ends it; closed, it
 * would kill the program at its next line, by SIGPIPE, which the core puts back to its default
 * (mainloop.rs). A file that fails is RunLog's to say and to try again.
 *
 * Context-free: the tests run it against a stand-in program.
 */
object LogPump {
    fun pump(stream: InputStream, file: RunLog, logcat: (String) -> Unit) {
        try {
            stream.bufferedReader().forEachLine { line ->
                try { logcat(line) } catch (_: Throwable) { }
                file.line(line)
            }
        } catch (_: Throwable) { }
        // (the program's output has ended: the run's end note may still come)
        file.done()
    }
}
