package io.github.ganten1998.grimoire.shell

import android.view.InputDevice

/**
 * The keyboards and controllers the core has been told of, by the system's device id, and what each
 * is (ShellActivity keeps one; HidsTest walks it). Only what is plugged in or paired from outside
 * counts: the tablet's own keys, its side strip and its cover switch are the system's. `send` tells
 * the core of a device that came or went (a HID record); `note` writes a line for the log.
 *
 * The system can describe one device differently over time. A Bluetooth keyboard with several
 * nodes (its keys, a mouse, its media keys) is added as each node arrives and merged into one
 * device, named after the first node: first a mouse alone, then the keyboard. So the kind is
 * decided again at every change the system reports (`changed`), and the core hears of the device
 * again when its kind changes.
 */
class Hids(
    private val send: (id: Int, came: Boolean, controller: Boolean, vendor: Int, product: Int, name: String) -> Unit,
    private val note: (String) -> Unit,
) {
    /** An input device as the system describes it now (InputDevice's fields). */
    data class Device(
        val id: Int,
        val name: String,
        val virtual: Boolean,
        val external: Boolean,
        val sources: Int,
        val keyboardType: Int,
        val vendor: Int,
        val product: Int,
    )

    /** Each device the core has been told of: whether it is a controller (else a keyboard). */
    private val known = HashMap<Int, Boolean>()

    /** Whether the device is a controller (true) or a keyboard (false) for the core; null if it was not told of it. */
    operator fun get(id: Int): Boolean? = known[id]

    /** A device the core may not have heard of yet: told, if it is a keyboard or a controller from outside. */
    fun announce(d: Device) {
        if (known.containsKey(d.id)) return
        val controller = kindOf(d) ?: return
        known[d.id] = controller
        note("shell: input device ${d.id} ${describe(d)}; ${kindName(controller)}")
        send(d.id, true, controller, d.vendor, d.product, d.name)
    }

    /**
     * The system says device `id` changed (`d` as it is now; null if it is gone): its kind is decided
     * again. One the core was not told of is announced if it is a keyboard or a controller now; one
     * that is neither now goes; one whose kind changed goes and comes again, as it is now. Answers
     * whether the core's device went (its controller state is to be let go).
     */
    fun changed(id: Int, d: Device?): Boolean {
        val was = known[id]
        val now = d?.let { kindOf(it) }
        if (was == null) {
            if (d == null) return false
            if (now != null) {
                announce(d)
            } else if (!d.virtual && d.external) {
                note("shell: input device $id changed: ${describe(d)}; ${kindName(null)}")
            }
            return false
        }
        if (now == was) return false
        note("shell: input device $id changed: ${d?.let { describe(it) } ?: "gone"}; ${kindName(now)}, was ${kindName(was)}")
        forget(id, was)
        if (d != null && now != null) announce(d)
        return true
    }

    /** A core just started knows of no device: each is announced again as it is seen. */
    fun clear() = known.clear()

    /** The system says device `id` is gone. Answers whether the core had been told of it. */
    fun removed(id: Int): Boolean {
        val was = known[id] ?: return false
        forget(id, was)
        return true
    }

    private fun forget(id: Int, controller: Boolean) {
        known.remove(id)
        send(id, false, controller, 0, 0, "")
    }

    companion object {
        /**
         * What a device is for the core: a keyboard (false), a controller (true), or null for anything
         * else (a mouse alone, the tablet's own devices, a virtual one). A device with letter keys is a
         * keyboard first: the system calls a keyboard alphabetic only when it has them, and a keyboard
         * whose media-key node carries an axis gets the joystick's source bits too (a Bluetooth
         * keyboard's merged nodes: sources 0x81002313, alphabetic). A controller set to its keyboard mode
         * is then a keyboard, as it types like one. Otherwise the gamepad's or the joystick's source
         * bits make a controller, whose type is never alphabetic.
         */
        fun kindOf(virtual: Boolean, external: Boolean, sources: Int, keyboardType: Int): Boolean? {
            if (virtual || !external) return null
            if (keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC) return false
            val pad = InputDevice.SOURCE_GAMEPAD
            val stick = InputDevice.SOURCE_JOYSTICK
            return if (sources and pad == pad || sources and stick == stick) true else null
        }

        fun kindOf(d: Device): Boolean? = kindOf(d.virtual, d.external, d.sources, d.keyboardType)

        /** The decision's inputs, for the log. */
        fun describe(d: Device): String {
            val type = when (d.keyboardType) {
                InputDevice.KEYBOARD_TYPE_ALPHABETIC -> "alphabetic"
                InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC -> "non-alphabetic"
                else -> "none"
            }
            val where = (if (d.virtual) "virtual" else if (d.external) "external" else "internal")
            return "\"${d.name}\" (%04x:%04x): sources 0x%08x, keyboard type %d (%s), %s".format(
                d.vendor and 0xffff, d.product and 0xffff, d.sources, d.keyboardType, type, where)
        }

        fun kindName(controller: Boolean?): String = when (controller) {
            true -> "a controller"
            false -> "a keyboard"
            null -> "neither"
        }
    }
}
