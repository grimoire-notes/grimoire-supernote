//! When the shell is told to ask the firmware for its flash (screen.rs, note 5), and when once more.
//!
//! The flash is the firmware's whole-panel refresh. It lands some time after the shell's call (up to
//! about a second on the owner's tablet), and live ink the driver is given while it runs comes out
//! half drawn. The owner, 2026-11-26: "when drawing and a flash or refresh occurs, there is a window
//! where the pen can still paint, and painting during the flash leaves a half rendered stroke".
//! Through build 0.25 the shell asked 300 ms after the core's last word for one, whatever the pen did,
//! and the core's settle after a lift (its every 30th a Full, its Clean after much erasing) put that
//! call just where the writer's next word began. So the platform times the word now, and the shell
//! calls at once. His rule, 2026-11-26 ("Hold + repair flash"):
//!
//! 1. **One flash for a burst.** Pages turned quickly ask for one each: the flash goes out
//!    FLASH_AFTER_MS after the last word of the burst, so the gray update it is for is on the panel
//!    first (the shell's debounce, moved here).
//! 2. **Never on the pen.** It waits while the pen touches, is near (hovers), or has been gone for
//!    less than PEN_AWAY_MS, and while a finger is down. Near and a finger hold it HOVER_CAP_MS at
//!    most, counted from the word or from the pen's last touch when that is later: a pen held over
//!    the glass while reading, or a resting hand, must not keep the page before's ghost on the panel
//!    (what build 0.11's flash cured). Between two words the pen is near for a moment only, and each
//!    touch starts the count again, so writing holds it throughout. A touching pen holds it as long
//!    as it touches.
//! 3. **A repair when it met the pen anyway.** A pen that comes back in the second or so between the
//!    call and the flash still meets it. The platform knows when it said the word: live ink sent and
//!    pen tips that came down from FLASH_EARLY_MS before it to FLASH_SURE_MS after it (the keep-awake
//!    is not ink, and goes on: screen.rs, note 7) mean one more flash is owed, at the next pause, under
//!    the same rule. The flash drives the panel again from the driver's picture, which the ink is in;
//!    a gray update does not (it moves only pixels it takes to have changed, and the pen-up settle,
//!    one of those, already failed to). His words: "at most one extra flash at the next pause
//!    repairs it", so a repair the pen met too is not repaired (REPAIRS_IN_A_ROW). A sleep, a wake
//!    and something of the system's over the app (its side menu, its toolbar) forget a repair owed
//!    (the wake flashes after its own pictures; the exposure's repaint brings its own flash), and
//!    none goes out while the wake's pictures are still coming (screen.rs, note 8), nor while the
//!    system's window is there (lib.rs, panel_ours). What is let go so is written down, since a
//!    test build has to show why no repair came. (Through ink1 any touch of the side strip let a
//!    repair go, a resting hand's too: its keys say nothing of the system's drawing, pens.rs.)
//!
//! Every flash said is written down with how long the pen held it and when the tip last touched,
//! beside the shell's line for the call (same clock), so the log shows each of the gate's choices.
//!
//! The display lab (lab.rs) can make what goes out when a flash is due a region update of the
//! driver's instead, or as well (lib.rs, `clean_due`): the same gate and the same burst time it.
//! A region update alone is no flash (`not_a_flash`): the driver takes it in order with the pen's
//! updates, with no blind second after the call, so it opens no window and owes no repair, and its
//! line in the log says "a region clean said, no flash". With both, the flash's window and repair
//! are as ever.

use std::collections::VecDeque;

/// From the last word of a burst to the flash (ms): the shell's debounce, before 0.25.
pub(crate) const FLASH_AFTER_MS: u32 = 300;
/// The pen counts as away this long after its last record (ms): longer than a lift between two
/// words, and than the core's settle after the pen leaves (150 ms and its update).
pub(crate) const PEN_AWAY_MS: u32 = 1000;
/// A pen near the glass, or a finger down, holds a flash this long at most (ms).
pub(crate) const HOVER_CAP_MS: u32 = 5000;
/// Live ink this long before the word was said is still in the driver's queue when the flash
/// comes (ms).
pub(crate) const FLASH_EARLY_MS: u32 = 200;
/// The flash is taken to be over this long after the word was said (ms): up to a second until the
/// firmware begins (the owner's tablet), the flash itself, and a margin.
pub(crate) const FLASH_SURE_MS: u32 = 2500;
/// Repairs in a row at most: one, the owner's "at most one extra flash".
const REPAIRS_IN_A_ROW: u8 = 1;
/// A repair waiting for the wake's pictures is looked at again this often (ms).
const WAKING_LOOK_MS: u32 = 100;
/// Hold lines for one flash, and for the whole run.
const HOLDS_NOTED_EACH: u8 = 3;
const HOLDS_NOTED: u32 = 400;
/// Lines for what a sleep, a wake or the system's drawing let go, for the whole run.
const LET_GO_NOTED: u32 = 200;
/// The writing of the last FLASH_EARLY_MS is kept as at most this many times.
const RECENT_MAX: usize = 256;

