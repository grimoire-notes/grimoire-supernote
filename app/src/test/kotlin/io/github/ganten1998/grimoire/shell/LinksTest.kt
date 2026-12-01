package io.github.ganten1998.grimoire.shell

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The addresses the shell opens when the core asks (Links.kt): https only, one word, not too long. */
class LinksTest {
    @Test
    fun onlyAnHttpsAddressInOneWordIsOpened() {
        assertTrue(Links.openable("https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v2.4.0"))
        for (bad in listOf("", "https://", "http://example.com/", "file:///sdcard/a.apk", "intent://x#Intent;end",
                "content://media/1", "https://a b/", "https://a/\nflash", "https://a/é", "HTTPS://A/")) {
            assertFalse(bad, Links.openable(bad))
        }
        assertTrue(Links.openable("https://a/" + "x".repeat(Links.MAX - 10)))
        assertFalse(Links.openable("https://a/" + "x".repeat(Links.MAX - 9)))
    }
}
