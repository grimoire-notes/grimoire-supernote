package io.github.ganten1998.grimoire.shell

import android.content.Context
import android.graphics.Rect
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.system.Os
import android.util.Log
import java.io.BufferedWriter
import java.io.File
import java.io.FileOutputStream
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
 */
class Core(private val context: Context, private val listener: Listener) {
    interface Listener {
        /** The core opened its display: w x h pixels. */
        fun onReady(w: Int, h: Int)
        /** Without the driver: this rect of the shared screen changed and the shell must draw it. */
        fun onDamage(r: Rect)
        /** The whole panel should be refreshed. */
        fun onRefresh()
        /** The core drew on the panel through the driver: the shell's layer is behind. */
        fun onChanged()
        /** Through the driver: a redraw went out that should also wipe the ghosts of earlier pictures. */
        fun onFlash()
        /** The core's "Sleep after: never" (true), or any other setting of it (false). */
        fun onAwake(keep: Boolean)
        /** The program ended, with its exit status. Once for each start. */
        fun onExit(status: Int)
    }

    /**
     * One run of the program and what the shell keeps of it. Each of the run's threads serves this
     * run alone, so one whose program has ended can never touch the next.
     */
    private class Run(val p: Process, val program: File) {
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
        /** The thread that copies its log into the log file. */
        var log: Thread? = null
    }

