package io.github.ganten1998.grimoire.shell

/**
 * What each pause of the activity is, and so what the core is told of it (#29). ShellActivity says what
 * happens, with the time (its uptime clock, ms), and does what is answered; PausesTest walks it. `note`
 * writes a line for the log, one for each decision, so a report from a tablet shows which case it was.
 *
 * To the core a pause is a sleep (LIFE_PAUSE): Live view and the link end, and nothing is drawn. Three
 * things bring one, and one of them is no sleep:
 *
 * - The tablet sleeps. The screen is off already when the pause comes, so it is known at once.
 * - Another app comes in front. It must reach the core soon, within 150 ms: the core draws straight to
 *   the panel's driver, over whatever is there.
 * - The Home key, which a keyboard's Windows (or Cmd) key with Enter is on Android 11, before any app
 *   sees it. This tablet's home has a see-through window: the app is paused but never stopped, its last
 *   picture stays on the panel, and the keys go to a window nobody sees. That is no sleep. The core
 *   goes on, and the shell brings the app back to the front. A home that covers the panel (another
 *   launcher) stops the activity, and is a sleep from then on.
 *
 * The system's word tells the Home key from another app: ACTION_CLOSE_SYSTEM_DIALOGS with the reason
 * "homekey", sent just before it starts its home. Whether the panel is covered, only the stop says.
 *
 * The stop is late, though: it comes once the other app has drawn. So the ways to another app from behind
 * a see-through home are watched as well: the system's side menu and toolbar, whose launcher says when
 * one shows and when it is gone (ShellActivity, systemBars). With one of them open the user may be on the
 * way to another app, and the shell does not ask for the front in that pause any more.
 */
class Pauses(private val note: (String) -> Unit) {
    /** What the shell does now. */
    enum class Do {
        /** Nothing: the core goes on as it was. */
        HOLD,
        /** Tells the core the screen is not the user's any more (LIFE_PAUSE). Once a pause at most. */
        SLEEP,
        /** Asks for the front again. Once a pause at most, and only after a Home key. */
        RETURN,
        /** In front again, and the core was told of a sleep: tells it of the wake (LIFE_RESUME). */
        WAKE,
        /** In front again, and the core never slept: there is nothing to wake. */
        SHOWN,
    }

    private enum class State {
        /** The activity is resumed. */
        FRONT,
        /** Paused with the screen on: the Home key's word may still come, until `due`. */
        WAITING,
        /** Paused by the Home key and not stopped: the app's picture is on the panel until something covers it. The return is asked for at `due`. */
        HELD,
        /** The return is asked for, and is given until `due`. */
        ASKED,
        /** Held or asked for, and then the system's side bar or status bar showed over the home: no return is asked for in this pause. The core is told at `due`, or by the stop. */
        BARS,
        /** The core was told of a sleep (or, before the first resume, of nothing yet: that resume is a wake, as any was). */
        AWAY,
    }

    private var state = State.AWAY
    /** When the pause came. */
    private var pausedAt = 0L
    /** When the Home key's word was last heard in front, for the pause it brings; NONE for not. */
    private var homeAt = NONE
    /** When tick() wants calling next; NONE for no need. */
    private var due = NONE
    /** When a held pause becomes a sleep if nothing else has ended it. */
    private var limit = NONE
    /** The system's side bar or status bar was open at a pause that waits for the Home key's word, or has shown since. */
    private var barsOpen = false

    /** The activity is resumed: what the system's bars say is not for a pause then. */
    val inFront: Boolean get() = state == State.FRONT

    /** When tick() wants calling next, on the caller's clock; NONE for no need. Asked again after every call. */
    fun nextDue(): Long = due

