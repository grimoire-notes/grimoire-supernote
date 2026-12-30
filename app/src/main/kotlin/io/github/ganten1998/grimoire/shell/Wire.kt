package io.github.ganten1998.grimoire.shell

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * What the shell sends the core: the writer's half of crates/platform/src/wire.rs, which has the
 * format. A record is a 4-byte header (u16 kind, u16 payload length, little-endian) and a payload.
 */
class Wire {
    val buffer: ByteBuffer = ByteBuffer.allocate(1 shl 16).order(ByteOrder.LITTLE_ENDIAN)

    val isEmpty: Boolean get() = buffer.position() == 0
    fun room(bytes: Int): Boolean = buffer.remaining() >= bytes
    fun clear() { buffer.clear() }

    fun pen(action: Int, eraser: Boolean, buttons: Int, x: Float, y: Float, pressure: Float, tiltX: Float,
            tiltY: Float, timeNs: Long) {
        buffer.putShort(PEN).putShort(32)
        buffer.put(action.toByte()).put(if (eraser) 1 else 0).put(buttons.toByte()).put(0)
        buffer.putFloat(x).putFloat(y).putFloat(pressure).putFloat(tiltX).putFloat(tiltY).putLong(timeNs)
    }

    /** The header and the fixed part of a touch record; `finger` follows `count` times. */
    fun touch(action: Int, count: Int, index: Int, timeNs: Long) {
        buffer.putShort(TOUCH).putShort((12 + count * 20).toShort())
        buffer.put(action.toByte()).put(count.toByte()).put(index.toByte()).put(0).putLong(timeNs)
    }
    fun finger(id: Int, x: Float, y: Float, major: Float, pressure: Float) {
        buffer.putInt(id).putFloat(x).putFloat(y).putFloat(major).putFloat(pressure)
    }

    fun key(down: Boolean, from: Int, repeat: Int, code: Int, scan: Int, timeNs: Long, device: Int) {
        buffer.putShort(KEY).putShort(24)
        buffer.put(if (down) 0 else 1).put(from.toByte()).putShort(repeat.coerceIn(0, 65535).toShort())
        buffer.putInt(code).putInt(scan).putLong(timeNs).putInt(device)
    }

    /** A keyboard or controller came or went. */
    fun hid(device: Int, came: Boolean, controller: Boolean, vendor: Int, product: Int, name: String) {
        val bytes = name.toByteArray(Charsets.UTF_8).let { if (it.size > 120) it.copyOf(120) else it }
        buffer.putShort(HID).putShort((11 + bytes.size).toShort())
        buffer.putInt(device).put(if (came) 1 else 0).put(if (controller) 1 else 0)
        buffer.putShort(vendor.toShort()).putShort(product.toShort()).put(bytes.size.toByte()).put(bytes)
    }

    /** A controller's direction pad where it is an axis: axis 0 across, 1 down; value -1, 0 or 1. */
    fun hat(device: Int, axis: Int, value: Int) {
        buffer.putShort(HAT).putShort(6).putInt(device).put(axis.toByte()).put(value.toByte())
    }

    fun life(what: Int) { buffer.putShort(LIFE).putShort(1).put(what.toByte()) }

    fun battery(percent: Int, charging: Boolean) {
        buffer.putShort(BATTERY).putShort(2).put(percent.toByte()).put(if (charging) 1 else 0)
    }

    /** Whether Wi-Fi and Bluetooth are on, as the system says: each RADIO_OFF, RADIO_ON or RADIO_UNKNOWN. */
    fun radios(wifi: Int, bluetooth: Int) {
        buffer.putShort(RADIOS).putShort(2).put(wifi.toByte()).put(bluetooth.toByte())
    }

    /** Whether an app on the system opens https links (Links.kt): before every resume, and after an open that failed. */
    fun links(browser: Boolean) { buffer.putShort(LINKS).putShort(1).put(if (browser) 1 else 0) }

    /** How the tablet is held: quarter turns clockwise from upright, 0..3. */
    fun turn(quarters: Int) { buffer.putShort(TURN).putShort(1).put(quarters.toByte()) }

    /** The display lab's nine numbers (Lab.kt), in their order; sent before every resume. */
    fun lab(n: IntArray) {
        buffer.putShort(LAB).putShort(Lab.COUNT.toShort())
        for (i in 0 until Lab.COUNT) buffer.put(n[i].toByte())
    }

    companion object {
        const val PEN: Short = 1
        const val TOUCH: Short = 2
        const val KEY: Short = 3
        const val LIFE: Short = 4
        const val BATTERY: Short = 5
        const val TURN: Short = 6
        const val HID: Short = 7
        const val HAT: Short = 8
        const val LAB: Short = 9
        const val RADIOS: Short = 10
        const val LINKS: Short = 11

        const val RADIO_OFF = 0
        const val RADIO_ON = 1
        const val RADIO_UNKNOWN = 2

        const val PEN_DOWN = 0
        const val PEN_MOVE = 1
        const val PEN_UP = 2
        const val PEN_HOVER = 3
        const val PEN_LEAVE = 4
        const val BUTTON_FIRST = 1
        const val BUTTON_SECOND = 2

        const val TOUCH_DOWN = 0
        const val TOUCH_MOVE = 1
        const val TOUCH_MORE = 2
        const val TOUCH_LESS = 3
        const val TOUCH_UP = 4
        const val TOUCH_CANCEL = 5

        const val FROM_KEYBOARD = 0
        const val FROM_CONTROLLER = 1
        const val FROM_STRIP = 2

        const val LIFE_PAUSE = 0
        const val LIFE_RESUME = 1
        const val LIFE_QUIT = 2
        const val LIFE_EXPOSED = 3
        const val LIFE_COVERED = 4
        const val LIFE_REDRAWN = 5
    }
}
