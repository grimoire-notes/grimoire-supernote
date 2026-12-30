//! The picture again after Android drew the shell's window by itself.
//!
//! The shell's window is Android's to draw whenever it likes: a keyboard that connects is enough (it
//! changes the configuration twice, and the window's surface is made anew each time). What it draws
//! is the shell's layer, which is the core's picture of that moment since ScreenView takes it at
//! every such frame (LayerFrames.kt). But the panel holds Android's frame then, with its grays in the
//! system's tones (docs/PROBES.md), and neither the record of what the panel was told (screen.rs,
//! `Shadow`) nor what the driver's sessions last sent is true any more. The shell sees the frame go
//! out and says so (wire.rs, LIFE_REDRAWN), and the platform draws the whole picture again, cleanly:
//!
//! 1. **Once for frames that come together.** It waits REDRAWN_AFTER_MS from the last word. A
//!    keyboard's two changes come 100 to 130 ms apart and make two or three frames; the wait is also
//!    past the frame's own way to the panel, which the word runs ahead of.
//! 2. **Under the flash's gate** (flash.rs, `gate`): never on the pen or a finger, by the same holds
//!    and the same cap. A flash that waits meanwhile waits for this picture and goes after it, once.
//! 3. **Not when it is there already.** A whole gray picture that went out REDRAWN_AFTER_MS after the
//!    last word or later is that picture (a page turned, the wake's second), so nothing more goes out.
//!    While the wake's pictures are coming, or the panel is someone else's, this one waits for them; a
//!    sleep forgets it.
//! 4. **Never in a circle, and never put off for long.** The picture goes through the driver, which
//!    Android hears nothing of. If a frame of Android's should follow it within AGAIN_MS all the same,
//!    the next picture goes `apart` after that one at the earliest, twice as long each time, and the
//!    log says so. That time runs from the picture and not from the last word, and AGAIN_CAP_MS ends
//!    it: a keyboard that drops and comes back every three seconds would move a wait that ran from the
//!    word along with it, and there would be no picture and no flash for as long as it went on.
//! 5. **It is the picture after the system's window, too** (its toolbar, its side menu: `exposed`).
//!    That repaint went out at once through 2.4.0-beta.1, and Android draws the shell's window as the
//!    focus comes back, within the tenth of a second that repaint is being made in (docs/PROBES.md). So
//!    Android's frame would meet it on its way, and a second whole picture would be owed. Now the
//!    repaint waits as a word does, from the exposure or from Android's frame after it, and one picture
//!    is for both. It is not held as rule 2 has it, for nothing held it before: a pen near the glass or
//!    a hand on it is somebody who closed the toolbar and writes on, and until the picture is out the
//!    panel's is not known, so each stroke would be dots all over its rect (screen.rs, `Shadow`) as
//!    long as the writing goes on. The tip on the glass holds it (a gray picture does not go into a
//!    stroke), and so do the gate's holds that outlast its cap: a finger that landed at the top or right
//!    edge just now (a gesture of the system's may start with it), a touch at the right edge that just
//!    ended, and any finger's lift, each for its own time and all of them for TOUCH_PAST_CAP_MS at most.
//!    Where the pen or a finger is what ended the cover (after two fingers from the top whose toolbar
//!    never took the focus), no frame of Android's comes, and it goes at once, before the stroke's first
//!    ink (lib.rs, `exposure_round`).

use crate::flash::{gate, hold_ends, PenNow, HOVER_CAP_MS};

/// From the last word to the picture (ms). Less than the flash's FLASH_AFTER_MS, so a flash wanted
/// just before the word has not gone when this picture is due.
pub(crate) const REDRAWN_AFTER_MS: u32 = 250;
/// A word this soon after the picture went out may be its own doing (ms), and the longest two
/// pictures are kept apart then.
const AGAIN_MS: u32 = 3000;
const AGAIN_CAP_MS: u32 = 15_000;
/// A word this soon after the system's window went is of Android's drawing as it went (ms), also when
/// the exposure's picture is out already.
const EXPOSED_MS: u32 = 1000;
/// How soon to look again while the wake's pictures are coming (ms).
const WAKING_LOOK_MS: u32 = 100;
/// The lines a run writes of Android's own frames, and those of the system's windows that went.
const NOTED: u32 = 100;