    private val main = Handler(Looper.getMainLooper())
    /** The program running now (the main thread's). */
    private var run: Run? = null
    val logFile = File(context.filesDir, "grimoire.log")
    private val lastLog = File(context.filesDir, "grimoire.log.1")
    val running: Boolean get() = run != null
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
        // The last run's log is kept once.
        try { if (logFile.exists()) logFile.renameTo(lastLog) } catch (_: Throwable) { }
        forgetVerdicts()
        return try {
            val builder = ProcessBuilder(program.path).directory(context.filesDir)
            val env = builder.environment()
            env["GRIMOIRE_ROOT"] = root.path
            // Files and its picks browse the whole shared storage (Download, INBOX, MyStyle, Note...), as a
            // Kindle's browse all of its user storage, not just the folder Grimoire's is in. Named by the
            // system's own call, never /sdcard (a link the core's storage refuses to walk), and only while
            // Grimoire's folder is inside it: the core keeps paths there relative to the storage.
            val storage = Environment.getExternalStorageDirectory()
            if (root.path.startsWith(storage.path + "/")) env["GRIMOIRE_STORAGE"] = storage.path
            // The storage's places by this tablet's names (a Kindle's are documents and Downloads): the
            // tablet's own Document, the folder Grimoire's is in (not Android's stock Documents); the
            // system's Download; no folder of fonts. Android's own folder is the system's, not the user's
            // to browse. (A core newer than 2.2.0 reads these; 2.2.0 reads none of them.)
            env["GRIMOIRE_PLACE_DOCUMENTS"] = "Document"
            env["GRIMOIRE_PLACE_DOWNLOADS"] = Environment.DIRECTORY_DOWNLOADS
            env["GRIMOIRE_PLACE_FONTS"] = ""
            env["GRIMOIRE_STORAGE_SYSTEM"] = "Android"
            // The shared storage has no file locks (flock: "Function not implemented"); the app's own folder has.
            env["GRIMOIRE_LOCKS"] = File(context.filesDir, "locks").path
            // What the font check finds of each font is kept outside the shared storage, which USB can write: the
            // core makes this folder itself (mode 0700) under the app's own one, as it keeps it outside the
            // storage on a Kindle.
            env["GRIMOIRE_STATE"] = File(context.filesDir, "state").path
            env["GRIMOIRE_PANEL"] = "$x,$y,$w,$h"
            env["GRIMOIRE_DPI"] = dpi.toString()
            env["GRIMOIRE_FIRMWARE"] = Build.DISPLAY
            env["GRIMOIRE_SCREEN_FILE"] = screenFile.path
            env["HOME"] = context.filesDir.path
            env["TMPDIR"] = context.cacheDir.path
            val locale = Locale.getDefault()
            env["LANG"] = "${locale.language}_${locale.country.ifEmpty { "US" }}.UTF-8"
            fetcher(env)
            val p = builder.start()
            val r = Run(p, program)
            r.beats = beatsKnown(program)
            run = r
            r.log = Thread({ log(p) }, "grimoire-log").apply { start() }
            Thread({ words(r) }, "grimoire-words").start()
            Thread({ write(r) }, "grimoire-input").start()
            Thread({ end(r) }, "grimoire-end").start()
            Log.i(TAG, "started ${program.name}: panel $x,$y ${w}x$h, data in $root")
            true
        } catch (t: Throwable) {
            Log.e(TAG, "could not start ${program.path}", t)
            run = null
            false
        }
    }

    /**
     * The program runs "curl" to fetch widget packages (a Kindle has curl; this tablet has none):
     * here that is the app's own fetcher, libgrimoire_fetch.so (crates/fetch), linked under that
     * name in filesDir/bin, which goes first on the program's PATH. The link is made again at every
     * start, since the library folder moves with each update of the app and the last one's link
     * points nowhere. A failure leaves the widgets without their fetcher, never the program unstarted.
     */
    private fun fetcher(env: MutableMap<String, String>) {
        val bin = File(context.filesDir, "bin")
        try {
            bin.mkdirs()
            val link = File(bin, "curl")
            link.delete() // (also a link into an earlier install's folder, which exists() calls missing)
            val fetch = File(context.applicationInfo.nativeLibraryDir, "libgrimoire_fetch.so")
            if (fetch.isFile) Os.symlink(fetch.path, link.path)
        } catch (t: Throwable) { note("shell: the widgets' fetcher could not be linked: $t") }
        // (the core runs nothing else by its name alone: its other helpers have whole paths)
        env["PATH"] = bin.path + ":" + (System.getenv("PATH")?.takeIf { it.isNotEmpty() } ?: "/system/bin")
    }

    /**
     * Once: the font check's verdicts from before the program had its real limit for drawing one
     * glyph (it had none of its own, so a glyph could take 5 s, not the Kindle's 20 ms) go, so each
     * font is checked again under it. The core makes the folder afresh and checks every font in the
     * background, reading in Terminess until the font in use passes. The marker beside the folder
     * names the limit it was emptied for, so a change of the limit empties it once more. A failure
     * is silent and leaves the marker as it was: the next start tries again.
     */
    private fun forgetVerdicts() {
        try {
            val marker = File(context.filesDir, "state.limit")
            val was = try { marker.readText().trim() } catch (_: Throwable) { "" }
            if (was != STATE_LIMIT && File(context.filesDir, "state").deleteRecursively()) marker.writeText("$STATE_LIMIT\n")
        } catch (_: Throwable) { }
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
                        "ready" -> { val w = parts[1].toInt(); val h = parts[2].toInt(); main.post { listener.onReady(w, h) } }
                        "damage" -> {
                            val rect = Rect(parts[1].toInt(), parts[2].toInt(), parts[1].toInt() + parts[3].toInt(),
                                parts[2].toInt() + parts[4].toInt())
                            main.post { listener.onDamage(rect) }
                        }
                        "refresh" -> main.post { listener.onRefresh() }
                        "changed" -> main.post { listener.onChanged() }
                        "flash" -> main.post { listener.onFlash() }
                        "awake" -> { val keep = parts[1] == "1"; main.post { listener.onAwake(keep) } }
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
                // (SIGTERM does not end a stopped program, nor one stuck in the kernel)
                if (now >= hardAt) { hardAt = Long.MAX_VALUE; signal(p, hard = true) }
                continue
            }
            val quiet = now - r.lastBeat
            if (judging && (if (r.sawBeat) quiet > STALE_MS else r.beats && quiet > FIRST_MS)) {
                note("shell: no heartbeat for ${quiet / 1000}s, ending the program")
                signal(p, hard = false)
                hardAt = now + HARD_AFTER_MS
            }
        }
        val status = try { p.exitValue() } catch (_: Throwable) { -1 }
        // It takes no more input: what is still queued is for nobody, and the writer ends.
        r.open = false
        r.queue.clear(); r.queue.offer(CLOSE)
        // Its last lines (a crash's own among them) into the log first: the notice shows the log's tail.
        // Not for longer: a child of it may hold its log open for as long as the child runs.
        try { r.log?.join(LOG_DRAIN_MS) } catch (_: Throwable) { }
        Log.i(TAG, "the program ended with status $status")
        main.post {
            if (run === r) run = null
            listener.onExit(status)
        }
    }

    /**
     * Ends the process: SIGTERM, or SIGKILL when hard. On a thread of its own: Process's destroy
     * calls also close its streams, and closing its input waits while the writer is inside a write
     * to a full pipe, which for a stopped program is for ever.
     */
    private fun signal(p: Process, hard: Boolean) {
        Thread({ try { if (hard) p.destroyForcibly() else p.destroy() } catch (_: Throwable) { } }, "grimoire-kill").start()
    }

    /** The program's log: into the app's own file, and the system's log. */
    private fun log(p: Process) {
        try {
            BufferedWriter(FileWriter(logFile, true)).use { out ->
                p.errorStream.bufferedReader().forEachLine { line ->
                    Log.i(TAG, line)
                    out.write(line); out.newLine(); out.flush()
                }
            }
        } catch (_: Throwable) { }
    }

    /** A line of the shell's own into the program's log file (and the system's log): rare things only. */
    fun note(line: String) {
        Log.i(TAG, line)
        try { FileWriter(logFile, true).use { it.write("$line\n") } } catch (_: Throwable) { }
    }

    /**
     * Copies the log, and the last run's, into the notebooks' folder, where USB and the Files app
     * reach them: a Kindle keeps grimoire.log in its data folder, and the core's texts say "see
     * grimoire.log". Copies at moments (a pause, the end, a start), never the live log there: a line
     * at a time on the shared storage is a round trip each, and a file that changes all the time is
     * what makes the cloud's sync keep conflict copies. On a thread of its own, only what changed
     * since the last copy; a failure is silent and leaves the copy as it was.
     */
    fun publish(root: File) {
        Thread({
            synchronized(published) {
                for ((from, to) in listOf(logFile to File(root, "grimoire.log"), lastLog to File(root, "grimoire.log.1"))) {
                    try {
                        if (!from.isFile) continue
                        val stamp = from.length() to from.lastModified()
                        if (published[from.name] == stamp && to.length() == stamp.first) continue
                        // (written over in place: the same file for USB and the sync, not a new one each time)
                        from.inputStream().use { input -> FileOutputStream(to).use { input.copyTo(it) } }
                        published[from.name] = stamp
                    } catch (_: Throwable) { }
                }
            }
        }, "grimoire-publish").start()
    }
    /** What each log file was (length, time) when it was last copied. */
    private val published = HashMap<String, Pair<Long, Long>>()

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
                if (r.dropped > 0) { note("shell: the program reads its input again (${r.dropped} sends dropped)"); r.dropped = 0 }
            } else if (r.dropped++ == 0) note("shell: the program reads no input: what is sent is dropped until it does")
        }
        wire.clear()
    }

    /** The run's input: what send() queued, written in order, here alone (a write to a full pipe waits). */
    private fun write(r: Run) {
        val out = r.p.outputStream
        try {
            while (true) {
                val bytes = r.queue.take()
                if (bytes === CLOSE) break
                out.write(bytes); out.flush()
            }
        } catch (t: Throwable) {
            if (r.open) Log.w(TAG, "the program takes no more input: ${t.message}")
            r.open = false
            r.queue.clear()
        }
        try { out.close() } catch (_: Throwable) { }
    }

    /** Says goodbye and closes the program's input; it saves and leaves by itself. */
    fun stop(wire: Wire) {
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
                Log.w(TAG, "the program did not leave in time; ending it")
                signal(p, hard = false)
                main.postDelayed({ if (p.isAlive) signal(p, hard = true) }, HARD_AFTER_MS)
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
        /** What filesDir/state.limit says once the verdicts made without the real glyph limit are gone. */
        private const val STATE_LIMIT = "glyph-limit-1"
    }
}
