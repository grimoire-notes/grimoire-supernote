package io.github.ganten1998.grimoire.shell

import java.io.OutputStream

/**
 * One run's log file (Core.start makes it): the program's lines (LogPump) and the shell's notes for
 * the run, each line in one write. It is opened at the start, just after the last run's log was set
 * aside, and kept open: a note the run writes late (its end, a program that did not leave in time)
 * lands in its own log even when a later start has set that aside under the last run's name. (An
 * activity that is gone can still be ending its program while the next one's Core starts; by the
 * log's name, that note would land in the next run's log.)
 *
 * The file is the log's second home, never a reason to stop: a file that cannot be opened, or that
 * fails a write, is said to `report` (the system's log), and what comes meanwhile goes to the system's
 * log only. A line of the program's tries the file again once RETRY_MS have passed (not every line of
 * a burst), a note of the shell's at once (they are few, and the run's end is one). The first line the
 * file takes again comes after a note of the gap, how long and how many lines it missed, on a line of
 * its own: a write that failed may have left part of a line.
 *
 * Context-free, so the tests can fail its file. Times are the caller's clock (uptime ms in the app).
 * Its writers are on several threads (the log thread, the main thread, the end thread), one at a time.
 */
class RunLog(private val open: () -> OutputStream, private val report: (String) -> Unit, private val clock: () -> Long) {
    private var out: OutputStream? = null
    /** Since when the file takes no lines (the caller's clock), NONE while it takes them; and why. */
    private var stoppedAt = NONE
    private var why = ""
    /** When a line of the program's tries the file again. */
    private var retryAt = 0L
    /** The lines that went to the system's log only since the file stopped. */
    private var missed = 0
    /** A write failed since the file stopped: part of a line may be in it. */
    private var torn = false
    /** The writers still to finish (done()): the program's output, and the run's end. */
    private var writers = 2
    private var reports = 0

    init {
        try { out = open() } catch (t: Throwable) { stopped(clock(), t, "could not be opened") }
    }

    /** A line of the program's (LogPump). */
    fun line(text: String) = write(text, atOnce = false)

    /** A line of the shell's own for the run. */
    fun note(text: String) = write(text, atOnce = true)

    @Synchronized
    private fun write(text: String, atOnce: Boolean) {
        if (writers <= 0) return
        try {
            val at = clock()
            if (stoppedAt != NONE && !atOnce && at < retryAt) { missed++; return }
            val o = out ?: try { open().also { out = it } } catch (t: Throwable) {
                stopped(at, t, "could not be opened"); missed++; return
            }
            val gap = if (stoppedAt == NONE) "" else (if (torn) "\n" else "") +
                "shell: the log file took no lines for ${(at - stoppedAt) / 1000} s ($why): $missed lines went to the system's log only\n"
            try {
                o.write((gap + text + "\n").toByteArray())
                o.flush()
            } catch (t: Throwable) {
                torn = true
                stopped(at, t, "took no more lines"); missed++; return
            }
            if (stoppedAt != NONE) {
                say("shell: the log file takes lines again after ${(at - stoppedAt) / 1000} s: $missed lines went to the system's log only")
                stoppedAt = NONE; missed = 0; torn = false
            }
        } catch (_: Throwable) { }
    }

    /** The file failed at `at`: said when it had been taking lines, and tried again RETRY_MS on. */
    private fun stopped(at: Long, t: Throwable, what: String) {
        retryAt = at + RETRY_MS
        if (stoppedAt != NONE) return
        stoppedAt = at
        why = t.toString()
        say("shell: the log file $what ($t): the lines go to the system's log only until it takes them again")
    }

    private fun say(text: String) {
        if (reports++ < REPORTS_MAX) try { report(text) } catch (_: Throwable) { }
    }

    /** One of its writers is done (LogPump at the end of the program's output, Core's end after its last note): closed after both. */
    @Synchronized
    fun done() {
        if (writers > 0 && --writers == 0) shut()
    }

    /** Closed now, whoever was still to write (a start that failed). */
    @Synchronized
    fun close() {
        writers = 0
        shut()
    }

    private fun shut() {
        try { out?.close() } catch (_: Throwable) { }
        out = null
    }

    companion object {
        /** No time: the file takes lines. */
        private const val NONE = Long.MAX_VALUE
        /** From a failure until a line of the program's tries the file again (ms). */
        const val RETRY_MS = 5_000L
        /** The most failures and returns said. */
        private const val REPORTS_MAX = 16
    }
}
