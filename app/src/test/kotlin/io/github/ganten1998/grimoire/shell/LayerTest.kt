package io.github.ganten1998.grimoire.shell

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The shell's layer paints each view pixel from the shared screen's pixel the core's platform put
 * there (Layer.kt; crates/platform/src/screen.rs, `place`): on a panel scanned sideways (the Nomad,
 * turn 1) the view's (x, y) is the shared screen's (y, w - 1 - x), as the screen's (x, y) is the
 * driver buffer's (y, 1403 - x) (third_party/fasteink/DEVICES.md).
 */
class LayerTest {
    /** The platform's own place for view pixel (x, y), turned `turn` quarters (screen.rs, to_fb). */
    private fun platform(turn: Int, w: Int, h: Int, x: Int, y: Int): Pair<Int, Int> {
        val (bw, bh) = Layer.size(turn, w, h)
        return when (turn) {
            1 -> Pair(y, bh - 1 - x)
            2 -> Pair(bw - 1 - x, bh - 1 - y)
            3 -> Pair(bw - 1 - y, x)
            else -> Pair(x, y)
        }
    }

    @Test
    fun eachViewPixelIsPaintedFromTheSharedScreensPixelThere() {
        val (w, h) = Pair(14, 19)
        for (turn in 0..3) {
            val m = Layer.matrix(turn, w, h)
            val (bw, bh) = Layer.size(turn, w, h)
            for (y in 0 until h) for (x in 0 until w) {
                val (sx, sy) = platform(turn, w, h, x, y)
                assertEquals("turn $turn: inside the shared screen", true, sx in 0 until bw && sy in 0 until bh)
                // the shared screen's pixel centre lands on the view's pixel centre
                val (vx, vy) = Layer.apply(m, sx + 0.5f, sy + 0.5f)
                assertEquals("turn $turn at $x,$y", x + 0.5f, vx, 1e-4f)
                assertEquals("turn $turn at $x,$y", y + 0.5f, vy, 1e-4f)
            }
        }
    }

    @Test
    fun theNomadsSharedScreenIsItsBuffersShape() {
        assertEquals(Pair(1872, 1404), Layer.size(1, 1404, 1872))
        assertEquals(Pair(1920, 2560), Layer.size(0, 1920, 2560))
        // the view's top left pixel is the shared screen's bottom left, its top right the top left
        val m = Layer.matrix(1, 1404, 1872)
        assertEquals(Pair(0.5f, 0.5f), Layer.apply(m, 0.5f, 1403.5f))
        assertEquals(Pair(1403.5f, 0.5f), Layer.apply(m, 0.5f, 0.5f))
    }
}
