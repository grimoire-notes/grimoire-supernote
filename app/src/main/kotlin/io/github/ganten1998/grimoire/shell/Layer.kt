package io.github.ganten1998.grimoire.shell

/**
 * How the shared screen sits under the shell's view. The core's platform writes it in the panel's
 * own pixels, which are the e-ink driver's buffer: the view's on a tablet whose driver scans the
 * panel as the screen stands (the Manta), turned on one whose driver scans it sideways (the Nomad,
 * whose 1872x1404 buffer the firmware turns onto its 1404x1872 screen). The platform says which at
 * ready: the view is the shared screen turned `turn` quarters clockwise
 * (crates/platform/src/screen.rs, `place` and `SCAN_TURN`).
 */
object Layer {
    /** The shared screen's width and height for a view of w x h. */
    fun size(turn: Int, w: Int, h: Int): Pair<Int, Int> = if (turn and 1 != 0) Pair(h, w) else Pair(w, h)

    /**
     * The shared screen's pixels onto the view of w x h, as android.graphics.Matrix values (setValues:
     * scale x, skew x, translate x, skew y, scale y, translate y, then the perspective row). Pixel
     * (x, y) of the shared screen covers the view's pixel the platform put there: turned 1, (w - 1 - y, x),
     * the inverse of the platform's (y, w - 1 - x).
     */
    fun matrix(turn: Int, w: Int, h: Int): FloatArray {
        val wf = w.toFloat(); val hf = h.toFloat()
        return when (turn and 3) {
            1 -> floatArrayOf(0f, -1f, wf, 1f, 0f, 0f, 0f, 0f, 1f)
            2 -> floatArrayOf(-1f, 0f, wf, 0f, -1f, hf, 0f, 0f, 1f)
            3 -> floatArrayOf(0f, 1f, 0f, -1f, 0f, hf, 0f, 0f, 1f)
            else -> floatArrayOf(1f, 0f, 0f, 0f, 1f, 0f, 0f, 0f, 1f)
        }
    }

    /** Where `matrix`'s values put a point (x, y): what the system's Matrix does with them. */
    fun apply(m: FloatArray, x: Float, y: Float): Pair<Float, Float> =
        Pair(m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5])
}
