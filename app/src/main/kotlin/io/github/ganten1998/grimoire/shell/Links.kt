package io.github.ganten1998.grimoire.shell

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.util.Log

/**
 * Links the core asks the shell to open (its word "open", crates/platform `sys_open_link`): Settings >
 * Updates' Open, with the page of a newer release, and nothing else. The system's browser opens them;
 * the shell says whether there is one at the program's start (GRIMOIRE_LINKS) and before every resume
 * (Wire.LINKS), so the core shows the address and its QR code where there is none.
 */
object Links {
    /** What the pages of the port's releases start with, the platform's RELEASE_PAGES (a platform test
     *  holds the two lists together): the only pages the shell opens, so a word from anywhere else (a
     *  cached answer planted in the shared storage) reaches no other address. */
    val PAGES = listOf("https://github.com/grimoire-notes/grimoire-supernote/releases/")
    /** The longest address the shell opens (the core's RELEASE_PAGE_MAX). */
    const val MAX = 200

    /** An address the shell opens: a page of the port's releases, at most MAX characters: one of PAGES,
     *  then a plain path (letters, digits and . - _ ~ + / only, with no "." or ".." segment and no escape,
     *  so no browser reads it as a page above it), as the core's update_page_in has it. */
    fun openable(url: String): Boolean = url.length <= MAX && PAGES.any { start ->
        val rest = url.removePrefix(start)
        url.startsWith(start) && rest.isNotEmpty() &&
            rest.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in "._-~+/" } &&
            rest.split('/').none { it == "." || it == ".." }
    }

    private fun view(url: String) =
        Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE)

    /** Whether an app on the system opens https links (the manifest's queries let the shell see it). */
    fun browser(context: Context): Boolean = try {
        context.packageManager.queryIntentActivities(view("https://example.com/"), PackageManager.MATCH_DEFAULT_ONLY).isNotEmpty()
    } catch (_: Throwable) { false }

    /** Opens url in the system's browser; false (and a line in the log) when it could not. */
    fun open(context: Context, url: String): Boolean {
        if (!openable(url)) { Log.w(Core.TAG, "links: not an address the shell opens"); return false }
        return try {
            context.startActivity(view(url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            Log.i(Core.TAG, "links: the browser opens $url")
            true
        } catch (e: ActivityNotFoundException) {
            Log.w(Core.TAG, "links: no app opens $url")
            false
        } catch (t: Throwable) {
            Log.w(Core.TAG, "links: $url did not open: $t")
            false
        }
    }
}