/// The pen and the fingers as the gate asks about them, at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PenNow {
    /// the tip is on the glass
    pub touching: bool,
    /// the pen is within reach and not touching
    pub near: bool,
    /// a finger is down
    pub finger: bool,
    /// since the pen's last record of any kind (ms); None for never
    pub quiet_ms: Option<u32>,
    /// since the tip last touched (ms); None for never
    pub touch_ms: Option<u32>,
}

/// What holds a flash back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Hold {
    Touching,
    Near,
    /// the pen left this long ago (ms)
    Lifted(u32),
    Finger,
}

impl Hold {
    /// The same hold whatever its number, for when the log hears of a change.
    fn kind(self) -> u8 {
        match self {
            Hold::Touching => 1,
            Hold::Near => 2,
            Hold::Lifted(_) => 3,
            Hold::Finger => 4,
        }
    }
    fn why(self) -> String {
        match self {
            Hold::Touching => "touching".to_string(),
            Hold::Near => "near".to_string(),
            Hold::Lifted(ms) => format!("lifted {ms} ms"),
            Hold::Finger => "finger".to_string(),
        }
    }
}

/// The gate (the module's notes, 2): what holds a flash back now, or None when it may go.
/// `waited_ms` is how long it has been held against the pen near or a finger: since its first word,
/// or since the pen's last touch when that is later.
pub(crate) fn gate(pen: &PenNow, waited_ms: u32) -> Option<Hold> {
    if pen.touching {
        return Some(Hold::Touching);
    }
    // (a pen near says something all the time, so a pen gone for under PEN_AWAY_MS is capped with
    // it: else hovering would hold for ever)
    if waited_ms >= HOVER_CAP_MS {
        return None;
    }
    if pen.near {
        Some(Hold::Near)
    } else if pen.finger {
        Some(Hold::Finger)
    } else {
        match pen.quiet_ms {
            Some(q) if q < PEN_AWAY_MS => Some(Hold::Lifted(q)),
            _ => None,
        }
    }
}

/// `then` to `now` in ms over the clock's wrap, never less than 0 (a time read a moment before
/// `now` was may be a millisecond ahead of it).
fn ago(now: u32, then: u32) -> u32 {
    (now.wrapping_sub(then) as i32).max(0) as u32
}

/// A flash wanted and not yet said.
#[derive(Debug)]
struct Pending {
    /// the burst's first word and its last (now_ms)
    first_at: u32,
    last_at: u32,
    /// 0 for the core's own; for a repair, its place in the row (from 1)
    repair: u8,
    /// when the gate first held it (now_ms), what held it last, and how many holds went into the log
    held_at: Option<u32>,
    held_by: u8,
    holds_noted: u8,
}

impl Pending {
    fn new(now: u32, repair: u8) -> Pending {
        Pending { first_at: now, last_at: now, repair, held_at: None, held_by: 0, holds_noted: 0 }
    }
    /// How long until the burst is over (ms): a repair has no burst to wait for.
    fn burst_left(&self, now: u32) -> u32 {
        if self.repair > 0 {
            0
        } else {
            FLASH_AFTER_MS.saturating_sub(ago(now, self.last_at))
        }
    }
    /// How long it has been held against the pen near or a finger (`gate`).
    fn waited(&self, now: u32, pen: &PenNow) -> u32 {
        let since_word = ago(now, self.first_at);
        pen.touch_ms.map_or(since_word, |t| t.min(since_word))
    }
}

/// The time after a flash was said, and the writing that met it.
#[derive(Debug, Clone, PartialEq)]
struct Window {
    said_at: u32,
    repair: u8,
    fast: u32,
    downs: u32,
    /// the first and the last of them, from the word (ms; before it is negative)
    first: i32,
    last: i32,
}

impl Window {
    fn add(&mut self, at: u32, down: bool) {
        let off = at.wrapping_sub(self.said_at) as i32;
        if self.fast + self.downs == 0 {
            (self.first, self.last) = (off, off);
        } else {
            self.first = self.first.min(off);
            self.last = self.last.max(off);
        }
        if down {
            self.downs += 1;
        } else {
            self.fast += 1;
        }
    }
}

/// The writing a window met, as the log has it.
fn met(w: &Window) -> String {
    format!(
        "display: a flash met writing: {} fast, {} pen-down{} (first {}, last {} ms)",
        w.fast,
        w.downs,
        if w.downs == 1 { "" } else { "s" },
        signed(w.first),
        signed(w.last)
    )
}

/// An offset from the word as the log has it: "+120", "-40".
fn signed(ms: i32) -> String {
    if ms >= 0 {
        format!("+{ms}")
    } else {
        ms.to_string()
    }
}

/// The flashes' timing (the module's notes). Times are now_ms; the caller passes them in, so all of
/// it can be walked through in a test.
#[derive(Default)]
pub(crate) struct Flashes {
    pending: Option<Pending>,
    window: Option<Window>,
    /// the writing of the last FLASH_EARLY_MS: when, and whether a pen-down (else live ink)
    recent: VecDeque<(u32, bool)>,
    said: u32,
    /// the word `poll` gave last, until the caller says what went out (`not_a_flash`)
    last_said: Option<LastSaid>,
    holds_noted: u32,
    let_go_noted: u32,
    /// lines for the log: the caller takes them
    pub notes: Vec<String>,
}