    /**
     * onPause: whether the screen is on then (PowerManager.isInteractive), and whether the system's side
     * bar or status bar is open. A pause with one open is a leave, whatever the Home key said: it may be
     * an app tapped in the side menu, and the bar's going, which a Home may bring too, cannot tell.
     */
    fun paused(now: Long, screenOn: Boolean, barsOpen: Boolean): Do {
        pausedAt = now
        this.barsOpen = barsOpen
        // (the word is this pause's alone, whatever becomes of it)
        val home = homeAt
        homeAt = NONE
        if (!screenOn) return sleeps("shell: the pause is a sleep: the screen is off")
        if (home != NONE && now - home <= WORD_KEPT && !barsOpen) return held(home)
        state = State.WAITING
        due = now + WORD_WAIT
        return Do.HOLD
    }

    /** The system's word of a Home key. It comes before the pause it brings or after it: the two take different ways here. */
    fun homeKey(now: Long): Do = when (state) {
        State.FRONT -> { homeAt = now; Do.HOLD }
        State.WAITING -> if (barsOpen) Do.HOLD else held(now)
        State.HELD -> {
            // Home pressed again, as one does when nothing answers: Android's hold on app switches
            // starts afresh, so the wait does too.
            note("shell: Home again: the return waits for it afresh")
            due = now + BACK_AFTER
            limit = due + BACK_WITHIN
            Do.HOLD
        }
        // (asked once already, or not to be asked; or away, where Home is another app's)
        State.ASKED, State.BARS, State.AWAY -> Do.HOLD
    }

    /**
     * The system's side bar or status bar shows, by its own word. An app tapped there starts at once, at
     * any time (BACK_AFTER says why), and covers the panel only once it has drawn: a return asked for in
     * between would take the front from the app the user has just opened. The core goes on while the bar
     * is open, as it does under one in front, but no longer than a held pause may last.
     */
    fun barsShow(now: Long): Do {
        when (state) {
            State.WAITING -> barsOpen = true
            State.HELD, State.ASKED, State.BARS -> {
                if (state != State.BARS) note("shell: the system's side bar or status bar shows over the home: another app may be opened from it, so the front is not asked for in this pause")
                state = State.BARS
                due = limit
            }
            // (in front it is the cover's, SystemCover; away, the core sleeps already)
            State.FRONT, State.AWAY -> { }
        }
        return Do.HOLD
    }

    /**
     * It is gone, by its own word. It goes when an app is tapped in it, right after the app's start and
     * before the app has drawn, and it goes when it is put away: the word is the same. So the core is told
     * soon after it, unless the app is in front by then.
     */
    fun barsGone(now: Long): Do {
        if (state == State.BARS) due = minOf(limit, now + BARS_WAIT)
        return Do.HOLD
    }

    /** onStop: something covers the panel (another app, an opaque home), or the tablet sleeps. */
    fun stopped(now: Long): Do =
        if (undecided()) sleeps("shell: stopped ${now - pausedAt} ms after the pause, so covered or asleep: $TOLD") else Do.HOLD

    /** ACTION_SCREEN_OFF. */
    fun screenOff(now: Long): Do =
        if (undecided()) sleeps("shell: the screen went off ${now - pausedAt} ms after the pause: $TOLD") else Do.HOLD

    /**
     * The time nextDue() named has come (called earlier, it does nothing). `running`: Grimoire's program
     * runs. With none there is nothing to bring back, and a resume would start one: the notice of a program
     * that ended would go unread, and the next start sets the ended run's log aside (RunLog). That start
     * is the user's to ask for.
     */
    fun tick(now: Long, running: Boolean): Do {
        if (due == NONE || now < due) return Do.HOLD
        return when (state) {
            State.WAITING -> sleeps(
                if (barsOpen) "shell: the pause came with the system's side bar or status bar open, so it is a leave: $TOLD"
                else "shell: the pause is no Home key's (no word of one in $WORD_WAIT ms): $TOLD")
            State.HELD -> if (!running) sleeps("shell: Grimoire's program does not run, so the front is not asked for") else {
                note("shell: $BACK_AFTER ms after Home nothing covers the panel, it is no sleep: asking for the front again")
                state = State.ASKED
                due = now + BACK_WITHIN
                limit = due
                Do.RETURN
            }
            State.BARS -> sleeps("shell: the side bar or status bar had shown and Grimoire is not in front ${now - pausedAt} ms after the pause: $TOLD")
            State.ASKED -> sleeps("shell: not in front again $BACK_WITHIN ms after asking: $TOLD")
            State.FRONT, State.AWAY -> Do.HOLD
        }
    }

