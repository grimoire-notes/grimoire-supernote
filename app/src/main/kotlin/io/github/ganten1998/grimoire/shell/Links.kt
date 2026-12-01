package io.github.ganten1998.grimoire.shell

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.util.Log

/**
 * Links the core asks the shell to open (its word "open", crates/platform `sys_open_link`): Settings >
 * Updates' Open, with the page of a newer release. The system's browser opens them; the shell says at
 * the program's start whether there is one (GRIMOIRE_LINKS), so the core shows the address and its QR
 * code where there is none.
 */
object Links {
    /** The longest address the shell opens (the platform's LINK_MAX). */
    const val MAX = 2048

    /** An address the shell opens: https, printable ASCII with no space, at most MAX characters. */
    fun openable(url: String): Boolean =
        url.length > "https://".length && url.length <= MAX && url.startsWith("https://") && url.all { it in '!'..'~' }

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