/// `then` to `now` in ms over the clock's wrap, never less than 0.
fn ago(now: u32, then: u32) -> u32 {
    (now.wrapping_sub(then) as i32).max(0) as u32
}

#[derive(Clone, Copy, Debug)]
struct Owed {
    first_at: u32,
    last_at: u32,
    /// how many frames of Android's there were
    words: u32,
    /// it is the picture after the system's window, too (the module's notes, 5)
    exposed: bool,
}

/// Times are now_ms; the caller passes them in, so all of it can be walked through in a test.
#[derive(Default)]
pub(crate) struct Redrawn {
    owed: Option<Owed>,
    /// when the picture last went out for this (now_ms)
    out_at: Option<u32>,
    /// how long after it the next may go at the earliest (ms; the module's notes, 4), 0 for whenever
    apart: u32,
    /// when the system's window last went (now_ms)
    exposed_at: Option<u32>,
    /// lines written (NOTED)
    noted: [u32; 2],
    /// lines for the log: the caller takes them
    pub notes: Vec<String>,
}

impl Redrawn {
    /// The shell said Android drew its window by itself.
    pub(crate) fn said(&mut self, now: u32) {
        if let Some(o) = self.owed.as_mut() {
            o.last_at = now;
            o.words += 1;
            return;
        }
        let exposed = self.exposed_at.is_some_and(|at| ago(now, at) < EXPOSED_MS);
        self.apart = match self.out_at {
            Some(at) if !exposed && ago(now, at) < AGAIN_MS => {
                let apart = (self.apart * 2).clamp(2 * REDRAWN_AFTER_MS, AGAIN_CAP_MS);
                self.note(false, format!("display: Android drew the window again {} ms after the picture went out for that; the next goes {apart} ms after that one at the earliest", ago(now, at)));
                apart
            }
            _ => 0,
        };
        self.owed = Some(Owed { first_at: now, last_at: now, words: 1, exposed });
    }

    /// The system's window over the app is gone (lib.rs, panel_news, as the exposure is read): its
    /// repaint is owed (the module's notes, 5). A picture owed from before it came is that one.
    pub(crate) fn exposed(&mut self, now: u32) {
        self.exposed_at = Some(now);
        self.owed = Some(Owed { first_at: now, last_at: now, words: 0, exposed: true });
    }

    /// The picture after the system's window is owed, and Android has drawn nothing since: a pen or a
    /// finger that lands now need not wait for it (lib.rs, `exposure_round`).
    pub(crate) fn exposed_alone(&self) -> bool {
        self.owed.is_some_and(|o| o.exposed && o.words == 0)
    }

    /// A picture is owed: a flash waits for it (lib.rs, flash_round).
    pub(crate) fn owes(&self) -> bool {
        self.owed.is_some()
    }

    /// The panel went away or came back: the wake draws everything again.
    pub(crate) fn forget(&mut self) {
        self.owed = None;
        self.exposed_at = None;
    }

    /// A whole gray picture went out at `at` and the panel has shown it since: nothing is owed when
    /// that was late enough (the module's notes, 3).
    pub(crate) fn shown_since(&mut self, at: u32) {
        let Some(o) = self.owed else { return };
        if at.wrapping_sub(o.last_at) as i32 >= REDRAWN_AFTER_MS as i32 {
            self.owed = None;
            self.note(o.exposed, format!("display: {}; the picture that went out {} ms later is the repaint", why(o), ago(at, o.last_at)));
        }
    }

    /// How long until the picture may go out (ms): 0 for now, None while nothing is owed, or when a
    /// record will say (a touching pen's lift, the end of a cover, a resume). `ours`: the panel is
    /// the app's (lib.rs, panel_ours); `waking`: the wake's pictures are still coming.
    pub(crate) fn due_in(&self, now: u32, pen: &PenNow, waking: bool, ours: bool) -> Option<u32> {
        let o = self.owed.filter(|_| ours)?;
        let left = self.left(o, now);
        if left > 0 {
            return Some(left as u32);
        }
        if waking {
            return Some(WAKING_LOOK_MS);
        }
        let waited = self.waited(o, now, pen);
        match gate(pen, waited) {
            Some(hold) => hold_ends(hold, waited).map(|ms| ms.max(1)),
            None => Some(0),
        }
    }

