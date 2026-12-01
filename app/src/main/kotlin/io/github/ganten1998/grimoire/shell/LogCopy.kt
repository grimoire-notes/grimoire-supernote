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
 *   PAUSE_SETTLE_MS later. The core answers the pause (its "sleep: ..." lines) only after the shell's
 *   own note, so the first copy can come before the answer. The second is a timer, not the answer:
 *   it has the answer when the core gave it by then (within 22 ms on a Manta), and misses one that
 *   long work holds back, which a later copy brings (with a computer connected, within HOST_EVERY_MS);
 * - while a computer is connected over USB (host(): the system's USB state, a host that configured
 *   the tablet; a wall charger is none), in front or not: at the connection, then every HOST_EVERY_MS
 *   if the log changed. With no computer connected nothing more is copied, so the sync's rule holds
 *   there; with one, the copy changes at most that often.
 *
 * A copy is the live file's tail, from the start of a line, at most PUBLISH_MAX bytes: the live log is
 * only set aside at a start, so a run that stays up for days has a long one, and each copy would write
 * all of it through the shared storage (and the cloud's sync). While the copy is still the tail of the
 * same live file (by the file's identity key; forgotten at a start, the last log's too), only what came
 * since goes on its end, so the bytes a reader already has (it takes the size first, as USB does) do
 * not change under it. Past PUBLISH_MAX the live log's copy is cut back to the file's last PUBLISH_KEEP
 * bytes, from a line start, and grows from there again: written from its start once in every
 * PUBLISH_MAX - PUBLISH_KEEP of log, not at every copy. The last run's log has stopped growing, so its
 * copy keeps the whole PUBLISH_MAX, as much of a run that went wrong as a Kindle keeps. Written from
 * its start (a new file, a copy changed from outside, a cut), a copy is written over in place and then
 * cut to its length, never truncated first: whoever reads it meanwhile never finds it empty, and an
 * empty live log leaves it as it was. A file not changed since its last copy (the last run's, at every
 * pause) is not copied again.
 *
 * Context-free, so the tests can replay a day with it. Times are the caller's clock (uptime ms in the
 * app). The moments and tick() come on one thread (the main thread). The copies are one Side for these
 * files in the whole process, whichever LogCopy asks: each activity has a Core and a LogCopy of its own,
 * and one that is gone can still ask (its pause's second copy, its program's end) while the next one's
 * copies run; two copiers at once would write the same file, one adding past where the other had just
 * cut it. The side's copies run on one thread (the first LogCopy's `copier`; a thread of its own in the
 * app). A request made while a copy waits to start is that copy, and one made while a copy runs brings
 * one more after it: every request is followed by a copy that starts after it, and none is dropped.
 * Each distinct failure goes to `report` once. A copy that fails partway can leave its file part new
 * and part old: what was copied of that file is forgotten then, so the next copy writes it whole.
 */
class LogCopy(live: File, last: File, root: File, report: (String) -> Unit, copier: Executor? = null) {
    /** The copies: the one side for these files in the process (the first LogCopy's `report` and `copier` serve it). */
    private val side = Side.of(live, last, root, report, copier)

    // ---- the moments: the main thread's ----

    /** A computer is connected (host()). */
    private var host = false
    /** When the pause's second copy is due; NONE for none. */
    private var settleAt = NONE
    /** When the next copy is due while a computer is connected; NONE for none. */
    private var hostAt = NONE

    /** Core.start set the live log aside as `last` and begins a new one: what was copied of either is forgotten. */
    fun begun() = side.begun()

    /** A copy now (a start, the end): on the copy thread, after any copy that runs. */
    fun copy() = side.copy()

    /** A pause: a copy now, and another PAUSE_SETTLE_MS later (which usually has the core's answer to it). */
    fun paused(now: Long) {
        copy()
        settleAt = now + PAUSE_SETTLE_MS
    }

    /** Whether a computer is connected over USB (Core.host), as each of the system's words says it. */
    fun host(on: Boolean, now: Long) {
        val was = host
        host = on
        if (!on) hostAt = NONE
        else if (!was) {
            copy()
            hostAt = now + HOST_EVERY_MS
        }
    }

    /** The timer (Core posts it at nextDue()): the copies due by `now`. */
    fun tick(now: Long) {
        var due = false
        if (now >= settleAt) { settleAt = NONE; due = true }
        if (now >= hostAt) { hostAt = now + HOST_EVERY_MS; due = true }
        if (due) copy()
    }

    /** When tick() wants calling next, on the caller's clock; NONE for no need. */
    fun nextDue(): Long = minOf(settleAt, hostAt)

    // ---- the copies: the copy thread's ----

