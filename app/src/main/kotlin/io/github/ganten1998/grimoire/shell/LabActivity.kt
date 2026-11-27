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
 * "Grimoire Lab": the display lab's options (Lab.kt; the platform's crates/platform/src/lab.rs does
 * them) as plain controls, black on white for the panel. It is opened by its explicit name from
 * the "Grimoire Lab" launcher app (lablauncher/, a package of its own, because the tablet's launcher
 * shows one icon per package), so it is exported with no intent filter. Whoever opens it, it only
 * shows the options: it reads nothing from the intent, and nothing applies until Done. Nothing
 * picked or typed here is in force until Done (or Back) keeps it, so a number half typed never is;
 * Restore keeps the defaults at once. Each option's default is listed first. Grimoire takes what is kept when it is back in front (its
 * resume), with no restart. The Lab is a task of its own (the manifest), so Home and then
 * Grimoire's icon goes to the notebook, and Done brings Grimoire's task forward (or starts it).
 * Nothing here touches the panel or the driver itself.
 */
class LabActivity : Activity() {
    /** What Grimoire uses (as kept), and what the controls show (kept by Done). */
    private lateinit var inForce: IntArray
    private lateinit var n: IntArray
    private lateinit var status: TextView
    private val fields = ArrayList<Field>()
    private val groups = ArrayList<Pair<Int, RadioGroup>>()

