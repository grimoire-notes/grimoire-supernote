package io.github.ganten1998.grimoire.shell

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.text.Editable
import android.text.InputFilter
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView

/**
 * "Grimoire Lab", the app's second launcher entry: the display lab's options (Lab.kt; the platform's
 * crates/platform/src/lab.rs does them) as plain controls, black on white for the panel. Every
 * change is kept at once in the app's own storage; Grimoire takes it when it is back in front (its
 * resume), with no restart. Nothing here touches the panel or the driver itself.
 */
class LabActivity : Activity() {
    private lateinit var n: IntArray
    private lateinit var status: TextView
    private val fields = ArrayList<Field>()

    /** A number field: which of the seven numbers it holds, and whether it is a mode (else flags). */
    private class Field(val at: Int, val mode: Boolean, val edit: EditText, val what: String)

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        n = Lab.load(this)
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.WHITE)
            setPadding(PAD, PAD, PAD, PAD)
        }
        box.addView(text("Grimoire Lab", 30f, bold = true))
        box.addView(text(
            "Display tests for this tablet. Live ink is how a stroke shows while the pen draws it. Cleaning is " +
                "what wipes the pale ghosts that gray updates leave behind. Tone darkens the grays (white and " +
                "black stay). Your choice is kept, and Grimoire uses it as soon as you go back to it, without a " +
                "restart. The first option of each is Grimoire as it was: Restore = pick the first option of " +
                "each. Driver modes 16 to 21 change the driver's state and are refused.", 17f), gap(24))

        box.addView(text("Live ink", 22f, bold = true), gap(48))
        box.addView(choices(Lab.LIVE, listOf(
            "Fast binary, dithered (today)",
            "Fast gray in mode N, flags F (experimental): the pen's grays as they are, no dots",
            "Split: left half the Kindle's rule (only changed pixels), right half today (current test)")))
        box.addView(numbers("Fast gray:", Lab.LIVE_MODE, Lab.LIVE_FLAGS, "live ink"))

        box.addView(text("Cleaning", 22f, bold = true), gap(48))
        box.addView(choices(Lab.CLEAN, listOf(
            "Firmware flash (today): the whole panel",
            "Region clean in mode N, flags F (experimental): the refreshed area again as one driver update, " +
                "no whole-panel flash",
            "Both: the region clean, then the firmware flash")))
        box.addView(numbers("Region clean:", Lab.CLEAN_MODE, Lab.CLEAN_FLAGS, "cleaning"))

        box.addView(text("Tone of grays", 22f, bold = true), gap(48))
        box.addView(choices(Lab.TONE, listOf(
            "Off (today)",
            "Darker A: mild (gamma 1.25 on darkness)",
            "Darker B: medium (gamma 1.5)",
            "Darker C: strong (gamma 1.8)")))

        status = text("", 17f)
        box.addView(status, gap(32))
        box.addView(Button(this).apply {
            text = "Done: back to Grimoire"; isAllCaps = false; textSize = 20f; setTextColor(Color.BLACK)
            stateListAnimator = null
            background = GradientDrawable().apply { setColor(Color.WHITE); setStroke(4, Color.BLACK) }
            setPadding(60, 36, 60, 36)
            setOnClickListener { done() }
        }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = 32 })
        say()
        setContentView(ScrollView(this).apply { setBackgroundColor(Color.WHITE); addView(box) })
    }

    private fun text(s: String, size: Float, bold: Boolean = false) = TextView(this).apply {
        text = s; textSize = size; setTextColor(Color.BLACK)
        if (bold) typeface = Typeface.DEFAULT_BOLD
    }

    private fun gap(top: Int) = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = top }

    /** One option out of `labels` for number `at`, kept as soon as it is picked. */
    private fun choices(at: Int, labels: List<String>) = RadioGroup(this).apply {
        orientation = RadioGroup.VERTICAL
        labels.forEachIndexed { i, label ->
            addView(RadioButton(this@LabActivity).apply {
                id = 1000 * (at + 1) + i
                text = label; textSize = 19f; setTextColor(Color.BLACK)
                setPadding(16, 18, 0, 18)
                isChecked = n[at] == i
            })
        }
        setOnCheckedChangeListener { _, id ->
            val i = id - 1000 * (at + 1)
            if (i in labels.indices && n[at] != i) { n[at] = i; Lab.save(this@LabActivity, n); say() }
        }
    }

    /** The driver mode and flags fields of an experimental option. */
    private fun numbers(label: String, modeAt: Int, flagsAt: Int, what: String) = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(16, 8, 0, 0)
        addView(text("$label driver mode", 18f))
        addView(field(modeAt, mode = true, what))
        addView(text("flags", 18f), LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { leftMargin = 32 })
        addView(field(flagsAt, mode = false, what))
    }

    private fun field(at: Int, mode: Boolean, what: String): EditText {
        val edit = EditText(this).apply {
            inputType = InputType.TYPE_CLASS_NUMBER
            filters = arrayOf(InputFilter.LengthFilter(3))
            setText(n[at].toString()); textSize = 20f; setTextColor(Color.BLACK)
            minEms = 3; gravity = Gravity.CENTER
        }
        val f = Field(at, mode, edit, what)
        fields.add(f)
        edit.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                val v = problem(f) ?: return say()
                // (a refused or unfinished number is never kept: the last good one stays in force)
                status.text = v
            }
        })
        return edit
    }

    /** What is wrong with a field's number, or null when it is good (and then it is kept). */
    private fun problem(f: Field): String? {
        val v = f.edit.text.toString().toIntOrNull() ?: return "The ${f.what} ${if (f.mode) "mode" else "flags"} needs a number."
        if (f.mode && !Lab.modeAllowed(v)) return "Mode $v is refused for ${f.what}: ${Lab.refusedWhy(v)}. Mode ${n[f.at]} stays in force."
        if (!f.mode && !Lab.flagsAllowed(v)) return "Flags go from 0 to 255. Flags ${n[f.at]} stay in force for ${f.what}."
        if (n[f.at] != v) { n[f.at] = v; Lab.save(this, n) }
        return null
    }

    /** The settings in force, under the options. */
    private fun say() {
        val live = when (n[Lab.LIVE]) {
            Lab.LIVE_FAST_GRAY -> "fast gray in mode ${n[Lab.LIVE_MODE]}, flags ${n[Lab.LIVE_FLAGS]}"
            Lab.LIVE_SPLIT -> "split"
            else -> "fast binary (today)"
        }
        val clean = when (n[Lab.CLEAN]) {
            Lab.CLEAN_REGION -> "region clean in mode ${n[Lab.CLEAN_MODE]}, flags ${n[Lab.CLEAN_FLAGS]}"
            Lab.CLEAN_BOTH -> "region clean in mode ${n[Lab.CLEAN_MODE]}, flags ${n[Lab.CLEAN_FLAGS]}, then the flash"
            else -> "firmware flash (today)"
        }
        val tone = when (n[Lab.TONE]) { 1 -> "darker A"; 2 -> "darker B"; 3 -> "darker C"; else -> "off (today)" }
        status.text = "In force when Grimoire is back: live ink $live; cleaning $clean; tone $tone."
    }

    /** Back to Grimoire, unless a number field holds one that is refused. */
    private fun done() {
        for (f in fields) problem(f)?.let { status.text = it; return }
        // (opened from the launcher with Grimoire not running, nothing is under this screen)
        if (isTaskRoot) try { startActivity(Intent(this, ShellActivity::class.java)) } catch (_: Throwable) { }
        finish()
    }

    private companion object {
        const val PAD = 64
    }
}
