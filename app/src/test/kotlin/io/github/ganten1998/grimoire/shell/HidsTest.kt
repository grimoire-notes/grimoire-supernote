package io.github.ganten1998.grimoire.shell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What the shell tells the core a device is (Hids.kt), from what the system says of it. The cases are the
 * owner's: a Bluetooth keyboard paired on 2026-12-08, whose three nodes (Mouse, Keyboard, Consumer
 * Control) the system merged into one device named after the first, added again as each node came: a
 * mouse alone (sources 0x2002), then the keyboard with its media keys, whose axis gives it the joystick's
 * source bits (0x81002313; its keyboard type alphabetic, and after a reconnect non-alphabetic, the media keys'
 * part's). It was announced as a controller, and is a keyboard by its letters.
 */
class HidsTest {
    private val sent = mutableListOf<String>()
    private val notes = mutableListOf<String>()
    private val hids = Hids({ id, came, controller, vendor, product, name ->
        sent += "$id ${if (came) "came" else "went"} ${if (controller) "controller" else "keyboard"} $vendor:$product \"$name\""
    }, { notes += it })

    private fun device(
        id: Int, sources: Int, type: Int, name: String = "Keyboard Mouse", virtual: Boolean = false, external: Boolean = true,
        letters: Boolean = false, buttons: Boolean = false, hat: Boolean = false, keys: Boolean = false,
    ) = Hids.Device(id, name, virtual, external, sources, type, 0x1234, 0x5678, letters, buttons, hat, keys)

    /** The owner's keyboard merged: its keys, a mouse and its media keys, the media keys' axis giving it the joystick's bits. */
    private val merged = 0x81002313.toInt()

    private val alphabetic = 2
    private val nonAlphabetic = 1
    private val none = 0

    /** kindOf from outside, with what the device has. */
    private fun kind(sources: Int, letters: Boolean = false, buttons: Boolean = false, hat: Boolean = false, keys: Boolean = false) =
        Hids.kindOf(false, true, sources, letters, buttons, hat, keys)

    @Test
    fun theKindIsDecidedFromTheKeysADeviceHasAsTheCoreDecidesIt() {
        // the merged keyboard, whatever its keyboard type says (non-alphabetic after a reconnect, 2026-12-08):
        // its letters make it a keyboard, its media keys' joystick bits notwithstanding
        assertEquals(false, kind(merged, letters = true, keys = true))
        // a plain keyboard
        assertEquals(false, kind(0x00000101, letters = true, keys = true))
        // a page turner: a few keys the core counts (arrows, Page Up and Down, Enter, the volume keys), no letters
        assertEquals(false, kind(0x00000101, keys = true))
        // a gamepad: its buttons, and the gamepad's sources
        assertEquals(true, kind(0x01000411, buttons = true, hat = true, keys = true))
        assertEquals(true, kind(0x01000411))
        assertEquals(true, kind(0x00000501, buttons = true))
        // a direction pad's hat alone, as the core's ABS_HAT0X and ABS_HAT0Y
        assertEquals(true, kind(0x01000010, hat = true))
        // a keyboard's media keys alone (a consumer control: keyboard, d-pad and joystick sources from its axis): a
        // keyboard, as the core makes a part with keys under 256 one (the volume and media keys are), and an axis
        // that is no hat no controller
        assertEquals(false, kind(0x01000311, keys = true))
        // the same with no key the core counts (only the power keys, or keys it does not read): neither
        assertNull(kind(0x01000311))
        // the joystick's source bits alone: neither (no hat, no buttons)
        assertNull(kind(0x01000010))
        // a mouse alone
        assertNull(kind(0x2002))
        // a pen or a touch screen from outside, even with keys: neither, as the core turns a digitizer away first
        assertNull(kind(0x00004002 or 0x101, keys = true))
        assertNull(kind(0x00001002, buttons = true))
        // ... though a keyboard with letters stays one
        assertEquals(false, kind(0x00004002 or 0x101, letters = true, keys = true))
        // the tablet's own devices, and a virtual one, whatever they have
        assertNull(Hids.kindOf(false, false, 0x00000101, true, false, false, true))
        assertNull(Hids.kindOf(false, false, 0x01000411, false, true, true, false))
        assertNull(Hids.kindOf(true, true, 0x00000101, true, false, false, true))
        assertNull(Hids.kindOf(true, false, 0x01000411, false, true, false, false))
    }

    @Test
    fun theLoggedReconnectIsAKeyboardAndItsLineSaysWhatItHas() {
        // the owner's reconnect, 19:50:08: the parts merged, the type non-alphabetic
        hids.announce(device(10, merged, nonAlphabetic, letters = true, keys = true))
        assertEquals(false, hids[10])
        assertEquals("10 came keyboard 4660:22136 \"Keyboard Mouse\"", sent.single())
        assertEquals("shell: input device 10 \"Keyboard Mouse\" (1234:5678): sources 0x81002313, keyboard type 1 (non-alphabetic), " +
            "letters yes, buttons no, hat no, keys yes, external; a keyboard", notes.single())
        // a page turner comes: a keyboard too
        hids.announce(device(11, 0x101, nonAlphabetic, name = "Page Turner", keys = true))
        assertEquals("11 came keyboard 4660:22136 \"Page Turner\"", sent.last())
        // the parts merging in any order end as a keyboard: the media keys first (a keyboard already), then the mouse,
        // then the keys
        hids.announce(device(12, 0x01000311, nonAlphabetic, keys = true))
        assertFalse(hids.changed(12, device(12, 0x01002313, nonAlphabetic, keys = true)))
        assertFalse(hids.changed(12, device(12, merged, nonAlphabetic, letters = true, keys = true)))
        assertEquals(false, hids[12])
        assertEquals(1, sent.count { it.startsWith("12 ") })
    }

    @Test
    fun aKeyboardMergedFromItsNodesIsAnnouncedAsAKeyboardWhenItBecomesOne() {
        // first the mouse node alone: nothing for the core
        hids.announce(device(9, 0x2002, none))
        assertNull(hids[9])
        assertTrue(sent.isEmpty())
        // the keyboard's node merges in: the system says it changed
        assertFalse(hids.changed(9, device(9, merged, alphabetic, letters = true, keys = true)))
        assertEquals(false, hids[9])
        assertEquals(listOf("9 came keyboard 4660:22136 \"Keyboard Mouse\""), sent)
        // the log line holds what it was decided from
        val line = notes.last()
        assertTrue(line, line.contains("\"Keyboard Mouse\"") && line.contains("sources 0x81002313") &&
            line.contains("keyboard type 2 (alphabetic)") && line.contains("external") && line.endsWith("; a keyboard"))
        // a change that keeps its kind tells the core nothing
        assertFalse(hids.changed(9, device(9, merged, alphabetic, letters = true, keys = true)))
        assertEquals(1, sent.size)
        // seen again (a key, a resume): already known
        hids.announce(device(9, merged, alphabetic, letters = true, keys = true))
        assertEquals(1, sent.size)
        // a name with a % in it is written as it is
        hids.announce(device(10, 0x101, alphabetic, name = "100% Keys %s", letters = true, keys = true))
        assertTrue(notes.last(), notes.last().contains("\"100% Keys %s\" (1234:5678)"))
    }

    @Test
    fun aDeviceWhoseKindChangesGoesAndComesAgainAsItIsNow() {
        // announced as a controller at a moment the system had it so
        hids.announce(device(9, 0x01000411, nonAlphabetic, name = "Pad", buttons = true))
        assertEquals(true, hids[9])
        // now with its letter keys: it goes as a controller and comes as a keyboard, under its name now
        assertTrue(hids.changed(9, device(9, merged, alphabetic, letters = true, keys = true)))
        assertEquals(false, hids[9])
        assertEquals(listOf(
            "9 came controller 4660:22136 \"Pad\"",
            "9 went controller 0:0 \"\"",
            "9 came keyboard 4660:22136 \"Keyboard Mouse\"",
        ), sent)
        assertTrue(notes.any { it.contains("changed") && it.endsWith("a keyboard, was a controller") })
        // neither now (a mouse alone again): it goes
        assertTrue(hids.changed(9, device(9, 0x2002, none)))
        assertNull(hids[9])
        assertEquals("9 went keyboard 0:0 \"\"", sent.last())
        // gone from the system while known: it goes; unknown: nothing
        hids.announce(device(9, 0x01000411, nonAlphabetic, buttons = true))
        assertTrue(hids.removed(9))
        assertEquals("9 went controller 0:0 \"\"", sent.last())
        val n = sent.size
        assertFalse(hids.removed(9))
        assertFalse(hids.changed(9, null))
        assertEquals(n, sent.size)
    }

    @Test
    fun aKeyboardsOrControllersKeyIsTakenBeforeTheInputMethodAndTheStripsAfterIt() {
        // the owner's test: the system keyboard took every letter before the stage after it
        assertEquals(Hids.Route.KEYBOARD, Hids.route(Hids.PRE_IME, strip = false, controller = false))
        assertEquals(Hids.Route.CONTROLLER, Hids.route(Hids.PRE_IME, strip = false, controller = true))
        // the stage after it stays for anything the first misses
        assertEquals(Hids.Route.KEYBOARD, Hids.route(Hids.POST_IME, strip = false, controller = false))
        assertEquals(Hids.Route.CONTROLLER, Hids.route(Hids.POST_IME, strip = false, controller = true))
        // the strip's keys as before: only after the input method, and still the system's there
        assertEquals(Hids.Route.PASS, Hids.route(Hids.PRE_IME, strip = true, controller = null))
        assertEquals(Hids.Route.STRIP, Hids.route(Hids.POST_IME, strip = true, controller = null))
        // a device the core was not told of: the system's at both
        assertEquals(Hids.Route.PASS, Hids.route(Hids.PRE_IME, strip = false, controller = null))
        assertEquals(Hids.Route.PASS, Hids.route(Hids.POST_IME, strip = false, controller = null))
    }

    @Test
    fun theFirstEightKeysOfEachDeviceAfterItsAnnouncementGoIntoTheLog() {
        hids.announce(device(9, merged, alphabetic, letters = true, keys = true))
        notes.clear()
        repeat(10) { hids.keyNote(9, true, Hids.PRE_IME, it % 2 == 0, 29, 30, 0x101, 0, Hids.Route.KEYBOARD) }
        assertEquals(Hids.KEY_NOTES, notes.size)
        assertEquals("shell: key down 29 (scan 30, source 0x00000101, repeat 0) from device 9, a keyboard, pre-IME: the core's", notes[0])
        assertTrue(notes[1], notes[1].startsWith("shell: key up 29"))
        // announced again (its kind changed): eight more
        hids.changed(9, device(9, 0x01000411, nonAlphabetic, buttons = true))
        notes.clear()
        repeat(10) { hids.keyNote(9, true, Hids.POST_IME, true, 96, 304, 0x501, 0, Hids.Route.CONTROLLER) }
        assertEquals(Hids.KEY_NOTES, notes.size)
        assertTrue(notes[0], notes[0].endsWith("from device 9, a controller, post-IME: the core's"))
        // a device from outside that is neither: its first eight too, as the system's
        val mouse = device(12, 0x2002, none, name = "Mouse")
        hids.announce(mouse)
        notes.clear()
        repeat(10) { hids.keyNote(12, true, Hids.PRE_IME, true, 4, 158, 0x2002, 0, Hids.Route.PASS) }
        assertEquals(Hids.KEY_NOTES, notes.size)
        assertEquals("shell: key down 4 (scan 158, source 0x00002002, repeat 0) from device 12, neither keyboard nor controller, pre-IME: left to the system", notes[0])
        // the tablet's own (its strip) and virtual devices: never
        notes.clear()
        hids.keyNote(3, false, Hids.POST_IME, true, 300, 300, 0x101, 0, Hids.Route.STRIP)
        hids.keyNote(4, false, Hids.PRE_IME, true, 29, 30, 0x101, 0, Hids.Route.PASS)
        assertTrue(notes.isEmpty())
        // a new core: each device's eight again
        hids.clear()
        hids.keyNote(12, true, Hids.PRE_IME, true, 4, 158, 0x2002, 0, Hids.Route.PASS)
        assertEquals(1, notes.size)
    }

    @Test
    fun theTabletsOwnDevicesAreNeverAnnouncedNorLogged() {
        hids.announce(device(3, 0x00000101, alphabetic, name = "ratta-slide", external = false))
        assertFalse(hids.changed(3, device(3, 0x00000101, alphabetic, name = "ratta-slide", external = false)))
        hids.announce(device(4, 0x01000411, nonAlphabetic, virtual = true))
        assertTrue(sent.isEmpty())
        assertTrue(notes.isEmpty())
        // a new core knows of nothing: announced again
        hids.announce(device(9, merged, alphabetic, letters = true, keys = true))
        hids.clear()
        hids.announce(device(9, merged, alphabetic, letters = true, keys = true))
        assertEquals(2, sent.count { it.startsWith("9 came keyboard") })
    }

    /** The left stick as the d-pad (#23): the core's rule for a stick it reads itself (hidkeys.rs, hidkeys_stick_event). */
    @Test
    fun theLeftStickPressesTheDpadPastHalfAndLetsGoAtAQuarter() {
        // at rest, and a push to half or less: nothing
        assertEquals(0, Hids.stick(0, 0f, 0f))
        assertEquals(0, Hids.stick(0, 0.5f, 0f))
        assertEquals(0, Hids.stick(0, 0f, -0.5f))
        // past half: that way's button (left and up are negative, as the system gives them)
        assertEquals(Hids.DPAD_RIGHT, Hids.stick(0, 0.6f, 0f))
        assertEquals(Hids.DPAD_LEFT, Hids.stick(0, -0.6f, 0f))
        assertEquals(Hids.DPAD_UP, Hids.stick(0, 0f, -0.6f))
        assertEquals(Hids.DPAD_DOWN, Hids.stick(0, 0f, 0.6f))
        // held while it stays past a quarter; let go at a quarter or under
        assertEquals(Hids.DPAD_RIGHT, Hids.stick(Hids.DPAD_RIGHT, 0.3f, 0f))
        assertEquals(0, Hids.stick(Hids.DPAD_RIGHT, 0.25f, 0f))
        assertEquals(Hids.DPAD_UP, Hids.stick(Hids.DPAD_UP, 0f, -0.3f))
        assertEquals(0, Hids.stick(Hids.DPAD_UP, 0f, -0.2f))
        // a diagonal: only the axis pushed further presses
        assertEquals(Hids.DPAD_RIGHT, Hids.stick(0, 0.7f, -0.6f))
        assertEquals(Hids.DPAD_UP, Hids.stick(0, 0.6f, -0.7f))
        // one direction at a time: the one held stays while it is past a quarter, however far the other axis goes
        assertEquals(Hids.DPAD_RIGHT, Hids.stick(Hids.DPAD_RIGHT, 0.3f, -0.9f))
        // let go of it, the other axis presses at once
        assertEquals(Hids.DPAD_UP, Hids.stick(Hids.DPAD_RIGHT, 0.1f, -0.9f))
        // thrown straight across: the other way
        assertEquals(Hids.DPAD_LEFT, Hids.stick(Hids.DPAD_RIGHT, -0.8f, 0f))
    }
}