    /**
     * A number field: which of the nine numbers it holds, and whether it is a mode (else flags);
     * `live`: live ink's flags (1 or 5 only), not the region clean's.
     */
    private class Field(val at: Int, val mode: Boolean, val edit: EditText, val what: String, val live: Boolean = false)

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        inForce = Lab.load(this)
        n = inForce.copyOf()
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.WHITE)
            setPadding(PAD, PAD, PAD, PAD)
        }
        box.addView(text("Grimoire Lab", 30f, bold = true))
        box.addView(text(
            "Display tests for this tablet. Live ink is how a stroke shows while the pen draws it. Cleaning is " +
                "what wipes the pale ghosts that gray updates leave behind. Tone darkens the grays (white and " +
                "black stay). Ink is how a pen stroke settles when you pause: the core's soft gray edges, or " +
                "darker and harder, like the notes app's pens. Nothing changes until you tap Done (or Back): " +
                "then Grimoire uses your choice as soon as it is back, without a restart. The first choice of " +
                "each is the default: \"Restore the defaults\" puts them all back at once. A reboot does too. " +
                "For the region clean, driver modes 0, 22 and 23 are refused (the driver refuses them), and so " +
                "are 16 to 21 (they change the driver's state) and flags other than 0, 1, 5, 9 and 16 (the " +
                "only ones the firmware sends). Modes 13 and 1, and mode 8 with flags 9, are taken with a " +
                "warning: probe 0.9 saw 13 and 8 with flags 9 turn the area black, and 1 flash it to blank.", 17f), gap(24))

        box.addView(text("Live ink", 22f, bold = true), gap(48))
        box.addView(choices(Lab.LIVE, listOf(
            Lab.LIVE_FAST_BINARY to "Fast binary, dithered (default)",
            Lab.LIVE_SPLIT to "Split: left half the Kindle's rule (only changed pixels), right half dithered",
            Lab.LIVE_SOLID to "Solid: each pixel the pen darkens goes straight to black, the rest is left as it is, " +
                "like the notes app's pens (pair it with Ink: Binary, no second pass)")))
        box.addView(text(Lab.SOLID_NOTE, 17f), gap(8))
        box.addView(liveFlags())

        box.addView(text("Cleaning", 22f, bold = true), gap(48))
        box.addView(choices(Lab.CLEAN, listOf(
            Lab.CLEAN_REGION to "Region clean in mode N, flags F (default: mode 3, flags 0): the refreshed area " +
                "again as one driver update, no whole-panel flash. No ghosts in the 0.30 Lab; mode 14 does the same",
            Lab.CLEAN_FLASH to "Firmware flash: the whole panel",
            Lab.CLEAN_BOTH to "Both: the region clean, then the firmware flash")))
        box.addView(numbers("Region clean:", Lab.CLEAN_MODE, Lab.CLEAN_FLAGS, "cleaning"))

        box.addView(text("Tone of grays", 22f, bold = true), gap(48))
        box.addView(choices(Lab.TONE, listOf(
            0 to "Off (default)",
            1 to "Darker A: mild (gamma 1.25 on darkness)",
            2 to "Darker B: medium (gamma 1.5)",
            3 to "Darker C: strong (gamma 1.8)")))

        box.addView(text("Ink", 22f, bold = true), gap(48))
        box.addView(text(
            "How a pen stroke settles, on its own pixels only: the paper, the rulings and pencil stay as they " +
                "are (pencil is told apart by its paper grain), and erasing gives the paper back. Only what you " +
                "write after the page was drawn whole settles crisp: the strokes already on a page you open, " +
                "turn to or zoom show soft as before. Changing between the choices other than Off redraws " +
                "the strokes already crisp in the new style, so the same words can be compared; Off, then on " +
                "again, starts soft. A small mark (a dot) before any word was judged stays soft.", 17f), gap(8))
        box.addView(choices(Lab.INK, listOf(
            Lab.INK_OFF to "Off (default): the core's grays, soft anti-aliased edges",
            Lab.INK_CRISP to "Crisp: the stroke's body black (from level 5 darkness), its faint outer edge back to paper",
            Lab.INK_CRISP_EXTRUDE to "Crisp + extrude: crisp, and one pixel more black into the stroke's own edge " +
                "(the one to try for wet black)",
            Lab.INK_BINARY to "Binary ink: black from half dark, else paper, no gray edge at all",
            Lab.INK_BINARY_NO_SECOND to "Binary, no second pass: black from the faintest visible edge (as Solid), " +
                "else paper; at the pause only what differs from the screen is sent, so a stroke drawn with " +
                "Solid is never drawn again")))

        box.addView(text("What probe 0.9 saw, mode by mode", 22f, bold = true), gap(48))
        box.addView(text(Lab.FAST_GRAY_GONE, 16f), gap(8))
        box.addView(text(Lab.PROBE_09.joinToString("\n"), 16f), gap(8))

        status = text("", 17f)
        box.addView(status, gap(32))
        val buttons = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        buttons.addView(button("Restore the defaults") { restore() })
        buttons.addView(button("Done: back to Grimoire") { done() },
            LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { leftMargin = 48 })
        box.addView(buttons, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = 32 })
        say()
        setContentView(ScrollView(this).apply { setBackgroundColor(Color.WHITE); addView(box) })
    }

    override fun onResume() {
        super.onResume()
        // (kept meanwhile by another way in, or put back to the defaults by a reboot)
        inForce = Lab.load(this)
        say()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        // Back is Done: what the screen shows is kept, unless a number is refused (then it stays).
        done()
    }

    private fun text(s: String, size: Float, bold: Boolean = false) = TextView(this).apply {
        text = s; textSize = size; setTextColor(Color.BLACK)
        if (bold) typeface = Typeface.DEFAULT_BOLD
    }

    private fun gap(top: Int) = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = top }

    private fun button(label: String, onTap: () -> Unit) = Button(this).apply {
        text = label; isAllCaps = false; textSize = 20f; setTextColor(Color.BLACK)
        stateListAnimator = null
        background = GradientDrawable().apply { setColor(Color.WHITE); setStroke(4, Color.BLACK) }
        setPadding(60, 36, 60, 36)
        setOnClickListener { onTap() }
    }

    private fun choiceId(at: Int, i: Int) = 1000 * (at + 1) + i

    /** One option out of `options` (its value and label, the default first) for number `at` (kept by Done). */
    private fun choices(at: Int, options: List<Pair<Int, String>>) = RadioGroup(this).apply {
        orientation = RadioGroup.VERTICAL
        for ((value, label) in options) {
            addView(RadioButton(this@LabActivity).apply {
                id = choiceId(at, value)
                text = label; textSize = 19f; setTextColor(Color.BLACK)
                setPadding(16, 18, 0, 18)
                isChecked = n[at] == value
            })
        }
        setOnCheckedChangeListener { _, id ->
            val value = id - choiceId(at, 0)
            if (options.any { it.first == value } && n[at] != value) { n[at] = value; say() }
        }
        groups.add(at to this)
    }

    /** The driver mode and flags fields of the region clean. */
    private fun numbers(label: String, modeAt: Int, flagsAt: Int, what: String) = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(16, 8, 0, 0)
        addView(text("$label driver mode", 18f))
        addView(field(modeAt, mode = true, what))
        addView(text("flags", 18f), LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { leftMargin = 32 })
        addView(field(flagsAt, mode = false, what))
    }

    /** Live ink's flags field: 1 or 5. */
    private fun liveFlags() = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(16, 8, 0, 0)
        addView(text("Live ink: driver flags", 18f))
        addView(field(Lab.LIVE_FLAGS, mode = false, "live ink", live = true))
        addView(text("1 (default) or 5: 5 is the notes app's other flags for its pen. Only the pen's ink takes " +
            "them: erasing, the lasso and the keyboard keep 1", 16f),
            LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { leftMargin = 24 })
    }

    private fun field(at: Int, mode: Boolean, what: String, live: Boolean = false): EditText {
        val edit = EditText(this).apply {
            inputType = InputType.TYPE_CLASS_NUMBER
            filters = arrayOf(InputFilter.LengthFilter(3))
            setText(n[at].toString()); textSize = 20f; setTextColor(Color.BLACK)
            minEms = 3; gravity = Gravity.CENTER
        }
        val f = Field(at, mode, edit, what, live)
        fields.add(f)
        edit.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) { say() }
        })
        return edit
    }

    /**
     * What is wrong with a field's number, or null when it is good (and then the screen's numbers
     * have it, for Done to keep). A refused or unfinished number is never kept.
     */
    private fun problem(f: Field): String? {
        val kept = inForce[f.at]
        val v = f.edit.text.toString().toIntOrNull()
            ?: return "The ${f.what} ${if (f.mode) "mode" else "flags"} needs a number (${if (f.mode) "mode" else "flags"} $kept is kept)."
        if (f.mode && !Lab.modeAllowed(v)) return "Mode $v is refused for ${f.what}: ${Lab.refusedWhy(v)}. Mode $kept is kept."
        if (f.live && !Lab.liveFlagsAllowed(v)) return "Flags $v are refused for ${f.what}: ${Lab.LIVE_FLAGS_WHY}. Flags $kept are kept."
        if (!f.mode && !f.live && !Lab.flagsAllowed(v)) return "Flags $v are refused for ${f.what}: ${Lab.FLAGS_WHY}. Flags $kept are kept."
        n[f.at] = v
        return null
    }

    /** What is in force, what Done would keep when that differs, and what is wrong, under the options. */
    private fun say(lead: String? = null) {
        val lines = ArrayList<String>()
        if (lead != null) lines.add(lead)
        lines.add("In force when Grimoire is back: ${Lab.describe(inForce)}.")
        val wrong = fields.mapNotNull { problem(it) }
        if (!Lab.sameDisplay(n, inForce)) lines.add("Done puts this in force instead: ${Lab.describe(n)}.")
        lines.addAll(wrong)
        lines.addAll(cautions())
        status.text = lines.joinToString("\n")
    }

    /**
     * A warning for the region clean, when it is picked on the screen and its mode and flags (as
     * the screen shows them) are ones probe 0.9 saw blacken or blank the area (Lab.cautions). It
     * does not stop Done: they are his to try.
     */
    private fun cautions(): List<String> =
        Lab.cautions(n).map { (what, why) -> "Warning for $what: $why (allowed; Restore undoes it)." }

    /** The defaults at once, the region clean's mode and flags with them (3 and 0) and live ink's flags (1), kept now. */
    private fun restore() {
        val d = Lab.DEFAULT
        d.copyInto(n)
        for ((at, group) in groups) group.check(choiceId(at, n[at]))
        for (f in fields) f.edit.setText(n[f.at].toString())
        Lab.save(this, d)
        inForce = Lab.load(this)
        say("Restored: the defaults. Done goes back to Grimoire.")
    }

    /** Keeps what the screen shows and goes back to Grimoire, unless a number field holds one that is refused. */
    private fun done() {
        val wrong = fields.mapNotNull { problem(it) }
        if (wrong.isNotEmpty()) { say(); return }
        Lab.save(this, n)
        inForce = n.copyOf()
        // Grimoire's own task forward, its resume taking what was kept; or Grimoire started, when it
        // is not running (its start takes it too).
        try { startActivity(Intent(this, ShellActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: Throwable) { }
        // Its own task gone with it (the launcher app's way in); but opened inside another app's
        // task (it is exported, and a start without a new task puts it there), only the Lab goes,
        // never that app's whole task.
        if (isTaskRoot) finishAndRemoveTask() else finish()
    }

    private companion object {
        const val PAD = 64
    }
}
