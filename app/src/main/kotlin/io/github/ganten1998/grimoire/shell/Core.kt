package io.github.ganten1998.grimoire.shell

import android.content.Context
import android.graphics.Rect
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.system.Os
import android.system.OsConstants
import android.util.Log
import java.io.File
import java.io.FileWriter
import java.util.Locale
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Grimoire's own program (crates/grimoire-tablet, packaged as libgrimoire.so), run as a separate
 * process: started from the library folder, fed input records on its standard input, heard on its
 * standard output (a few words, each a line that starts with "@") and its standard error (its log).
 *
 * Nothing the program does can hold up the main thread: its input is written by a thread of its
 * own, its end is decided by another (which also ends a program that has stopped going round, by
 * its heartbeat), and the main thread only hears of both.
 *
 * Each run's log goes into a file of its own (RunLog), and that log and the last run's are copied into
 * `root`, the notebooks' folder (LogCopy).
 */
class Core(private val context: Context, private val listener: Listener, root: File) {
    interface Listener {
        /**
         * The core opened its display: w x h pixels, the view's size. The shared screen is the panel's
         * pixels: the view is it turned `turn` quarters clockwise (Layer.kt; 0 from a platform that says none).
         */
        fun onReady(w: Int, h: Int, turn: Int)
        /** Without the driver: this rect of the shared screen changed and the shell must draw it. */
        fun onDamage(r: Rect)
        /** The whole panel should be refreshed. */
        fun onRefresh()
        /** The core drew on the panel through the driver: the shell's layer is behind. */
        fun onChanged()
        /** Through the driver: a redraw went out that should also wipe the ghosts of earlier pictures. */
        fun onFlash()
        /** Through the driver: a turn's first whole picture went out; the shell's layer still holds the one before. */
        fun onRelayer()
        /** The core's "Sleep after: never" (true), or any other setting of it (false). */
        fun onAwake(keep: Boolean)
        /** The core asks for an https address to be opened in the system's browser (Links.kt). */
        fun onOpen(url: String)
        /** The program ended, with its exit status. Once for each start. */
        fun onExit(status: Int)
    }

    /**
     * One run of the program and what the shell keeps of it. Each of the run's threads serves this
     * run alone, so one whose program has ended can never touch the next.
     */
    private class Run(val p: Process, val pid: Int, val program: File, val file: RunLog) {
        /** Records on their way to the program's input, in the order sent: the run's writer takes them. */
        val queue = ArrayBlockingQueue<ByteArray>(QUEUE_SENDS)
        /** It takes input: false once its pipe failed, it ended, or the shell said goodbye. */
        @Volatile var open = true
        /** Sends dropped in a row because the queue was full (the main thread's). */
        var dropped = 0
        /** It has said "@beat" (the words thread's). */
        @Volatile var sawBeat = false
        /** When it last said "@beat", or else when it started or the activity last resumed (uptime ms). */
        @Volatile var lastBeat = SystemClock.uptimeMillis()
        /** A run of this same program file has beaten before: this build beats, so one that never does is stuck. */
        var beats = false
        /** The thread that reads its log (LogPump) into the system's log and `file`. */
        var pump: Thread? = null
    }

    private val main = Handler(Looper.getMainLooper())
    /** The program running now (the main thread's). */
    private var run: Run? = null
    val logFile = File(context.filesDir, "grimoire.log")
    private val lastLog = File(context.filesDir, "grimoire.log.1")
    val running: Boolean get() = run != null

    /**
     * The log's copies in the notebooks' folder, where USB and the Files app reach them (LogCopy.kt
     * has the rules). Copied at moments, never line by line: a line at a time on the shared storage
     * is a round trip each, and a file that changes all the time is what makes the cloud's sync keep
     * conflict copies. The moments: a start, the end, a pause (at once, and again 500 ms later, which
     * usually has the core's answer to it), and while a computer is connected over USB, in front or
     * not (at the connection, then every 10 s if the log changed): with none connected, nothing more
     * is copied. A copy is the log's tail from the start of a line, LogCopy.PUBLISH_MAX bytes at most.
     * The moments come on the main thread; the copies run on a thread of their own, one for the
     * process, whichever activity's Core asks.
     */
    private val copies = LogCopy(logFile, lastLog, root, { Log.w(TAG, it) })
    private val copyTick = Runnable { copies.tick(SystemClock.uptimeMillis()); scheduleCopies() }
    /** The activity is gone (stop()): its copies' timer is not posted again. */
    private var gone = false
    private val prefs by lazy { context.getSharedPreferences("core", Context.MODE_PRIVATE) }

