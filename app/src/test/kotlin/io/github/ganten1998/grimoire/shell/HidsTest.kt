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
 * source bits (0x81002313, alphabetic). Announced as a controller, its letters typed nothing.
 */
class HidsTest {
    private val sent = mutableListOf<String>()
    private val notes = mutableListOf<String>()
    private val hids = Hids({ id, came, controller, vendor, product, name ->
        sent += "$id ${if (came) "came" else "went"} ${if (controller) "controller" else "keyboard"} $vendor:$product \"$name\""
    }, { notes += it })

    private fun device(id: Int, sources: Int, type: Int, name: String = "Keyboard Mouse", virtual: Boolean = false, external: Boolean = true) =
        Hids.Device(id, name, virtual, external, sources, type, 0x1234, 0x5678)

    private val alphabetic = 2
    private val nonAlphabetic = 1
    private val none = 0

    @Test
    fun theKindIsDecidedFromTheLetterKeysFirstThenTheControllersSources() {
        // the merged keyboard: alphabetic, and the joystick's bits from its media keys
        assertEquals(false, Hids.kindOf(false, true, 0x81002313.toInt(), alphabetic))
        // a gamepad
        assertEquals(true, Hids.kindOf(false, true, 0x01000411, nonAlphabetic))
        // a joystick alone, and a gamepad's bits alone
        assertEquals(true, Hids.kindOf(false, true, 0x01000010, none))
        assertEquals(true, Hids.kindOf(false, true, 0x00000401, nonAlphabetic))
        // a plain keyboard
        assertEquals(false, Hids.kindOf(false, true, 0x00000101, alphabetic))
        // a mouse alone
        assertNull(Hids.kindOf(false, true, 0x2002, none))
        // the tablet's own devices, and a virtual one, whatever they say
        assertNull(Hids.kindOf(false, false, 0x00000101, alphabetic))
        assertNull(Hids.kindOf(false, false, 0x01000411, nonAlphabetic))
        assertNull(Hids.kindOf(true, true, 0x00000101, alphabetic))
        assertNull(Hids.kindOf(true, false, 0x01000411, nonAlphabetic))
    }

    @Test
    fun aKeyboardMergedFromItsNodesIsAnnouncedAsAKeyboardWhenItBecomesOne() {
        // first the mouse node alone: nothing for the core
        hids.announce(device(9, 0x2002, none))
        assertNull(hids[9])
        assertTrue(sent.isEmpty())
        // the keyboard's node merges in: the system says it changed
        assertFalse(hids.changed(9, device(9, 0x81002313.toInt(), alphabetic)))
        assertEquals(false, hids[9])
        assertEquals(listOf("9 came keyboard 4660:22136 \"Keyboard Mouse\""), sent)
        // the log line holds what it was decided from
        val line = notes.last()
        assertTrue(line, line.contains("\"Keyboard Mouse\"") && line.contains("sources 0x81002313") &&
            line.contains("keyboard type 2 (alphabetic)") && line.contains("external") && line.endsWith("; a keyboard"))
        // a change that keeps its kind tells the core nothing
        assertFalse(hids.changed(9, device(9, 0x81002313.toInt(), alphabetic)))
        assertEquals(1, sent.size)
        // seen again (a key, a resume): already known
        hids.announce(device(9, 0x81002313.toInt(), alphabetic))
        assertEquals(1, sent.size)
        // a name with a % in it is written as it is
        hids.announce(device(10, 0x101, alphabetic, name = "100% Keys %s"))
        assertTrue(notes.last(), notes.last().contains("\"100% Keys %s\" (1234:5678)"))
    }

    @Test
    fun aDeviceWhoseKindChangesGoesAndComesAgainAsItIsNow() {
        // announced as a controller at a moment the system had it so
        hids.announce(device(9, 0x01002011, nonAlphabetic, name = "Pad"))
        assertEquals(true, hids[9])
        // now with its letter keys: it goes as a controller and comes as a keyboard, under its name now
        assertTrue(hids.changed(9, device(9, 0x81002313.toInt(), alphabetic)))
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
        hids.announce(device(9, 0x01000411, nonAlphabetic))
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
        val keyboard = device(9, 0x81002313.toInt(), alphabetic)
        hids.announce(keyboard)
        notes.clear()
        repeat(10) { hids.keyNote(keyboard, Hids.PRE_IME, it % 2 == 0, 29, 30, 0x101, 0, Hids.Route.KEYBOARD) }
        assertEquals(Hids.KEY_NOTES, notes.size)
        assertEquals("shell: key down 29 (scan 30, source 0x00000101, repeat 0) from device 9, a keyboard, pre-IME: the core's", notes[0])
        assertTrue(notes[1], notes[1].startsWith("shell: key up 29"))
        // announced again (its kind changed): eight more
        hids.changed(9, device(9, 0x01000411, nonAlphabetic))
        notes.clear()
        repeat(10) { hids.keyNote(device(9, 0x01000411, nonAlphabetic), Hids.POST_IME, true, 96, 304, 0x501, 0, Hids.Route.CONTROLLER) }
        assertEquals(Hids.KEY_NOTES, notes.size)
        assertTrue(notes[0], notes[0].endsWith("from device 9, a controller, post-IME: the core's"))
        // a device from outside that is neither: its first eight too, as the system's
        val mouse = device(12, 0x2002, none, name = "Mouse")
        hids.announce(mouse)
        notes.clear()
        repeat(10) { hids.keyNote(mouse, Hids.PRE_IME, true, 4, 158, 0x2002, 0, Hids.Route.PASS) }
        assertEquals(Hids.KEY_NOTES, notes.size)
        assertEquals("shell: key down 4 (scan 158, source 0x00002002, repeat 0) from device 12, neither keyboard nor controller, pre-IME: left to the system", notes[0])
        // the tablet's own (its strip) and virtual devices: never
        notes.clear()
        hids.keyNote(device(3, 0x101, alphabetic, name = "ratta-slide", external = false), Hids.POST_IME, true, 300, 300, 0x101, 0, Hids.Route.STRIP)
        hids.keyNote(device(4, 0x101, alphabetic, virtual = true), Hids.PRE_IME, true, 29, 30, 0x101, 0, Hids.Route.PASS)
        assertTrue(notes.isEmpty())
        // a new core: each device's eight again
        hids.clear()
        hids.keyNote(mouse, Hids.PRE_IME, true, 4, 158, 0x2002, 0, Hids.Route.PASS)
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
        hids.announce(device(9, 0x81002313.toInt(), alphabetic))
        hids.clear()
        hids.announce(device(9, 0x81002313.toInt(), alphabetic))
        assertEquals(2, sent.count { it.startsWith("9 came keyboard") })
    }
}