/// The word `poll` just gave: its line in the notes, its place in a row of repairs, the line's
/// end (the time, the hold, the last touch), and the window it replaced.
#[derive(Debug)]
struct LastSaid {
    line: String,
    repair: u8,
    rest: String,
    before: Option<Window>,
}

impl Flashes {
    /// The display half wants a flash: a Full, a Clean, a large Ui, the repaint after the system's
    /// toolbar, the wake's second picture. A repair owed becomes this one: it wipes the same.
    pub(crate) fn want(&mut self, now: u32) {
        match self.pending.as_mut() {
            Some(p) => {
                p.last_at = now;
                p.repair = 0;
            }
            None => self.pending = Some(Pending::new(now, 0)),
        }
    }

    /// Live ink went to the driver (`down` false: a fast present, not the keep-awake), or the pen's
    /// tip came down (`down`).
    pub(crate) fn writing(&mut self, now: u32, down: bool) {
        self.close_window(now);
        if let Some(w) = self.window.as_mut() {
            w.add(now, down);
        }
        while self.recent.front().is_some_and(|&(t, _)| ago(now, t) > FLASH_EARLY_MS) || self.recent.len() >= RECENT_MAX {
            self.recent.pop_front();
        }
        self.recent.push_back((now, down));
    }

    /// The flash's time is up: when writing met it, a repair is owed (the module's notes, 3).
    fn close_window(&mut self, now: u32) {
        if !self.window.as_ref().is_some_and(|w| ago(now, w.said_at) > FLASH_SURE_MS) {
            return;
        }
        let w = self.window.take().unwrap();
        if w.fast + w.downs == 0 {
            return;
        }
        let met = met(&w);
        if self.pending.is_some() {
            // (a word came meanwhile: the flash it waits for wipes the same)
            self.notes.push(format!("{met}; the flash waiting repairs it"));
        } else if w.repair >= REPAIRS_IN_A_ROW {
            self.notes.push(format!("{met}; no repair: {REPAIRS_IN_A_ROW} in a row already"));
        } else {
            self.pending = Some(Pending::new(now, w.repair + 1));
            self.notes.push(format!("{met}; a repair is owed"));
        }
    }

    /// At every round of the loop: true when the word is to be said now. `waking`: the wake's
    /// pictures are still coming (screen.rs, note 8), which a repair waits for.
    pub(crate) fn poll(&mut self, now: u32, pen: &PenNow, waking: bool) -> bool {
        self.close_window(now);
        let Some(p) = self.pending.as_mut() else { return false };
        if p.burst_left(now) > 0 || (p.repair > 0 && waking) {
            return false;
        }
        if let Some(hold) = gate(pen, p.waited(now, pen)) {
            let first = p.held_at.is_none();
            if first {
                p.held_at = Some(now);
            }
            if (first || p.held_by != hold.kind()) && p.holds_noted < HOLDS_NOTED_EACH && self.holds_noted < HOLDS_NOTED {
                p.holds_noted += 1;
                self.holds_noted += 1;
                self.notes.push(format!("display: a flash waits for the pen ({})", hold.why()));
            }
            p.held_by = hold.kind();
            return false;
        }
        let p = self.pending.take().unwrap();
        self.said += 1;
        // (the shell writes down every call with the same clock's time: the two lines meet there)
        let what = if p.repair > 0 { format!("repair flash said ({} in a row)", p.repair) } else { "a flash said".to_string() };
        let waited = p.held_at.map_or(0, |held| ago(now, held));
        let touched = pen.touch_ms.map_or("never".to_string(), |t| format!("{t} ms ago"));
        let rest = format!("at {now} ms after waiting {waited} ms for the pen; last touch {touched}");
        let line = format!("display: {what} {rest}");
        self.notes.push(line.clone());
        // The window opens with the writing just before the word, and replaces one still open: this
        // flash drives the whole panel again, whatever met the one before.
        let mut w = Window { said_at: now, repair: p.repair, fast: 0, downs: 0, first: 0, last: 0 };
        for &(t, down) in &self.recent {
            if ago(now, t) <= FLASH_EARLY_MS {
                w.add(t, down);
            }
        }
        let before = self.window.replace(w);
        self.last_said = Some(LastSaid { line, repair: p.repair, rest, before });
        true
    }

    /// What went out for the word `poll` just gave was no flash: the display lab's region update
    /// alone, or nothing (a full queue; lib.rs, `clean_due`). The driver takes a region update in
    /// order with the pen's, from the plane as it is when it gets to it, so there is no blind second
    /// after it for live ink to meet: the window the word opened is shut with no repair (a window
    /// it replaced, from a flash before, is back), and the word's line says what it was.
    pub(crate) fn not_a_flash(&mut self) {
        let Some(said) = self.last_said.take() else { return };
        self.window = said.before;
        let what = if said.repair > 0 {
            format!("repair region clean said ({} in a row), no flash", said.repair)
        } else {
            "a region clean said, no flash".to_string()
        };
        // (only while the line is still the caller's to take)
        if let Some(line) = self.notes.iter_mut().rev().find(|l| **l == said.line) {
            *line = format!("display: {what} {}", said.rest);
        }
    }