    /**
     * Whether the program is judged by its heartbeat: from the activity's resume to its pause. A
     * resume starts the wait for the next beat afresh, as the Kindle's launcher gives a fresh grace
     * after the device slept: while the app was away the program may not have been let run.
     */
    @Volatile var judging = false
        set(on) {
            if (on) run?.lastBeat = SystemClock.uptimeMillis()
            field = on
        }

    /** Starts the program over the panel rectangle (x, y, w, h); false when it could not start. */
    fun start(x: Int, y: Int, w: Int, h: Int, dpi: Int, root: File, screenFile: File): Boolean {
        if (run != null) return true
        val program = File(context.applicationInfo.nativeLibraryDir, "libgrimoire.so")
        // The last run's log is kept once, and this run's log file is open from now on: what the run writes
        // lands in it even once a later start has set it aside. A start that fails takes it away again, so
        // the next start keeps the last run's log (RunLog).
        val file = RunLog.begin(logFile, lastLog, { Log.w(TAG, it) }, { SystemClock.uptimeMillis() })
        copies.begun()
        var started: Process? = null
        return try {
            val builder = ProcessBuilder(program.path).directory(context.filesDir)
            val env = builder.environment()
            env["GRIMOIRE_ROOT"] = root.path
            if (WHOLE_STORAGE) storage(root, env)
            // The shared storage has no file locks (flock: "Function not implemented"); the app's own folder has.
            env["GRIMOIRE_LOCKS"] = File(context.filesDir, "locks").path
            // What the font check finds of each font is kept outside the shared storage, which USB can write: the
            // core makes this folder itself (mode 0700) under the app's own one, as it keeps it outside the
            // storage on a Kindle. (The program empties it when the glyph limit it was checked under changes:
            // crates/grimoire-tablet/src/state.rs.)
            env["GRIMOIRE_STATE"] = File(context.filesDir, "state").path
            env["GRIMOIRE_PANEL"] = "$x,$y,$w,$h"
            env["GRIMOIRE_DPI"] = dpi.toString()
            env["GRIMOIRE_FIRMWARE"] = Build.DISPLAY
            env["GRIMOIRE_SCREEN_FILE"] = screenFile.path
            // The display lab's settings from the start (the Lab screen keeps them; Lab.kt).
            env["GRIMOIRE_LAB"] = Lab.envText(Lab.load(context))
            // Settings > Updates' Open, with a newer release's page, where the system has a browser (Links.kt).
            env["GRIMOIRE_LINKS"] = if (Links.browser(context)) "1" else "0"
            env["HOME"] = context.filesDir.path
            env["TMPDIR"] = context.cacheDir.path
            val locale = Locale.getDefault()
            env["LANG"] = "${locale.language}_${locale.country.ifEmpty { "US" }}.UTF-8"
            fetcher(env, file)
            val p = builder.start()
            started = p
            val r = Run(p, pidOf(p), program, file)
            r.beats = beatsKnown(program)
            run = r
            r.pump = Thread({ log(p, file) }, "grimoire-log").apply { start() }
            Thread({ words(r) }, "grimoire-words").start()
            Thread({ write(r) }, "grimoire-input").start()
            // (last: once it runs, onExit follows)
            Thread({ end(r) }, "grimoire-end").start()
            Log.i(TAG, "started ${program.name} (pid ${r.pid}): panel $x,$y ${w}x$h, data in $root")
            true
        } catch (t: Throwable) {
            Log.e(TAG, "could not start ${program.path}", t)
            // A program that started but cannot be served (a thread of its own would not start) is ended,
            // not left running with nobody reading it; its writer, if it has one, is let go.
            run?.let { it.open = false; it.queue.clear(); it.queue.offer(CLOSE) }
            started?.let { try { signal(it, pidOf(it), hard = true) } catch (_: Throwable) { } }
            // (its log file goes too: left there, the next start would set it aside over the last run's log)
            file.failed()
            run = null
            false
        }
    }

