package io.github.ganten1998.grimoire.shell

import android.content.Context
import android.graphics.Rect
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import java.io.BufferedWriter
import java.io.File
import java.io.FileWriter
import java.io.OutputStream
import java.util.Locale

/**
 * Grimoire's own program (crates/grimoire-tablet, packaged as libgrimoire.so), run as a separate
 * process: started from the library folder, fed input records on its standard input, heard on its
 * standard output (a few words, each a line that starts with "@") and its standard error (its log).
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
        /** The program ended, with its exit status. */
        fun onExit(status: Int)
    }

    private val main = Handler(Looper.getMainLooper())
    private var process: Process? = null
    private var input: OutputStream? = null
    val logFile = File(context.filesDir, "grimoire.log")
    val running: Boolean get() = process != null

    /** Starts the program over the panel rectangle (x, y, w, h); false when it could not start. */
    fun start(x: Int, y: Int, w: Int, h: Int, dpi: Int, root: File, screenFile: File): Boolean {
        if (process != null) return true
        val program = File(context.applicationInfo.nativeLibraryDir, "libgrimoire.so")
        // The last run's log is kept once.
        try { if (logFile.exists()) logFile.renameTo(File(context.filesDir, "grimoire.log.1")) } catch (_: Throwable) { }
        return try {
            val builder = ProcessBuilder(program.path).directory(context.filesDir)
            val env = builder.environment()
            env["GRIMOIRE_ROOT"] = root.path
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
            val p = builder.start()
            process = p
            input = p.outputStream
            Thread({ words(p) }, "grimoire-words").start()
            Thread({ log(p) }, "grimoire-log").start()
            Log.i(TAG, "started ${program.name}: panel $x,$y ${w}x$h, data in $root")
            true
        } catch (t: Throwable) {
            Log.e(TAG, "could not start ${program.path}", t)
            process = null; input = null
            false
        }
    }

    /** The program's words to the shell, and its end. */
    private fun words(p: Process) {
        try {
            p.inputStream.bufferedReader().forEachLine { line ->
                if (!line.startsWith("@")) return@forEachLine
                val parts = line.substring(1).trim().split(' ')
                try {
                    when (parts[0]) {
                        "ready" -> { val w = parts[1].toInt(); val h = parts[2].toInt(); main.post { listener.onReady(w, h) } }
                        "damage" -> {
                            val r = Rect(parts[1].toInt(), parts[2].toInt(), parts[1].toInt() + parts[3].toInt(),
                                parts[2].toInt() + parts[4].toInt())
                            main.post { listener.onDamage(r) }
                        }
                        "refresh" -> main.post { listener.onRefresh() }
                        "changed" -> main.post { listener.onChanged() }
                        "flash" -> main.post { listener.onFlash() }
                        "awake" -> { val keep = parts[1] == "1"; main.post { listener.onAwake(keep) } }
                    }
                } catch (_: Throwable) { Log.w(TAG, "a word not understood: $line") }
            }
        } catch (_: Throwable) { }
        val status = try { p.waitFor() } catch (_: Throwable) { -1 }
        Log.i(TAG, "the program ended with status $status")
        main.post {
            if (process === p) { process = null; input = null }
            listener.onExit(status)
        }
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

    /** Sends the records in `wire` (called on the main thread only) and empties it. */
    fun send(wire: Wire) {
        val out = input
        if (out != null && !wire.isEmpty) {
            try { out.write(wire.buffer.array(), 0, wire.buffer.position()); out.flush() }
            catch (t: Throwable) { Log.w(TAG, "the program takes no more input: ${t.message}"); input = null }
        }
        wire.clear()
    }

    /** Says goodbye and closes the program's input; it saves and leaves by itself. */
    fun stop(wire: Wire) {
        val p = process ?: return
        wire.clear(); wire.life(Wire.LIFE_QUIT); send(wire)
        try { input?.close() } catch (_: Throwable) { }
        input = null
        // It should be gone within a moment (it saves first); make sure of it after a while.
        main.postDelayed({ if (p.isAlive) { Log.w(TAG, "the program did not leave in time; ending it"); p.destroy() } }, 5000)
    }

    companion object { const val TAG = "Grimoire" }
}
