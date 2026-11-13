package io.github.ganten1998.grimoire.probe

import android.graphics.Bitmap

/** The native side (probe_jni.c): the vendored e-ink core's calls and two read-only checks. */
object Native {
    init { System.loadLibrary("grimprobe") }

    const val GRAY = 0          // driver mode 7
    const val FAST_BINARY = 1   // driver mode 9
    const val PRESENTED = 1
    const val UNCHANGED = 0
    const val BUSY = -1
    const val FAILED = -2

    /** Opens the display node and reports the driver's info words and the layout match. No display write. */
    @JvmStatic external fun describe(firmware: String): String
    /** Opens and closes a path; 0 or the errno. */
    @JvmStatic external fun tryOpen(path: String, write: Boolean): Int
    @JvmStatic external fun strerror(errnum: Int): String
    @JvmStatic external fun lastError(): String
    /** A session over the bitmap's rectangle at (x, y) of the driver buffer; 0 on failure. */
    @JvmStatic external fun open(background: Bitmap, x: Int, y: Int, mode: Int, firmware: String): Long
    @JvmStatic external fun present(handle: Long, bitmap: Bitmap, left: Int, top: Int, right: Int,
                                    bottom: Int, force: Boolean): Int
    @JvmStatic external fun close(handle: Long)
    /**
     * One region update with a driver mode of the caller's choosing: the bitmap's rect into the gray
     * plane at (x, y) of the driver buffer, then the request. 0, or the errno. Only for a test the
     * owner starts by a tap.
     */
    @JvmStatic external fun rawUpdate(bitmap: Bitmap, x: Int, y: Int, left: Int, top: Int, right: Int,
                                      bottom: Int, mode: Int, flags: Int, firmware: String): Int
    /** Forks without exec; the child queries the display node and reports through a pipe. A query only. */
    @JvmStatic external fun forkProbe(): String
}