    /**
     * Files and its picks browse the whole shared storage (Download, INBOX, MyStyle, Note...), as a
     * Kindle's browse all of its user storage, not just the folder Grimoire's is in. Named by the
     * system's own call, never /sdcard (a link the core's storage refuses to walk), and only while
     * Grimoire's folder is inside it: the core keeps paths there relative to the storage.
     *
     * With it, the storage's places by this tablet's names (a Kindle's are documents and Downloads):
     * the tablet's own Document, the folder Grimoire's is in (not Android's stock Documents); the
     * system's Download; no folder of fonts. Android's own folder is the system's, not the user's to
     * browse. Only while WHOLE_STORAGE says the core reads them.
     */
    private fun storage(root: File, env: MutableMap<String, String>) {
        val storage = Environment.getExternalStorageDirectory()
        if (!root.path.startsWith(storage.path + "/")) return
        env["GRIMOIRE_STORAGE"] = storage.path
        env["GRIMOIRE_PLACE_DOCUMENTS"] = "Document"
        env["GRIMOIRE_PLACE_DOWNLOADS"] = Environment.DIRECTORY_DOWNLOADS
        env["GRIMOIRE_PLACE_FONTS"] = ""
        env["GRIMOIRE_STORAGE_SYSTEM"] = "Android"
    }

    /**
     * The process's id, for its signals; -1 when it cannot be had. Java's pid() is not on Android 11:
     * it is read from the process's text, which names it ("Process[pid=1234, ..."), or else from its
     * field, which is the system's own and may be refused.
     */
    private fun pidOf(p: Process): Int {
        Regex("pid=(\\d+)").find(p.toString())?.groupValues?.get(1)?.toIntOrNull()?.let { return it }
        return try { p.javaClass.getDeclaredField("pid").apply { isAccessible = true }.getInt(p) } catch (_: Throwable) { -1 }
    }

    /**
     * The program runs "curl" to fetch widget packages, for apps' HTTP requests and for Settings >
     * Updates' list of releases (a Kindle has curl; this tablet has none):
     * here that is the app's own fetcher, libgrimoire_fetch.so (crates/fetch), linked under that
     * name in filesDir/bin, which goes first on the program's PATH. The link is made again at every
     * start, since the library folder moves with each update of the app and the last one's link
     * points nowhere. A failure leaves the widgets without their fetcher, never the program unstarted.
     */
    private fun fetcher(env: MutableMap<String, String>, file: RunLog) {
        val bin = File(context.filesDir, "bin")
        try {
            bin.mkdirs()
            val link = File(bin, "curl")
            link.delete() // (also a link into an earlier install's folder, which exists() calls missing)
            val fetch = File(context.applicationInfo.nativeLibraryDir, "libgrimoire_fetch.so")
            if (fetch.isFile) Os.symlink(fetch.path, link.path)
        } catch (t: Throwable) { note(file, "shell: the widgets' fetcher could not be linked: $t") }
        // (the core runs nothing else by its name alone: its other helpers have whole paths)
        env["PATH"] = bin.path + ":" + (System.getenv("PATH")?.takeIf { it.isNotEmpty() } ?: "/system/bin")
    }

