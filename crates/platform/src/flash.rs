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
//! Beside his three, the port's own (issue #10, 2026-12-01):
//!
//! 4. **Not under the system's drawing.** A finger on the glass can be the start of a gesture of
//!    the system's: a slide down the right edge opens its side menu, a swipe from the top edge its
//!    status bar. The system decides a moment later and draws its window over the app, and its
//!    word that the window shows reaches the app 2 to 5 ms after it decided (lib.rs, panel_ours).
//!    A slide is a string of short contacts, and rule 2 held for a finger only while one was down:
//!    a lift let a whole-panel region clean go 107 ms before the system decided on its side menu,
//!    the two met on the panel, and it was left almost black. So a finger holds a flash (or a
//!    clean) also for FINGER_AWAY_MS after the last finger lifts or the system cancels the touch,
//!    and for EDGE_AWAY_MS after a touch with a contact in the right-edge band (EDGE_BAND_MM of the
//!    upright window): on 2026-12-01 the system decided its status bar 53 to 103 ms after a finger
//!    landed at the top edge, and its side menu 66 to 283 ms after the slide's first contact. Rule
//!    2's HOVER_CAP_MS ends neither of the two, nor a touch at the right edge or the top edge while
//!    it is down and younger than EDGE_DOWN_MS: a clean the cap let go would meet a slide begun just
//!    before the cap. A touch down longer is a hand resting there, which the cap ends as it ends any
//!    finger's. The three end TOUCH_PAST_CAP_MS past the cap at the latest (or past a clean's first
//!    stop there, below), so a hand that keeps touching cannot hold a flash for ever, and a later
//!    touch never makes either end sooner (`Lifts`). The side strip's keys hold nothing (a hand
//!    resting on the strip sends them all the time: pens.rs). A flash the system's window covers
//!    waits under it (lib.rs, panel_ours) and starts its burst again when the window is gone
//!    (`exposed`), so it follows the exposure's repaint instead of going out while the system takes
//!    its window away. A region clean is asked again after each strip of its staging, the last time
//!    once it is staged, just before the driver's call (lib.rs, clean_due): the system's word read
//!    meanwhile stops it there, and so does a touch at the right edge or the top edge, where the
//!    system's slides start, that holds it as the gate would after the stop (`finger_since_said`);
//!    a finger anywhere else does not, since a stop costs the panel's record. The flash then waits
//!    for that touch at the gate (the end of one at the top edge also while a later touch elsewhere
//!    is down), and past the cap its first stop since the tip last touched counts TOUCH_PAST_CAP_MS
//!    from the stop, however late past the cap the word was, so the touch that stopped it holds it
//!    to its own end (`stopped`). Since 2.3.1+wave.2 (the staging in strips, 2026-12-07) the pen
//!    coming back stops it too, as rule 2 holds for it (`pen_since_said`): the tip landing, or the
//!    pen near again before the cap; a pen held near since before the word, which only the cap let
//!    go, does not. And each cover read is written down with what was going on (`system_came`).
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
/// A finger counts as away this long after the last one lifted, or the system cancelled the touch
/// (ms; the module's notes, 4): the system decided its status bar 53 to 103 ms after a finger
/// landed at the top edge (nine of them, 2026-12-01), so after a finger that lifts at once, its
/// word may reach the core about 115 ms later. A tap's own flash is wanted after its lift and waits
/// FLASH_AFTER_MS for its burst anyway.
pub(crate) const FINGER_AWAY_MS: u32 = 300;
/// And this long after a touch with a contact in the right-edge band (ms): the system decided its
/// side menu 66 to 283 ms after the slide's first contact (eight of them), and a slower slide is
/// decided later still (once the strip has moved far enough), so this leaves room for one about
/// 1.7 times slower than the slowest seen.
pub(crate) const EDGE_AWAY_MS: u32 = 500;
/// A touch at the right edge or the top edge holds a flash past the cap while it is down, for this
/// long at most from its first finger down (ms; the module's notes, 4): a slide 1.7 times slower
/// than the slowest seen has been decided by then. A touch down longer is a hand resting there,
/// and the cap ends it as it ends any finger's.
pub(crate) const EDGE_DOWN_MS: u32 = EDGE_AWAY_MS;
/// A touch's holds (one at an edge while it is down, and those after a touch's end) outlast
/// HOVER_CAP_MS by this much at most (ms): a contact at the right edge from just before the cap,
/// down for EDGE_DOWN_MS and held EDGE_AWAY_MS after its lift. It counts from the cap, or from a
/// clean's first stop before the driver past it (`Flashes::stopped`), so a hand that keeps touching
/// cannot hold a flash for ever: that stop comes a staging after the bound from the cap at the
/// latest, so its holds let it go 2 x TOUCH_PAST_CAP_MS and a staging past the cap at the latest,
/// and its clean goes after its own staging.
pub(crate) const TOUCH_PAST_CAP_MS: u32 = EDGE_DOWN_MS + EDGE_AWAY_MS;
/// The right-edge band, in from the upright window's right edge, and the top edge's, down from its
/// top (mm): 60 pixels at 300 dpi. The side-menu slides' contacts were 8 to 38 pixels in (x 1882 to
/// 1912 of the Manta's 1920), and the status bars' fingers landed 3 to 17 pixels down.
pub(crate) const EDGE_BAND_MM: f32 = 5.08;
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
/// Hold lines for one flash, and for the whole run (a run of the test build used 384 of 400 in two
/// hours).
const HOLDS_NOTED_EACH: u8 = 3;
const HOLDS_NOTED: u32 = 1000;
/// Lines for what a sleep, a wake or the system's drawing let go, for the whole run.
const LET_GO_NOTED: u32 = 200;
/// Lines for the system's window coming over the app (`system_came`), for the whole run.
const COVERS_NOTED: u32 = 200;
/// A lift, a clean or a key of the side strip this recent is named in the said line and the cover
/// line (ms).
const NOTED_WITHIN_MS: u32 = 2000;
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
    /// since the last finger lifted, or the system cancelled the touch (ms); None while a finger is
    /// down, or for never (`Lifts`)
    pub finger_ms: Option<u32>,
    /// since a touch with a contact in the right-edge band last ended so (ms); None for never
    pub edge_ms: Option<u32>,
    /// since a touch with a contact at the top edge last ended so (ms), also while a later touch is
    /// down; None for never (`AtEdges::top_ms`)
    pub top_ms: Option<u32>,
    /// a finger is down, and the touch going on has had a contact in the right-edge band or at the
    /// top edge: since its first finger down (ms); None otherwise (`AtEdges::down_ms`)
    pub edge_down_ms: Option<u32>,
}

/// What holds a flash back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Hold {
    Touching,
    Near,
    /// the pen left this long ago (ms)
    Lifted(u32),
    Finger,
    /// a touch at the right edge or the top edge has been down this long (ms): the module's notes, 4
    EdgeDown(u32),
    /// the last finger lifted this long ago (ms): the module's notes, 4
    FingerLifted(u32),
    /// a touch with a contact in the right-edge band ended this long ago (ms)
    EdgeLifted(u32),
    /// a touch with a contact at the top edge ended this long ago (ms), and a later one is down
    TopLifted(u32),
}

impl Hold {
    /// The same hold whatever its number, for when the log hears of a change.
    fn kind(self) -> u8 {
        match self {
            Hold::Touching => 1,
            Hold::Near => 2,
            Hold::Lifted(_) => 3,
            Hold::Finger => 4,
            Hold::FingerLifted(_) => 5,
            Hold::EdgeLifted(_) => 6,
            Hold::EdgeDown(_) => 7,
            Hold::TopLifted(_) => 8,
        }
    }
    pub(crate) fn why(self) -> String {
        match self {
            Hold::Touching => "touching".to_string(),
            Hold::Near => "near".to_string(),
            Hold::Lifted(ms) => format!("lifted {ms} ms"),
            Hold::Finger => "finger".to_string(),
            Hold::EdgeDown(ms) => format!("finger down at the right edge or the top edge {ms} ms"),
            Hold::FingerLifted(ms) => format!("finger lifted {ms} ms"),
            Hold::EdgeLifted(ms) => format!("finger lifted at the right edge {ms} ms"),
            Hold::TopLifted(ms) => format!("finger lifted at the top edge {ms} ms"),
        }
    }
}

/// The gate (the module's notes, 2 and 4): what holds a flash back now, or None when it may go.
/// `waited_ms` is how long it has been held against the pen near or a finger: since its first word,
/// or since the pen's last touch when that is later (`Pending::waited`). HOVER_CAP_MS of it ends
/// those holds. A touch's holds (one at an edge while it is down, for EDGE_DOWN_MS at most, and
/// those after a touch's end) each end by themselves, so the cap does not end them:
/// TOUCH_PAST_CAP_MS past it does.
pub(crate) fn gate(pen: &PenNow, waited_ms: u32) -> Option<Hold> {
    if pen.touching {
        return Some(Hold::Touching);
    }
    // (a pen near says something all the time, so a pen gone for under PEN_AWAY_MS is capped with
    // it: else hovering would hold for ever)
    if waited_ms < HOVER_CAP_MS {
        if pen.near {
            return Some(Hold::Near);
        }
        if pen.finger {
            return Some(Hold::Finger);
        }
        if let Some(q) = pen.quiet_ms.filter(|&q| q < PEN_AWAY_MS) {
            return Some(Hold::Lifted(q));
        }
    }
    // (the cap ending a touch's holds would let a clean go in the middle of a slide begun just before
    // it, its contact still down or just lifted; a hand resting on the glass is one touch, older than
    // EDGE_DOWN_MS at an edge, so the cap ends it as `Finger` above; and the bound past the cap keeps
    // a hand that keeps touching from holding a flash for ever)
    if waited_ms >= HOVER_CAP_MS + TOUCH_PAST_CAP_MS {
        return None;
    }
    if let Some(d) = pen.edge_down_ms.filter(|&d| d < EDGE_DOWN_MS) {
        return Some(Hold::EdgeDown(d));
    }
    if let Some(e) = pen.edge_ms.filter(|&e| e < EDGE_AWAY_MS) {
        return Some(Hold::EdgeLifted(e));
    }
    if let Some(l) = pen.finger_ms.filter(|&l| l < FINGER_AWAY_MS) {
        return Some(Hold::FingerLifted(l));
    }
    // (the end of a touch at the top edge holds as the last lift does, also while a later touch is
    // down: the second look stops a clean for it, and past the cap a finger down holds nothing, so
    // the gate would say it again at once, a staging and the panel's record lost each time; with no
    // finger down the last lift is as recent, and is named)
    pen.top_ms.filter(|&t| t < FINGER_AWAY_MS).map(Hold::TopLifted)
}

/// When the last finger lifted and when the last touch at the right edge ended, for the gate's
/// holds after them, and the touches at the two edges where the system's slides start, for the
/// gate's holds while one is down and after one at the top edge, and the second look at a staged
/// clean (the module's notes, 4).
/// pens.rs keeps one with the times its records were read; a test walks one with times of its own.
/// A touch runs from its first finger down to its last lift or the system's cancel, and is the
/// right edge's (or the top edge's) when any contact of any of its records was in that band (one
/// that only moves there too: a slide's contact may land just short of it). Each time is the read
/// time of the record that set it, so they only ever move later, and a later touch elsewhere never
/// ends the right edge's hold sooner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Lifts {
    /// the touch going on has had a contact in the right-edge band, or at the top edge
    edge_touch: bool,
    top_touch: bool,
    /// when the last finger lifted, or the system cancelled the touch (now_ms), 0 for never
    lift_at: u32,
    /// when the last touch at the right edge ended so (now_ms), 0 for never; and at the top edge
    edge_at: u32,
    top_at: u32,
    /// when the touch going on, or the last, began (its first finger down; now_ms), 0 for not seen;
    /// and when the last touch at either edge began
    began_at: u32,
    at_edges_began: u32,
}

