package io.github.ganten1998.grimoire.shell

import android.view.InputDevice
import android.view.KeyEvent
import kotlin.math.abs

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
    /**
     * An input device as the system describes it now (InputDevice's fields), and what it has, as the system
     * answers for its keys (InputDevice.hasKeys: `letters` all of LETTERS, `buttons` any of BUTTONS, `keys`
     * any of KEYS) and its axes (`hat`: a direction pad's hat, AXIS_HAT_X or AXIS_HAT_Y).
     */
    data class Device(
        val id: Int,
        val name: String,
        val virtual: Boolean,
        val external: Boolean,
        val sources: Int,
        val keyboardType: Int,
        val vendor: Int,
        val product: Int,
        val letters: Boolean = false,
        val buttons: Boolean = false,
        val hat: Boolean = false,
        val keys: Boolean = false,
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
        keyNotes[d.id] = KEY_NOTES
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
    fun clear() {
        known.clear()
        keyNotes.clear()
    }

    /** The key lines each device has left (KEY_NOTES after each announcement, and at the first key of one that is neither). */
    private val keyNotes = HashMap<Int, Int>()

    /**
     * A key from device `d` at `stage` (PRE_IME or POST_IME), as the system gave it, and what the shell did
     * with it (`route`): one line in the log for each of the first KEY_NOTES keys of a keyboard or controller
     * after it was announced, and of the first KEY_NOTES keys of any other device from outside. The tablet's
     * own keys (its side strip) are never written. So a test of a keyboard says from the log alone which
     * stage saw its keys, if any did, and what they were.
     */
    fun keyNote(id: Int, outside: Boolean, stage: Int, down: Boolean, keyCode: Int, scanCode: Int, source: Int, repeat: Int, route: Route) {
        if (!outside) return
        val left = keyNotes.getOrPut(id) { KEY_NOTES }
        if (left <= 0) return
        keyNotes[id] = left - 1
        val kind = when (known[id]) { true -> "a controller"; false -> "a keyboard"; null -> "neither keyboard nor controller" }
        val did = when (route) {
            Route.KEYBOARD, Route.CONTROLLER -> "the core's"
            Route.STRIP -> "the strip's"
            Route.PASS -> "left to the system"
        }
        note("shell: key ${if (down) "down" else "up"} $keyCode (scan $scanCode, source 0x%08x, repeat $repeat) from device $id, $kind, ${stageName(stage)}: $did".format(source))
    }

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

    /** What the shell does with a key: the side strip's (counted by the core, and the system's still), a keyboard's or a controller's (the core's alone), or nothing (the system's). */
    enum class Route { STRIP, KEYBOARD, CONTROLLER, PASS }

    companion object {
        /** The stages a key passes in the app's window: before the input method (the focused view's dispatchKeyEventPreIme), and after it (the activity's dispatchKeyEvent). */
        const val PRE_IME = 0
        const val POST_IME = 1

        /** The key lines a device has (keyNote). */
        const val KEY_NOTES = 8

        fun stageName(stage: Int) = if (stage == PRE_IME) "pre-IME" else "post-IME"

        /**
         * What the shell does with a key at `stage`, from the side strip (`strip`) or a device the core was told
         * of as a controller (true), a keyboard (false) or not at all (null). A keyboard's or controller's key is
         * taken before the input method: the tablet's system keyboard otherwise takes every printable key, with
         * no text field anywhere in the window (the owner's test of 2026-12-08: each letter to it, none to
         * Grimoire). The strip's keys go on to the stage after it, as they always have, and are not kept from the
         * system there. Anything else is the system's.
         */
        fun route(stage: Int, strip: Boolean, controller: Boolean?): Route = when {
            strip -> if (stage == POST_IME) Route.STRIP else Route.PASS
            controller == true -> Route.CONTROLLER
            controller == false -> Route.KEYBOARD
            else -> Route.PASS
        }

        /** The letters: a device with all of them is a keyboard (kindOf). */
        val LETTERS = (KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z).toList().toIntArray()

        /**
         * A controller's buttons: the system's names for Linux's joystick and gamepad buttons, BTN_TRIGGER to
         * BTN_DEAD (BUTTON_1 to BUTTON_16) and BTN_A to BTN_THUMBR, the core's codes 288 to 319 (hidkeys.rs,
         * hidkeys_kind).
         */
        val BUTTONS = ((KeyEvent.KEYCODE_BUTTON_1..KeyEvent.KEYCODE_BUTTON_16) + listOf(
            KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_BUTTON_B, KeyEvent.KEYCODE_BUTTON_C, KeyEvent.KEYCODE_BUTTON_X,
            KeyEvent.KEYCODE_BUTTON_Y, KeyEvent.KEYCODE_BUTTON_Z, KeyEvent.KEYCODE_BUTTON_L1, KeyEvent.KEYCODE_BUTTON_R1,
            KeyEvent.KEYCODE_BUTTON_L2, KeyEvent.KEYCODE_BUTTON_R2, KeyEvent.KEYCODE_BUTTON_THUMBL, KeyEvent.KEYCODE_BUTTON_THUMBR,
            KeyEvent.KEYCODE_BUTTON_START, KeyEvent.KEYCODE_BUTTON_SELECT, KeyEvent.KEYCODE_BUTTON_MODE,
        )).toIntArray()

        /**
         * The keys the core counts as a keyboard's, the system's names for Linux's key codes under 256 (hidkeys.rs,
         * hidkeys_kind: any of them but the power keys makes a keyboard, a page turner or a media remote with a few
         * included): the letters, the digits, the signs, Enter, Space, Esc, Tab, Backspace, the modifiers, the F
         * keys, the arrows, Page Up and Down, Home, End, Insert, Delete, the keypad, the volume and media keys, Menu
         * and the camera key. Not Power, Sleep or Wake (the core's power keys), and not Back, Home or Forward,
         * which the system also makes of a mouse's buttons.
         */
        val KEYS = (LETTERS.toList() + (KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9) + (KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12) +
            (KeyEvent.KEYCODE_NUMPAD_0..KeyEvent.KEYCODE_NUMPAD_RIGHT_PAREN) + listOf(
            KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_MINUS, KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_DEL, KeyEvent.KEYCODE_TAB,
            KeyEvent.KEYCODE_LEFT_BRACKET, KeyEvent.KEYCODE_RIGHT_BRACKET, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_SEMICOLON,
            KeyEvent.KEYCODE_APOSTROPHE, KeyEvent.KEYCODE_GRAVE, KeyEvent.KEYCODE_BACKSLASH, KeyEvent.KEYCODE_COMMA,
            KeyEvent.KEYCODE_PERIOD, KeyEvent.KEYCODE_SLASH, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_CAPS_LOCK,
            KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT, KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_CTRL_RIGHT,
            KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_ALT_RIGHT, KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT,
            KeyEvent.KEYCODE_NUM_LOCK, KeyEvent.KEYCODE_SCROLL_LOCK, KeyEvent.KEYCODE_SYSRQ, KeyEvent.KEYCODE_BREAK,
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT,
            KeyEvent.KEYCODE_PAGE_UP, KeyEvent.KEYCODE_PAGE_DOWN, KeyEvent.KEYCODE_MOVE_HOME, KeyEvent.KEYCODE_MOVE_END,
            KeyEvent.KEYCODE_INSERT, KeyEvent.KEYCODE_FORWARD_DEL, KeyEvent.KEYCODE_VOLUME_UP, KeyEvent.KEYCODE_VOLUME_DOWN,
            KeyEvent.KEYCODE_VOLUME_MUTE, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_PLAY, KeyEvent.KEYCODE_MEDIA_PAUSE,
            KeyEvent.KEYCODE_MEDIA_STOP, KeyEvent.KEYCODE_MEDIA_NEXT, KeyEvent.KEYCODE_MEDIA_PREVIOUS, KeyEvent.KEYCODE_MEDIA_REWIND,
            KeyEvent.KEYCODE_MEDIA_FAST_FORWARD, KeyEvent.KEYCODE_MEDIA_RECORD, KeyEvent.KEYCODE_MENU, KeyEvent.KEYCODE_CAMERA,
        )).toIntArray()

        /**
         * What a device is for the core: a keyboard (false), a controller (true), or null for anything else
         * (a mouse alone, a pen or touch screen, the tablet's own devices, a virtual one). The core's own rule
         * for a Linux input device (hidkeys.rs, hidkeys_kind), on the device the system makes of a keyboard's
         * several parts:
         * - A device with all the letters is a keyboard, whatever else it has. The system merges a Bluetooth
         *   keyboard's parts (its keys, a mouse, its media keys) into one device, whose keyboard type is the
         *   last part's (a merged keyboard said non-alphabetic after a reconnect, 2026-12-08), and whose media
         *   keys' axis gives it the joystick's source bits; the core reads each part apart, and the keys part is
         *   a keyboard there.
         * - A pen or a touch screen (its sources) is neither, as the core turns a digitizer away first.
         * - The gamepad's sources, a controller's button (BUTTONS) or a direction pad's hat make a controller,
         *   as the core's buttons 288 to 319 and its ABS_HAT0X and ABS_HAT0Y do. The joystick's source bits
         *   alone do not: a media-key part's axis is no hat.
         * - Any key the core counts (KEYS) makes a keyboard: a page turner (arrows, Page Up and Down, Enter,
         *   the volume keys), a media remote, a keyboard's media keys alone.
         */
        fun kindOf(virtual: Boolean, external: Boolean, sources: Int, letters: Boolean, buttons: Boolean, hat: Boolean, keys: Boolean): Boolean? {
            if (virtual || !external) return null
            if (letters) return false
            val touch = InputDevice.SOURCE_TOUCHSCREEN
            val pen = InputDevice.SOURCE_STYLUS
            if (sources and touch == touch || sources and pen == pen) return null
            val pad = InputDevice.SOURCE_GAMEPAD
            if (sources and pad == pad || buttons || hat) return true
            return if (keys) false else null
        }

        fun kindOf(d: Device): Boolean? = kindOf(d.virtual, d.external, d.sources, d.letters, d.buttons, d.hat, d.keys)

        /** The decision's inputs, for the log. */
        fun describe(d: Device): String {
            val type = when (d.keyboardType) {
                InputDevice.KEYBOARD_TYPE_ALPHABETIC -> "alphabetic"
                InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC -> "non-alphabetic"
                else -> "none"
            }
            val where = (if (d.virtual) "virtual" else if (d.external) "external" else "internal")
            // (the name is no part of the format: a device may call itself anything, a % included)
            fun yes(b: Boolean) = if (b) "yes" else "no"
            return "\"%s\" (%04x:%04x): sources 0x%08x, keyboard type %d (%s), letters %s, buttons %s, hat %s, keys %s, %s".format(
                d.name, d.vendor and 0xffff, d.product and 0xffff, d.sources, d.keyboardType, type,
                yes(d.letters), yes(d.buttons), yes(d.hat), yes(d.keys), where)
        }

        fun kindName(controller: Boolean?): String = when (controller) {
            true -> "a controller"
            false -> "a keyboard"
            null -> "neither"
        }

        /** The d-pad's buttons, the core's codes for Linux's BTN_DPAD_UP to BTN_DPAD_RIGHT (hidkeys.rs). */
        const val DPAD_UP = 544
        const val DPAD_DOWN = 545
        const val DPAD_LEFT = 546
        const val DPAD_RIGHT = 547

        /**
         * A controller's left stick as the d-pad (#23), by the core's rule for one it reads itself (hidkeys.rs,
         * hidkeys_stick_event):
         * - An axis pushed past half its travel from the middle presses the d-pad's button that way.
         * - Let back to a quarter or under, that button is released.
         * - Only the axis pushed further presses, so a diagonal never presses two. One direction is held at a time.
         *
         * `held` is the button held (DPAD_UP to DPAD_RIGHT, or 0 for none). `x` and `y` are the stick as the system
         * gives it, -1 to 1, with left and up negative. The answer is the button held after this. When it differs
         * from `held`, `held` is let go and the answer, if not 0, is pressed.
         */
        fun stick(held: Int, x: Float, y: Float): Int {
            val d = floatArrayOf(x, y)
            if (held != 0) {
                val axis = if (held == DPAD_LEFT || held == DPAD_RIGHT) 0 else 1
                val sign = if (held == DPAD_UP || held == DPAD_LEFT) -1f else 1f
                if (d[axis] * sign * 4f > 1f) return held
            }
            val axis = if (abs(d[0]) >= abs(d[1])) 0 else 1
            if (abs(d[axis]) * 2f <= 1f) return 0
            return when {
                axis == 0 -> if (d[0] < 0f) DPAD_LEFT else DPAD_RIGHT
                else -> if (d[1] < 0f) DPAD_UP else DPAD_DOWN
            }
        }
    }
}