    /** The program's words to the shell. Not its end (end decides that): the words just stop with its output. */
    private fun words(r: Run) {
        try {
            r.p.inputStream.bufferedReader().forEachLine { line ->
                if (!line.startsWith("@")) return@forEachLine
                val parts = line.substring(1).trim().split(' ')
                try {
                    when (parts[0]) {
                        // (at most every 2 s, judged by the end thread: nothing for the main thread)
                        "beat" -> beat(r)
                        "ready" -> {
                            val w = parts[1].toInt(); val h = parts[2].toInt()
                            val turn = parts.getOrNull(3)?.toIntOrNull() ?: 0
                            main.post { listener.onReady(w, h, turn) }
                        }
                        "damage" -> {
                            val rect = Rect(parts[1].toInt(), parts[2].toInt(), parts[1].toInt() + parts[3].toInt(),
                                parts[2].toInt() + parts[4].toInt())
                            main.post { listener.onDamage(rect) }
                        }
                        "refresh" -> main.post { listener.onRefresh() }
                        "changed" -> main.post { listener.onChanged() }
                        "flash" -> main.post { listener.onFlash() }
                        "relayer" -> main.post { listener.onRelayer() }
                        "awake" -> { val keep = parts[1] == "1"; main.post { listener.onAwake(keep) } }
                        "open" -> { val url = parts[1]; if (Links.openable(url)) main.post { listener.onOpen(url) } }
                    }
                } catch (_: Throwable) { Log.w(TAG, "a word not understood: $line") }
            }
        } catch (_: Throwable) { }
    }

    /** The heartbeat: the program went round its main loop (or its long work did) within the last 2 s. */
    private fun beat(r: Run) {
        r.lastBeat = SystemClock.uptimeMillis()
        if (r.sawBeat) return
        r.sawBeat = true
        if (!r.beats) try { prefs.edit().putString(BEATS, build(r.program)).apply() } catch (_: Throwable) { }
    }

    /** The program file as installed: its folder changes with every update of the app, its size and time with any build. */
    private fun build(program: File) = "${program.path} ${program.length()} ${program.lastModified()}"

    private fun beatsKnown(program: File) = try { prefs.getString(BEATS, null) == build(program) } catch (_: Throwable) { false }

    /**
     * The run's end, decided here and nowhere else: from the process itself, not from the end of its
     * output, which a child it forked can hold open long after it is gone. Then onExit, once.
     *
     * While it waits it is also the watchdog, the Kindle launcher's rule: a program that is judged
     * (the app in front) and has not said "@beat" for STALE_MS, or not once FIRST_MS after its start
     * when this build is known to beat, has stopped going round. It is ended, as the Kindle's launcher
     * ends it, and the usual notice follows; unsaved strokes are lost, there too. A build that never
     * beats is never ended. On a thread of its own: the main thread must never be the one that waits.
     */
    private fun end(r: Run) {
        val p = r.p
        var hardAt = 0L
        while (true) {
            val gone = try { p.waitFor(WATCH_EVERY_MS, TimeUnit.MILLISECONDS) } catch (_: InterruptedException) { false }
            if (gone) break
            val now = SystemClock.uptimeMillis()
            if (hardAt != 0L) {
                // (Linux leaves a stopped program stopped with a SIGTERM pending; one that ignores it, or
                // holds it blocked, goes on: SIGKILL ends both. Nothing ends one stuck in the kernel.)
                if (now >= hardAt) {
                    hardAt = Long.MAX_VALUE
                    note(r.file, "shell: the program did not end on SIGTERM: SIGKILL" + if (r.pid > 0) "" else " (no pid: Process.destroyForcibly)")
                    signal(p, r.pid, hard = true)
                }
                continue
            }
            val quiet = now - r.lastBeat
            if (judging && (if (r.sawBeat) quiet > STALE_MS else r.beats && quiet > FIRST_MS)) {
                note(r.file, "shell: no heartbeat for ${quiet / 1000}s, ending the program")
                signal(p, r.pid, hard = false)
                hardAt = now + HARD_AFTER_MS
            }
        }
        val status = try { p.exitValue() } catch (_: Throwable) { -1 }
        // It takes no more input: what is still queued is for nobody, and the writer ends.
        r.open = false
        r.queue.clear(); r.queue.offer(CLOSE)
        // Its last lines (a crash's own among them) into the log first: the notice shows the log's tail.
        // Not for longer: a child of it may hold its log open for as long as the child runs.
        try { r.pump?.join(LOG_DRAIN_MS) } catch (_: Throwable) { }
        // (into the run's own file too, even once a later start has set it aside: a report's copy says
        // how the run ended)
        note(r.file, "shell: the program ended with status $status")
        r.file.done()
        main.post {
            if (run === r) run = null
            listener.onExit(status)
        }
    }