    /// What is left of its wait (ms), whatever holds it after that; below 0, how long that is over.
    fn left(&self, o: Owed, now: u32) -> i64 {
        let since = |from: u32, wait: u32| wait as i64 - ago(now, from) as i64;
        let left = since(o.last_at, REDRAWN_AFTER_MS);
        match self.out_at.filter(|_| self.apart > 0 && !o.exposed) {
            Some(at) => left.max(since(at, self.apart)),
            None => left,
        }
    }

    /// How long it has been held against the pen near or a finger, as the flash counts it (flash.rs,
    /// `Pending::waited`): from the first word, or from the tip's last touch when that is later. After
    /// the system's window that count begins past its cap (the module's notes, 5).
    fn waited(&self, o: Owed, now: u32, pen: &PenNow) -> u32 {
        let since = ago(now, o.first_at);
        pen.touch_ms.map_or(since, |t| t.min(since)) + if o.exposed { HOVER_CAP_MS } else { 0 }
    }

    /// The picture was sent at `now`, or the driver would not have it (`out` false: the next whole
    /// picture is it then, as after any refusal, and this one is not asked for again and again).
    pub(crate) fn went_out(&mut self, now: u32, pen: &PenNow, out: bool) {
        let Some(o) = self.owed.take() else { return };
        let held = (-self.left(o, now)).max(0);
        self.out_at = Some(now);
        let cap = if !o.exposed && self.waited(o, now, pen) >= HOVER_CAP_MS && gate(pen, 0).is_some() { format!("; let go by the {HOVER_CAP_MS} ms cap") } else { String::new() };
        self.note(o.exposed, if out {
            format!("display: {}; the whole picture again {} ms after {} (held {held} ms{cap})", why(o), ago(now, o.last_at), if o.words == 0 { "it" } else { "the last" })
        } else {
            format!("display: {}; the driver did not take the picture again", why(o))
        });
    }

    fn note(&mut self, exposed: bool, line: String) {
        let noted = &mut self.noted[exposed as usize];
        if *noted < NOTED {
            *noted += 1;
            self.notes.push(line);
        }
    }
}

/// What the picture is owed for, for the log.
fn why(o: Owed) -> String {
    match (o.exposed, o.words) {
        (false, n) => format!("Android drew the window {}", times(n)),
        (true, 0) => "the system's window is gone".to_string(),
        (true, n) => format!("the system's window is gone and Android drew ours {}", times(n)),
    }
}