    /** onResume. */
    fun resumed(now: Long): Do {
        val slept = !undecided()
        if (!slept) note("shell: resume ${now - pausedAt} ms after the pause; the core never slept, so no wake")
        state = State.FRONT
        // (a Home key heard since the pause was that pause's, not the next one's)
        homeAt = NONE
        due = NONE
        return if (slept) Do.WAKE else Do.SHOWN
    }

    /** Paused, and the core not told of a sleep. */
    private fun undecided() = state != State.FRONT && state != State.AWAY

    /** The pause is the Home key's, whose word came at `home`. */
    private fun held(home: Long): Do {
        note("shell: the pause is the Home key's, with the screen on: held, the core goes on while nothing covers the panel")
        state = State.HELD
        due = home + BACK_AFTER
        limit = due + BACK_WITHIN
        return Do.HOLD
    }

    private fun sleeps(line: String): Do {
        note(line)
        state = State.AWAY
        due = NONE
        return Do.SLEEP
    }

    companion object {
        /** No time: nothing is due. */
        const val NONE = Long.MAX_VALUE

        /**
         * How long a pause with the screen on waits for the Home key's word. The two come some 20 ms
         * apart on a Manta, so this is five times that, and it leaves a busy main thread a third of the
         * 150 ms within which the core must hear of another app.
         */
        const val WORD_WAIT = 100L

        /** How long the word waits for its pause. The system starts its home right after the word, so a pause this much later is another thing's. */
        const val WORD_KEPT = 1000L

        /**
         * How long after Home the shell asks for the front, when nothing has stopped the activity.
         *
         * For five seconds after a Home key Android runs no start by an ordinary app that is not in
         * front, as this one is not: it keeps the start and runs it at their end
         * (ActivityTaskManagerService, stopAppSwitches). So nothing is won by asking sooner, and three
         * things are lost:
         * - A kept start cannot be taken back. After a touch had resumed the app sooner, it would still
         *   run, a pause and a resume under the user's pen.
         * - Home pressed again runs the kept start under the new home, and the app would stay behind it.
         * - An opaque launcher that starts slowly covers the panel, and so stops the activity, only once
         *   it has drawn. The app would come back over the home the user went to.
         *
         * The word is heard after Android has begun to count, so five seconds from hearing it is late
         * enough; the rest is room. By then a launcher that Home started has long drawn.
         *
         * An activity not stopped by then has its picture on the panel, but another app may be starting
         * above it. The system's own starts are not kept back: its launcher (the side menu) has the same
         * user id as the home in front, and may start an app at any moment of the five seconds. That is
         * why nothing is asked for once the side bar or the status bar has shown (`barsShow`). An app the
         * system starts with no bar, for a keyboard's shortcut say, is known here only by the stop: one that
         * has started but not drawn when the front is asked for still loses it.
         */
        const val BACK_AFTER = 5_100L

        /** How long the return is given once asked for: eight seconds after Home in all, and then the pause is the sleep it always was. */
        const val BACK_WITHIN = 2_900L

        /**
         * How long after the side bar or status bar is gone the core is told, when the app is not in front
         * by then. Short, for an app tapped in the side menu starts just before that word, and the core
         * must hear of it before it draws; and not at once, for a finger on the page as the bar goes
         * brings Grimoire back, and then there was no sleep.
         */
        const val BARS_WAIT = 100L

        private const val TOLD = "the core is told it sleeps"
    }
}