    /**
     * Ends the process: SIGTERM, or SIGKILL when hard. By its pid when there is one, so that its log
     * and words read on to their end (Process's destroy calls close its streams), and so that hard is
     * SIGKILL: Android's destroyForcibly may be destroy's SIGTERM again. Without a pid, Process's own
     * calls, on a thread of their own: closing its input waits while the writer is inside a write to
     * a full pipe, which for a stopped program is for ever.
     */
    private fun signal(p: Process, pid: Int, hard: Boolean) {
        if (pid > 0) {
            try {
                // (not once it is gone: its pid may be another's by then)
                if (p.isAlive) Os.kill(pid, if (hard) OsConstants.SIGKILL else OsConstants.SIGTERM)
                return
            } catch (_: Throwable) { }
        }
        Thread({ try { if (hard) p.destroyForcibly() else p.destroy() } catch (_: Throwable) { } }, "grimoire-kill").start()
    }

    /**
     * The program's log: into the system's log and the run's own file. Read to its end whatever the
     * file does (LogPump): a file that fails is said and tried again later (RunLog), never a reason to
     * leave the program's pipe unread or to close it.
     */
    private fun log(p: Process, file: RunLog) = LogPump.pump(p.errorStream, file) { Log.i(TAG, it) }

    /** A line of the shell's own into the running program's log file (and the system's log): rare things only. */
    fun note(line: String) = note(run?.file, line)

    /**
     * A line of the shell's own into a run's log file (its RunLog: that run's own, even once a later
     * start has set it aside), or by the log's name when there is no run; and into the system's log.
     */
    private fun note(file: RunLog?, line: String) {
        Log.i(TAG, line)
        if (file != null) { file.note(line); return }
        try { FileWriter(logFile, true).use { it.write("$line\n") } } catch (_: Throwable) { }
    }

    /**
     * The log's copies brought up to date now: after a start's first note (the run before this one,
     * as its log was when it ended or the app was killed under it), and at the program's end (a
     * crash's last lines too, where the notice's "see grimoire.log" can be followed).
     */
    fun publish() = copies.copy()

    /**
     * The activity's pause (a sleep, Home or another app: the moment USB or the tablet's own file
     * manager may look): a copy now, and another 500 ms later, which usually has the core's answer to
     * the pause (one that long work holds back comes with a later copy).
     */
    fun paused() { copies.paused(SystemClock.uptimeMillis()); scheduleCopies() }

    /**
     * Whether a computer is connected over USB (the system's USB state: a host that configured the
     * tablet), when it can read the copies: they follow the log meanwhile, in front or not.
     */
    fun host(on: Boolean) { copies.host(on, SystemClock.uptimeMillis()); scheduleCopies() }

    /** The copies' timer, on the main thread, at the copies' next due time (uptime, the Handler's clock). */
    private fun scheduleCopies() {
        main.removeCallbacks(copyTick)
        if (gone) return
        val due = copies.nextDue()
        if (due != LogCopy.NONE) main.postAtTime(copyTick, due)
    }

    /**
     * Sends the records in `wire` (called on the main thread only) and empties it. They are queued for
     * the run's writer: the main thread never waits on the program. A program that reads nothing for
     * long (stuck, or gone while a child of it holds its input open) fills the queue, and what comes
     * then is dropped, not held: the watchdog ends a stuck program, and input that late is for nobody.
     */
    fun send(wire: Wire) {
        val r = run
        if (r != null && r.open && !wire.isEmpty) {
            if (r.queue.offer(wire.buffer.array().copyOf(wire.buffer.position()))) {
                // (said once it has caught up by half: one that reads a little slower than the pen comes and
                // goes at the brim, a note each way at the pen's rate)
                if (r.dropped > 0 && r.queue.size < QUEUE_SENDS / 2) {
                    note("shell: the program reads its input again (${r.dropped} sends dropped)")
                    r.dropped = 0
                }
            } else if (r.dropped++ == 0) note("shell: the program reads no input: what is sent is dropped until it does")
        }
        wire.clear()
    }