fn times(n: u32) -> String {
    if n == 1 { "by itself".to_string() } else { format!("by itself {n} times") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::FLASH_AFTER_MS;

    fn away() -> PenNow {
        PenNow::default()
    }

    #[test]
    fn two_frames_that_come_together_are_one_picture() {
        // three frames for one keyboard
        let mut r = Redrawn::default();
        let t = u32::MAX - 100; // (over the clock's wrap)
        for at in [0, 50, 150] {
            r.said(t.wrapping_add(at));
            assert!(r.owes());
        }
        assert_eq!(r.due_in(t.wrapping_add(150), &away(), false, true), Some(REDRAWN_AFTER_MS));
        assert_eq!(r.due_in(t.wrapping_add(150 + 249), &away(), false, true), Some(1));
        assert_eq!(r.due_in(t.wrapping_add(150 + 250), &away(), false, true), Some(0));
        r.went_out(t.wrapping_add(150 + 250), &away(), true);
        assert!(!r.owes());
        assert_eq!(r.due_in(t.wrapping_add(9000), &away(), false, true), None, "once");
        assert_eq!(r.notes, ["display: Android drew the window by itself 3 times; the whole picture again 250 ms after the last (held 0 ms)"]);
        // two changes 130 ms apart fall into one wait with as much again to spare
        assert!(REDRAWN_AFTER_MS >= 130 + 100);
        assert!(REDRAWN_AFTER_MS < FLASH_AFTER_MS, "a flash wanted before the word waits for the picture");
    }

    #[test]
    fn never_on_the_pen_or_a_finger_and_a_hovering_pen_five_seconds_at_most() {
        let mut r = Redrawn::default();
        r.said(1000);
        let touching = PenNow { touching: true, ..away() };
        for at in [1250, 5000, 60_000] {
            assert_eq!(r.due_in(at, &touching, false, true), None, "its lift is a record");
        }
        // (the tip has just gone: a second more)
        let lifted = |q| PenNow { quiet_ms: Some(q), touch_ms: Some(q), ..away() };
        assert_eq!(r.due_in(60_000, &lifted(300), false, true), Some(700));
        assert_eq!(r.due_in(60_700, &lifted(1000), false, true), Some(0));
        // a finger, and a pen that hovers and has not touched: up to the cap, and never a wait of 0 on the way
        for held in [PenNow { finger: true, ..away() }, PenNow { near: true, quiet_ms: Some(2), ..away() }] {
            assert_eq!(r.due_in(2000, &held, false, true), Some(HOVER_CAP_MS - 1000));
            assert_eq!(r.due_in(1000 + HOVER_CAP_MS - 1, &held, false, true), Some(1));
            assert_eq!(r.due_in(1000 + HOVER_CAP_MS, &held, false, true), Some(0));
        }
    }

    #[test]
    fn a_whole_picture_that_went_out_late_enough_is_the_one_owed() {
        let mut r = Redrawn::default();
        r.said(1000);
        r.said(1100);
        // sent while Android's frame may still have been on its way to the panel: not enough
        r.shown_since(1090);
        r.shown_since(1100 + REDRAWN_AFTER_MS - 1);
        assert!(r.owes());
        r.shown_since(1100 + REDRAWN_AFTER_MS);
        assert!(!r.owes());
        assert_eq!(r.due_in(2000, &away(), false, true), None);
        // (none owed: nothing to say)
        r.shown_since(5000);
        assert_eq!(r.notes.len(), 1);
    }

    #[test]
    fn it_waits_under_the_systems_window_and_for_the_wakes_pictures() {
        let mut r = Redrawn::default();
        r.said(1000);
        assert_eq!(r.due_in(5000, &away(), false, false), None, "the exposure is a record");
        assert_eq!(r.due_in(5000, &away(), true, true), Some(WAKING_LOOK_MS));
        assert_eq!(r.due_in(5000, &away(), false, true), Some(0));
        r.forget();
        assert_eq!(r.due_in(5000, &away(), false, true), None);
    }

    #[test]
    fn a_picture_that_made_a_frame_of_its_own_would_not_go_round_in_a_circle() {
        // the picture cannot reach Android; if it did all the same, a frame 30 ms after each
        let mut r = Redrawn::default();
        let (mut now, mut pictures) = (1000, Vec::new());
        r.said(now);
        while now < 600_000 {
            now += r.due_in(now, &away(), false, true).unwrap();
            if r.due_in(now, &away(), false, true) == Some(0) {
                r.went_out(now, &away(), true);
                pictures.push(now);
                now += 30;
                r.said(now);
            }
        }
        assert!(pictures.len() < 50, "{pictures:?}");
        let last = pictures.len() - 1;
        assert!(pictures[last] - pictures[last - 1] >= AGAIN_CAP_MS);
        // and a frame that comes later on its own waits as ever
        r.went_out(now, &away(), true);
        r.said(now + AGAIN_MS);
        assert_eq!(r.due_in(now + AGAIN_MS, &away(), false, true), Some(REDRAWN_AFTER_MS));
    }

    #[test]
    fn a_keyboard_that_keeps_dropping_is_never_long_without_its_picture() {
        // two frames for each change, for a minute: a wait that moved with every word would make 60 s
        // of nothing out of one change in three seconds
        for every in [1000, 1500, 2000, 3000, 3300, 4000, 10_000] {
            let mut r = Redrawn::default();
            let (mut owed_since, mut longest, mut pictures) = (None, 0, 0);
            for now in 0..60_000 {
                if now % every == 0 || now % every == 110 {
                    r.said(now);
                    owed_since = owed_since.or(Some(now));
                }
                if r.due_in(now, &away(), false, true) == Some(0) {
                    r.went_out(now, &away(), true);
                    longest = longest.max(now - owed_since.take().unwrap());
                    pictures += 1;
                }
            }
            longest = longest.max(owed_since.map_or(0, |at| 60_000 - at));
            assert!(longest <= 16_000, "every {every} ms: {longest} ms without it");
            assert!(pictures <= 60_000 / every && pictures >= 4, "every {every} ms: {pictures}");
        }
    }

    #[test]
    fn after_the_systems_window_it_waits_for_androids_frame_and_no_longer_for_a_pen_near() {
        let mut r = Redrawn::default();
        let hover = PenNow { near: true, finger: true, quiet_ms: Some(2), ..away() };
        // a word from before the window came is not another picture
        r.said(500);
        r.exposed(1000);
        assert!(r.owes() && r.exposed_alone());
        assert_eq!(r.due_in(1100, &hover, false, true), Some(150));
        assert_eq!(r.due_in(1250, &hover, false, true), Some(0), "with no frame of Android's, too");
        r.said(1040);
        assert!(!r.exposed_alone());
        assert_eq!(r.due_in(1250, &hover, false, true), Some(40));
        assert_eq!(r.due_in(1290, &hover, false, true), Some(0));
        // the tip on the glass, and the second after its lift
        assert_eq!(r.due_in(1290, &PenNow { touching: true, touch_ms: Some(0), ..away() }, false, true), None);
        assert_eq!(r.due_in(1290, &PenNow { near: true, quiet_ms: Some(1), touch_ms: Some(1), ..away() }, false, true), Some(0));
        // the start of a slide at an edge, and just after it, to its own end
        assert_eq!(r.due_in(1290, &PenNow { finger: true, edge_down_ms: Some(100), ..away() }, false, true), Some(crate::flash::EDGE_DOWN_MS - 100));
        assert_eq!(r.due_in(1290, &PenNow { finger_ms: Some(50), edge_ms: Some(50), ..away() }, false, true), Some(crate::flash::EDGE_AWAY_MS - 50));
        // any finger's lift, anywhere
        assert_eq!(r.due_in(1290, &PenNow { finger_ms: Some(50), ..away() }, false, true), Some(crate::flash::FINGER_AWAY_MS - 50));
        // and a second at most
        assert_eq!(r.due_in(1000 + crate::flash::TOUCH_PAST_CAP_MS, &PenNow { finger: true, edge_down_ms: Some(100), ..away() }, false, true), Some(0));
        r.went_out(1300, &hover, true);
        assert_eq!(r.notes, ["display: the system's window is gone and Android drew ours by itself; the whole picture again 260 ms after the last (held 10 ms)"]);
        // a frame that comes later in its drawing is one more picture, and waits no longer than ever
        r.said(1700);
        assert!(!r.exposed_alone());
        assert_eq!(r.due_in(1950, &hover, false, true), Some(0));
        r.went_out(1950, &hover, true);
        // but one after that second is Android's own again
        r.said(1000 + EXPOSED_MS);
        assert!(r.due_in(2250, &hover, false, true) > Some(0));
        // a picture with nothing of Android's; and a sleep forgets that there was a window
        let mut r = Redrawn::default();
        r.exposed(1000);
        r.went_out(1000, &hover, true);
        assert_eq!(r.notes, ["display: the system's window is gone; the whole picture again 0 ms after it (held 0 ms)"]);
        r.exposed(5000);
        r.forget();
        assert!(!r.owes());
        r.said(5100);
        assert!(r.due_in(5350, &hover, false, true) > Some(0));
    }

    #[test]
    fn a_refusal_is_not_asked_again_and_again() {
        let mut r = Redrawn::default();
        r.said(1000);
        r.went_out(1250, &away(), false);
        assert!(!r.owes());
        assert_eq!(r.notes, ["display: Android drew the window by itself; the driver did not take the picture again"]);
    }
}