    /// How soon `poll` should be asked again, also when no input comes (ms, at least 1): None while
    /// nothing is waiting, or only a touching pen holds the flash (its lift is a record).
    pub(crate) fn wake_in(&self, now: u32, pen: &PenNow, waking: bool) -> Option<u32> {
        let mut soonest: Option<u32> = None;
        let mut by = |ms: u32| soonest = Some(soonest.map_or(ms, |s| s.min(ms)));
        if let Some(w) = self.window.as_ref() {
            by((FLASH_SURE_MS + 1).saturating_sub(ago(now, w.said_at)));
        }
        if let Some(p) = self.pending.as_ref() {
            let burst = p.burst_left(now);
            if burst > 0 {
                by(burst);
            } else if p.repair > 0 && waking {
                by(WAKING_LOOK_MS);
            } else {
                let waited = p.waited(now, pen);
                let cap = HOVER_CAP_MS.saturating_sub(waited);
                match gate(pen, waited) {
                    Some(Hold::Touching) => {}
                    Some(Hold::Lifted(q)) => by(cap.min(PEN_AWAY_MS - q)),
                    Some(Hold::Near) | Some(Hold::Finger) => by(cap),
                    None => by(0),
                }
            }
        }
        soonest.map(|ms| ms.max(1))
    }

