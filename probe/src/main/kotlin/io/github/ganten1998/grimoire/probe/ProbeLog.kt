package io.github.ganten1998.grimoire.probe

import android.content.Context
import android.util.Log
import java.io.BufferedWriter
import java.io.File
import java.io.FileWriter

/**
 * The probe's record: every line goes to the app's private file (files/probe-log.txt, removed
 * with the app) and the headline lines to logcat too. Nothing is written outside the app's own
 * folder, and nothing that identifies the device (no serial, no Android id) is ever logged.
 */
class ProbeLog(context: Context) {
    val file = File(context.filesDir, "probe-log.txt")
    private val writer = BufferedWriter(FileWriter(file, true), 1 shl 16)
    private val recent = ArrayDeque<String>()

    /** A headline: the file, logcat and the on-screen tail. */
    @Synchronized fun line(text: String) {
        for (part in text.split('\n')) {
            Log.i(TAG, part)
            writer.write(part); writer.newLine()
            recent.addLast(part)
            while (recent.size > TAIL) recent.removeFirst()
        }
    }

    /** Detail (per-sample dumps, method lists): the file only. */
    @Synchronized fun quiet(text: String) { writer.write(text); writer.newLine() }

    @Synchronized fun flush() { try { writer.flush() } catch (_: Exception) { } }

    @Synchronized fun tail(lines: Int): String = recent.toList().takeLast(lines).joinToString("\n")

    companion object {
        const val TAG = "GrimProbe"
        private const val TAIL = 200
    }
}
