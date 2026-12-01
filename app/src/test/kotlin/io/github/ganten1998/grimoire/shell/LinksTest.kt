package io.github.ganten1998.grimoire.shell

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The addresses the shell opens when the core asks (Links.kt): a page of the port's releases, one word, not too long. */
class LinksTest {
    @Test
    fun onlyAPageOfThePortsReleasesInOneWordIsOpened() {
        assertTrue(Links.openable("https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v2.4.0"))
        for (bad in listOf("", "https://", "http://example.com/", "file:///sdcard/a.apk", "intent://x#Intent;end",
                "content://media/1", "https://a b/", "https://a/\nflash", "https://a/\u00e9", "HTTPS://A/",
                // an https page anywhere else: what a cached answer planted in the shared storage would name
                "https://elsewhere.example/grimoire.apk", "https://github.com/someone/grimoire-supernote/releases/tag/v9",
                "https://github.com/grimoire-notes/grimoire-supernote/releases/",
                "https://github.com.evil.example/grimoire-notes/grimoire-supernote/releases/tag/v9",
                "https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v9 x",
                // a path a browser would read as a page above the releases: dot segments, escapes, backslashes, a query
                "https://github.com/grimoire-notes/grimoire-supernote/releases/../../evil/app",
                "https://github.com/grimoire-notes/grimoire-supernote/releases/%2e%2e/%2e%2e/evil/app",
                "https://github.com/grimoire-notes/grimoire-supernote/releases/..\\..\\evil",
                "https://github.com/grimoire-notes/grimoire-supernote/releases/./tag/v9",
                "https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v9?next=https://elsewhere.example/")) {
            assertFalse(bad, Links.openable(bad))
        }
        val start = Links.PAGES[0]
        assertTrue(Links.openable(start + "x".repeat(Links.MAX - start.length)))
        assertFalse(Links.openable(start + "x".repeat(Links.MAX - start.length + 1)))
    }
}