/// The touches at the two edges where the system's own slides start, as the second look at a staged
/// clean asks about them (`Flashes::finger_since_said`), and the gate (PenNow's `edge_down_ms` and
/// `top_ms`): the right-edge band (its side menu) and the top edge (its status bar), EDGE_BAND_MM
/// each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AtEdges {
    /// a finger is down, and the touch going on has had a contact at one of the two edges
    pub down: bool,
    /// since the last touch at either edge began (ms): its first finger down; None for not seen
    pub began_ms: Option<u32>,
    /// since a touch at the right edge last ended (ms), and one at the top edge; None for never
    pub right_ms: Option<u32>,
    pub top_ms: Option<u32>,
}

impl AtEdges {
    /// How long the touch going on at either edge has been down (ms), if one is: the gate's hold
    /// while it is (PenNow's `edge_down_ms`).
    pub(crate) fn down_ms(&self) -> Option<u32> {
        self.began_ms.filter(|_| self.down)
    }
}

impl Lifts {
    /// A touch record read at `now`: `first`, its first finger came down (TOUCH_DOWN); `edge` and
    /// `top`, a contact of it is in the right-edge band, or at the top edge; `ended`, the last
    /// finger lifted or the system cancelled it. (`now` is always the newest read time, so each
    /// time is kept as it comes: picking the later of two by the clock's half turn took one more
    /// than 24.8 days after the last for an older one, and left that hold off for as long again.)
    pub(crate) fn touch(&mut self, now: u32, first: bool, edge: bool, top: bool, ended: bool) {
        let now = now.max(1);
        if first {
            // (a touch at an edge that never had its end: over when the next one began)
            if std::mem::take(&mut self.edge_touch) {
                self.edge_at = now;
            }
            if std::mem::take(&mut self.top_touch) {
                self.top_at = now;
            }
            self.began_at = now;
        }
        self.edge_touch |= edge;
        self.top_touch |= top;
        if edge || top {
            self.at_edges_began = self.began_at;
        }
        if ended {
            self.lift_at = now;
            if std::mem::take(&mut self.edge_touch) {
                self.edge_at = now;
            }
            if std::mem::take(&mut self.top_touch) {
                self.top_at = now;
            }
        }
    }
    /// PenNow's `finger_ms` and `edge_ms` at `now`; `down`: a finger is down now. A time read a
    /// moment after `now` was taken is 0 ms ago; one from before the clock's last half turn (24.8
    /// days and more) is none, not a lift just now: no touch at the right edge for that long must
    /// not hold every flash to the cap.
    pub(crate) fn since(&self, now: u32, down: bool) -> (Option<u32>, Option<u32>) {
        (if down { None } else { ms_since(now, self.lift_at) }, ms_since(now, self.edge_at))
    }
    /// The touches at the two edges at `now` (`AtEdges`); `down`: a finger is down now.
    pub(crate) fn at_edges(&self, now: u32, down: bool) -> AtEdges {
        AtEdges {
            down: down && (self.edge_touch || self.top_touch),
            began_ms: ms_since(now, self.at_edges_began),
            right_ms: ms_since(now, self.edge_at),
            top_ms: ms_since(now, self.top_at),
        }
    }
    /// After a wake: a touch from before the sleep never gets its end, and is nobody's now.
    pub(crate) fn reset(&mut self) {
        self.edge_touch = false;
        self.top_touch = false;
    }
    /// When the last finger lifted (now_ms), and whether that touch was the right edge's (the
    /// cover line, `system_came`).
    pub(crate) fn last(&self) -> Option<(u32, bool)> {
        (self.lift_at != 0).then_some((self.lift_at, self.edge_at == self.lift_at))
    }
}

/// Since `at` (now_ms, 0 for never) at `now` (ms): a time read a moment after `now` was taken is 0
/// ms ago, and one from before the clock's last half turn is none (`Lifts::since`).
fn ms_since(now: u32, at: u32) -> Option<u32> {
    let ms = now.wrapping_sub(at) as i32;
    match at {
        0 => None,
        _ if ms >= 0 => Some(ms as u32),
        _ if ms > -1000 => Some(0),
        _ => None,
    }
}

/// `then` to `now` in ms over the clock's wrap, never less than 0 (a time read a moment before
/// `now` was may be a millisecond ahead of it).
fn ago(now: u32, then: u32) -> u32 {
    (now.wrapping_sub(then) as i32).max(0) as u32
}

/// A flash wanted and not yet said.
#[derive(Clone, Copy, Debug)]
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
    /// when its clean was first stopped before the driver past the cap (now_ms; `Flashes::stopped`),
    /// since rule 2's count last began: a tip's touch begins it again, and the next cap is a new one
    /// (`Flashes::poll`)
    stopped_at: Option<u32>,
}

