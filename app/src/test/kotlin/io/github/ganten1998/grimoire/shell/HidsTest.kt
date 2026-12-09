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