    /**
     * The run's input: what send() queued, written in order, here alone (a write to a full pipe waits).
     * What has queued up meanwhile goes in one write, up to BATCH_SENDS: the rest waits in the queue,
     * whose size is then still what the program has not read (send's notes). The pen's way to the drawing runs through here,
     * so this thread is as urgent as the main thread it took the writes from, which the system raises
     * while the app is in front: not left at the default behind the program's own background work.
     */
    private fun write(r: Run) {
        try { android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_URGENT_DISPLAY) } catch (_: Throwable) {
            try { android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_DISPLAY) } catch (_: Throwable) { }
        }
        val out = r.p.outputStream
        val batch = ArrayList<ByteArray>()
        try {
            var more = true
            while (more) {
                batch.add(r.queue.take())
                r.queue.drainTo(batch, BATCH_SENDS - 1)
                for (bytes in batch) {
                    if (bytes === CLOSE) { more = false; break }
                    out.write(bytes)
                }
                batch.clear()
                out.flush()
            }
        } catch (t: Throwable) {
            if (r.open) Log.w(TAG, "the program takes no more input: ${t.message}")
            r.open = false
            r.queue.clear()
        }
        try { out.close() } catch (_: Throwable) { }
    }

    /**
     * Says goodbye and closes the program's input; it saves and leaves by itself. The activity is going:
     * its copies' timer goes with it (the next activity's Core has its own; the program's end still
     * brings a copy, through onExit).
     */
    fun stop(wire: Wire) {
        gone = true
        main.removeCallbacks(copyTick)
        val r = run ?: return
        if (r.open) {
            wire.clear(); wire.life(Wire.LIFE_QUIT)
            val quit = wire.buffer.array().copyOf(wire.buffer.position())
            wire.clear()
            r.open = false
            // The goodbye, then the end of its input (the writer closes the pipe after it). Input it has
            // not read yet makes room for them if it must: the goodbye is the one that matters.
            if (r.queue.remainingCapacity() < 2) r.queue.clear()
            r.queue.offer(quit); r.queue.offer(CLOSE)
        }
        // It should be gone within a moment (it saves first); make sure of it after a while.
        val p = r.p
        main.postDelayed({
            if (p.isAlive) {
                note(r.file, "shell: the program did not leave in time; ending it")
                signal(p, r.pid, hard = false)
                main.postDelayed({ if (p.isAlive) signal(p, r.pid, hard = true) }, HARD_AFTER_MS)
            }
        }, 5000)
    }

    companion object {
        const val TAG = "Grimoire"
        /**
         * Sends that wait for the writer, beyond the pipe's own 64 KiB: some 8 s of the pen's fastest
         * (482 a second, one record each), on top of the pipe's 3 or 4. The program reads its input in
         * its long work too (the platform's pump), so a queue this full is a program that is stuck.
         */
        private const val QUEUE_SENDS = 4096
        /** The most sends the writer takes from the queue for one write: a burst, never the backlog. */
        private const val BATCH_SENDS = 64
        /** The end of the input, after the last send. */
        private val CLOSE = ByteArray(0)
        /** The watchdog's round, and the heartbeat's age that means stuck, as the Kindle's launcher (ms). */
        private const val WATCH_EVERY_MS = 2000L
        private const val STALE_MS = 15_000L
        /** No beat this long after the start (or a resume) from a build known to beat: stuck before its first round. */
        private const val FIRST_MS = 25_000L
        /** From SIGTERM to SIGKILL. */
        private const val HARD_AFTER_MS = 2000L
        /** At the end, how long the log may take to bring in the program's last lines. */
        private const val LOG_DRAIN_MS = 500L
        private const val BEATS = "beats"
        /**
         * Whether the program is given the whole shared storage (storage()). Only with a core that also
         * reads the storage's places (GRIMOIRE_PLACE_*, GRIMOIRE_STORAGE_SYSTEM) and keeps Document in
         * Go to (audit G06, G07, G28): 2.2.0 reads GRIMOIRE_STORAGE alone, and then Files' "Documents"
         * is Android's empty stock folder, Document is missing from Go to, and Android/ is listed as
         * the user's. True in the same commit as the core that brings those, and that build installed
         * with no import running or waiting: the root that cut-off imports, waiting picks and Covers
         * previews are kept by moves from Document to the whole storage (audit C03).
         */
        private const val WHOLE_STORAGE = true
    }
}