impl Pending {
    fn new(now: u32, repair: u8) -> Pending {
        Pending { first_at: now, last_at: now, repair, held_at: None, held_by: 0, holds_noted: 0, stopped_at: None }
    }
    /// How long until the burst is over (ms): a repair has no burst to wait for.
    fn burst_left(&self, now: u32) -> u32 {
        if self.repair > 0 {
            0
        } else {
            FLASH_AFTER_MS.saturating_sub(ago(now, self.last_at))
        }
    }
    /// How long it has been held against the pen near or a finger (`gate`). From its first stop past
    /// the cap it counts on from the cap again: rule 2's holds stay ended, and TOUCH_PAST_CAP_MS of a
    /// touch's holds runs from the stop (`Flashes::stopped`).
    fn waited(&self, now: u32, pen: &PenNow) -> u32 {
        let since_word = ago(now, self.first_at);
        let since_word = self.stopped_at.map_or(since_word, |at| since_word.min(HOVER_CAP_MS.saturating_add(ago(now, at))));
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
    /// when a clean or the flash's word last went out (now_ms, 0 for never), and which (`went_out`)
    out_at: u32,
    out_what: &'static str,
    covers_noted: u32,
    /// lines for the log: the caller takes them
    pub notes: Vec<String>,
}

/// The word `poll` just gave: its line in the notes, its place in a row of repairs, the line's
/// end (the time, the hold, the last touch), the window it replaced, and the flash it was (put
/// back when the clean is stopped before the driver: `stopped`), when it was said and how long
/// the gate had held it by then (`Pending::waited`: the second look counts on from it).
#[derive(Debug)]
struct LastSaid {
    line: String,
    repair: u8,
    rest: String,
    before: Option<Window>,
    pending: Pending,
    at: u32,
    waited: u32,
}

/// What the said line adds of the fingers (the module's notes, 4): the last lift, when it was
/// lately, and whether that touch was the right edge's, or when the right edge's last ended.
fn lifts_noted(pen: &PenNow) -> String {
    let mut out = String::new();
    if let Some(l) = pen.finger_ms.filter(|&l| l < NOTED_WITHIN_MS) {
        out += &format!("; the last finger lifted {l} ms before{}", if pen.edge_ms == Some(l) { ", at the right edge" } else { "" });
    }
    if let Some(e) = pen.edge_ms.filter(|&e| e < NOTED_WITHIN_MS && pen.finger_ms != Some(e)) {
        out += &format!("; a touch at the right edge ended {e} ms before");
    }
    out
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
        let waited_now = p.waited(now, pen);
        // (a tip that touched since the stop began rule 2's count again: the wait is the touch's now,
        // and a stop past the next cap is that cap's first, which counts the bound from itself)
        if p.stopped_at.is_some_and(|at| waited_now < HOVER_CAP_MS.saturating_add(ago(now, at))) {
            p.stopped_at = None;
        }
        if let Some(hold) = gate(pen, waited_now) {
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
        let mut rest = format!("at {now} ms after waiting {waited} ms for the pen; last touch {touched}");
        rest += &lifts_noted(pen);
        // (only the cap opened the gate: what it let go, so a flash that met a finger shows why)
        if let Some(hold) = gate(pen, 0) {
            rest += &format!("; let go by the {HOVER_CAP_MS} ms cap ({})", hold.why());
        }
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
        self.last_said = Some(LastSaid { line, repair: p.repair, rest, before, pending: p, at: now, waited: waited_now });
        true
    }

    /// The word `poll` just gave, asked again once its region clean is staged, just before the
    /// driver's call (lib.rs, clean_due; the module's notes, 4): why it must not go now, when a
    /// touch at the right edge or the top edge (`edges`, where the system's side menu and status bar
    /// start) holds it as it would at the gate: one down there for less than EDGE_DOWN_MS (one that
    /// came down in the staging may be the start of either), or the end of one. A finger anywhere
    /// else is not asked: a region clean meets it without harm (the module's last note), and a clean
    /// stopped there costs the panel's record (screen.rs, `region_clean_with`), which live ink by the
    /// rule needs. The pen is asked apart (`pen_since_said`).
    ///
    /// The wait is the one the gate would count on after a stop now: `poll`'s, counted on through the
    /// staging (a tip that lands meanwhile does not count it again, and a hand resting at an edge,
    /// down longer than EDGE_DOWN_MS, holds nothing past the cap here either), but no more than
    /// HOVER_CAP_MS when this would be the first stop past the cap (`stopped`: it counts the bound
    /// from itself, so the gate holds for its touch however late past the cap the word was). Past
    /// TOUCH_PAST_CAP_MS from a first stop no touch stops it again, as no touch holds it at the gate,
    /// which would say it again at once.
    pub(crate) fn finger_since_said(&self, now: u32, edges: &AtEdges) -> Option<String> {
        let said = self.last_said.as_ref()?;
        let waited = said.waited.saturating_add(ago(now, said.at));
        let waited = if said.pending.stopped_at.is_none() { waited.min(HOVER_CAP_MS) } else { waited };
        let fingers = PenNow { edge_down_ms: edges.down_ms(), top_ms: edges.top_ms, edge_ms: edges.right_ms, ..PenNow::default() };
        gate(&fingers, waited).map(|hold| match hold {
            Hold::EdgeDown(_) => "a finger at the right edge or the top edge".to_string(),
            hold => hold.why(),
        })
    }

    /// The word `poll` just gave, asked after each strip of its region clean's staging and once it is
    /// staged (lib.rs, clean_due): why it must not go now, when the pen came back since (rule 2: a
    /// clean is due only while the pen is away). The gate's pen holds, with the gate's own wait
    /// (`Pending::waited`): the tip on the glass, and the pen near or gone under PEN_AWAY_MS while
    /// that wait is under HOVER_CAP_MS. So a pen held near since before the word, which only the cap
    /// let go, stops nothing, and the gate, which holds for whatever stopped it, never says it again
    /// at once; its tip landing does stop it. The fingers are `finger_since_said`'s.
    pub(crate) fn pen_since_said(&self, now: u32, pen: &PenNow) -> Option<String> {
        let said = self.last_said.as_ref()?;
        let pen = PenNow { touching: pen.touching, near: pen.near, quiet_ms: pen.quiet_ms, touch_ms: pen.touch_ms, ..PenNow::default() };
        gate(&pen, said.pending.waited(now, &pen)).map(|hold| format!("the pen came back ({})", hold.why()))
    }

    /// What `poll` just said went nowhere: the region clean was staged and stopped before the
    /// driver's call (lib.rs, clean_due; `why`, for the log), at `now`. The word is taken back: the
    /// window it replaced is back, it is not counted, its line says so, and the flash waits again
    /// as it was, with its first word and the time it was first held, for the gate's next opening
    /// (or the exposure, under the system's window: `exposed`). The touch at an edge that stopped
    /// it holds it at the gate as at the second look. Past the cap, the first stop counts the wait
    /// on from the cap again (`Pending::waited`): TOUCH_PAST_CAP_MS then runs from the stop, so that
    /// touch holds the flash to its own end also when the clean went late past the cap (an earlier
    /// touch's hold kept it till then). Only the first since rule 2's count last began (a tip's touch
    /// begins it again, and the next cap is a new one: `poll`): a hand that keeps touching cannot
    /// keep a flash stopped and held for ever.
    pub(crate) fn stopped(&mut self, now: u32, why: &str) {
        let Some(said) = self.last_said.take() else { return };
        self.window = said.before;
        self.said = self.said.saturating_sub(1);
        let what = if said.repair > 0 {
            format!("repair region clean ({} in a row) stopped before the driver ({why})", said.repair)
        } else {
            format!("a region clean stopped before the driver ({why})")
        };
        if let Some(line) = self.notes.iter_mut().rev().find(|l| **l == said.line) {
            *line = format!("display: {what} {}", said.rest);
        }
        let mut p = said.pending;
        p.held_at.get_or_insert(now);
        // (the hold that comes next is written down, as a new one)
        p.held_by = 0;
        if said.waited.saturating_add(ago(now, said.at)) >= HOVER_CAP_MS {
            p.stopped_at.get_or_insert(now);
        }
        self.pending = Some(match self.pending.take() {
            // (nothing wants a flash between the word and the driver's call; one that did would be
            // this one, from its first word)
            Some(mut newer) => {
                (newer.first_at, newer.stopped_at) = (p.first_at, p.stopped_at);
                newer
            }
            None => p,
        });
    }

    /// The system's window over the app is gone (lib.rs, panel_news, as the exposure is read): a
    /// flash the core wanted, held under it, starts its burst again from `now`, as the exposure's
    /// own (the module's notes, 4). It goes FLASH_AFTER_MS after the exposure's repaint, which
    /// wants one too (lib.rs, input_poll), under the gate and a cap counted afresh. Before, it went
    /// in the piece that read the exposure, while the system was taking its window away and before
    /// that repaint. A repair is never owed here (`stale_all` let it go).
    pub(crate) fn exposed(&mut self, now: u32) {
        let Some(p) = self.pending.as_mut().filter(|p| p.repair == 0) else { return };
        *p = Pending::new(now, 0);
        if self.let_go_noted < LET_GO_NOTED {
            self.let_go_noted += 1;
            self.notes.push(format!("display: the flash held under the system's window waits {FLASH_AFTER_MS} ms from the exposure"));
        }
    }

    /// A clean went to the driver, or the flash's word to the shell (lib.rs, clean_due), at `now`:
    /// the cover line says how long before the system's window came.
    pub(crate) fn went_out(&mut self, now: u32, what: &'static str) {
        (self.out_at, self.out_what) = (now.max(1), what);
    }

    /// The system's window came over the app (lib.rs, panel_news, as a cover is newly read), at
    /// `now`: one line for the first COVERS_NOTED of a run, with the last clean that went out, the
    /// flash waiting and what holds it, the last finger's lift (`last_lift`: when, and whether at the
    /// right edge) and the side strip's last key (`strip_at`, now_ms, 0 for never). A device check
    /// reads by it whether a clean met the system's drawing, and how close one came.
    pub(crate) fn system_came(&mut self, now: u32, pen: &PenNow, last_lift: Option<(u32, bool)>, strip_at: u32) {
        if self.covers_noted >= COVERS_NOTED {
            return;
        }
        self.covers_noted += 1;
        let lately = |at: u32| (at != 0).then(|| ago(now, at)).filter(|&ms| ms < NOTED_WITHIN_MS);
        let clean = match lately(self.out_at) {
            Some(ms) => format!("the last clean went out {ms} ms before ({})", self.out_what),
            None => format!("no clean in the last {NOTED_WITHIN_MS} ms"),
        };
        let waits = match self.pending.as_ref() {
            None => "nothing waits".to_string(),
            Some(p) if p.burst_left(now) > 0 => "a flash waits for its burst".to_string(),
            Some(p) => match gate(pen, p.waited(now, pen)) {
                Some(hold) => format!("a flash waits for the pen ({})", hold.why()),
                None => "a flash waits, held by nothing now".to_string(),
            },
        };
        let lift = match last_lift.and_then(|(at, edge)| lately(at).map(|ms| (ms, edge))) {
            _ if pen.finger => "a finger is down".to_string(),
            Some((ms, edge)) => format!("the last finger lifted {ms} ms before{}", if edge { ", at the right edge" } else { "" }),
            None => format!("no finger lifted in the last {NOTED_WITHIN_MS} ms"),
        };
        let strip = match lately(strip_at) {
            Some(ms) => format!("the side strip's last key came {ms} ms before"),
            None => format!("no side-strip key in the last {NOTED_WITHIN_MS} ms"),
        };
        self.notes.push(format!("display: the system's window came over the app: {clean}; {waits}; {lift}; {strip}"));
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
                // (a touch's hold runs to its own end, or to TOUCH_PAST_CAP_MS past the cap when
                // that comes sooner: `gate`; never a look every millisecond past the cap)
                let past_cap = (HOVER_CAP_MS + TOUCH_PAST_CAP_MS).saturating_sub(waited);
                // (no record comes when a hold after a lift runs out, nor when a touch at an edge
                // has been down EDGE_DOWN_MS: the loop looks again then, and the next poll names the
                // next hold, if any)
                match gate(pen, waited) {
                    Some(Hold::Touching) => {}
                    Some(Hold::Lifted(q)) => by(cap.min(PEN_AWAY_MS - q)),
                    Some(Hold::EdgeDown(d)) => by((EDGE_DOWN_MS - d).min(past_cap)),
                    Some(Hold::EdgeLifted(e)) => by((EDGE_AWAY_MS - e).min(past_cap)),
                    Some(Hold::FingerLifted(l)) | Some(Hold::TopLifted(l)) => by((FINGER_AWAY_MS - l).min(past_cap)),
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
    /// still goes out once the panel is the app's again, its burst started again at the exposure
    /// (`exposed`).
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
        PenNow { touching: true, near: false, finger: false, quiet_ms: Some(0), touch_ms: Some(0), ..PenNow::default() }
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
        for _ in 0..400 {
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

    // ---- not under the system's drawing (the module's notes, 4; port issue #10) ----

    /// The pen away, and the last finger lifted `ms` ago: elsewhere, or at the right edge.
    fn finger_lifted(ms: u32) -> PenNow {
        PenNow { finger_ms: Some(ms), ..away() }
    }
    fn edge_lifted(ms: u32) -> PenNow {
        PenNow { finger_ms: Some(ms), edge_ms: Some(ms), ..away() }
    }
    /// The pen away, and a finger down at the right edge (or the top edge) since `ms` ago.
    fn edge_down(ms: u32) -> PenNow {
        PenNow { finger: true, edge_down_ms: Some(ms), ..away() }
    }

    #[test]
    fn the_gate_holds_after_a_fingers_lift_and_longer_after_a_touch_at_the_right_edge_and_past_the_cap_to_a_bound() {
        // the last finger's lift, or the system's cancel: FINGER_AWAY_MS
        assert_eq!(gate(&finger_lifted(0), 0), Some(Hold::FingerLifted(0)));
        assert_eq!(gate(&finger_lifted(FINGER_AWAY_MS - 1), 0), Some(Hold::FingerLifted(FINGER_AWAY_MS - 1)));
        assert_eq!(gate(&finger_lifted(FINGER_AWAY_MS), 0), None);
        // a touch at the right edge: EDGE_AWAY_MS
        assert_eq!(gate(&edge_lifted(0), 0), Some(Hold::EdgeLifted(0)));
        assert_eq!(gate(&edge_lifted(EDGE_AWAY_MS - 1), 0), Some(Hold::EdgeLifted(EDGE_AWAY_MS - 1)));
        assert_eq!(gate(&edge_lifted(EDGE_AWAY_MS), 0), None);
        // a later touch elsewhere: the right edge's still holds and is named, then the lift's
        assert_eq!(gate(&PenNow { finger_ms: Some(10), edge_ms: Some(400), ..away() }, 0), Some(Hold::EdgeLifted(400)));
        assert_eq!(gate(&PenNow { finger_ms: Some(10), edge_ms: Some(EDGE_AWAY_MS), ..away() }, 0), Some(Hold::FingerLifted(10)));
        // the cap ends a finger down, and not a touch's holds: one at an edge while it is down, for
        // EDGE_DOWN_MS from its first down at most (a hand resting there is older), and those after
        // a touch's end; all of them end TOUCH_PAST_CAP_MS past it (a hand that keeps touching holds
        // no longer: port issue #10's verification); a touching pen holds whatever the wait
        let finger = PenNow { finger: true, ..away() };
        assert_eq!(gate(&finger, HOVER_CAP_MS - 1), Some(Hold::Finger));
        assert_eq!(gate(&finger, HOVER_CAP_MS), None);
        assert_eq!(gate(&edge_down(40), HOVER_CAP_MS - 1), Some(Hold::Finger));
        assert_eq!(gate(&edge_down(40), HOVER_CAP_MS), Some(Hold::EdgeDown(40)));
        assert_eq!(gate(&edge_down(EDGE_DOWN_MS - 1), HOVER_CAP_MS), Some(Hold::EdgeDown(EDGE_DOWN_MS - 1)));
        assert_eq!(gate(&edge_down(EDGE_DOWN_MS), HOVER_CAP_MS), None, "a hand resting at the edge");
        assert_eq!(gate(&edge_down(10), HOVER_CAP_MS + TOUCH_PAST_CAP_MS - 1), Some(Hold::EdgeDown(10)));
        assert_eq!(gate(&edge_down(10), HOVER_CAP_MS + TOUCH_PAST_CAP_MS), None);
        assert_eq!(gate(&finger_lifted(0), HOVER_CAP_MS), Some(Hold::FingerLifted(0)));
        assert_eq!(gate(&finger_lifted(0), HOVER_CAP_MS + TOUCH_PAST_CAP_MS - 1), Some(Hold::FingerLifted(0)));
        assert_eq!(gate(&finger_lifted(0), HOVER_CAP_MS + TOUCH_PAST_CAP_MS), None);
        assert_eq!(gate(&edge_lifted(0), HOVER_CAP_MS), Some(Hold::EdgeLifted(0)));
        assert_eq!(gate(&edge_lifted(0), HOVER_CAP_MS + TOUCH_PAST_CAP_MS - 1), Some(Hold::EdgeLifted(0)));
        assert_eq!(gate(&edge_lifted(0), HOVER_CAP_MS + TOUCH_PAST_CAP_MS), None);
        // (one contact at the right edge from just before the cap, down for all of EDGE_DOWN_MS and
        // held EDGE_AWAY_MS after its lift: the bound is that long)
        assert_eq!(TOUCH_PAST_CAP_MS, EDGE_DOWN_MS + EDGE_AWAY_MS);
        // past the cap: the lift's where the right edge's has run out; and near, a finger down and
        // the pen gone a moment hold nothing, so a touch's hold is named
        assert_eq!(gate(&PenNow { finger_ms: Some(10), edge_ms: Some(EDGE_AWAY_MS), ..away() }, HOVER_CAP_MS + 200), Some(Hold::FingerLifted(10)));
        let all = PenNow { near: true, finger: true, quiet_ms: Some(200), finger_ms: None, edge_ms: Some(40), ..away() };
        assert_eq!(gate(&all, HOVER_CAP_MS - 1), Some(Hold::Near));
        assert_eq!(gate(&all, HOVER_CAP_MS), Some(Hold::EdgeLifted(40)));
        assert_eq!(gate(&PenNow { edge_down_ms: Some(30), ..all }, HOVER_CAP_MS), Some(Hold::EdgeDown(30)), "the touch going on first");
        assert_eq!(gate(&PenNow { touching: true, ..edge_lifted(0) }, 10 * HOVER_CAP_MS), Some(Hold::Touching));
        // named first: near, a finger down, the pen gone a moment
        assert_eq!(gate(&PenNow { near: true, ..edge_lifted(0) }, 0), Some(Hold::Near));
        assert_eq!(gate(&PenNow { finger: true, finger_ms: None, ..edge_lifted(0) }, 0), Some(Hold::Finger));
        assert_eq!(gate(&PenNow { quiet_ms: Some(200), ..edge_lifted(0) }, 0), Some(Hold::Lifted(200)));
        // as the log has them
        assert_eq!(Hold::FingerLifted(42).why(), "finger lifted 42 ms");
        assert_eq!(Hold::EdgeLifted(7).why(), "finger lifted at the right edge 7 ms");
        assert_eq!(Hold::EdgeDown(70).why(), "finger down at the right edge or the top edge 70 ms");
        // the owner's numbers stand
        assert_eq!((FLASH_AFTER_MS, PEN_AWAY_MS, HOVER_CAP_MS, REPAIRS_IN_A_ROW), (300, 1000, 5000, 1));
    }

    #[test]
    fn a_touchs_end_and_the_right_edges_only_ever_move_later() {
        let mut l = Lifts::default();
        assert_eq!((l.since(1000, false), l.last()), ((None, None), None), "no touch yet");
        // a touch elsewhere: nothing while it is down, then from its lift
        l.touch(900, true, false, false, false);
        l.touch(950, false, false, false, false);
        assert_eq!(l.since(960, true), (None, None));
        l.touch(1000, false, false, false, true);
        assert_eq!(l.since(1000, false), (Some(0), None));
        assert_eq!(l.since(1299, false), (Some(299), None));
        // one with a contact in the band, also one that only moved there: both from its end
        l.touch(2000, true, false, false, false);
        l.touch(2050, false, true, false, false);
        l.touch(2080, false, false, false, false);
        l.touch(2100, false, false, false, true);
        assert_eq!(l.since(2101, false), (Some(1), Some(1)));
        assert_eq!(l.last(), Some((2100, true)));
        // a touch elsewhere after it: the lift's time moves on, and the right edge's hold does not
        // end any sooner
        l.touch(2200, true, false, false, false);
        l.touch(2300, false, false, false, true);
        assert_eq!(l.since(2301, false), (Some(1), Some(201)));
        assert_eq!(l.last(), Some((2300, false)));
        // the system's cancel ends a touch as its last lift does
        l.touch(3000, true, true, false, false);
        l.touch(3010, false, false, false, true);
        assert_eq!(l.since(3010, false), (Some(0), Some(0)));
        // a touch at the right edge that never had its end is over when the next one begins
        l.touch(4000, true, true, false, false);
        l.touch(4500, true, false, false, false);
        assert_eq!(l.since(4600, true), (None, Some(100)));
        l.touch(4600, false, false, false, true);
        // after a wake, a touch from before the sleep is no touch at the right edge
        l.touch(5000, true, true, false, false);
        l.reset();
        l.touch(5100, false, false, false, true);
        assert_eq!(l.since(5100, false), (Some(0), Some(600)));
        // a record read a moment after `now` was taken is now; one from before the clock's last
        // half turn is none (a right edge untouched for 25 days must not hold every flash)
        assert_eq!(l.since(5099, false), (Some(0), Some(599)));
        assert_eq!(l.since(5100u32.wrapping_add(1 << 31), false), (None, None));
        // over the clock's wrap, and its 0 kept as a time
        let mut l = Lifts::default();
        l.touch(u32::MAX - 5, true, true, false, false);
        l.touch(u32::MAX - 1, false, false, false, true);
        assert_eq!(l.since(3, false), (Some(5), Some(5)));
        l.touch(0, true, false, false, false);
        l.touch(0, false, false, false, true);
        assert_eq!(l.since(2, false), (Some(1), Some(4)));
    }

    #[test]
    fn a_touch_more_than_half_the_clocks_turn_after_the_last_is_written_down() {
        // (the later of two times was once picked by the clock's half turn, so a time 24.8 days or
        // more after the one before lost to it: no hold for as long again)
        let day = 86_400_000u32;
        // a slide's contact at the right edge 25 days after the last touch at the right edge, in one
        // run of the core: its end holds, and its lift is the last
        let mut l = Lifts::default();
        l.touch(1000, true, true, false, false);
        l.touch(1100, false, false, false, true);
        let later = 1100u32.wrapping_add(25 * day);
        assert!(later.wrapping_sub(1100) > 1 << 31);
        l.touch(later, true, true, false, false);
        l.touch(later + 50, false, false, false, true);
        assert_eq!(l.since(later + 60, false), (Some(10), Some(10)));
        assert_eq!(l.last(), Some((later + 50, true)));
        assert_eq!(l.at_edges(later + 60, false).right_ms, Some(10));
        // taps elsewhere every day meanwhile, and none at the right edge: the same
        let mut l = Lifts::default();
        l.touch(1000, true, true, false, false);
        l.touch(1100, false, false, false, true);
        for d in 1..25 {
            l.touch(1100 + d * day, true, false, false, false);
            l.touch(1100 + d * day + 20, false, false, false, true);
        }
        l.touch(later, true, true, false, false);
        l.touch(later + 50, false, false, false, true);
        assert_eq!(l.since(later + 60, false), (Some(10), Some(10)));
        // and no lift at all for that long: the lift's hold is back too
        let mut l = Lifts::default();
        l.touch(1000, true, false, false, false);
        l.touch(1100, false, false, false, true);
        l.touch(later, true, false, true, false);
        l.touch(later + 50, false, false, false, true);
        assert_eq!(l.since(later + 60, false), (Some(10), None));
        assert_eq!(l.at_edges(later + 60, false).top_ms, Some(10));
    }

    #[test]
    fn the_touches_at_the_two_edges_where_the_systems_slides_start() {
        let mut l = Lifts::default();
        assert_eq!(l.at_edges(1000, false), AtEdges::default(), "no touch yet");
        // a touch elsewhere is none of them
        l.touch(1000, true, false, false, false);
        assert_eq!(l.at_edges(1010, true), AtEdges::default());
        l.touch(1050, false, false, false, true);
        assert_eq!(l.at_edges(1060, false), AtEdges::default());
        // a finger landing at the top edge: down, from its first down; then from its end
        l.touch(2000, true, false, true, false);
        assert_eq!(l.at_edges(2030, true), AtEdges { down: true, began_ms: Some(30), right_ms: None, top_ms: None });
        l.touch(2040, false, false, false, true);
        assert_eq!(l.at_edges(2050, false), AtEdges { down: false, began_ms: Some(50), right_ms: None, top_ms: Some(10) });
        // one that only moves into the right-edge band: from its own first down, not from the move
        l.touch(3000, true, false, false, false);
        l.touch(3080, false, true, false, false);
        assert_eq!(l.at_edges(3100, true), AtEdges { down: true, began_ms: Some(100), right_ms: None, top_ms: Some(1060) });
        l.touch(3120, false, false, false, true);
        assert_eq!(l.at_edges(3130, false), AtEdges { down: false, began_ms: Some(130), right_ms: Some(10), top_ms: Some(1090) });
        // a touch elsewhere after them: a finger down there is none of them, and their times stay
        l.touch(4000, true, false, false, false);
        assert_eq!(l.at_edges(4010, true), AtEdges { down: false, began_ms: Some(1010), right_ms: Some(890), top_ms: Some(1970) });
        l.touch(4020, false, false, false, true);
        // any end ends one (the last lift's, or the system's cancel); after a wake, a touch from
        // before the sleep is none of them
        l.touch(5000, true, false, true, false);
        l.touch(5010, false, false, false, true);
        assert_eq!(l.at_edges(5010, false).top_ms, Some(0));
        l.touch(6000, true, true, true, false);
        l.reset();
        assert!(!l.at_edges(6010, true).down);
    }

    #[test]
    fn a_flash_held_after_a_lift_looks_again_when_that_hold_ends() {
        let mut f = Flashes::default();
        let t = 9_000;
        f.want(t);
        let at = t + FLASH_AFTER_MS;
        assert!(!f.poll(at, &finger_lifted(100), false));
        assert_eq!(f.wake_in(at, &finger_lifted(100), false), Some(FINGER_AWAY_MS - 100));
        assert_eq!(f.wake_in(at, &edge_lifted(100), false), Some(EDGE_AWAY_MS - 100));
        // the right edge's after a later lift elsewhere: when the right edge's ends (the next poll
        // names what is left: nothing here)
        assert_eq!(f.wake_in(at, &PenNow { finger_ms: Some(10), edge_ms: Some(450), ..away() }, false), Some(EDGE_AWAY_MS - 450));
        // the pen gone a moment and a lift at the edge: the pen's first
        assert_eq!(f.wake_in(at, &PenNow { quiet_ms: Some(900), ..edge_lifted(10) }, false), Some(PEN_AWAY_MS - 900));
        // at its own end, also past the cap, or TOUCH_PAST_CAP_MS past the cap when that is sooner;
        // and past that, due (never a look every millisecond); a touch at an edge while it is down,
        // when it has been down EDGE_DOWN_MS
        assert_eq!(f.wake_in(t + HOVER_CAP_MS - 20, &edge_lifted(0), false), Some(EDGE_AWAY_MS));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS + 100, &edge_lifted(50), false), Some(EDGE_AWAY_MS - 50));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS + 800, &edge_lifted(0), false), Some(TOUCH_PAST_CAP_MS - 800));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS + 100, &finger_lifted(0), false), Some(FINGER_AWAY_MS));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS + 900, &finger_lifted(0), false), Some(TOUCH_PAST_CAP_MS - 900));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS + TOUCH_PAST_CAP_MS, &finger_lifted(0), false), Some(1));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS - 20, &edge_down(100), false), Some(20), "a finger down: the cap");
        assert_eq!(f.wake_in(t + HOVER_CAP_MS, &edge_down(100), false), Some(EDGE_DOWN_MS - 100));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS + 900, &edge_down(100), false), Some(TOUCH_PAST_CAP_MS - 900));
        assert_eq!(f.wake_in(t + HOVER_CAP_MS, &edge_down(EDGE_DOWN_MS), false), Some(1), "a hand resting at the edge");
        // looked at again when it ends, it goes, and its line names the lift
        assert!(!f.poll(at + 399, &edge_lifted(499), false));
        assert!(f.poll(at + 400, &edge_lifted(500), false));
        assert_eq!(
            f.notes.last().unwrap(),
            &format!("display: a flash said at {} ms after waiting 400 ms for the pen; last touch 60000 ms ago; the last finger lifted 500 ms before, at the right edge", at + 400)
        );
    }

    #[test]
    fn a_flash_the_cap_lets_go_says_what_still_held_it() {
        let mut f = Flashes::default();
        let t = 11_000;
        f.want(t);
        let finger = PenNow { finger: true, ..away() };
        assert!(!f.poll(t + FLASH_AFTER_MS, &finger, false));
        assert!(f.poll(t + HOVER_CAP_MS, &finger, false));
        assert_eq!(
            f.notes.last().unwrap(),
            &format!("display: a flash said at {} ms after waiting {} ms for the pen; last touch 60000 ms ago; let go by the 5000 ms cap (finger)", t + HOVER_CAP_MS, HOVER_CAP_MS - FLASH_AFTER_MS)
        );
        // a hold after a lift is not the cap's to end (a slide's first contact lifting just before
        // the cap: port issue #10's review): it holds past it, by TOUCH_PAST_CAP_MS at most, so lifts
        // that keep coming are let go there, with the lift named
        f.want(t + 10_000);
        let at_cap = t + 10_000 + HOVER_CAP_MS;
        assert!(!f.poll(at_cap, &edge_lifted(30), false));
        assert_eq!(f.notes.last().unwrap(), "display: a flash waits for the pen (finger lifted at the right edge 30 ms)");
        assert!(!f.poll(at_cap + TOUCH_PAST_CAP_MS - 1, &edge_lifted(30), false));
        assert!(f.poll(at_cap + TOUCH_PAST_CAP_MS, &edge_lifted(30), false));
        assert_eq!(
            f.notes.last().unwrap(),
            &format!(
                "display: a flash said at {} ms after waiting {TOUCH_PAST_CAP_MS} ms for the pen; last touch 60000 ms ago; the last finger lifted 30 ms before, at the right edge; let go by the 5000 ms cap (finger lifted at the right edge 30 ms)",
                at_cap + TOUCH_PAST_CAP_MS
            )
        );
        // a slide's contact down across the cap: held while it is down, and the cap named only when
        // its bound let the flash go
        f.want(t + 20_000);
        let at_cap = t + 20_000 + HOVER_CAP_MS;
        assert!(!f.poll(at_cap, &edge_down(40), false));
        assert_eq!(f.notes.last().unwrap(), "display: a flash waits for the pen (finger down at the right edge or the top edge 40 ms)");
        assert!(!f.poll(at_cap + 100, &edge_lifted(0), false));
        assert_eq!(f.notes.last().unwrap(), "display: a flash waits for the pen (finger lifted at the right edge 0 ms)");
        assert!(f.poll(at_cap + 100 + EDGE_AWAY_MS, &edge_lifted(EDGE_AWAY_MS), false));
        assert!(!f.notes.last().unwrap().contains("cap"), "{:?}", f.notes);
        // one lift before the cap: held to its own end, past the cap, and gone then with no word of
        // the cap
        f.want(t + 30_000);
        let at_cap = t + 30_000 + HOVER_CAP_MS;
        assert!(!f.poll(at_cap, &edge_lifted(30), false));
        assert!(!f.poll(at_cap + 469, &edge_lifted(499), false));
        assert!(f.poll(at_cap + 470, &edge_lifted(500), false));
        assert!(!f.notes.last().unwrap().contains("cap"), "{:?}", f.notes);
    }

    /// Port issue #10's slide (2026-12-01 12:23:21), as the system's log and Grimoire's have it, in
    /// ms from P, the gate's opening that day (now_ms 520414776, 107 ms before the system decided on
    /// its side menu). The flash was wanted at P-331 (its burst over at P-31). The slide's first
    /// contact landed at the right edge (x 1912) at P-119 and lifted at P-1; the second (x 1884) came
    /// down at P+23 and lifted at P+76. The launcher's broadcast reached the shell at P+111 (13 ms
    /// after that day's clean left the driver) and its cover at P+112, which the core read at about
    /// P+122. The pen was away, its last touch 124434 ms before P. Each record is read 1 ms after it
    /// happened and the gate asked every millisecond until the cover; `holds` false is the gate
    /// through 2.3.0-beta.2+nomad.1, which knew no lifts. (When it was said, if it was; the
    /// flashes.)
    fn issue_10(holds: bool) -> (Option<u32>, Flashes) {
        const P: u32 = 520_414_776;
        // (read at, from P; x; its first finger down; its end)
        let records = [(-118, 1912.0, true, false), (0, 1912.0, false, true), (24, 1884.0, true, false), (77, 1884.0, false, true)];
        let band = |x: f32| x >= 1920.0 - (EDGE_BAND_MM * 300.0 / 25.4).round();
        let mut f = Flashes::default();
        let mut l = Lifts::default();
        let mut down = false;
        f.want(P - 331);
        for ms in -331..122 {
            let now = P.wrapping_add_signed(ms);
            for &(at, x, first, ended) in &records {
                if at == ms {
                    l.touch(now, first, band(x), false, ended);
                    down = !ended;
                }
            }
            let (finger_ms, edge_ms) = l.since(now, down);
            let gone = 124_434u32.wrapping_add_signed(ms);
            let pen = PenNow {
                finger: down,
                quiet_ms: Some(gone),
                touch_ms: Some(gone),
                finger_ms: finger_ms.filter(|_| holds),
                edge_ms: edge_ms.filter(|_| holds),
                ..PenNow::default()
            };
            if f.poll(now, &pen, false) {
                // (the display lab's region clean: lib.rs, clean_due)
                f.not_a_flash();
                return (Some(now), f);
            }
        }
        (None, f)
    }

    #[test]
    fn issue_10_the_gate_said_the_clean_at_the_slides_first_lift_and_now_holds_it_past_the_cover() {
        const P: u32 = 520_414_776;
        // through 2.3.0-beta.2+nomad.1, as its log has it, word for word: one flash, held by the
        // first contact and let go at its lift (the said line is written after the clean's staging
        // and the driver's call, so the log's clock has it 98 ms later)
        let (said, f) = issue_10(false);
        assert_eq!(said, Some(P));
        assert_eq!(
            f.notes,
            [
                "display: a flash waits for the pen (finger)",
                "display: a region clean said, no flash at 520414776 ms after waiting 31 ms for the pen; last touch 124434 ms ago",
            ]
        );
        // now: nothing before the system's cover is read
        let (said, mut f) = issue_10(true);
        assert_eq!(said, None);
        assert_eq!(
            f.notes,
            [
                "display: a flash waits for the pen (finger)",
                "display: a flash waits for the pen (finger lifted at the right edge 0 ms)",
                "display: a flash waits for the pen (finger)",
            ]
        );
        // the cover read (P+122), with the side strip's key 310 read at P-45: its line, and the
        // flash stays under the window
        f.notes.clear();
        let at_cover = PenNow { quiet_ms: Some(124_556), touch_ms: Some(124_556), finger_ms: Some(45), edge_ms: Some(45), ..PenNow::default() };
        f.system_came(P + 122, &at_cover, Some((P + 77, true)), P - 45);
        assert_eq!(
            f.notes,
            ["display: the system's window came over the app: no clean in the last 2000 ms; a flash waits for the pen (finger lifted at the right edge 45 ms); the last finger lifted 45 ms before, at the right edge; the side strip's last key came 167 ms before"]
        );
        f.stale_all();
        assert!(f.pending.is_some());
        // gone at P+1500 (the focus back): its burst starts again there, and it goes once, 300 ms on
        f.exposed(P + 1500);
        let later = |ms: u32| PenNow { quiet_ms: Some(124_434 + ms), touch_ms: Some(124_434 + ms), finger_ms: Some(ms - 77), edge_ms: Some(ms - 77), ..PenNow::default() };
        assert!(!f.poll(P + 1500 + FLASH_AFTER_MS - 1, &later(1500 + FLASH_AFTER_MS - 1), false));
        assert!(f.poll(P + 1500 + FLASH_AFTER_MS, &later(1500 + FLASH_AFTER_MS), false));
        assert!(f.notes.last().unwrap().starts_with(&format!("display: a flash said at {} ms after waiting 0 ms for the pen", P + 1800)), "{:?}", f.notes);
        assert_eq!(f.said, 1);
    }

    /// One of the system's slides of 2026-12-01 with Grimoire in front and its lines in the log
    /// (port issue #10's evidence), in ms from the system's decision: each contact's x, down and up
    /// (an up the log did not keep is taken 1 ms after its down, the worst case; i32::MAX: none
    /// before the cover), the slide's own first contact (10:25:50 began with a swipe the system did
    /// not take), and when the core read the system's cover: the shell's cover line, 10 ms on, or
    /// for two fingers from the top the shell's own cover, which comes with the touch's cancel.
    struct Slide {
        name: &'static str,
        side_menu: bool,
        contacts: &'static [(f32, i32, i32)],
        first: i32,
        cover: i32,
        shell_cover: bool,
    }

    const SLIDES: [Slide; 14] = [
        Slide { name: "10:25:42 side menu", side_menu: true, contacts: &[(1910.0, -219, -218)], first: -219, cover: 14, shell_cover: false },
        Slide { name: "10:25:50 side menu", side_menu: true, contacts: &[(1915.0, -1504, -1503), (1885.0, -1466, -1465), (1882.0, -66, -65)], first: -66, cover: 14, shell_cover: false },
        Slide { name: "10:26:10 side menu", side_menu: true, contacts: &[(1902.0, -275, -274)], first: -275, cover: 14, shell_cover: false },
        Slide { name: "12:22:22 side menu", side_menu: true, contacts: &[(1912.0, -283, -179)], first: -283, cover: 15, shell_cover: false },
        Slide { name: "12:23:21 side menu", side_menu: true, contacts: &[(1912.0, -226, -108), (1884.0, -84, -31)], first: -226, cover: 15, shell_cover: false },
        Slide { name: "08:32:28 status bar", side_menu: false, contacts: &[(1329.0, -103, -102)], first: -103, cover: 12, shell_cover: false },
        Slide { name: "10:17:15 status bar", side_menu: false, contacts: &[(1673.0, -63, -62)], first: -63, cover: 14, shell_cover: false },
        Slide { name: "11:07:25 status bar", side_menu: false, contacts: &[(1215.0, -77, -76)], first: -77, cover: 14, shell_cover: false },
        Slide { name: "12:09:12 status bar", side_menu: false, contacts: &[(1377.0, -53, -52)], first: -53, cover: 14, shell_cover: false },
        Slide { name: "12:09:28 status bar", side_menu: false, contacts: &[(1342.0, -79, -78)], first: -79, cover: 13, shell_cover: false },
        Slide { name: "12:09:39 status bar", side_menu: false, contacts: &[(1535.0, -89, -88)], first: -89, cover: 13, shell_cover: false },
        Slide { name: "12:09:41 status bar", side_menu: false, contacts: &[(1500.0, -92, -91)], first: -92, cover: 14, shell_cover: false },
        Slide { name: "10:51:54 two fingers", side_menu: false, contacts: &[(1808.0, -78, i32::MAX)], first: -78, cover: -76, shell_cover: true },
        Slide { name: "11:31:51 two fingers", side_menu: false, contacts: &[(1052.0, -86, i32::MAX)], first: -86, cover: -84, shell_cover: true },
    ];

    /// A flash wanted at `want` (ms from the decision) through slide `s`: each record read 1 ms after
    /// it happened, the gate asked every millisecond until the cover is read, the pen long away.
    /// `lifts`: the gate knows the lifts (else only a finger down, as through 2.3.0-beta.2+nomad.1);
    /// `edge`: and the right edge's. (When it was said, if it was before the cover; and what was
    /// left of the holds after the lifts when the cover was read.)
    fn walk(s: &Slide, want: i32, lifts: bool, edge: bool) -> (Option<i32>, i32) {
        let at = |ms: i32| 10_000_000u32.wrapping_add_signed(ms);
        let band = |x: f32| x >= 1920.0 - (EDGE_BAND_MM * 300.0 / 25.4).round();
        let mut f = Flashes::default();
        let mut l = Lifts::default();
        let mut down = false;
        let mut said = None;
        for ms in want.min(s.contacts[0].1)..s.cover {
            for &(x, d, u) in s.contacts {
                if ms == d + 1 {
                    l.touch(at(ms), true, band(x), false, false);
                    down = true;
                }
                if u != i32::MAX && ms == u + 1 {
                    l.touch(at(ms), false, band(x), false, true);
                    down = false;
                }
            }
            if ms == want {
                f.want(at(ms));
            }
            let (finger_ms, edge_ms) = l.since(at(ms), down);
            let pen = PenNow {
                finger: down,
                quiet_ms: Some(60_000),
                touch_ms: Some(60_000),
                finger_ms: finger_ms.filter(|_| lifts),
                edge_ms: edge_ms.filter(|_| lifts && edge),
                ..PenNow::default()
            };
            if said.is_none() && f.poll(at(ms), &pen, false) {
                said = Some(ms);
            }
        }
        if s.shell_cover {
            l.touch(at(s.cover), false, false, false, true);
            down = false;
        }
        let (finger_ms, edge_ms) = l.since(at(s.cover), down);
        let left = |hold: u32, since: Option<u32>| since.map_or(0, |ms| hold as i32 - ms as i32);
        (said, left(FINGER_AWAY_MS, finger_ms).max(if edge { left(EDGE_AWAY_MS, edge_ms) } else { 0 }))
    }

    #[test]
    fn todays_slides_get_no_clean_from_their_first_contact_to_their_cover() {
        // (from the read of the slide's first contact to the read of its cover: what no hold can
        // reach is a clean said before the core heard of the slide at all)
        let under = |s: &Slide, said: Option<i32>| said.is_some_and(|t| t > s.first && t < s.cover);
        let mut unguarded = Vec::new();
        for s in &SLIDES {
            // with the holds: never, wherever in the 2.5 s before the decision the flash was wanted
            for want in -2500..=0 {
                let (said, _) = walk(s, want, true, true);
                assert!(!under(s, said), "{}: wanted at {want}, said at {said:?}", s.name);
            }
            // through 2.3.0-beta.2+nomad.1: a flash wanted at the wrong moment went out under it
            if (-2500..=0).step_by(5).any(|want| under(s, walk(s, want, false, false).0)) {
                unguarded.push(s.name);
            }
        }
        // only the two-finger pulls were safe, by the shell's own cover
        let others: Vec<&str> = SLIDES.iter().filter(|s| !s.shell_cover).map(|s| s.name).collect();
        assert_eq!(unguarded, others);
        // what was left of the holds when the cover was read: the smallest margins, side menus
        // (10:26:10) and one-finger status bars (08:32:28)
        let least = |side: bool, edge: bool| SLIDES.iter().filter(|s| s.side_menu == side && !s.shell_cover).map(|s| walk(s, 1, true, edge).1).min();
        assert_eq!((least(true, true), least(false, true)), (Some(213), Some(187)));
        // the lift's hold alone kept today's side menus too, but 10:26:10 by 13 ms
        assert_eq!(least(true, false), Some(13));
    }

    #[test]
    fn the_exposure_starts_the_burst_of_a_flash_held_under_the_systems_window_again() {
        let t = 20_000;
        let finger = PenNow { finger: true, ..away() };
        // wanted, the system's window over the app for 10 s (no round while it is there: lib.rs,
        // panel_ours), then gone
        let mut f = Flashes::default();
        f.want(t);
        f.stale_all();
        f.exposed(t + 10_000);
        assert_eq!(f.notes, ["display: the flash held under the system's window waits 300 ms from the exposure"]);
        assert!(!f.poll(t + 10_000 + FLASH_AFTER_MS - 1, &away(), false), "its burst again");
        assert!(f.poll(t + 10_000 + FLASH_AFTER_MS, &away(), false));
        // under a cap counted afresh: a finger on the glass then holds it, where its first word
        // 10 s back let it go under the finger (as the exposure's repaint's word alone does)
        let mut f = Flashes::default();
        f.want(t);
        f.stale_all();
        f.exposed(t + 10_000);
        f.want(t + 10_020);
        assert!(!f.poll(t + 10_400, &finger, false));
        let mut before = Flashes::default();
        before.want(t);
        before.stale_all();
        before.want(t + 10_020);
        assert!(before.poll(t + 10_400, &finger, false), "without the restart: let go by the cap under the finger");
        // nothing waiting: nothing wanted, and no line
        let mut f = Flashes::default();
        f.exposed(t);
        assert!(f.notes.is_empty() && f.wake_in(t, &away(), false).is_none());
        // a repair owed is not the core's flash: left as it is
        let mut f = Flashes::default();
        let said = say_one(&mut f, t);
        f.writing(said + 10, false);
        assert!(!f.poll(said + FLASH_SURE_MS + 1, &touching(), false));
        f.notes.clear();
        f.exposed(said + FLASH_SURE_MS + 5);
        assert!(f.notes.is_empty());
        assert!(f.pending.as_ref().is_some_and(|p| p.repair == 1 && p.first_at == said + FLASH_SURE_MS + 1));
    }

    #[test]
    fn a_clean_stopped_before_the_driver_waits_again_as_it_was() {
        let t = 30_000;
        let down = PenNow { finger: true, ..away() };
        let mut f = Flashes::default();
        // an earlier flash's window, still open: the stop leaves it as it was
        let flashed = say_one(&mut f, t);
        f.writing(flashed + 100, true);
        let window = f.window.clone();
        // the core's next word, held by a finger, said 300 ms after its lift
        f.want(t + 1000);
        assert!(!f.poll(t + 1300, &down, false));
        let said = t + 2000;
        assert!(f.poll(said, &finger_lifted(FINGER_AWAY_MS), false));
        assert_eq!(f.said, 2);
        // asked again once staged: a finger at the right edge or the top edge that came down
        // meanwhile holds it, and so does the end of a touch there; a finger anywhere else, which
        // `AtEdges` leaves out, does not (the pen is not asked at all)
        let came = AtEdges { down: true, began_ms: Some(40), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(said + 80, &came).as_deref(), Some("a finger at the right edge or the top edge"));
        let right = AtEdges { began_ms: Some(50), right_ms: Some(3), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(said + 80, &right).as_deref(), Some("finger lifted at the right edge 3 ms"));
        let top = AtEdges { began_ms: Some(50), top_ms: Some(3), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(said + 80, &top).as_deref(), Some("finger lifted at the top edge 3 ms"));
        let long_ago = AtEdges { began_ms: Some(5000), right_ms: Some(EDGE_AWAY_MS), top_ms: Some(FINGER_AWAY_MS), down: false };
        for edges in [AtEdges::default(), long_ago] {
            assert_eq!(f.finger_since_said(said + 80, &edges), None, "{edges:?}");
        }
        f.stopped(said + 80, "a finger at the right edge or the top edge");
        assert_eq!(f.said, 1);
        assert_eq!(f.window, window, "the earlier flash's window is back");
        assert_eq!(
            f.notes.last().unwrap(),
            &format!("display: a region clean stopped before the driver (a finger at the right edge or the top edge) at {said} ms after waiting 700 ms for the pen; last touch 60000 ms ago; the last finger lifted 300 ms before")
        );
        // it waits again from its first word (the cap counts from it) and its hold's start
        assert!(!f.poll(said + 100, &down, false));
        assert_eq!(f.notes.last().unwrap(), "display: a flash waits for the pen (finger)");
        assert!(!f.poll(said + 200 + FINGER_AWAY_MS - 1, &finger_lifted(FINGER_AWAY_MS - 1), false));
        assert!(f.poll(said + 200 + FINGER_AWAY_MS, &finger_lifted(FINGER_AWAY_MS), false));
        assert!(
            f.notes.last().unwrap().starts_with(&format!("display: a flash said at {} ms after waiting {} ms for the pen", said + 200 + FINGER_AWAY_MS, said + 200 + FINGER_AWAY_MS - (t + 1300))),
            "{:?}",
            f.notes
        );
        // the cap: a hand resting at an edge since before the word cannot keep a clean staged and
        // stopped for ever: the second look counts on from the gate's wait, and a touch down there
        // for EDGE_DOWN_MS and more holds nothing past the cap (port issue #10's review: it took the
        // pen as it was then, so a tip that landed in the staging counted the wait again, and the
        // hold the cap had let go stopped the clean)
        f.want(t + 10_000);
        let at_cap = t + 10_000 + HOVER_CAP_MS;
        assert!(f.poll(at_cap, &down, false), "the gate's cap");
        let resting = AtEdges { down: true, began_ms: Some(HOVER_CAP_MS + 2000), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(at_cap + 80, &resting), None, "and the second look's");
        // its end in the staging holds as at the gate; and however late past the cap the clean was
        // let go, a first stop there counts the bound from itself (`stopped`), so it is asked as the
        // gate would ask it after that stop (port issue #10's second verification: TOUCH_PAST_CAP_MS
        // past the cap, the second look let the clean go into a slide begun in its staging)
        let ended = AtEdges { down: false, began_ms: Some(HOVER_CAP_MS + 2000), right_ms: Some(10), top_ms: None };
        for look in [80, TOUCH_PAST_CAP_MS, 3 * TOUCH_PAST_CAP_MS] {
            assert_eq!(f.finger_since_said(at_cap + look, &ended).as_deref(), Some("finger lifted at the right edge 10 ms"), "{look}");
        }
        // a touch at an edge down for less than EDGE_DOWN_MS may be a slide's start: it holds
        let fresh = AtEdges { down: true, began_ms: Some(30), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(at_cap + 80, &fresh).as_deref(), Some("a finger at the right edge or the top edge"));
        let young = AtEdges { down: true, began_ms: Some(EDGE_DOWN_MS - 1), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(at_cap + 80, &young).as_deref(), Some("a finger at the right edge or the top edge"));
        let rested = AtEdges { down: true, began_ms: Some(EDGE_DOWN_MS), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(at_cap + 80, &rested), None);
        let tapped = AtEdges { down: false, began_ms: Some(30), top_ms: Some(5), right_ms: None };
        assert_eq!(f.finger_since_said(at_cap + EDGE_AWAY_MS, &tapped).as_deref(), Some("finger lifted at the top edge 5 ms"));
        // after a first stop past the cap, TOUCH_PAST_CAP_MS from it a touch at an edge stops nothing
        // again, as it holds nothing at the gate (a stop there was said again at the next round: a
        // staging and the panel's record lost)
        let stop = at_cap + TOUCH_PAST_CAP_MS;
        assert_eq!(f.finger_since_said(stop, &fresh).as_deref(), Some("a finger at the right edge or the top edge"));
        f.stopped(stop, "a finger at the right edge or the top edge");
        assert!(f.poll(stop + 1, &down, false), "a finger down at no edge holds nothing past the cap");
        assert_eq!(f.finger_since_said(stop + 80, &fresh).as_deref(), Some("a finger at the right edge or the top edge"));
        f.stopped(stop + 80, "a finger at the right edge or the top edge");
        assert!(f.poll(stop + TOUCH_PAST_CAP_MS, &down, false));
        assert_eq!(f.finger_since_said(stop + TOUCH_PAST_CAP_MS + 80, &fresh), None);
        // nothing said: nothing to ask, nothing to take back
        let mut f = Flashes::default();
        assert_eq!(f.finger_since_said(t, &fresh), None);
        f.stopped(t, "a finger at the right edge or the top edge");
        assert!(f.pending.is_none() && f.notes.is_empty());
    }

    #[test]
    fn a_clean_stopped_past_the_cap_waits_for_the_touch_that_stopped_it_and_its_first_stop_counts_the_bound_again() {
        // Port issue #10's verification: the stop was undone at the next round, which said the
        // clean again at once (past the cap the gate held for a touch's end only), and its second
        // look took the same contact for one from before the word: the clean went out mid-slide.
        let mut f = Flashes::default();
        let t = 60_000;
        let near = PenNow { near: true, quiet_ms: Some(5), touch_ms: Some(60_000), ..PenNow::default() };
        let down = |ms: u32| PenNow { finger: true, edge_down_ms: Some(ms), ..near };
        let lifted = |ms: u32| PenNow { finger_ms: Some(ms), edge_ms: Some(ms), ..near };
        f.want(t);
        // let go 800 ms past the cap (as after a touch at an edge just past it), and a slide's
        // first contact at the right edge lands while the clean is staged: stopped
        let late = t + HOVER_CAP_MS + 800;
        assert!(f.poll(late, &near, false));
        let stop = late + 100;
        let came = AtEdges { down: true, began_ms: Some(20), ..AtEdges::default() };
        assert_eq!(f.finger_since_said(stop, &came).as_deref(), Some("a finger at the right edge or the top edge"));
        f.stopped(stop, "a finger at the right edge or the top edge");
        // the gate holds it for that contact while it is down, and EDGE_AWAY_MS after its lift,
        // though that ends past TOUCH_PAST_CAP_MS from the cap: it counts from the stop now
        assert!(!f.poll(stop + 1, &down(21), false));
        assert_eq!(f.notes.last().unwrap(), "display: a flash waits for the pen (finger down at the right edge or the top edge 21 ms)");
        assert_eq!(f.wake_in(stop + 1, &down(21), false), Some(EDGE_DOWN_MS - 21));
        assert!(!f.poll(stop + 200, &down(220), false));
        assert!(!f.poll(stop + 200 + EDGE_AWAY_MS - 1, &lifted(EDGE_AWAY_MS - 1), false));
        let again = stop + 200 + EDGE_AWAY_MS;
        assert!(again - (t + HOVER_CAP_MS) > TOUCH_PAST_CAP_MS);
        assert!(f.poll(again, &lifted(EDGE_AWAY_MS), false));
        assert!(f.notes.last().unwrap().starts_with(&format!("display: a flash said at {again} ms after waiting ")), "{:?}", f.notes);
        // a second slide in that staging stops it again, and holds it to TOUCH_PAST_CAP_MS from the
        // first stop, no further: a hand that keeps touching cannot hold a flash for ever; and its
        // second look past that stops for no touch
        let stop2 = again + 100;
        assert_eq!(f.finger_since_said(stop2, &came).as_deref(), Some("a finger at the right edge or the top edge"));
        f.stopped(stop2, "a finger at the right edge or the top edge");
        let end = stop + TOUCH_PAST_CAP_MS;
        assert!(!f.poll(end - 1, &down(end - 1 - (stop2 - 20)), false));
        assert_eq!(f.wake_in(end - 1, &down(end - 1 - (stop2 - 20)), false), Some(1));
        assert!(f.poll(end, &down(end - (stop2 - 20)), false));
        assert_eq!(f.finger_since_said(end + 100, &came), None);
        // a stop under the cap counts nothing again: the cap's own bound covers its touch
        let mut f = Flashes::default();
        f.want(t);
        assert!(f.poll(t + 1000, &PenNow::default(), false));
        f.stopped(t + 1100, "a finger at the right edge or the top edge");
        assert_eq!(f.pending.as_ref().map(|p| p.stopped_at), Some(None));
    }

    /// Where a hand's touch is (`walk_the_cap`): in the right-edge band, at the top edge, or elsewhere.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum At {
        Right,
        Top,
        Mid,
    }

    /// Around a cap (the module's notes, 4; port issue #10's verifications), in ms from C, from
    /// `from` to `until`. `words`: when the core wanted a flash (one before `from` is wanted before
    /// the walk); `tips`: when the pen's tip was on the glass, each (down, up), the pen held over the
    /// glass otherwise, its last touch long ago before the first; `contacts`: a hand's touches, each
    /// (down, up, where; up None: never lifted), read as they happen. The gate is asked every
    /// millisecond; a clean it says is staged for `staging` ms, while the loop asks nothing, then
    /// asked again (`finger_since_said`) and stopped or sent. (When it was sent, if it was before
    /// `until`; and when it was stopped.)
    fn walk_the_cap(from: i32, words: &[i32], tips: &[(i32, i32)], contacts: &[(i32, Option<i32>, At)], staging: i32, until: i32) -> (Option<i32>, Vec<i32>) {
        let at = |ms: i32| 50_000_000u32.wrapping_add_signed(ms);
        // (each lift before the next touch's first down in the same millisecond)
        let mut records: Vec<(i32, bool, At)> = contacts.iter().flat_map(|&(d, u, w)| [Some((d, true, w)), u.map(|u| (u, false, w))]).flatten().collect();
        records.sort_unstable_by_key(|r| (r.0, r.1));
        let mut records = records.into_iter().peekable();
        let mut f = Flashes::default();
        let mut l = Lifts::default();
        let mut down = false;
        let mut staged = None;
        let mut stops = Vec::new();
        for &w in words.iter().filter(|&&w| w < from) {
            f.want(at(w));
        }
        for ms in from..until {
            while let Some((_, first, w)) = records.next_if(|r| r.0 == ms) {
                l.touch(at(ms), first, w == At::Right, w == At::Top, !first);
                down = first;
            }
            if let Some(said) = staged {
                assert!(!words.contains(&ms), "a word at {ms} ms, in a staging");
                if ms - said == staging {
                    staged = None;
                    match f.finger_since_said(at(ms), &l.at_edges(at(ms), down)) {
                        Some(why) => {
                            f.stopped(at(ms), &why);
                            stops.push(ms);
                        }
                        None => return (Some(ms), stops),
                    }
                }
                continue;
            }
            if words.contains(&ms) {
                f.want(at(ms));
            }
            let touching = tips.iter().any(|&(d, u)| d <= ms && ms < u);
            let touch_ms = match tips.iter().filter(|t| t.1 <= ms).map(|t| (ms - t.1) as u32).min() {
                _ if touching => 0,
                Some(t) => t,
                None => 60_000,
            };
            let (finger_ms, edge_ms) = l.since(at(ms), down);
            let edges = l.at_edges(at(ms), down);
            let pen = PenNow {
                touching,
                near: !touching,
                quiet_ms: Some(if touching { 0 } else { 5 }),
                touch_ms: Some(touch_ms),
                finger: down,
                finger_ms,
                edge_ms,
                edge_down_ms: edges.down_ms(),
                top_ms: edges.top_ms,
            };
            if f.poll(at(ms), &pen, false) {
                staged = Some(ms);
            }
        }
        (None, stops)
    }

    /// Past the cap (port issue #10's verification): a flash wanted at C - HOVER_CAP_MS with the pen
    /// held over the glass and never touching, so that rule 2 holds it to C, the cap, and a hand's
    /// touches at the right edge (`walk_the_cap`), from the first of them or the cap. (When it was
    /// sent, if it was before `until`; and how many times it was stopped.)
    fn past_the_cap(contacts: &[(i32, Option<i32>)], staging: i32, until: i32) -> (Option<i32>, u32) {
        let from = contacts.iter().map(|c| c.0).min().unwrap_or(0).min(0) - 1;
        let contacts: Vec<(i32, Option<i32>, At)> = contacts.iter().map(|&(d, u)| (d, u, At::Right)).collect();
        let (sent, stops) = walk_the_cap(from, &[-(HOVER_CAP_MS as i32)], &[], &contacts, staging, until);
        (sent, stops.len() as u32)
    }

    #[test]
    fn past_the_cap_no_clean_reaches_the_driver_from_a_slides_first_contact_to_the_end_of_its_holds() {
        // Port issue #10's verification: a contact at the right edge still down at the cap held
        // nothing, so the clean was said there and sent into the slide; and one that landed while a
        // clean the cap let go was staged stopped it only until the next round. Every slide begun
        // from 350 ms before the cap to 900 ms after it, of one contact from 53 to 450 ms long
        // (2026-12-01's slide contacts were 53 to 118 ms) or of two (12:23:21's, 118 and 53 ms with
        // 24 ms between), with the stagings seen (79 to 149 ms): the clean reaches the driver before
        // the slide's first contact or once its last lift is EDGE_AWAY_MS behind, stopped once at
        // most, and within the bound.
        let shapes = [vec![(0, 53)], vec![(0, 118)], vec![(0, 250)], vec![(0, 450)], vec![(0, 118), (142, 195)]];
        let (mut slides, mut wrong) = (0, Vec::new());
        for staging in [79, 149] {
            for shape in &shapes {
                for start in (-350..=900).step_by(3) {
                    let contacts: Vec<(i32, Option<i32>)> = shape.iter().map(|&(d, u)| (start + d, Some(start + u))).collect();
                    let last_lift = start + shape.last().unwrap().1;
                    let (sent, stops) = past_the_cap(&contacts, staging, 3000);
                    let sent = sent.unwrap_or(i32::MAX);
                    slides += 1;
                    if !(sent < start || sent >= last_lift + EDGE_AWAY_MS as i32) || stops > 1 || sent > 2 * TOUCH_PAST_CAP_MS as i32 + staging {
                        wrong.push(format!("{shape:?} from {start} ms, staged {staging} ms: sent at {sent} ms, {stops} stops"));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {slides} slides: {:?}", wrong.len(), &wrong[..wrong.len().min(6)]);
    }

    #[test]
    fn past_the_cap_a_slide_begun_while_its_clean_is_staged_holds_it_to_its_own_end_however_late_the_cap_let_it_go() {
        // The stop's own hold (port issue #10's verifications). The clean is let go at the cap, or
        // 490 ms past it after a tap at the right edge lifted 10 ms before it, or 800 or 900 ms past
        // it after a slow contact down across it, or at the bound (TOUCH_PAST_CAP_MS past it) after
        // taps that keep coming, or past the bound when a word came in the last of those holds and
        // its burst ran on; a slide's first contact lands while the clean is staged, at every
        // millisecond of the staging. Stopped once, then held to the slide's own end, also where
        // that is more than TOUCH_PAST_CAP_MS past the cap. (The second verification: a clean let go
        // in the last staging's length before the bound, or later, was sent into the slide, since
        // its second look took the bound from the cap and not from the stop it would make.)
        let shapes = [vec![(0, 53)], vec![(0, 118)], vec![(0, 250)], vec![(0, 450)], vec![(0, 118), (142, 195)]];
        let word = -(HOVER_CAP_MS as i32);
        let taps = vec![(-100, Some(300)), (350, Some(400)), (450, Some(520))];
        let befores = [
            (vec![], vec![word], 0),
            (vec![(-60, Some(-10))], vec![word], 490),
            (vec![(-100, Some(300))], vec![word], 800),
            (vec![(-100, Some(400))], vec![word], 900),
            (taps, vec![word], TOUCH_PAST_CAP_MS as i32),
            (vec![(-100, Some(400))], vec![word, 850], 850 + FLASH_AFTER_MS as i32),
        ];
        let (mut slides, mut wrong) = (0, Vec::new());
        for staging in [79, 149] {
            for (before, words, let_go) in &befores {
                let walk = |contacts: &[(i32, Option<i32>)]| {
                    let contacts: Vec<(i32, Option<i32>, At)> = contacts.iter().map(|&(d, u)| (d, u, At::Right)).collect();
                    let (sent, stops) = walk_the_cap(-101, words, &[], &contacts, staging, 4000);
                    (sent, stops.len() as u32)
                };
                // (when the clean is let go with no slide: the slides land in its staging)
                let alone = walk(before);
                if alone != (Some(let_go + staging), 0) {
                    wrong.push(format!("{before:?} alone, words {words:?}, staged {staging} ms: {alone:?}, not let go at {let_go} ms"));
                }
                let let_go = alone.0.map_or(*let_go, |sent| sent - staging);
                for shape in &shapes {
                    for start in let_go + 1..=let_go + staging {
                        let slide = shape.iter().map(|&(d, u)| (start + d, Some(start + u)));
                        let contacts: Vec<(i32, Option<i32>)> = before.iter().copied().chain(slide).collect();
                        let last_lift = start + shape.last().unwrap().1;
                        let (sent, stops) = walk(&contacts);
                        let sent = sent.unwrap_or(i32::MAX);
                        slides += 1;
                        if stops != 1 || sent < last_lift + EDGE_AWAY_MS as i32 || sent > let_go + TOUCH_PAST_CAP_MS as i32 + 2 * staging {
                            wrong.push(format!("{shape:?} from {start} ms after {before:?}, words {words:?}, staged {staging} ms: sent at {sent} ms, {stops} stops"));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {slides} slides: {:?}", wrong.len(), &wrong[..wrong.len().min(6)]);
    }

    #[test]
    fn a_tips_touch_after_a_stop_past_the_cap_makes_the_next_caps_first_stop_count_the_bound_from_itself() {
        // Port issue #10's second verification: the first stop past the cap was the pending's, kept
        // through a tip's touch that began rule 2's count again, so a stop past the next cap counted
        // nothing again and that cap's bound cut a slide's hold. Wanted at -20 s: the first cap at
        // -15 s lets the clean go, and a slide's contact at the right edge lands in its staging and
        // stops it. The pen then writes from -14.7 s to -5 s (a word at -10 s joins the flash
        // waiting) and is held over the glass: the next cap at 0. A tap at the right edge across that
        // cap (-100 to 300 ms) holds the clean to 800 ms; a slide's contact (118 ms) lands at 840 ms,
        // in its staging.
        let slide = |d: i32| (d, Some(d + 118), At::Right);
        let contacts = [slide(-14_950), (-100, Some(300), At::Right), slide(840)];
        for staging in [79, 149] {
            let (sent, stops) = walk_the_cap(-20_001, &[-20_000, -10_000], &[(-14_700, -5_000)], &contacts, staging, 4000);
            assert_eq!(stops, [-15_000 + staging, 800 + staging], "staged {staging} ms");
            // held to that slide's own end, EDGE_AWAY_MS after its lift (the bound from the cap's
            // first stop is at 1800 ms and more), and sent after the staging
            assert_eq!(sent, Some(840 + 118 + EDGE_AWAY_MS as i32 + staging), "staged {staging} ms");
        }
        // with no touch of the tip between the two, one cap: its first stop's bound stands, and the
        // second stop counts nothing again
        let mut f = Flashes::default();
        let t = 70_000;
        let near = PenNow { near: true, quiet_ms: Some(5), touch_ms: Some(60_000), ..PenNow::default() };
        f.want(t);
        assert!(f.poll(t + HOVER_CAP_MS, &near, false));
        f.stopped(t + HOVER_CAP_MS + 100, "a finger at the right edge or the top edge");
        assert!(f.poll(t + HOVER_CAP_MS + 700, &near, false));
        assert!(f.last_said.as_ref().is_some_and(|said| said.pending.stopped_at == Some(t + HOVER_CAP_MS + 100)));
        f.stopped(t + HOVER_CAP_MS + 800, "a finger at the right edge or the top edge");
        assert_eq!(f.pending.as_ref().and_then(|p| p.stopped_at), Some(t + HOVER_CAP_MS + 100));
        // a tip's touch: the stop is forgotten at the gate's next look, the wait being the touch's
        let touched = PenNow { touch_ms: Some(10), ..near };
        assert!(!f.poll(t + HOVER_CAP_MS + 900, &touched, false));
        assert_eq!(f.pending.as_ref().map(|p| p.stopped_at), Some(None));
    }

    #[test]
    fn past_the_cap_the_end_of_a_touch_at_the_top_edge_holds_a_flash_while_a_later_touch_is_down() {
        // Port issue #10's second verification: the second look stopped a clean for a touch at the
        // top edge that had ended, and the gate held it only for the last lift, none while a later
        // touch elsewhere is down, nor a finger down past the cap: it was said again at once and
        // stopped again, a staging and the panel's record lost each time, until that end was
        // FINGER_AWAY_MS old.
        let top_then_down = |t: u32| PenNow { finger: true, top_ms: Some(t), ..away() };
        assert_eq!(gate(&top_then_down(20), HOVER_CAP_MS - 1), Some(Hold::Finger));
        assert_eq!(gate(&top_then_down(20), HOVER_CAP_MS), Some(Hold::TopLifted(20)));
        assert_eq!(gate(&top_then_down(FINGER_AWAY_MS - 1), HOVER_CAP_MS), Some(Hold::TopLifted(FINGER_AWAY_MS - 1)));
        assert_eq!(gate(&top_then_down(FINGER_AWAY_MS), HOVER_CAP_MS), None);
        assert_eq!(gate(&top_then_down(0), HOVER_CAP_MS + TOUCH_PAST_CAP_MS), None, "the bound");
        // with no finger down the last lift is as recent, and named; the right edge's first
        assert_eq!(gate(&PenNow { finger_ms: Some(20), top_ms: Some(20), ..away() }, HOVER_CAP_MS), Some(Hold::FingerLifted(20)));
        assert_eq!(gate(&PenNow { edge_ms: Some(20), ..top_then_down(10) }, HOVER_CAP_MS), Some(Hold::EdgeLifted(20)));
        assert_eq!(Hold::TopLifted(9).why(), "finger lifted at the top edge 9 ms");
        let mut f = Flashes::default();
        f.want(80_000);
        assert_eq!(f.wake_in(80_000 + HOVER_CAP_MS + 100, &top_then_down(40), false), Some(FINGER_AWAY_MS - 40));
        // the cap lets the clean go; a flick from the top edge lands and lifts in its staging, and a
        // finger lands mid-page after it and stays (a page turned, a hand come to rest): stopped
        // once, and sent FINGER_AWAY_MS after the flick's end, the finger still down
        for staging in [79, 149] {
            let contacts = [(10, Some(40), At::Top), (60, Some(2000), At::Mid)];
            let (sent, stops) = walk_the_cap(-1, &[-(HOVER_CAP_MS as i32)], &[], &contacts, staging, 3000);
            assert_eq!(stops, [staging], "staged {staging} ms");
            assert_eq!(sent, Some(40 + FINGER_AWAY_MS as i32 + staging), "staged {staging} ms");
        }
    }

    #[test]
    fn a_hand_at_the_right_edge_holds_a_flash_past_the_cap_to_a_bound_however_it_touches() {
        let (mut hands, mut wrong) = (0, Vec::new());
        for staging in [79, 149] {
            // A hand that comes to rest at the right edge (never lifted): held while it is younger
            // than EDGE_DOWN_MS, as a slide's first contact would be, then the flash goes with the
            // hand still down, after a staging (or two, when its touch stopped one); one resting
            // there since EDGE_DOWN_MS before the cap or longer is let go at the cap.
            for start in (-2000..=900).step_by(3) {
                let (sent, stops) = past_the_cap(&[(start, None)], staging, 3000);
                let sent = sent.unwrap_or(i32::MAX);
                let right = if start <= staging {
                    sent >= start + EDGE_DOWN_MS as i32 && sent <= (start + EDGE_DOWN_MS as i32).max(0) + staging * (1 + stops as i32)
                } else {
                    sent == staging
                };
                hands += 1;
                if !right || stops > 1 {
                    wrong.push(format!("resting from {start} ms, staged {staging} ms: sent at {sent} ms, {stops} stops"));
                }
            }
            // Taps at the right edge that keep coming, 50 ms each, every 100 to 600 ms from anywhere
            // around the cap: let go TOUCH_PAST_CAP_MS past the cap, or past its first stop there (a
            // staging past that at the latest), and sent after the staging.
            for every in [100, 150, 300, 600] {
                for start in (-1000..=900).step_by(3) {
                    let taps: Vec<(i32, Option<i32>)> = (0..).map(|k| start + k * every).take_while(|&d| d < 3000).map(|d| (d, Some(d + 50))).collect();
                    let sent = past_the_cap(&taps, staging, 3000).0.unwrap_or(i32::MAX);
                    hands += 1;
                    if sent > 2 * (TOUCH_PAST_CAP_MS as i32 + staging) {
                        wrong.push(format!("taps every {every} ms from {start} ms, staged {staging} ms: sent at {sent} ms"));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {hands} hands: {:?}", wrong.len(), &wrong[..wrong.len().min(6)]);
    }

    #[test]
    fn a_cover_is_written_down_with_what_was_going_on_and_such_lines_are_few() {
        let t = 40_000;
        let mut f = Flashes::default();
        // the issue's moment: a region clean left 13 ms before the system's word was read, the
        // slide's last contact lifted at the right edge 46 ms before, a strip key 20 ms before
        f.went_out(t - 13, "a region clean");
        f.system_came(t, &edge_lifted(46), Some((t - 46, true)), t - 20);
        assert_eq!(
            f.notes.last().unwrap(),
            "display: the system's window came over the app: the last clean went out 13 ms before (a region clean); nothing waits; the last finger lifted 46 ms before, at the right edge; the side strip's last key came 20 ms before"
        );
        // a flash waiting for its burst, then for a lift; a finger down; nothing lately
        f.want(t + 100);
        f.system_came(t + 200, &PenNow { finger: true, ..away() }, Some((t - 46, true)), 0);
        assert_eq!(
            f.notes.last().unwrap(),
            "display: the system's window came over the app: the last clean went out 213 ms before (a region clean); a flash waits for its burst; a finger is down; no side-strip key in the last 2000 ms"
        );
        f.system_came(t + 3000, &finger_lifted(150), Some((t + 2850, false)), t + 2999);
        assert_eq!(
            f.notes.last().unwrap(),
            "display: the system's window came over the app: no clean in the last 2000 ms; a flash waits for the pen (finger lifted 150 ms); the last finger lifted 150 ms before; the side strip's last key came 1 ms before"
        );
        f.system_came(t + 9000, &away(), Some((t + 2850, false)), t + 2999);
        assert_eq!(
            f.notes.last().unwrap(),
            "display: the system's window came over the app: no clean in the last 2000 ms; a flash waits, held by nothing now; no finger lifted in the last 2000 ms; no side-strip key in the last 2000 ms"
        );
        // the first COVERS_NOTED of a run
        for i in 0..2 * COVERS_NOTED {
            f.system_came(t + 10_000 + i, &away(), None, 0);
        }
        assert_eq!(f.notes.iter().filter(|l| l.starts_with("display: the system's window came")).count(), COVERS_NOTED as usize);
    }
}