    /// The panel is not the app's any more, or is again: nothing waits (the wake's own pictures
    /// bring their flash), and nothing is owed.
    pub(crate) fn slept(&mut self) {
        self.forget("the panel went away");
    }
    pub(crate) fn woke(&mut self) {
        self.forget("the panel came back");
    }
    fn forget(&mut self, why: &str) {
        self.let_go(why, false);
        self.pending = None;
        self.window = None;
        self.recent.clear();
    }
    /// Something of the system's is over the app (lib.rs, panel_news: at every look while it is
    /// there): a repair owed is let go, and the window's writing with it. A flash the core asked for
    /// still goes out once the panel is the app's again.
    pub(crate) fn stale_all(&mut self) {
        self.let_go("the system's window is over the app", true);
        if self.pending.as_ref().is_some_and(|p| p.repair > 0) {
            self.pending = None;
        }
        self.window = None;
    }
    /// What a sleep, a wake or the system's drawing is about to let go, into the log (the module's
    /// notes, 3): a flash waiting, and writing that met a flash whose time is not up. `keeps_core`:
    /// a flash the core asked for stays, and wipes what that writing left.
    fn let_go(&mut self, why: &str, keeps_core: bool) {
        let mut lines = Vec::new();
        let core_stays = keeps_core && self.pending.as_ref().is_some_and(|p| p.repair == 0);
        match self.pending.as_ref() {
            Some(p) if p.repair > 0 => lines.push(format!("display: the repair owed was let go: {why}")),
            Some(_) if !core_stays => lines.push(format!("display: the flash waiting was let go: {why}")),
            _ => {}
        }
        if let Some(w) = self.window.as_ref().filter(|w| w.fast + w.downs > 0) {
            if core_stays {
                lines.push(format!("{}; the flash waiting repairs it", met(w)));
            } else {
                lines.push(format!("{}; no repair: {why}", met(w)));
            }
        }
        for line in lines {
            if self.let_go_noted < LET_GO_NOTED {
                self.let_go_noted += 1;
                self.notes.push(line);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pen gone long ago and no finger: nothing holds a flash.
    fn away() -> PenNow {
        PenNow { quiet_ms: Some(60_000), touch_ms: Some(60_000), ..PenNow::default() }
    }
    fn touching() -> PenNow {
        PenNow { touching: true, near: false, finger: false, quiet_ms: Some(0), touch_ms: Some(0) }
    }
    /// Near since the tip lifted `touch_ms` ago.
    fn near(touch_ms: u32) -> PenNow {
        PenNow { near: true, quiet_ms: Some(5), touch_ms: Some(touch_ms), ..PenNow::default() }
    }
    fn lifted(quiet_ms: u32) -> PenNow {
        PenNow { quiet_ms: Some(quiet_ms), touch_ms: Some(quiet_ms + 100), ..PenNow::default() }
    }

    /// A flash wanted at `t` and said once the burst is over, with the pen away: when it was said.
    fn say_one(f: &mut Flashes, t: u32) -> u32 {
        f.want(t);
        assert!(!f.poll(t + FLASH_AFTER_MS - 1, &away(), false));
        assert!(f.poll(t + FLASH_AFTER_MS, &away(), false));
        t + FLASH_AFTER_MS
    }

    #[test]
    fn the_gate_holds_for_a_touching_pen_always_and_for_near_lifted_and_a_finger_up_to_the_cap() {
        // touching: whatever the wait
        for waited in [0, HOVER_CAP_MS, 10 * HOVER_CAP_MS] {
            assert_eq!(gate(&touching(), waited), Some(Hold::Touching));
        }
        // near and a finger: up to HOVER_CAP_MS
        assert_eq!(gate(&near(0), HOVER_CAP_MS - 1), Some(Hold::Near));
        assert_eq!(gate(&near(0), HOVER_CAP_MS), None);
        let finger = PenNow { finger: true, ..away() };
        assert_eq!(gate(&finger, 0), Some(Hold::Finger));
        assert_eq!(gate(&finger, HOVER_CAP_MS - 1), Some(Hold::Finger));
        assert_eq!(gate(&finger, HOVER_CAP_MS), None);
        // gone: for PEN_AWAY_MS after the pen's last record
        assert_eq!(gate(&lifted(0), 0), Some(Hold::Lifted(0)));
        assert_eq!(gate(&lifted(PEN_AWAY_MS - 1), 0), Some(Hold::Lifted(PEN_AWAY_MS - 1)));
        assert_eq!(gate(&lifted(PEN_AWAY_MS), 0), None);
        // no pen ever, no finger
        assert_eq!(gate(&PenNow::default(), 0), None);
        assert_eq!(gate(&away(), 0), None);
        // the pen near and a finger down: the pen is named
        assert_eq!(gate(&PenNow { finger: true, ..near(0) }, 0), Some(Hold::Near));
        assert_eq!(Hold::Lifted(420).why(), "lifted 420 ms");
    }

    #[test]
    fn a_burst_of_words_is_one_flash_a_moment_after_the_last() {
        let mut f = Flashes::default();
        let t = 10_000;
        assert!(!f.poll(t, &away(), false), "nothing wanted");
        f.want(t);
        f.want(t + 100);
        f.want(t + 250);
        assert!(!f.poll(t + 300, &away(), false));
        assert!(!f.poll(t + 250 + FLASH_AFTER_MS - 1, &away(), false));
        assert!(f.poll(t + 250 + FLASH_AFTER_MS, &away(), false));
        assert!(!f.poll(t + 1000, &away(), false), "said once");
        assert_eq!(f.said, 1);
        // every flash said is written down, one the pen never held too
        assert_eq!(f.notes, vec![format!("display: a flash said at {} ms after waiting 0 ms for the pen; last touch 60000 ms ago", t + 250 + FLASH_AFTER_MS)]);
        // and a tablet whose pen never touched
        f.notes.clear();
        f.want(t + 5000);
        assert!(f.poll(t + 5000 + FLASH_AFTER_MS, &PenNow::default(), false));
        assert_eq!(f.notes, vec![format!("display: a flash said at {} ms after waiting 0 ms for the pen; last touch never", t + 5000 + FLASH_AFTER_MS)]);
    }

    #[test]
    fn the_pen_holds_the_flash_and_it_goes_out_once_the_pen_has_been_away_a_second() {
        let mut f = Flashes::default();
        let t = 50_000;
        f.want(t);
        // writing: held however long
        assert!(!f.poll(t + 400, &touching(), false));
        assert!(!f.poll(t + 20_000, &touching(), false));
        // lifted between two words (near) and down again: held
        assert!(!f.poll(t + 20_200, &near(200), false));
        assert!(!f.poll(t + 20_500, &touching(), false));
        // gone: for PEN_AWAY_MS after its last record
        assert!(!f.poll(t + 20_700, &lifted(100), false));
        assert!(!f.poll(t + 21_599, &lifted(999), false));
        assert!(f.poll(t + 21_600, &lifted(1000), false));
        assert_eq!(
            f.notes,
            vec![
                "display: a flash waits for the pen (touching)".to_string(),
                "display: a flash waits for the pen (near)".to_string(),
                "display: a flash waits for the pen (touching)".to_string(),
                format!("display: a flash said at {} ms after waiting 21200 ms for the pen; last touch 1100 ms ago", t + 21_600),
            ],
            "three hold lines for one flash at most"
        );
    }

    #[test]
    fn a_pen_near_or_a_finger_holds_a_flash_five_seconds_at_most_and_each_touch_starts_that_again() {
        // A page turned with a finger, the pen then held over the glass while reading: the flash
        // goes out HOVER_CAP_MS after the word.
        let mut f = Flashes::default();
        let t = 100_000;
        f.want(t);
        let finger = PenNow { finger: true, ..away() };
        assert!(!f.poll(t + 1000, &finger, false));
        assert!(!f.poll(t + 3000, &near(60_000), false));
        assert_eq!(f.wake_in(t + 3000, &near(60_000), false), Some(HOVER_CAP_MS - 3000), "looked at again in time");
        assert!(!f.poll(t + HOVER_CAP_MS - 1, &near(60_000), false));
        assert!(f.poll(t + HOVER_CAP_MS, &near(60_000), false));
        // A resting hand alone: the same.
        f.want(t + 10_000);
        assert!(!f.poll(t + 10_000 + HOVER_CAP_MS - 1, &finger, false));
        assert!(f.poll(t + 10_000 + HOVER_CAP_MS, &finger, false));
        // Writing with lifts between the words: each touch starts the count again, so the flash
        // waits for the writing to stop, however long it goes on.
        let t = t + 30_000;
        f.want(t);
        let mut at = t;
        for _ in 0..20 {
            at += 900;
            assert!(!f.poll(at, &touching(), false));
            at += 400;
            assert!(!f.poll(at, &near(400), false));
        }
        assert!(at - t > 4 * HOVER_CAP_MS);
        // then the pen hovers: HOVER_CAP_MS after its last touch
        assert!(!f.poll(at + HOVER_CAP_MS - 401, &near(HOVER_CAP_MS - 1), false));
        assert!(f.poll(at + HOVER_CAP_MS - 400, &near(HOVER_CAP_MS), false));
        // A touching pen is never capped.
        f.want(at + 10_000);
        assert!(!f.poll(at + 10_000 + 6 * HOVER_CAP_MS, &touching(), false));
        assert_eq!(f.wake_in(at + 10_000 + 6 * HOVER_CAP_MS, &touching(), false), None, "its lift is a record");
    }

    #[test]
    fn a_held_flash_says_when_to_look_again_without_input() {
        let mut f = Flashes::default();
        let t = 7_000;
        assert_eq!(f.wake_in(t, &away(), false), None, "nothing waits");
        f.want(t);
        assert_eq!(f.wake_in(t + 100, &away(), false), Some(FLASH_AFTER_MS - 100), "the burst");
        assert_eq!(f.wake_in(t + 400, &lifted(250), false), Some(PEN_AWAY_MS - 250), "the pen away a second");
        assert_eq!(f.wake_in(t + 400, &near(60_000), false), Some(HOVER_CAP_MS - 400), "the cap");
        assert_eq!(f.wake_in(t + 400, &near(0), false), Some(HOVER_CAP_MS), "the cap from a touch just now");
        assert_eq!(f.wake_in(t + 400, &away(), false), Some(1), "due now");
        assert!(f.poll(t + 400, &away(), false));
        // the window's end, when nothing else waits
        assert_eq!(f.wake_in(t + 400, &away(), false), Some(FLASH_SURE_MS + 1));
        assert_eq!(f.wake_in(t + 400 + FLASH_SURE_MS, &away(), false), Some(1));
    }

    #[test]
    fn writing_around_a_flash_owes_one_repair_under_the_same_gate() {
        let mut f = Flashes::default();
        let t = 1_000_000;
        // ink before the word: 250 ms before it is not counted, 150 ms is
        f.want(t);
        f.writing(t + FLASH_AFTER_MS - 250, false);
        f.writing(t + FLASH_AFTER_MS - 150, false);
        let said = t + FLASH_AFTER_MS;
        // (the gate opened at the word all the same: these tests give it the pen as away)
        assert!(f.poll(said, &away(), false));
        // a pen-down and ink inside the window, and ink just after it
        f.writing(said + 900, true);
        f.writing(said + 920, false);
        f.writing(said + FLASH_SURE_MS, false);
        assert!(!f.poll(said + FLASH_SURE_MS, &away(), false), "the window is still open");
        f.writing(said + FLASH_SURE_MS + 1, false);
        assert_eq!(
            f.notes.last().unwrap(),
            "display: a flash met writing: 3 fast, 1 pen-down (first -150, last +2500 ms); a repair is owed"
        );
        // owed, and under the gate: not while the pen writes, nor before it has been away a second
        let now = said + FLASH_SURE_MS + 10;
        assert!(!f.poll(now, &touching(), false));
        assert!(!f.poll(now + 500, &lifted(400), false));
        assert!(f.poll(now + 1100, &lifted(1000), false), "a repair waits for no burst");
        assert_eq!(
            f.notes.last().unwrap(),
            &format!("display: repair flash said (1 in a row) at {} ms after waiting 1100 ms for the pen; last touch 1100 ms ago", now + 1100)
        );
        // the repair met nothing: nothing more
        let notes = f.notes.len();
        assert!(!f.poll(now + 1100 + FLASH_SURE_MS + 1, &away(), false));
        assert!(!f.poll(now + 20_000, &away(), false));
        assert_eq!(f.notes.len(), notes);
        assert_eq!(f.said, 2);

        // A flash nothing met owes nothing.
        let mut f = Flashes::default();
        f.writing(t, false);
        let said = say_one(&mut f, t + 500);
        assert!(!f.poll(said + FLASH_SURE_MS + 1, &away(), false));
        assert!(!f.poll(said + 30_000, &away(), false));
        assert_eq!(f.said, 1);
        assert!(f.notes.iter().all(|l| !l.contains("met writing") && !l.contains("repair")), "{:?}", f.notes);
    }

    #[test]
    fn no_more_repairs_come_in_a_row_than_the_owner_allows() {
        let mut f = Flashes::default();
        let mut t = 2_000_000;
        // the core's flash, met; each repair met too
        let owed = |f: &Flashes| f.notes.iter().filter(|l| l.ends_with("a repair is owed")).count();
        for repair in 1..=REPAIRS_IN_A_ROW {
            let said = if repair == 1 { say_one(&mut f, t) } else { t };
            f.writing(said + 100, true);
            assert!(!f.poll(said + FLASH_SURE_MS + 1, &touching(), false));
            assert_eq!(owed(&f), repair as usize, "{:?}", f.notes);
            t = said + FLASH_SURE_MS + 2000;
            assert!(f.poll(t, &away(), false), "repair {repair}");
            assert!(f.notes.last().unwrap().contains(&format!("({repair} in a row)")));
        }
        f.writing(t + 50, false);
        assert!(!f.poll(t + FLASH_SURE_MS + 1, &away(), false));
        assert_eq!(
            f.notes.last().unwrap(),
            &format!("display: a flash met writing: 1 fast, 0 pen-downs (first +50, last +50 ms); no repair: {REPAIRS_IN_A_ROW} in a row already")
        );
        // his words: one extra flash at most
        assert_eq!(REPAIRS_IN_A_ROW, 1);
        assert!(!f.poll(t + 60_000, &away(), false));
        assert_eq!(f.said, 1 + REPAIRS_IN_A_ROW as u32);

        // A word of the core's in the meantime starts the row over: its flash is no repair.
        let said = say_one(&mut f, t + 100_000);
        f.writing(said + 10, false);
        f.want(said + 2000);
        assert!(!f.poll(said + FLASH_SURE_MS + 1, &touching(), false));
        assert_eq!(
            f.notes[f.notes.len() - 2],
            "display: a flash met writing: 1 fast, 0 pen-downs (first +10, last +10 ms); the flash waiting repairs it"
        );
        assert_eq!(f.notes.last().unwrap(), "display: a flash waits for the pen (touching)");
        assert!(f.poll(said + FLASH_SURE_MS + 10, &away(), false));
        assert_eq!(f.window.as_ref().map(|w| w.repair), Some(0));
        // and a word while a repair is owed makes it the core's own
        f.writing(said + FLASH_SURE_MS + 20, true);
        let close = said + 2 * FLASH_SURE_MS + 20;
        assert!(!f.poll(close, &touching(), false));
        assert_eq!(f.pending.as_ref().map(|p| p.repair), Some(1));
        f.want(close + 5);
        assert_eq!(f.pending.as_ref().map(|p| p.repair), Some(0));
        assert!(!f.poll(close + 5 + FLASH_AFTER_MS - 1, &away(), false), "it waits for the burst now");
        assert!(f.poll(close + 5 + FLASH_AFTER_MS, &away(), false));
    }

    #[test]
    fn a_sleep_a_wake_and_the_systems_drawing_forget_a_repair_and_the_wake_holds_one_back() {
        // owes a repair: the flash said at `t` met writing
        let owing = |t: u32| {
            let mut f = Flashes::default();
            let said = say_one(&mut f, t);
            f.writing(said + 10, false);
            assert!(!f.poll(said + FLASH_SURE_MS + 1, &touching(), false));
            assert!(f.pending.as_ref().is_some_and(|p| p.repair == 1));
            (f, said + FLASH_SURE_MS + 1)
        };
        let whys = ["the panel went away", "the panel came back", "the system's window is over the app"];
        for (how, why) in whys.iter().enumerate() {
            let (mut f, at) = owing(3_000_000);
            match how {
                0 => f.slept(),
                1 => f.woke(),
                _ => f.stale_all(),
            }
            assert!(!f.poll(at + 60_000, &away(), false), "case {how}");
            assert!(f.pending.is_none() && f.window.is_none());
            // written down, so a run where no repair came says why
            assert_eq!(f.notes.last().unwrap(), &format!("display: the repair owed was let go: {why}"));
        }
        // a window still open is forgotten too: nothing is owed at its end
        for (how, why) in whys.iter().enumerate() {
            let mut f = Flashes::default();
            let said = say_one(&mut f, 4_000_000);
            f.writing(said + 10, true);
            match how {
                0 => f.slept(),
                1 => f.woke(),
                _ => f.stale_all(),
            }
            assert_eq!(
                f.notes.last().unwrap(),
                &format!("display: a flash met writing: 0 fast, 1 pen-down (first +10, last +10 ms); no repair: {why}")
            );
            let notes = f.notes.len();
            assert!(!f.poll(said + FLASH_SURE_MS + 1, &away(), false));
            assert!(f.pending.is_none(), "case {how}");
            assert_eq!(f.notes.len(), notes, "nothing more at the window's end");
            // a window nothing met is let go without a word
            let said = say_one(&mut f, 4_100_000);
            let notes = f.notes.len();
            match how {
                0 => f.slept(),
                1 => f.woke(),
                _ => f.stale_all(),
            }
            assert!(f.window.is_none());
            assert_eq!(f.notes.len(), notes, "case {how}, said at {said}");
        }
        // the system's drawing keeps a flash the core asked for, which wipes what met an open
        // window; a sleep and a wake do not keep it
        let mut f = Flashes::default();
        let said = say_one(&mut f, 4_500_000);
        f.writing(said + 30, false);
        f.want(said + 40);
        f.stale_all();
        assert_eq!(f.notes.last().unwrap(), "display: a flash met writing: 1 fast, 0 pen-downs (first +30, last +30 ms); the flash waiting repairs it");
        assert!(f.poll(said + 40 + FLASH_AFTER_MS, &away(), false));
        let mut f = Flashes::default();
        f.want(5_000_000);
        f.stale_all();
        assert!(f.notes.is_empty(), "{:?}", f.notes);
        assert!(f.poll(5_000_000 + FLASH_AFTER_MS, &away(), false));
        for (how, why) in whys[..2].iter().enumerate() {
            let mut f = Flashes::default();
            f.want(5_000_000);
            if how == 0 {
                f.slept()
            } else {
                f.woke()
            }
            assert_eq!(f.notes, vec![format!("display: the flash waiting was let go: {why}")]);
            assert!(!f.poll(5_000_000 + 60_000, &away(), false));
        }
        // while the wake's pictures are coming no repair goes out, and it is looked at again soon;
        // the core's own flash is not held back by that
        let (mut f, at) = owing(6_000_000);
        assert!(!f.poll(at + 2000, &away(), true));
        assert_eq!(f.wake_in(at + 2000, &away(), true), Some(WAKING_LOOK_MS));
        assert!(f.poll(at + 2100, &away(), false));
        let mut f = Flashes::default();
        f.want(7_000_000);
        assert!(f.poll(7_000_000 + FLASH_AFTER_MS, &away(), true));
    }

    #[test]
    fn hold_lines_are_few() {
        let mut f = Flashes::default();
        let mut t = 8_000_000;
        for _ in 0..200 {
            f.want(t);
            for i in 0..10 {
                let pen = if i % 2 == 0 { touching() } else { near(10) };
                f.poll(t + FLASH_AFTER_MS + i * 10, &pen, false);
            }
            assert!(f.poll(t + 10_000, &away(), false));
            t += 20_000;
        }
        let holds = f.notes.iter().filter(|l| l.contains("waits for the pen")).count();
        assert_eq!(holds, HOLDS_NOTED as usize, "three for each flash, and no more than HOLDS_NOTED in all");
        // what the sleeps let go: LET_GO_NOTED lines in all
        for i in 0..2 * LET_GO_NOTED {
            f.want(t + i);
            f.slept();
        }
        let let_go = f.notes.iter().filter(|l| l.contains("let go")).count();
        assert_eq!(let_go, LET_GO_NOTED as usize);
    }

    #[test]
    fn a_region_clean_alone_opens_no_window_and_owes_no_repair() {
        let mut f = Flashes::default();
        let t = 50_000u32;
        // a region clean said: writing at once after it owes nothing
        f.want(t);
        assert!(f.poll(t + FLASH_AFTER_MS, &away(), false));
        f.not_a_flash();
        assert_eq!(f.window, None);
        assert!(f.notes.last().unwrap().starts_with("display: a region clean said, no flash at "), "{:?}", f.notes);
        assert!(!f.notes.iter().any(|l| l.contains("a flash said")), "{:?}", f.notes);
        f.writing(t + FLASH_AFTER_MS + 100, true);
        f.writing(t + FLASH_AFTER_MS + 120, false);
        assert!(!f.poll(t + FLASH_AFTER_MS + FLASH_SURE_MS + 10, &away(), false), "no repair");
        assert!(!f.notes.iter().any(|l| l.contains("met writing")), "{:?}", f.notes);
        // a flash's window still open when a region clean is said stays, and its repair is owed
        let t = t + 20_000;
        f.notes.clear();
        f.want(t);
        assert!(f.poll(t + FLASH_AFTER_MS, &away(), false));
        let flash_window = f.window.clone();
        f.writing(t + FLASH_AFTER_MS + 200, true);
        f.want(t + FLASH_AFTER_MS + 1500);
        assert!(f.poll(t + FLASH_AFTER_MS + 1500 + FLASH_AFTER_MS, &away(), false));
        f.not_a_flash();
        assert_eq!(f.window.as_ref().map(|w| (w.said_at, w.downs)), flash_window.map(|w| (w.said_at, 1)));
        assert!(f.notes[0].starts_with("display: a flash said at "), "{:?}", f.notes);
        assert!(f.notes[1].starts_with("display: a region clean said, no flash at "), "{:?}", f.notes);
        assert!(f.poll(t + FLASH_AFTER_MS + FLASH_SURE_MS + 10, &away(), false), "the flash's repair");
        f.not_a_flash();
        assert!(f.notes.last().unwrap().starts_with("display: repair region clean said (1 in a row), no flash at "), "{:?}", f.notes);
        // the line taken by the log already: the window still shuts, and no other line is touched;
        // a second call changes nothing
        f.notes.clear();
        f.want(t + 30_000);
        assert!(f.poll(t + 30_000 + FLASH_AFTER_MS, &away(), false));
        assert!(f.notes.last().unwrap().starts_with("display: a flash said at "));
        f.notes.clear();
        f.notes.push("display: something else".to_string());
        f.not_a_flash();
        assert!(f.window.is_none());
        assert_eq!(f.notes, ["display: something else"]);
        f.not_a_flash();
        assert!(f.window.is_none());
    }
}
