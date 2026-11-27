package io.github.ganten1998.grimoire.lab

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.widget.Toast

/**
 * The "Grimoire Lab" icon: opens Grimoire's display lab (its LabActivity, by explicit name, in a new
 * task) and finishes, with no screen of its own. When Grimoire is not installed, or is a build with
 * no Lab, a toast says so. Nothing is read, kept or sent here.
 */
class LaunchActivity : Activity() {
    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        val lab = Intent(Intent.ACTION_MAIN)
            .setComponent(ComponentName(GRIMOIRE, LAB))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            startActivity(lab)
        } catch (_: ActivityNotFoundException) {
            say(if (installed()) NO_LAB else NOT_INSTALLED)
        } catch (_: SecurityException) {
            // a Grimoire whose Lab is not exported (a build before 0.30-dev+lab3)
            say(NO_LAB)
        }
        finish()
    }

    private fun installed(): Boolean = try {
        packageManager.getPackageInfo(GRIMOIRE, 0)
        true
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    private fun say(text: String) {
        Toast.makeText(applicationContext, text, Toast.LENGTH_LONG).show()
    }

    private companion object {
        const val GRIMOIRE = "io.github.ganten1998.grimoire"
        const val LAB = "io.github.ganten1998.grimoire.shell.LabActivity"
        const val NOT_INSTALLED = "Grimoire is not installed. The Lab is part of Grimoire: install Grimoire first."
        const val NO_LAB = "This Grimoire has no Lab. Install the Grimoire Lab test build (0.30-dev+lab3 or later)."
    }
}
