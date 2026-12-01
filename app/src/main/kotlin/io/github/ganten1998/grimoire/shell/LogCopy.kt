package io.github.ganten1998.grimoire.shell

import java.io.File
import java.io.RandomAccessFile
import java.nio.file.Files
import java.nio.file.attribute.BasicFileAttributes
import java.util.concurrent.Executor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The copies of the program's log, and of the last run's, in the notebooks' folder `root`, where USB
 * and the Files app reach them: a Kindle keeps grimoire.log in its data folder, and the core's texts
 * say "see grimoire.log". The live logs stay in the app's own folder (Core: the program's stderr and
 * the shell's notes go into `live`; a start sets it aside as `last`).
 *
 * Copies at moments, never the live log there: a line at a time on the shared storage is a round
 * trip each, and a file that changes all the time is what makes the cloud's sync keep conflict
 * copies. The moments (Core passes them on from the activity):
 * - a start (the run before this one, as its log was when it ended or the app was killed under it)
 *   and the program's end (a crash's last lines too, where the notice's "see grimoire.log" leads);
 * - a pause (a sleep, Home or another app: when USB or the tablet's file manager may look), and again
 *   PAUSE_SETTLE_MS later: the core answers the pause (its "sleep: ..." lines) only after the shell's
 *   own note, so the first copy can come before the answer is in the log;
 * - while the tablet is plugged in and the app is in front, which is when a computer can read the
 *   folder over USB without the app leaving: at the plug-in, then every PLUGGED_EVERY_MS if the log
 *   changed. Unplugged and in front nothing is copied, so the sync's rule holds there; plugged in,
 *   the copy changes at most that often.
 *
 * A copy is the live file's last PUBLISH_MAX bytes at most, from the start of a line: the live log is
 * only set aside at a start, so a run that stays up for days has a long one, and each copy would write
 * all of it through the shared storage (and the cloud's sync). While the copy is still the whole of
 * the same live file (by the file's identity key, and forgotten at a start), only what came since goes
 * on its end. Otherwise it is written over in place and then cut to its length, never truncated first:
 * whoever reads it meanwhile never finds it empty, and an empty live log leaves it as it was. A file
 * not changed since its last copy (the last run's, at every pause) is not copied again.
 *
 * Context-free, so the tests can replay a day with it. Times are the caller's clock (uptime ms in the
 * app). The moments and tick() come on one thread (the main thread); the copies run on `copier`, one
 * thread of its own in the app. A request made while a copy waits to start is that copy, and one made
 * while a copy runs brings one more after it: every request is followed by a copy that starts after
 * it, and none is dropped. Each distinct failure goes to `report` once, and leaves the copy as it was.
 */
class LogCopy(
    private val live: File,
    private val last: File,
    private val root: File,
    private val report: (String) -> Unit,
    private val copier: Executor = copyThread(),
) {
    // ---- the moments: the main thread's ----

    private var front = false
    private var plugged = false
    /** When the pause's second copy is due; NONE for none. */
    private var settleAt = NONE
    /** When the next copy is due while plugged in and in front; NONE for none. */
    private var pluggedAt = NONE

    /** Core.start set the live log aside as `last` and begins a new one: what was copied of it is forgotten. */
    fun begun() = fresh.set(true)

    /** A copy now (a start, the end): on the copy thread, after any copy that runs. */
    fun copy() {
        if (!waiting.compareAndSet(false, true)) return
        try {
            copier.execute { waiting.set(false); copyAll() }
        } catch (t: Throwable) {
            waiting.set(false)
            fail("shell: the log's copies could not be started: $t")
        }
    }

    /** The app is in front (a resume). */
    fun resumed(now: Long) {
        front = true
        if (plugged) pluggedAt = now + PLUGGED_EVERY_MS
    }

    /** A pause: a copy now, and another once the core has answered it. */
    fun paused(now: Long) {
        front = false
        pluggedAt = NONE
        copy()
        settleAt = now + PAUSE_SETTLE_MS
    }

    /** Whether the tablet is plugged in (the battery's EXTRA_PLUGGED, as each of its broadcasts says it). */
    fun plugged(on: Boolean, now: Long) {
        val was = plugged
        plugged = on
        if (!on) pluggedAt = NONE
        else if (!was && front) {
            copy()
            pluggedAt = now + PLUGGED_EVERY_MS
        }
    }

    /** The timer (Core posts it at nextDue()): the copies due by `now`. */
    fun tick(now: Long) {
        var due = false
        if (now >= settleAt) { settleAt = NONE; due = true }
        if (front && plugged && now >= pluggedAt) { pluggedAt = now + PLUGGED_EVERY_MS; due = true }
        if (due) copy()
    }

    /** When tick() wants calling next, on the caller's clock; NONE for no need. */
    fun nextDue(): Long = minOf(settleAt, if (front && plugged) pluggedAt else NONE)

    // ---- the copies: the copy thread's ----

    /** What a file was when it was last copied (length, time, identity key), and how long its copy is. */
    private class Copied(val length: Long, val time: Long, val key: Any?, val copy: Long)
    private val copied = HashMap<File, Copied>()
    private val reported = HashSet<String>()
    /** A copy is asked for and has not started yet. */
    private val waiting = AtomicBoolean(false)
    /** The live log was begun again since the last copy (begun()). */
    private val fresh = AtomicBoolean(false)
    private val pairs = listOf(live to File(root, live.name), last to File(root, last.name))

    private fun copyAll() = synchronized(copied) {
        if (fresh.getAndSet(false)) copied.remove(live)
        for ((from, to) in pairs) {
            try {
                copyOne(from, to)
            } catch (t: Throwable) {
                fail("shell: the log's copy ${to.name} could not be written: $t")
            }
        }
    }

    private fun copyOne(from: File, to: File) {
        if (!from.isFile) return
        // What the file is now: it may grow while it is copied, and the copy takes this much of it.
        val length = from.length()
        val time = from.lastModified()
        val key = key(from)
        val was = copied[from]
        val toLength = to.length()
        if (was != null && was.length == length && was.time == time && was.key == key && toLength == was.copy) return
        val at = maxOf(0L, length - PUBLISH_MAX)
        // The copy is still the whole of this same file, which has only grown since.
        val grown = was?.takeIf { at == 0L && key != null && it.key == key && it.copy == it.length && toLength == it.copy && length >= it.copy }
        val copy = if (grown != null) {
            // Only what came since goes on its end.
            if (length > grown.copy) {
                val bytes = read(from, grown.copy, length)
                RandomAccessFile(to, "rw").use { it.seek(grown.copy); it.write(bytes) }
            }
            length
        } else {
            val bytes = read(from, at, length)
            val line = if (at == 0L) 0 else bytes.indexOf('\n'.code.toByte()).let { if (it < 0) bytes.size else it + 1 }
            val n = bytes.size - line
            // (nothing to write: the copy stays as it was rather than empty)
            if (n == 0) return
            // Over it in place: the same file for USB and the sync, not a new one each time, and never
            // empty on the way (the new bytes over the old, then the old's rest cut off).
            RandomAccessFile(to, "rw").use { it.seek(0); it.write(bytes, line, n); it.setLength(n.toLong()) }
            n.toLong()
        }
        copied[from] = Copied(length, time, key, copy)
    }

    /** Bytes `from` until `to` of the file. */
    private fun read(f: File, from: Long, to: Long): ByteArray {
        val bytes = ByteArray((to - from).toInt())
        RandomAccessFile(f, "r").use { it.seek(from); it.readFully(bytes) }
        return bytes
    }

    /** The file's identity (device and inode where the system has them), null where it cannot be had. */
    private fun key(f: File): Any? =
        try { Files.readAttributes(f.toPath(), BasicFileAttributes::class.java).fileKey() } catch (_: Throwable) { null }

    /** Says a failure once (a few kinds at most: a copy that fails every time fails the same way). */
    private fun fail(why: String) {
        val first = synchronized(reported) { reported.size < REPORTS_MAX && reported.add(why) }
        if (first) report(why)
    }

    companion object {
        /** No time: nothing due. */
        const val NONE = Long.MAX_VALUE
        /** The most a copy holds: as much as a Kindle keeps (grimoire.sh sets its log aside past 1 MiB). */
        const val PUBLISH_MAX = 1L shl 20
        /** From a pause to its second copy (ms): the core's answer to it is in the log by then. */
        const val PAUSE_SETTLE_MS = 500L
        /** Plugged in and in front, the copy is brought up to date this often if the log changed (ms). */
        const val PLUGGED_EVERY_MS = 10_000L
        /** The most distinct failures said. */
        private const val REPORTS_MAX = 16

        /** The copies' one thread: started when a copy is asked for, gone after a while without one. */
        fun copyThread(): Executor =
            ThreadPoolExecutor(1, 1, 30, TimeUnit.SECONDS, LinkedBlockingQueue<Runnable>()) { r ->
                Thread(r, "grimoire-log-copy").apply { isDaemon = true }
            }.apply { allowCoreThreadTimeOut(true) }
    }
}