    /** The copies themselves, one for these files in the process (of()): one copy at a time, whichever LogCopy asks. */
    private class Side(
        private val live: File,
        private val last: File,
        root: File,
        private val report: (String) -> Unit,
        private val copier: Executor,
    ) {
        /** What a file was when it was last copied (length, time, identity key), and how long its copy is: its last `copy` bytes. */
        private class Copied(val length: Long, val time: Long, val key: Any?, val copy: Long)
        private val copied = HashMap<File, Copied>()
        private val reported = HashSet<String>()
        /** A copy is asked for and has not started yet. */
        private val waiting = AtomicBoolean(false)
        /** The live log was set aside and begun again since the last copy (begun()). */
        private val fresh = AtomicBoolean(false)
        /**
         * Each log, its copy, and how much of a log past PUBLISH_MAX a copy written whole keeps. The live
         * log's copy is cut back to PUBLISH_KEEP, so that it can grow at its end. The last run's log has
         * stopped growing (a start set it aside: what its run writes after that is a few late lines), so its
         * copy keeps the whole PUBLISH_MAX.
         */
        private val logs = listOf(
            Triple(live, File(root, live.name), PUBLISH_KEEP),
            Triple(last, File(root, last.name), PUBLISH_MAX),
        )

        fun begun() = fresh.set(true)

        fun copy() {
            if (!waiting.compareAndSet(false, true)) return
            try {
                copier.execute { waiting.set(false); copyAll() }
            } catch (t: Throwable) {
                waiting.set(false)
                fail("shell: the log's copies could not be started: $t")
            }
        }

        private fun copyAll() = synchronized(copied) {
            // A start renamed the live log onto the last one: both names are other files now, and the one
            // the last name had is gone, so a later file can be given its identity key.
            if (fresh.getAndSet(false)) { copied.remove(live); copied.remove(last) }
            for ((from, to, keep) in logs) {
                try {
                    copyOne(from, to, keep)
                } catch (t: Throwable) {
                    // (it may be part new and part old now: the next copy writes it whole)
                    copied.remove(from)
                    fail("shell: the log's copy ${to.name} could not be written: $t")
                }
            }
        }

        private fun copyOne(from: File, to: File, keep: Long) {
            if (!from.isFile) return
            // What the file is now: it may grow while it is copied, and the copy takes this much of it.
            val length = from.length()
            val time = from.lastModified()
            val key = key(from)
            val was = copied[from]
            val toLength = to.length()
            if (was != null && was.length == length && was.time == time && was.key == key && toLength == was.copy) return
            // The copy is still the tail of this same file, which has only grown since, and stays within
            // PUBLISH_MAX with what came since.
            val grown = was?.takeIf {
                key != null && it.key == key && toLength == it.copy && length >= it.length &&
                    it.copy + (length - it.length) <= PUBLISH_MAX
            }
            val copy = if (grown != null) {
                // Only what came since goes on its end: what a reader already has stays as it was.
                if (length > grown.length) {
                    val bytes = read(from, grown.length, length)
                    RandomAccessFile(to, "rw").use { it.seek(grown.copy); it.write(bytes) }
                }
                grown.copy + (length - grown.length)
            } else {
                // Written whole: the file while it fits, else its last `keep` bytes from a line start.
                val at = if (length > PUBLISH_MAX) length - keep else 0L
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
            /** The sides, by the path of the live log's copy: one in the app. */
            private val sides = HashMap<String, Side>()

            fun of(live: File, last: File, root: File, report: (String) -> Unit, copier: Executor?): Side = synchronized(sides) {
                sides.getOrPut(File(root, live.name).absolutePath) { Side(live, last, root, report, copier ?: copyThread()) }
            }
        }
    }

    companion object {
        /** No time: nothing due. */
        const val NONE = Long.MAX_VALUE
        /** The most a copy holds: as much as a Kindle keeps (grimoire.sh sets its log aside past 1 MiB). */
        const val PUBLISH_MAX = 1L shl 20
        /**
         * What the live log's copy past PUBLISH_MAX is cut back to, from a line start; it grows at its end from
         * there. (The last run's copy keeps PUBLISH_MAX: that log has stopped growing.)
         */
        const val PUBLISH_KEEP = 3L shl 18
        /**
         * From a pause to its second copy (ms): the core's answer to the pause is usually in the log by
         * then; one that long work holds back comes with a later copy.
         */
        const val PAUSE_SETTLE_MS = 500L
        /** While a computer is connected, the copy is brought up to date this often if the log changed (ms). */
        const val HOST_EVERY_MS = 10_000L
        /** The most distinct failures said. */
        private const val REPORTS_MAX = 16

        /** The copies' one thread: started when a copy is asked for, gone after a while without one. */
        fun copyThread(): Executor =
            ThreadPoolExecutor(1, 1, 30, TimeUnit.SECONDS, LinkedBlockingQueue<Runnable>()) { r ->
                Thread(r, "grimoire-log-copy").apply { isDaemon = true }
            }.apply { allowCoreThreadTimeOut(true) }
    }
}
