//! The input half: the shell's records (wire.rs) into the core's events.
//!
//! The shell forwards what the system gives it, every pen sample with its own time. Here each
//! becomes an InEvent in screen pixels, as the core's other platforms make them from their own
//! devices. The pen is complete (contact, hover, pressure, tilt, eraser end, two buttons). The
//! tip's pressure is given as the Kindle's pen reads the same hand (pressure_fit). Touch
//! goes through the core's own recognizer (touchgest.rs), as on its other devices: each touch
//! record is a frame of the contacts down, and the recognizer answers with the one-finger stream,
//! the two-finger sessions (pinch, pan) and the gestures (two fingers down opens the Graph). Fingers
//! held still, then the pen, are its chords: the pen's coming and going is told to it
//! (touchgest_pen), and the system's cancel of the contacts goes to it as the system's
//! (touchgest_cancel_system), which keeps an armed chord for the pen's next stroke.

use crate::flash::{AtEdges, Lifts, PenNow, EDGE_BAND_MM};
use crate::hand::{self, HandJudge};
use crate::penstats::PenStats;
use crate::trace::{self, Trace};
use crate::wire::{self, Record};
use grimoire::hidkeys::{hidkeys_event, hidkeys_mods, hidkeys_name, hidkeys_pointer_mods, hidkeys_set_mods_held, HidKeys, HidKind, HidPress};
use grimoire::prelude::*;
use std::collections::VecDeque;

/// How many turns have the side strip's state written down at them (`Pens::at_turn`), as many as
/// screen.rs writes the whole pictures of.
const TURNS_TOLD: u32 = 8;
/// The first downs of the pen's tip after a start whose lean goes into the log, as the digitizer
/// reported it and as the core is given it (`base` and `rot`): a lean toward a named edge says
/// whether the turn is right. The pen's stats say only how far it leans, which a wrong turn keeps.
const LEANS_TOLD: u32 = 40;
/// The first touches after a start whose summary goes into the log (`TouchSummary`): how many contacts,
/// how large the largest was, and what became of it. A palm's size against a fingertip's is what
/// port issue #2 needs, from the testers' tablets too, which keep no touch trace (trace.rs), and so
/// is what the hand judge saw of a pair as it formed and why it ruled (hand.rs).
const TOUCHES_TOLD: u32 = 40;
/// The system's cancel of contacts held still has a line of its own every time, past TOUCHES_TOLD
/// (`CancelLog`): whether the system takes fingers held still as the pen comes is what tells the
/// chords' two paths apart (the fingers kept, or kept loose for the pen's next stroke). Held still:
/// every contact down this long at least (ms, since the latest landed) ...
const CANCEL_HELD_MS: u32 = 100;
/// ... and none of them moved more than this from where it landed (mm). A chord kept is told
/// whatever these say.
const CANCEL_STILL_MM: f32 = 3.0;
/// At most this many of those lines in a minute of the records' clock; past it, the first cancel of
/// a later minute says how many were not written.
const CANCELS_A_MINUTE: u32 = 120;
/// The recognizer's chord notes (armed, kept, ended, a near miss) have the same guard: at most this
/// many lines in a minute of the records' clock, and the first of a later minute says how many were
/// not written. A resting hand can arm and end a chord every half second.
const NOTES_A_MINUTE: u32 = 120;

/// The system's cancels of contacts held still (or the recognizer's chord notes), for their lines:
/// how many so far, and the flood guard's minute (its start by the records' clock, the lines written
/// in it, the ones not).
#[derive(Clone, Copy, Debug, Default)]
struct CancelLog {
    n: u32,
    started: bool,
    minute_k: u32,
    written: u32,
    unwritten: u32,
}

impl CancelLog {
    /// One more at `k_ms`, at most `cap` lines a minute: whether its line is written, and first,
    /// when a new minute begins, how many of the last minute's were not.
    fn admit(&mut self, k_ms: u32, cap: u32) -> (bool, Option<u32>) {
        self.n += 1;
        let mut before = None;
        if !self.started || k_ms.wrapping_sub(self.minute_k) as i32 >= 60_000 {
            before = (self.unwritten > 0).then_some(self.unwritten);
            *self = CancelLog { n: self.n, started: true, minute_k: k_ms, ..CancelLog::default() };
        }
        if self.written < cap {
            self.written += 1;
            (true, before)
        } else {
            self.unwritten += 1;
            (false, before)
        }
    }
}

/// The line for the system's cancel number `n`: what was down (`held`, read just before it), the
/// pen as `pen` says it, and what became of a chord (`out`, the recognizer's answer to the cancel).
fn cancel_line(n: u32, held: &TgHeld, pen: &str, out: &TgOut) -> String {
    let chord = match (out.note, held.chord) {
        (TgNote::Loose { .. }, Some((slot, armed_ms))) => {
            format!("a chord armed {armed_ms} ms before ({}): kept for the pen's next stroke", touchgest_chord_slot_name(slot))
        }
        (TgNote::Loose { .. }, None) => "one finger ready: kept for the pen's next stroke".to_string(),
        _ => "no chord".to_string(),
    };
    format!(
        "touch: the system's cancel #{n}: {} contact{}, held {} ms, still ({:.1} mm at most), the pen {pen}, {chord}",
        held.n,
        if held.n == 1 { "" } else { "s" },
        held.held_ms,
        held.far_mm
    )
}

/// The pen's last records by their own clock (k_ms), for the system's cancel's line.
#[derive(Clone, Copy, Debug, Default)]
struct PenClock {
    /// a pen record came since the start (or the last wake)
    seen: bool,
    /// its last record, its tip's last down, its last leaving
    last_k: u32,
    down_k: u32,
    left_k: u32,
}

/// One touch, from its first contact to its last lift or the system's cancel, for the log
/// (`TOUCHES_TOLD`).
#[derive(Clone, Copy, Debug, Default)]
struct TouchSummary {
    /// the recognizer's clock at its first frame (ms)
    began: u32,
    /// the most contacts down at once
    most: usize,
    /// the largest contact size seen, in the recognizer's units (the panel's 0..255)
    major: i32,
    /// the pen was near (or on the glass) at some frame
    pen: bool,
    /// what the two-finger session it became did: 0 nothing moved, 1 zoom, 2 pan, 3 swipe
    moved: i32,
    /// the recognizer's last decision in it
    outcome: TgOutcome,
    /// the hand judge's ruling: the touch was taken for a hand at rest (hand.rs)
    hand: Option<hand::Verdict>,
    /// its pair of contacts as it formed, when one did (the last one)
    pair: Option<hand::Landing>,
}

/// The log's line for touch number `n`, ended at `k_ms` (by the system's cancel when `cancelled`).
fn touch_line(n: u32, t: &TouchSummary, k_ms: u32, cancelled: bool) -> String {
    let moved = match t.moved {
        1 => "zoomed",
        2 => "panned",
        3 => "swiped",
        _ => "moved nothing",
    };
    let outcome = match (t.outcome, t.hand) {
        (TgOutcome::None, _) => String::new(),
        (TgOutcome::Fired(id), _) => format!(", fired {}", touchgest_gesture_name(id)),
        (TgOutcome::Rejected(TgReject::Hand), Some(v)) => format!(", refused (hand: {v})"),
        (TgOutcome::Rejected(r), _) => format!(", refused ({})", touchgest_reject_name(r)),
        (TgOutcome::Chord(slot), _) => format!(", chord ({})", touchgest_chord_slot_name(slot)),
    };
    // (a ruling the recognizer's own decision in the same frame wrote over)
    let hand = match (t.outcome, t.hand) {
        (TgOutcome::Rejected(TgReject::Hand), _) | (_, None) => String::new(),
        (_, Some(v)) => format!(", taken for a hand ({v})"),
    };
    let pair = t.pair.map_or(String::new(), |l| format!(", {l}"));
    format!(
        "touch: #{n}, {} contact{} at most, the largest {} (the panel's 0..255), {} ms, the pen {}, {moved}{outcome}{hand}{pair}{}",
        t.most,
        if t.most == 1 { "" } else { "s at once" },
        t.major,
        k_ms.wrapping_sub(t.began),
        if t.pen { "near" } else { "away" },
        if cancelled { ", ended by the system's cancel" } else { "" }
    )
}

/// A keyboard or controller the shell announced: what the core's own devices keep of one
/// (input_evdev.rs), with the system's id for it in place of a device node.
struct Hid {
    device: i32,
    name: FixedStr<41>,
    kind: HidKind,
    vendor: u16,
    product: u16,
    keys: HidKeys,
}

pub(crate) struct Pens {
    /// where the records come from (the shell's pipe), or -1
    pub fd: i32,
    /// the core's extra descriptor: a poll returns early when it is readable
    pub watch_fd: i32,
    /// the last poll came back because that descriptor was readable (input.rs: the core's poll
    /// returns 0 early then, which a wait cut into pieces must not swallow)
    pub watched: bool,
    pub w: f32,
    pub h: f32,
    /// the core's logical screen is the panel turned this many quarters clockwise
    pub rot: i32,
    /// the digitizer reports the pen's lean in a frame this many quarters back from the upright
    /// window's (screen.rs, `SCAN_TURN`: the Nomad's, whose driver scans the panel sideways), while
    /// its place comes upright: the lean is turned by this and `rot` together
    pub base: i32,
    /// how the tablet is held, as the shell's sensor last said (quarter turns clockwise); None
    /// until it says anything (no sensor, or not yet)
    pub turn: Option<i32>,
    /// the keyboards and controllers attached now, and whether their keys are read at all (the
    /// core says: only while its Shortcuts setting is on, as on its other devices)
    hids: Vec<Hid>,
    keys_on: bool,
    /// the system may have drawn on the panel since the display half last looked: the app was
    /// away (a resume), or the shell said something of the system's came over it (`covered`)
    pub system_drew: bool,
    /// when the pen's last record came (now_ms)
    pen_at: u32,
    /// when a finger's last record came (now_ms)
    touch_at: u32,
    /// when the last finger lifted and when the last touch at the right edge ended, and the touch
    /// going on at an edge, by the times their records were read: the flash's holds after them and
    /// while one is down (flash.rs, the notes, 4)
    pub(crate) lifts: Lifts,
    /// when the tip was last on the glass: its last down, move or up record (now_ms), 0 for never
    tip_at: u32,
    /// a finger is down: the last touch record was not the last lift or the system's cancel
    fingers: bool,
    /// when the tip came down since the flashes last looked (now_ms; flash.rs counts them)
    downs: Vec<u32>,
    /// the owner's writing, for the log (penstats.rs)
    pub stats: PenStats,
    /// since when the pen has been near without a second's silence (now_ms)
    near_since: u32,
    /// the tip came down and the display half has not been told: how long the pen had been near (ms)
    stroke_start: Option<u32>,
    buf: Vec<u8>,
    queue: VecDeque<InEvent>,
    ended: bool,
    side: bool,
    side2: bool,
    pub dpi: f32,
    /// the core's touch recognizer, and the pen as it wants to know it
    tg: TouchGest,
    tpen: TgPen,
    /// the hand at rest told from fingers, before the recognizer (hand.rs), and what the screen in
    /// front allows a touch, as the core last pushed it (its keyboard's keys)
    hand: HandJudge,
    view: TgView,
    /// a touch record came in this read: the recognizer's clock needs no tick
    touched: bool,
    /// the shell said the screen is not the app's now (asleep, or another app in front)
    pub away: bool,
    /// the shell said the system drew over the app and is gone: the panel is owed a clean repaint
    pub exposed: bool,
    /// the shell said something of the system's is over the app (its side menu, its toolbar, a
    /// dialog), and has not said since that it is gone: the system may draw on the panel at any
    /// moment, so nothing the display half or the flashes knew of it holds (lib.rs, panel_news).
    /// Until the exposure, a pause or a resume; never while away, where the wake draws it all.
    pub covered: bool,
    /// a cover newly read, and an exposure, that lib.rs has not passed on to the flashes yet: the
    /// cover's line, and the flash held under the window started again (lib.rs, panel_news)
    pub cover_news: bool,
    pub exposed_news: bool,
    /// the shell said the screen went away, or came back, since the display half last looked
    pub paused: bool,
    pub resumed: bool,
    /// the display lab's numbers the shell sent since lib.rs last looked (the newest; lab.rs)
    pub lab: Option<[u8; crate::lab::NUMBERS]>,
    pub battery: Battery,
    /// whether Wi-Fi and Bluetooth are on, as the shell last said (None: not known; the status bar
    /// then leaves that radio out)
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// whether the system has a browser, as the shell last said (wire.rs, LINKS); None before it says,
    /// when the program's start (GRIMOIRE_LINKS) stands
    pub links: Option<bool>,
    /// the side strip's keys so far (none of them is anything here: `take`), when the last came
    /// (now_ms, 0 for never; the cover's line says it), and how many turns had the strip's state
    /// written down (`at_turn`)
    pub strip_keys: u32,
    pub(crate) strip_at: u32,
    turns_told: u32,
    /// how many of the tip's downs had their lean written down (`LEANS_TOLD`)
    leans_told: u32,
    /// the touch going on now, and how many were written down (`TOUCHES_TOLD`)
    touch_now: Option<TouchSummary>,
    touches_told: u32,
    /// the system's cancels of contacts held still, and the pen's times, for their lines
    cancels: CancelLog,
    /// the recognizer's chord notes, for their flood guard
    notes: CancelLog,
    pclock: PenClock,
    /// the owner's touch trace, when the core asked for one (trace.rs)
    trace: Trace,
    pub sample_hook: Option<fn(&mut InEvent)>,
    pub batch_hook: Option<fn()>,
    /// the touch lines written to the log (the tests read them)
    #[cfg(test)]
    said: Vec<String>,
}

impl Default for Pens {
    fn default() -> Self {
        Pens {
            fd: -1,
            watch_fd: -1,
            watched: false,
            w: 1.0,
            h: 1.0,
            rot: 0,
            base: 0,
            turn: None,
            hids: Vec::new(),
            keys_on: false,
            system_drew: false,
            pen_at: 0,
            touch_at: 0,
            lifts: Lifts::default(),
            tip_at: 0,
            fingers: false,
            downs: Vec::new(),
            stats: PenStats::default(),
            near_since: 0,
            stroke_start: None,
            buf: Vec::new(),
            queue: VecDeque::new(),
            ended: false,
            side: false,
            side2: false,
            dpi: 300.0,
            tg: TouchGest::default(),
            tpen: TgPen::default(),
            hand: HandJudge::default(),
            view: TgView::default(),
            touched: false,
            away: false,
            exposed: false,
            covered: false,
            cover_news: false,
            exposed_news: false,
            paused: false,
            resumed: false,
            lab: None,
            battery: Battery { percent: -1, charging: false },
            wifi: None,
            bluetooth: None,
            links: None,
            strip_keys: 0,
            strip_at: 0,
            turns_told: 0,
            leans_told: 0,
            touch_now: None,
            touches_told: 0,
            cancels: CancelLog::default(),
            notes: CancelLog::default(),
            pclock: PenClock::default(),
            trace: Trace::default(),
            sample_hook: None,
            batch_hook: None,
            #[cfg(test)]
            said: Vec::new(),
        }
    }
}

/// The owner's median raw pressure on this tablet with the Supernote pen: ink1's pen log over 219
/// strokes of his own writing (2026-11-26 08:14, every tool but the eraser end, which the log
/// leaves out): p10 0.127, p25 0.163, p50 0.211, p75 0.249, p90 0.284, max 0.538. Another pen can
/// read the same hand differently (the Kindle Scribe's pen works here too): if he changes pen,
/// refit from the pen log's raw percentiles (penstats.rs).
const FIT_FROM_P50: f64 = 0.211;
/// His median raw pressure on the Kindle Scribe, from his backup of 2026-11-11 (his own notebooks,
/// 144 pages; no guests' pages). Each page's own percentiles are taken, as one sitting is what
/// the tablet's log measures, and their median over the 135 pages with 2000 samples or more, all
/// his tools together but the eraser (the log here cannot tell his tools apart either): p10 0.225,
/// p25 0.390, p50 0.547, p75 0.669, p90 0.749. By tool, p50 over the same pages: ballpoint (59
/// pages, 8274 strokes in all) 0.523, mechanical pencil (44, 6764) 0.545, fountain pen (27, 2772)
/// 0.570, pencil (21, 1947) 0.602.
const FIT_TO_P50: f64 = 0.547;
/// How much the curve spreads his range, as a slope in log-odds about the median: the value that
/// best fits p10, p25, p75 and p90 onto the target (least squares on the pressures: 2.26, rms
/// 0.011; 2.2 to 2.3 all fit within 0.001 of that).
const FIT_SPREAD: f64 = 2.25;

/// The tip's raw pressure (0..1, from the wire) as the Kindle's pen would read the same hand:
/// what the core's tools were tuned on, and how the Kindle gives them its own raw pressure
/// (input_evdev.rs, ABS_PRESSURE / 4095; brush.rs takes it as it comes). He writes at about 0.37
/// times the Kindle's pressure here, so with no fit his pencil drew 61% of the Kindle's ink for the
/// same writing (his 1945 Kindle pencil strokes drawn again by the core's brush at this tablet's
/// pressure and lean, today's pencil defaults); with it, 97%.
///
/// A straight line in log-odds, with logit x = ln(x / (1 - x)):
///   logit f(q) = logit(FIT_TO_P50) + FIT_SPREAD * (logit q - logit(FIT_FROM_P50))
/// So 0 stays 0 and 1 stays 1, and it rises everywhere between. His median here becomes the
/// Kindle's, and his p10 to p90 come out 0.235, 0.372, 0.547, 0.662, 0.746 (the target above
/// within 0.02). His hardest press, 0.538, comes out 0.971: below 1, and a harder press still adds
/// (slope 0.26 there; the Kindle's own per-page p99, all tools: 0.86). (A one-parameter
/// 1 - (1 - q)^n through the median squeezes his range: p10 0.38, p90 0.69.)
///
/// Below 0.074 the line would give less than it is given (near 0 it goes as q^2.25): nothing was
/// measured there (his p10 is 0.127), and everything measured reads lower here than on the Kindle.
/// So below that the raw pressure goes as it came: a stroke's light ends stay as they were, and so
/// does the marker's deadzone (pressure_floor 0.01, brush.rs brush_dab). The two meet at 0.074,
/// and the curve still rises there (slope 1, then 2.25).
///
/// For one tool at his median this is what Pen feel's "Pressure full at" 0.40 already does (0.53
/// against 0.55, the graphite's fill too: brush.rs brush_pressure). He tried that on ink1 and
/// called it "super washed out", yet the core's own picture of his strokes at that setting is
/// darker than without it (45% of their inked pixels at L8 or darker, against 32%; the Kindle's
/// 30%). If that look comes back with this fit, its cause is after the brush (the display path),
/// not the pressure.
///
/// The lean needs no fit: both devices give degrees (the Kindle's digitizer -9000..9000 in
/// hundredths, input_evdev.rs tilt_deg; this one's in Android's tilt axes, ScreenView.kt), and
/// both p10s agree (29.9 here; 28.4 to 30.6 there). His p50 and p90 are lower here (35.5 and 40.4
/// against about 40 and 44 to 47), which makes the pencil narrower and darker (brush.rs,
/// tilt_size and tilt_opacity), not lighter.
pub fn pressure_fit(q: f32) -> f32 {
    // (NaN, and anything at or below 0, is no pressure; 1 and above is full)
    if q.is_nan() || q <= 0.0 {
        return 0.0;
    }
    if q >= 1.0 {
        return 1.0;
    }
    let logit = |x: f64| (x / (1.0 - x)).ln();
    let l = logit(FIT_TO_P50) + FIT_SPREAD * (logit(q as f64) - logit(FIT_FROM_P50));
    // (never below what it is given: see above)
    (1.0 / (1.0 + (-l).exp())).max(q as f64) as f32
}

/// The system's nanoseconds as the core's two clocks for a sample: milliseconds and microseconds
/// of CLOCK_MONOTONIC, wrapping (input.rs, k_ms and k_us).
fn kernel_times(t_ns: i64) -> (u32, u32) {
    ((t_ns / 1_000_000) as u64 as u32, (t_ns / 1000) as u64 as u32)
}

impl Pens {
    pub(crate) fn open(&mut self) -> i32 {
        if self.fd < 0 {
            return -1;
        }
        // SAFETY: fcntl on a descriptor this process was handed; a failure leaves it blocking, and
        // reads then only happen after poll said there is something.
        unsafe {
            let flags = libc::fcntl(self.fd, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(self.fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        touchgest_init(&mut self.tg, self.dpi);
        touchgest_set_slots(&mut self.tg, 10);
        0
    }

    /// What the screen in front allows a touch (the core pushes it as it changes).
    pub(crate) fn set_view(&mut self, v: TgView) {
        self.view = v;
        touchgest_set_view(&mut self.tg, v);
    }

    /// The core's logical screen (px): the panel's sides swapped when it is turned a quarter.
    fn logical_size(&self) -> (f32, f32) {
        if self.rot & 1 != 0 {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        }
    }

    /// The core asks for its touch trace at `path`, or for none (trace.rs).
    pub(crate) fn trace_to(&mut self, path: Option<&str>) {
        let screen = self.trace_screen();
        self.trace.open(path, now_ms(), screen);
    }

    /// The core's screen turned: the trace says so before its next frame.
    pub(crate) fn set_rotation(&mut self, quarter_turns: i32) {
        self.rot = quarter_turns & 3;
        let screen = self.trace_screen();
        self.trace.header(screen);
    }

    fn trace_screen(&self) -> trace::Screen {
        let (w, h) = (self.w.round() as i32, self.h.round() as i32);
        let (w, h) = if self.rot & 1 != 0 { (h, w) } else { (w, h) };
        (self.rot, w, h, self.dpi)
    }

    /// The recognizer's events, in its order, read now.
    fn push_out(&mut self, out: &TgOut) {
        let now = now_ms();
        for e in &out.ev[..out.n] {
            let mut e = *e;
            e.t_ms = now;
            e.key_mods |= self.pointer_mods(e.type_);
            self.queue.push_back(e);
        }
    }

    /// A touch line into the log.
    fn say(&mut self, line: &str) {
        grimoire::util::qlog_str(line);
        #[cfg(test)]
        self.said.push(line.to_owned());
    }

    /// The recognizer's chord note (armed, kept, ended, a near miss) into the log, in the line the
    /// core's other devices write (touchgest_note_line), under the flood guard (NOTES_A_MINUTE), and
    /// a chord's end into the trace.
    fn tg_note(&mut self, k_ms: u32, out: &TgOut) {
        let mut line = String::new();
        if touchgest_note_line(out, &mut line) {
            let (write, before) = self.notes.admit(k_ms, NOTES_A_MINUTE);
            if let Some(m) = before {
                self.say(&format!("touch: {m} more chord notes not written (at most {NOTES_A_MINUTE} lines a minute)"));
            }
            if write {
                self.say(&line);
            }
        }
        if !self.away {
            self.trace.note(k_ms, out);
        }
    }

    /// A decision the recognizer made away from a frame (a tick's, the pen's): the touch going on
    /// keeps it for its line.
    fn summary_outcome(&mut self, o: TgOutcome) {
        if let (Some(t), false) = (self.touch_now.as_mut(), o == TgOutcome::None) {
            t.outcome = o;
        }
    }

    /// The pen's news for the recognizer (touchgest_pen): with no chord it ends the fingers down at
    /// the pen's arrival or touch, as the pen always did; with one armed it keeps them and judges
    /// where the pen came. Its answer is queued and its note logged; the judge's word for the trace's
    /// pen line, when the judge ran.
    fn pen_news(&mut self, k_ms: u32, news: TgPenNews) -> Option<&'static str> {
        let mut out = TgOut::default();
        touchgest_pen(&mut self.tg, k_ms, news, &mut out);
        self.hand.answered(&out);
        self.push_out(&out);
        self.summary_outcome(out.outcome);
        self.tg_note(k_ms, &out);
        touchgest_trace_judge(&out)
    }

    /// The pen at `k_ms` (the records' clock), for the system's cancel's line.
    fn pen_state(&self, k_ms: u32) -> String {
        let ago = |at: u32| (k_ms.wrapping_sub(at) as i32).max(0);
        let c = &self.pclock;
        if !c.seen {
            "not seen yet".to_string()
        } else if self.tpen.touching {
            format!("touching (down {} ms)", ago(c.down_k))
        } else if self.tpen.prox {
            format!("hovering (its last sample {} ms before)", ago(c.last_k))
        } else {
            format!("away (left {} ms before)", ago(c.left_k))
        }
    }

    /// The system's cancel at `k_ms` of what `held` says was down, which the recognizer answered
    /// with `out`: its line when the contacts were held still or a chord was kept, past
    /// TOUCHES_TOLD, under the flood guard.
    fn cancel_told(&mut self, k_ms: u32, held: &TgHeld, out: &TgOut) {
        let still = held.n > 0 && held.held_ms >= CANCEL_HELD_MS && held.far_mm <= CANCEL_STILL_MM;
        if !still && !matches!(out.note, TgNote::Loose { .. }) {
            return;
        }
        let (write, before) = self.cancels.admit(k_ms, CANCELS_A_MINUTE);
        if let Some(m) = before {
            self.say(&format!("touch: {m} more of the system's cancels not written (at most {CANCELS_A_MINUTE} lines a minute)"));
        }
        if write {
            let line = cancel_line(self.cancels.n, held, &self.pen_state(k_ms), out);
            self.say(&line);
        }
    }

    // ---- keyboards and controllers --------------------------------------------------------------

    /// The modifier keys held on the keyboards, for a pen or touch event (a modifier alone is an
    /// event only for an open app: Shift held while New page is tapped opens its count pad).
    fn pointer_mods(&self, t: InType) -> u32 {
        hidkeys_pointer_mods(t, self.hids.iter().filter(|h| h.kind == HidKind::Keyboard).map(|h| &h.keys))
    }

    fn mods_sync(&self) {
        hidkeys_set_mods_held(self.hids.iter().fold(0, |m, h| m | hidkeys_mods(&h.keys)));
    }

    fn announce(&mut self, i: usize, type_: InType) {
        if !self.keys_on {
            return;
        }
        let h = &self.hids[i];
        let e = InEvent {
            type_,
            gamepad: h.kind == HidKind::Gamepad,
            t_ms: now_ms(),
            hid_name: h.name,
            hid_vendor: h.vendor,
            hid_product: h.product,
            ..InEvent::default()
        };
        self.queue.push_back(e);
    }

    /// A keyboard or controller came or went.
    fn hid(&mut self, device: i32, came: bool, controller: bool, vendor: u16, product: u16, raw: &[u8]) {
        let at = self.hids.iter().position(|h| h.device == device);
        if came {
            if at.is_some() {
                return;
            }
            let mut shown = String::new();
            hidkeys_name(&mut shown, 41, raw);
            let kind = if controller { HidKind::Gamepad } else { HidKind::Keyboard };
            self.hids.push(Hid { device, name: FixedStr::from_str(&shown), kind, vendor, product, keys: HidKeys::default() });
            grimoire::util::qlog_str(&format!("input: {} \"{shown}\" came", if controller { "controller" } else { "keyboard" }));
            self.announce(self.hids.len() - 1, InType::HidAttach);
        } else if let Some(i) = at {
            // (what it held gets no release: the core lets a held action go at the detach itself)
            self.announce(i, InType::HidDetach);
            self.hids.remove(i);
            self.mods_sync();
        }
    }

    /// One key, button or direction of an announced device, in the Linux input numbers the core's
    /// shortcuts are written in (type 1 a key with value 1 down and 0 up; type 3 a direction pad's
    /// axis 16 or 17). The core's own rules decide what it is: a new press, a release, or nothing
    /// (a repeat; a modifier alone is a key only an open app takes). `k_ms` is the system's time of
    /// it in the core's milliseconds (the event's own, `kernel_times`), 0 where the wire gives none
    /// (a direction pad's axis): an app's KEY event passes it on (grimoire-scribe #586), so a key
    /// read late is timed when it happened.
    fn key(&mut self, device: i32, type_: i32, code: i32, value: i32, k_ms: u32) {
        if !self.keys_on {
            return;
        }
        let Some(i) = self.hids.iter().position(|h| h.device == device) else { return };
        let mut out = [HidPress::default(); 2];
        let h = &mut self.hids[i];
        let n = hidkeys_event(&mut h.keys, h.kind, type_, code, value, &mut out);
        let (name, vendor, product) = (h.name, h.vendor, h.product);
        for p in &out[..n as usize] {
            self.queue.push_back(InEvent {
                type_: if p.up { InType::KeyUp } else { InType::Key },
                value: p.code,
                key_mods: p.mods as u32,
                gamepad: p.gamepad,
                t_ms: now_ms(),
                k_ms,
                hid_name: name,
                hid_vendor: vendor,
                hid_product: product,
                ..InEvent::default()
            });
        }
        if type_ == 1 {
            self.mods_sync();
        }
    }

    /// The core's Shortcuts setting: keys are read only while it is on. Turned on, it hears of the
    /// devices that are there.
    pub(crate) fn set_keys_on(&mut self, on: bool) {
        if on == self.keys_on {
            return;
        }
        self.keys_on = on;
        if on {
            for i in 0..self.hids.len() {
                self.announce(i, InType::HidAttach);
            }
        } else {
            for h in &mut self.hids {
                h.keys = HidKeys::default();
            }
            self.mods_sync();
        }
    }

    /// The devices attached, for the core's Shortcuts sheet.
    pub(crate) fn hid_list(&self, out: &mut [InputHid]) -> i32 {
        let n = self.hids.len().min(out.len());
        for (o, h) in out.iter_mut().zip(&self.hids) {
            *o = InputHid { name: h.name, gamepad: h.kind == HidKind::Gamepad, held: false, switch_layout: false, vendor: h.vendor, product: h.product };
        }
        n as i32
    }

    /// A place on the panel, in the system's upright pixels, on the core's logical screen: the
    /// panel turned `rot` quarters clockwise, as the core's own devices map it (panel_to_logical).
    pub(crate) fn to_logical(&self, px: f32, py: f32) -> (f32, f32) {
        let (w, h) = (self.w - 1.0, self.h - 1.0);
        match self.rot & 3 {
            1 => (h - py, px),
            2 => (w - px, h - py),
            3 => (py, w - px),
            _ => (px, py),
        }
    }

    /// And back.
    pub(crate) fn to_panel(&self, lx: f32, ly: f32) -> (f32, f32) {
        let (w, h) = (self.w - 1.0, self.h - 1.0);
        match self.rot & 3 {
            1 => (ly, h - lx),
            2 => (w - lx, h - ly),
            3 => (w - ly, lx),
            _ => (lx, ly),
        }
    }

    /// An event at a place on the panel (px, py): x and y on the logical screen, nx and ny the
    /// panel's own, as on the core's other devices.
    fn event(&self, type_: InType, px: f32, py: f32, t_ns: i64) -> InEvent {
        let (k_ms, k_us) = kernel_times(t_ns);
        let (x, y) = self.to_logical(px, py);
        InEvent { type_, x, y, nx: px / self.w, ny: py / self.h, t_ms: now_ms(), k_ms, k_us, ..InEvent::default() }
    }

    /// The driver should be kept awake: the pen said something within the last WARM_AFTER_MS,
    /// near, writing or just gone, or a finger did. A hand that lifts between two words takes the
    /// pen out of the digitizer's reach for a moment, a pen that rests on the glass says nothing
    /// new, and the palm often lands before the tip does.
    pub(crate) fn warm_wanted(&self) -> bool {
        let lately = |at: u32| at != 0 && now_ms().wrapping_sub(at) < crate::screen::WARM_AFTER_MS;
        lately(self.pen_at) || lately(self.touch_at)
    }

    /// The pen and the fingers at `now`, as the flash's gate asks about them (flash.rs).
    pub(crate) fn pen_now(&self, now: u32) -> PenNow {
        // (a record read after `now` was taken may be a millisecond ahead of it)
        let ago = |at: u32| (at != 0).then(|| (now.wrapping_sub(at) as i32).max(0) as u32);
        let (finger_ms, edge_ms) = self.lifts.since(now, self.fingers);
        let edges = self.at_edges(now);
        PenNow {
            touching: self.tpen.touching,
            near: self.tpen.prox && !self.tpen.touching,
            finger: self.fingers,
            quiet_ms: ago(self.pen_at),
            touch_ms: ago(self.tip_at),
            finger_ms,
            edge_ms,
            edge_down_ms: edges.down_ms(),
            top_ms: edges.top_ms,
        }
    }

    /// A contact's x is in the right-edge band (flash.rs, EDGE_BAND_MM): the wire's x, in the
    /// upright window's pixels, whatever the core's turn, since the side strip and the system's
    /// side menu stay where they are when the tablet turns. 60 pixels at 300 dpi: x 1860 and up of
    /// the Manta's 1920, 1344 and up of the Nomad's 1404.
    fn in_edge_band(&self, x: f32) -> bool {
        x >= self.w - (EDGE_BAND_MM * self.dpi / 25.4).round()
    }

    /// A contact's y is at the top edge, where the system's status bar is pulled down from: the
    /// same width down from the upright window's top (y under 60 at 300 dpi), the wire's y, since
    /// the status bar stays there too.
    fn in_top_band(&self, y: f32) -> bool {
        y < (EDGE_BAND_MM * self.dpi / 25.4).round()
    }

    /// The touches at the right edge and the top edge, where the system's slides start, as the
    /// second look at a staged clean asks about them (flash.rs, `finger_since_said`), at `now`.
    pub(crate) fn at_edges(&self, now: u32) -> AtEdges {
        self.lifts.at_edges(now, self.fingers)
    }

    /// When the tip came down since this was last asked (now_ms, oldest first).
    pub(crate) fn take_downs(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.downs)
    }

    /// The tip came down since this was last asked: how long the pen had been near before (ms).
    pub(crate) fn take_stroke_start(&mut self) -> Option<u32> {
        self.stroke_start.take()
    }

    fn pen(&mut self, p: wire::Pen) {
        let before = self.pen_at;
        self.pen_at = now_ms();
        let k_ms = kernel_times(p.t_ns).0;
        let near = p.action != wire::PEN_LEAVE;
        let touching = matches!(p.action, wire::PEN_DOWN | wire::PEN_MOVE);
        let (was_near, was_touching) = (self.tpen.prox, self.tpen.touching);
        let (arrive, down) = (near && !was_near, touching && !was_touching);
        self.pclock.seen = true;
        self.pclock.last_k = k_ms;
        if down {
            self.pclock.down_k = k_ms;
        }
        if was_near && !near {
            self.pclock.left_k = k_ms;
        }
        if touching || p.action == wire::PEN_UP {
            self.tip_at = self.pen_at;
        }
        // (for the display half's notes on a stroke's first updates: screen.rs, `stroke_began`)
        if near && (!self.tpen.prox || before == 0 || self.pen_at.wrapping_sub(before) >= 1000) {
            self.near_since = self.pen_at;
        }
        if down {
            self.stroke_start = Some(self.pen_at.wrapping_sub(self.near_since));
            // (the work pump reads during long work too: each down keeps its own time, the
            // newest 64 at most)
            if self.downs.len() >= 64 {
                self.downs.remove(0);
            }
            self.downs.push(self.pen_at);
        }
        let (lx, ly) = self.to_logical(p.x, p.y);
        let mut judge = None;
        if arrive || down {
            // The pen arrived (or touched) while a finger, likely the palm, was down: the recognizer
            // ends that touch with the off-screen cancel, a pinch with its end, before the pen's own
            // event (the pen always wins); unless fingers held still armed a chord, which keeps them
            // for the pen and judges where it came.
            let busy = touchgest_busy(&self.tg);
            let at = TgPenAt::Pos(lx, ly);
            for (now, news) in [(arrive, TgPenNews::Arrive(at)), (down, TgPenNews::Down(at))] {
                if now {
                    judge = judge.or(self.pen_news(k_ms, news));
                }
            }
            if busy {
                self.hand.stop();
            }
        }
        // (the trace's order of the core's devices: one word a sample)
        let what = if arrive {
            Some("prox")
        } else if down {
            Some("down")
        } else if !touching && was_touching {
            Some("up")
        } else if !near && was_near {
            Some("leave")
        } else {
            None
        };
        if let Some(what) = what.filter(|_| !self.away) {
            self.trace.pen(k_ms, what, judge);
        }
        self.tpen.prox = near;
        self.tpen.touching = touching;
        if touching {
            self.tpen.last = (lx, ly);
        }
        match p.action {
            wire::PEN_HOVER => self.tpen.hover = Some((lx, ly, k_ms)),
            wire::PEN_LEAVE => {
                self.tpen.left_ms = now_ms();
                self.tpen.hover = None;
            }
            _ => {}
        }
        // A button's change is its own event, before the sample that carries the new state.
        let (first, second) = (p.buttons & wire::BUTTON_FIRST != 0, p.buttons & wire::BUTTON_SECOND != 0);
        for (now, held, value) in [(first, self.side, 0), (second, self.side2, 2)] {
            if now != held {
                if value == 0 {
                    self.side = now;
                } else {
                    self.side2 = now;
                }
                let mut e = self.event(InType::PenButton, p.x, p.y, p.t_ns);
                e.value = value;
                e.side_button = self.side;
                e.side_button2 = self.side2;
                e.eraser = p.tool == wire::TOOL_ERASER;
                self.queue.push_back(e);
            }
        }
        let type_ = match p.action {
            wire::PEN_DOWN => InType::PenDown,
            wire::PEN_MOVE => InType::PenMove,
            wire::PEN_UP => InType::PenUp,
            wire::PEN_HOVER => InType::PenHover,
            _ => InType::PenLeave,
        };
        let mut e = self.event(type_, p.x, p.y, p.t_ns);
        // Pressure only while touching: the tip's as the Kindle's pen reads the same hand
        // (pressure_fit); the eraser end's as it comes (the fit is of his writing: the log leaves
        // the eraser end out). The tip's erasing is fitted too (the Eraser tool, and the side
        // button's erase on a pen that has one): the eraser's width follows pressure (editor.rs
        // erase_segment), 4.7 mm at his median raw and 7.5 mm fitted, as the Kindle's pen would
        // read the same hand.
        e.pressure = match type_ {
            InType::PenDown | InType::PenMove if p.tool == wire::TOOL_ERASER => p.pressure.clamp(0.0, 1.0),
            InType::PenDown | InType::PenMove => pressure_fit(p.pressure),
            _ => 0.0,
        };
        // A lean turns like a step on the screen does (the core's calib_tilt), from the frame the
        // digitizer reports it in (`base`).
        (e.tilt_x, e.tilt_y) = match (self.rot + self.base) & 3 {
            1 => (-p.tilt_y, p.tilt_x),
            2 => (-p.tilt_x, -p.tilt_y),
            3 => (p.tilt_y, -p.tilt_x),
            _ => (p.tilt_x, p.tilt_y),
        };
        e.eraser = p.tool == wire::TOOL_ERASER;
        if type_ == InType::PenDown && !e.eraser && self.leans_told < LEANS_TOLD {
            self.leans_told += 1;
            grimoire::util::qlog_str(&format!(
                "pen: down #{} at ({:.0}, {:.0}) of the window, leaning ({:.1}, {:.1}) as reported, ({:.1}, {:.1}) on the core's screen (turned {} + {})",
                self.leans_told, p.x, p.y, p.tilt_x, p.tilt_y, e.tilt_x, e.tilt_y, self.rot & 3, self.base
            ));
        }
        e.side_button = self.side;
        e.side_button2 = self.side2;
        e.key_mods |= self.pointer_mods(type_);
        // (the wire's pressure, before any clamp; the lean as the core gets it)
        self.stats.pen(p.action, e.eraser, p.pressure, e.tilt_x, e.tilt_y, self.pen_at);
        if let Some(hook) = self.sample_hook {
            hook(&mut e);
        }
        self.queue.push_back(e);
        // After the pen's own event: its lift and its leaving (a lasso finishes before the chord
        // that drew it ends), and each hover sample's place (a chord whose judge waits for one).
        if was_touching && !touching {
            self.pen_news(k_ms, TgPenNews::Up);
        }
        if p.action == wire::PEN_HOVER {
            self.pen_news(k_ms, TgPenNews::Hover(TgPenAt::Pos(lx, ly)));
        }
        if was_near && !near {
            self.pen_news(k_ms, TgPenNews::Leave);
        }
    }

    fn contact(&self, f: &wire::Finger) -> TgContact {
        let (x, y) = self.to_logical(f.x, f.y);
        TgContact {
            id: f.id,
            slot: f.id,
            x,
            y,
            nx: f.x / self.w,
            ny: f.y / self.h,
            // (the system scales the panel's 0..255 contact size up by about 12.5; the recognizer's
            // numbers are the panel's)
            major: (f.major / 12.55).round() as i32,
            tool: 0,
            pressure: (f.pressure.clamp(0.0, 1.0) * 255.0) as i32,
        }
    }

    /// A touch record is a frame for the recognizer: the contacts still down, and the ones this
    /// record lifts, with where they lifted.
    fn touch(&mut self, t: wire::Touch) {
        let k_ms = kernel_times(t.t_ns).0;
        self.touched = true;
        self.touch_at = now_ms();
        // (a further finger's lift leaves one down)
        self.fingers = !matches!(t.action, wire::TOUCH_UP | wire::TOUCH_CANCEL);
        // The flash waits a while after the touch ends, longer when it was at the right edge: it
        // may be the start of the system's side menu or status bar (flash.rs, the notes, 4). A
        // touch there, or at the top edge, holds it past the cap while it is down too, and stops a
        // staged clean.
        let edge = t.fingers.iter().any(|f| self.in_edge_band(f.x));
        let top = t.fingers.iter().any(|f| self.in_top_band(f.y));
        self.lifts.touch(self.touch_at, t.action == wire::TOUCH_DOWN, edge, top, !self.fingers);
        let mut out = TgOut::default();
        if t.action == wire::TOUCH_CANCEL {
            // The system took the contacts away (its own palm rejection as the pen comes near):
            // whatever was going on ends without a lift in its place, and nothing is down (the
            // recognizer's cancel, then a frame with nothing down); unless fingers held still had
            // armed a chord, or one finger was ready for one, which the recognizer keeps for the
            // pen's next stroke. What was down is read first, for the cancel's own line.
            let held = touchgest_held_info(&self.tg, k_ms);
            self.hand.clear();
            touchgest_cancel_system(&mut self.tg, k_ms, &self.tpen, &mut out);
            self.push_out(&out);
            if !self.away {
                self.trace.cancel(k_ms);
            }
            self.touch_seen(None, &out, k_ms);
            self.tg_note(k_ms, &out);
            self.cancel_told(k_ms, &held, &out);
            self.touch_ended(k_ms, true);
            return;
        }
        let mut frame = TgFrame { k_ms, ..TgFrame::default() };
        for (i, f) in t.fingers.iter().enumerate() {
            let c = self.contact(f);
            let lifts = match t.action {
                wire::TOUCH_UP => true,
                wire::TOUCH_LESS => i == t.index as usize,
                _ => false,
            };
            if lifts {
                if frame.ended_n < TG_MAX {
                    frame.ended[frame.ended_n] = c;
                    frame.ended_n += 1;
                }
            } else if frame.n < TG_MAX {
                frame.c[frame.n] = c;
                frame.n += 1;
            }
        }
        // A hand at rest (its heel and the fingers beside it) is flagged a palm before the
        // recognizer sees the frame: its own palm paths then end the touch with nothing moved. The
        // ruling goes into the trace and the log as the refusal it is.
        let (w, h) = self.logical_size();
        let ruled = self.hand.judge(&mut frame, self.view.keys, w, h, self.dpi);
        touchgest_frame(&mut self.tg, &frame, &self.tpen, &mut out);
        self.hand.answered(&out);
        if ruled.is_some() && out.outcome == TgOutcome::None {
            out.outcome = TgOutcome::Rejected(TgReject::Hand);
        }
        self.push_out(&out);
        self.touch_seen(Some(&frame), &out, k_ms);
        self.tg_note(k_ms, &out);
        if t.action == wire::TOUCH_UP {
            self.touch_ended(k_ms, false);
        }
    }

    /// A frame the recognizer was given (None: only its cancel) and what it answered, into the
    /// trace and the touch going on (`TouchSummary`).
    fn touch_seen(&mut self, frame: Option<&TgFrame>, out: &TgOut, k_ms: u32) {
        if !self.away {
            if let Some(f) = frame {
                self.trace.frame(f, k_ms);
            }
            self.trace.outcome(k_ms, out.outcome);
        }
        let pen = self.tpen.prox || self.tpen.touching;
        let t = self.touch_now.get_or_insert(TouchSummary { began: k_ms, ..TouchSummary::default() });
        if let Some(f) = frame {
            t.most = t.most.max(f.n);
            for c in f.c[..f.n.min(TG_MAX)].iter().chain(&f.ended[..f.ended_n.min(TG_MAX)]) {
                t.major = t.major.max(c.major);
            }
        }
        t.pen |= pen;
        for e in &out.ev[..out.n] {
            if e.type_ == InType::PinchMove && e.value > 0 {
                t.moved = e.value;
            }
        }
        if out.outcome != TgOutcome::None {
            t.outcome = out.outcome;
        }
        // (the judge forgets them at the last lift, before this frame's line is written)
        if let Some(v) = self.hand.verdict() {
            t.hand = Some(v);
        }
        if let Some(l) = self.hand.landing() {
            t.pair = Some(l);
        }
    }

    /// The last contact lifted, or the system took them all away: the log's line for the first
    /// TOUCHES_TOLD, and what the trace holds goes to its file.
    fn touch_ended(&mut self, k_ms: u32, cancelled: bool) {
        if let Some(t) = self.touch_now.take() {
            if self.touches_told < TOUCHES_TOLD && (t.most > 0 || t.major > 0) {
                self.touches_told += 1;
                let line = touch_line(self.touches_told, &t, k_ms, cancelled);
                self.say(&line);
            }
        }
        self.trace.flush(k_ms);
    }

    fn take(&mut self, record: Record) {
        match record {
            Record::Pen(p) => self.pen(p),
            Record::Touch(t) => self.touch(t),
            Record::Life(wire::LIFE_PAUSE) => {
                self.away = true;
                self.covered = false;
                (self.paused, self.resumed) = (true, false);
                self.queue.push_back(self.event(InType::Sleep, 0.0, 0.0, 0));
            }
            Record::Life(wire::LIFE_RESUME) => {
                self.away = false;
                self.covered = false;
                self.system_drew = true;
                (self.paused, self.resumed) = (false, true);
                self.queue.push_back(self.event(InType::Wake, 0.0, 0.0, 0));
            }
            Record::Life(wire::LIFE_QUIT) => self.queue.push_back(self.event(InType::Quit, 0.0, 0.0, 0)),
            Record::Life(wire::LIFE_EXPOSED) => {
                self.exposed = true;
                self.covered = false;
                self.exposed_news |= !self.away;
            }
            Record::Life(wire::LIFE_COVERED) => {
                if !self.away {
                    self.cover_news |= !self.covered;
                    self.covered = true;
                    self.system_drew = true;
                }
            }
            Record::Battery { percent, charging } => self.battery = Battery { percent, charging },
            Record::Radios { wifi, bluetooth } => {
                self.wifi = wifi;
                self.bluetooth = bluetooth;
            }
            Record::Links(on) => self.links = Some(on),
            // (no event: lib.rs hands them to the display half with the panel's news, before the
            // resume that follows them is acted on)
            Record::Lab(numbers) => self.lab = Some(numbers),
            Record::Turn(quarters) => {
                // The core turns its screen when its settings say to follow the device.
                self.turn = Some(quarters as i32);
                let mut e = self.event(InType::Orientation, 0.0, 0.0, 0);
                e.value = quarters as i32;
                self.queue.push_back(e);
            }
            Record::Key { down, from, repeat, scan, device, t_ns, .. } => {
                // The side strip's keys are the system's and none is the core's. They say nothing
                // of the system's drawing either: the strip sends them for any touch of it, a hand
                // resting on it while writing included (keys 300, 301, 309 and 310, whole streams
                // of them with no slide), and the system decides its two slides from the strip's
                // own reports, which never reach the app (the system's log, 2026-11-25). Through
                // ink1 each key forgot the panel's picture and let a repair go, so a resting hand
                // kept live ink dithered whole. The slide down (the side menu) is told by
                // LIFE_COVERED and LIFE_EXPOSED. The slide up (the system's full refresh, the
                // launcher's refreshScreen) takes no focus and shows no window, but it does send a
                // broadcast, whose action is not known yet (no copy of the launcher has been read),
                // and the system's notes app reloads its page within a few milliseconds of each one
                // (docs/PROBES.md). Until that action is heard (as the side bar's word is, in the
                // shell), nothing here marks the slide up, and the record is kept through it. Nor
                // do the keys hold a flash (flash.rs, the notes, 4): a hand resting on the strip
                // sends several a second, which would keep most flashes after writing to the cap.
                // The cover's line says when the last came.
                if from == wire::FROM_STRIP {
                    self.strip_key();
                } else if repeat == 0 && scan > 0 {
                    self.key(device, 1, scan, down as i32, kernel_times(t_ns).0);
                }
            }
            Record::Hid { device, came, controller, vendor, product, name } => self.hid(device, came, controller, vendor, product, &name),
            Record::Hat { device, axis, value } => self.key(device, 3, 16 + (axis & 1) as i32, value as i32, 0),
            Record::Life(_) | Record::Other(_) => {}
        }
    }

    /// A key of the side strip (`take`): counted, and the count written down at 1, 10, 100 and so
    /// on, so a run's log shows a hand on the strip without a line for each key.
    fn strip_key(&mut self) {
        self.strip_keys = self.strip_keys.wrapping_add(1);
        self.strip_at = now_ms().max(1);
        let n = self.strip_keys;
        if n > 0 && 10u32.pow(n.ilog10()) == n {
            grimoire::util::qlog_str(&format!("input: {n} side-strip key{} so far; the strip's keys are the system's and change nothing here", if n == 1 { "" } else { "s" }));
        }
    }

    /// At one of the first TURNS_TOLD turns of the core's screen (lib.rs): the side strip's keys
    /// and the system's cover as they stand, into the log. Through ink1 a key of the strip forgot
    /// the panel's picture and forced the next gray updates, so a hand on the strip between the
    /// first landscape turn's Full and Ui would have forced the repeat note 6 of screen.rs stops
    /// (plausible for ink1's first turn, not shown by its log). screen.rs writes down whether the
    /// turn's whole pictures went out forced, and this says what the strip and the system's window
    /// were doing then.
    pub(crate) fn at_turn(&mut self, quarters: i32) {
        if self.turns_told >= TURNS_TOLD {
            return;
        }
        self.turns_told += 1;
        let last = if self.strip_at == 0 { "never".to_string() } else { format!("{} ms ago", now_ms().wrapping_sub(self.strip_at)) };
        grimoire::util::qlog_str(&format!(
            "input: at the turn to {quarters} quarters, {} side-strip keys so far (the last {last}), and the system's window {} over the app",
            self.strip_keys,
            if self.covered { "is" } else { "is not" }
        ));
    }

    /// Reads what the shell has sent, without waiting, into the queue. The core's work pump calls
    /// this in the middle of long work too, so the pipe never fills while a page is drawn.
    pub(crate) fn read(&mut self) {
        if self.fd < 0 || self.ended {
            return;
        }
        let mut chunk = [0u8; 16384];
        loop {
            // SAFETY: read fills at most chunk's length of the buffer we own.
            let n = unsafe { libc::read(self.fd, chunk.as_mut_ptr() as *mut libc::c_void, chunk.len()) };
            if n > 0 {
                self.buf.extend_from_slice(&chunk[..n as usize]);
                if (n as usize) < chunk.len() {
                    break;
                }
            } else if n == 0 {
                // The shell closed its end: it is gone, and so is the reason to run.
                self.ended = true;
                let e = self.event(InType::Quit, 0.0, 0.0, 0);
                self.queue.push_back(e);
                break;
            } else {
                let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if e == libc::EINTR {
                    continue;
                }
                break; // nothing more for now (EAGAIN), or an error the next poll will meet again
            }
        }
        let mut at = 0;
        while let Some((record, used)) = wire::parse(&self.buf[at..]) {
            at += used;
            self.take(record);
        }
        self.buf.drain(..at);
        // Fingers held still send nothing: what only time decides (a tap's last lift, a lone
        // finger's wait for its partner, a chord's arm and its windows) is decided by the
        // recognizer's tick.
        if !self.touched && touchgest_busy(&self.tg) {
            let mut out = TgOut::default();
            let k = now_ms();
            touchgest_tick(&mut self.tg, k, &mut out);
            self.hand.answered(&out);
            self.push_out(&out);
            self.summary_outcome(out.outcome);
            self.tg_note(k, &out);
        }
        self.touched = false;
        if let Some(batch) = self.batch_hook {
            batch();
        }
    }

    pub(crate) fn poll(&mut self, ev: &mut InEvent, timeout_ms: i32) -> i32 {
        self.watched = false;
        if self.queue.is_empty() && !self.ended {
            let mut fds = [
                libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.watch_fd, events: libc::POLLIN, revents: 0 },
            ];
            let n = if self.watch_fd >= 0 { 2 } else { 1 };
            // SAFETY: poll reads and writes the n entries of the array we own.
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), n as libc::nfds_t, timeout_ms) };
            self.watched = ready > 0 && n == 2 && fds[1].revents != 0;
            if (ready > 0 && fds[0].revents != 0) || touchgest_busy(&self.tg) {
                // (with a finger down and nothing new, the read is only the recognizer's tick)
                self.read();
            }
        } else if self.queue.is_empty() && self.ended && timeout_ms != 0 {
            // (the quit was taken; nothing will come: do not spin)
            sleep_ms(timeout_ms.clamp(1, 50));
        }
        match self.queue.pop_front() {
            Some(e) => {
                *ev = e;
                1
            }
            None => 0,
        }
    }

    /// After a wake: contacts from before the sleep never get their lift, so none is kept.
    pub(crate) fn reset(&mut self) {
        let mut out = TgOut::default();
        touchgest_cancel(&mut self.tg, now_ms(), &mut out);
        touchgest_frame(&mut self.tg, &TgFrame { k_ms: now_ms(), ..TgFrame::default() }, &TgPen::default(), &mut out);
        self.hand.clear();
        self.tpen = TgPen::default();
        self.pclock = PenClock::default();
        self.fingers = false;
        self.lifts.reset();
    }

    pub(crate) fn close(&mut self) {
        self.queue.clear();
        self.buf.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{encode, Finger, Pen, Touch};
    use grimoire::hidkeys::hidkeys_modifier;

    fn pipe() -> (i32, i32) {
        let mut fds = [0i32; 2];
        // SAFETY: pipe fills the two descriptors of the array we own.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        (fds[0], fds[1])
    }

    fn send(fd: i32, records: &[Record]) {
        let mut bytes = Vec::new();
        for r in records {
            encode(r, &mut bytes);
        }
        // SAFETY: write reads the bytes we own.
        assert_eq!(unsafe { libc::write(fd, bytes.as_ptr() as *const libc::c_void, bytes.len()) }, bytes.len() as isize);
    }

    fn drain(p: &mut Pens) -> Vec<InEvent> {
        let mut out = Vec::new();
        let mut e = InEvent::default();
        while p.poll(&mut e, 0) != 0 {
            out.push(e);
        }
        out
    }

    #[test]
    fn the_pressure_fit_keeps_its_ends_rises_everywhere_and_meets_the_kindles_percentiles() {
        // the ends, and what is no pressure or more than full
        assert_eq!((pressure_fit(0.0), pressure_fit(1.0)), (0.0, 1.0));
        assert_eq!((pressure_fit(-0.1), pressure_fit(f32::NAN), pressure_fit(1.5)), (0.0, 0.0, 1.0));
        // never down over a fine grid of the whole range, never below what it is given, and up at
        // every thousandth of the range he writes in, without a step (its steepest is about 3.9,
        // near 0.16)
        let mut last = 0.0f32;
        for i in 0..=100_000 {
            let q = i as f32 / 100_000.0;
            let f = pressure_fit(q);
            assert!(f >= last && f >= q && (0.0..=1.0).contains(&f), "{i}: {f} after {last}");
            last = f;
        }
        for i in 10..=900 {
            let (a, b) = (pressure_fit((i - 1) as f32 / 1000.0), pressure_fit(i as f32 / 1000.0));
            assert!(b > a && b - a < 0.005, "{i}: {a} then {b}");
        }
        // his p10, p25, p50, p75 and p90 here onto the Kindle's: per sitting, all his tools
        let manta = [0.127, 0.163, 0.211, 0.249, 0.284];
        let kindle = [0.225, 0.390, 0.547, 0.669, 0.749];
        for i in 0..5 {
            let f = pressure_fit(manta[i]);
            assert!((f - kindle[i]).abs() < 0.02, "{}: {f}, the Kindle's {}", manta[i], kindle[i]);
        }
        assert!((pressure_fit(0.211) - 0.547).abs() < 0.001, "the median onto the median");
        // his hardest press is not full, and a harder one still adds
        let top = pressure_fit(0.538);
        assert!(top < 0.98 && top - pressure_fit(0.45) > 0.02, "{top}");
        // below where the line meets the raw pressure (0.074), the raw pressure: the lightest
        // touches as they came, and the marker's deadzone (pressure_floor 0.01) where it was
        assert_eq!((pressure_fit(0.005), pressure_fit(0.02), pressure_fit(0.05), pressure_fit(0.07)), (0.005, 0.02, 0.05, 0.07));
        assert!(pressure_fit(0.08) > 0.085 && pressure_fit(0.1) > 0.14);
    }

    #[test]
    fn a_tip_coming_down_is_told_once_with_how_long_the_pen_was_near() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        assert!(!p.warm_wanted(), "no pen yet");
        let pen = |action, t_ns| Record::Pen(Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 100.0, y: 1280.0, pressure: 0.25, tilt_x: 0.0, tilt_y: 0.0, t_ns });
        send(w, &[pen(wire::PEN_HOVER, 1_000_000_000)]);
        drain(&mut p);
        assert_eq!(p.take_stroke_start(), None, "near, not down");
        assert!(p.warm_wanted());
        std::thread::sleep(std::time::Duration::from_millis(30));
        send(w, &[pen(wire::PEN_DOWN, 1_030_000_000), pen(wire::PEN_MOVE, 1_032_000_000)]);
        drain(&mut p);
        let near = p.take_stroke_start().expect("the tip came down");
        assert!((25..500).contains(&near), "near for {near} ms");
        assert_eq!(p.take_stroke_start(), None, "told once");
        // a second stroke without leaving: near since the same moment; and the keep-awake is
        // wanted while the pen writes and after it has gone
        send(w, &[pen(wire::PEN_UP, 1_034_000_000), pen(wire::PEN_DOWN, 1_036_000_000)]);
        drain(&mut p);
        assert!(p.take_stroke_start().expect("down again") >= near);
        assert!(p.warm_wanted());
        send(w, &[pen(wire::PEN_UP, 1_038_000_000), pen(wire::PEN_LEAVE, 1_040_000_000)]);
        drain(&mut p);
        assert!(p.warm_wanted(), "for a while after the pen has gone");
        // gone and back: near anew
        send(w, &[pen(wire::PEN_HOVER, 1_050_000_000), pen(wire::PEN_DOWN, 1_052_000_000)]);
        drain(&mut p);
        assert!(p.take_stroke_start().expect("down after coming back") < 25);
    }

    #[test]
    fn a_stroke_with_a_button_and_an_eraser_end() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        let pen = |action, tool, buttons, x: f32, t_ns| {
            Record::Pen(Pen { action, tool, buttons, flags: 0, x, y: 1280.0, pressure: 0.25, tilt_x: 10.0, tilt_y: -5.0, t_ns })
        };
        send(w, &[
            pen(wire::PEN_HOVER, wire::TOOL_TIP, 0, 100.0, 1_000_000_000),
            pen(wire::PEN_DOWN, wire::TOOL_TIP, 0, 100.0, 1_002_000_000),
            pen(wire::PEN_MOVE, wire::TOOL_TIP, wire::BUTTON_FIRST, 960.0, 1_004_000_000),
            pen(wire::PEN_UP, wire::TOOL_TIP, wire::BUTTON_FIRST, 970.0, 1_006_000_000),
            pen(wire::PEN_DOWN, wire::TOOL_ERASER, 0, 50.0, 1_008_500_000),
            pen(wire::PEN_LEAVE, wire::TOOL_ERASER, 0, 50.0, 1_010_000_000),
        ]);
        let ev = drain(&mut p);
        let types: Vec<InType> = ev.iter().map(|e| e.type_).collect();
        assert_eq!(types, vec![
            InType::PenHover, InType::PenDown, InType::PenButton, InType::PenMove, InType::PenUp,
            InType::PenButton, InType::PenDown, InType::PenLeave,
        ]);
        // pressure only while touching, the tip's fitted to the Kindle's and the eraser end's as it
        // came; positions and the normalized ones
        assert_eq!((ev[0].pressure, ev[1].pressure, ev[3].pressure, ev[4].pressure), (0.0, pressure_fit(0.25), pressure_fit(0.25), 0.0));
        assert!((ev[1].pressure - 0.665).abs() < 0.001, "{}", ev[1].pressure);
        assert_eq!((ev[6].pressure, ev[7].pressure), (0.25, 0.0));
        assert_eq!((ev[3].x, ev[3].nx, ev[3].ny), (960.0, 0.5, 0.5));
        assert_eq!((ev[3].tilt_x, ev[3].tilt_y), (10.0, -5.0));
        // the button's event comes first, with the new state, and the samples after it carry it
        assert!(ev[2].side_button && ev[2].value == 0 && ev[3].side_button && ev[4].side_button);
        assert!(!ev[5].side_button && !ev[6].side_button);
        // the eraser end
        assert!(!ev[1].eraser && ev[6].eraser && ev[7].eraser);
        // the system's times as the core's two clocks
        assert_eq!((ev[1].k_ms, ev[1].k_us), (1002, 1_002_000));
        assert_eq!(ev[6].k_us, 1_008_500);
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn a_turned_screen_turns_the_pen_the_fingers_and_the_lean() {
        // The panel's corners on each logical screen, as the core's own devices map them, and back.
        let mut p = Pens { w: 1920.0, h: 2560.0, ..Pens::default() };
        let corners = [(0.0, 0.0), (1919.0, 0.0), (1919.0, 2559.0), (0.0, 2559.0)]; // clockwise from the top left
        for (rot, top_left_is) in [(0, 0usize), (1, 3), (2, 2), (3, 1)] {
            p.rot = rot;
            // held `rot` quarters clockwise, the logical top left is the panel corner that far back
            assert_eq!(p.to_logical(corners[top_left_is].0, corners[top_left_is].1), (0.0, 0.0), "rot {rot}");
            for (x, y) in corners {
                let (lx, ly) = p.to_logical(x, y);
                assert_eq!(p.to_panel(lx, ly), (x, y), "rot {rot}");
            }
        }
        // A stroke held one quarter clockwise: the place, the panel's own nx and ny, and the lean.
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        send(w, &[Record::Turn(1)]);
        let ev = drain(&mut p);
        assert_eq!((ev.len(), ev[0].type_, ev[0].value), (1, InType::Orientation, 1));
        assert_eq!(p.turn, Some(1));
        p.rot = 1; // (the core answers the event with input_set_orientation)
        send(w, &[
            Record::Pen(Pen { action: wire::PEN_DOWN, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 480.0, y: 2559.0, pressure: 0.5, tilt_x: 10.0, tilt_y: -5.0, t_ns: 1_000_000 }),
            Record::Pen(Pen { action: wire::PEN_UP, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 480.0, y: 2559.0, pressure: 0.0, tilt_x: 10.0, tilt_y: -5.0, t_ns: 2_000_000 }),
            Record::Touch(Touch { action: wire::TOUCH_DOWN, index: 0, t_ns: 3_000_000, fingers: vec![Finger { id: 0, x: 0.0, y: 0.0, major: 60.0, pressure: 0.5 }] }),
        ]);
        let ev = drain(&mut p);
        assert_eq!((ev[0].type_, ev[0].x, ev[0].y), (InType::PenDown, 0.0, 480.0));
        assert_eq!((ev[0].nx, ev[0].ny), (0.25, 2559.0 / 2560.0));
        assert_eq!((ev[0].tilt_x, ev[0].tilt_y), (5.0, 10.0));
        // the panel's top left is the logical top right when held that way
        let down = ev.iter().find(|e| e.type_ == InType::TouchDown).expect("the finger's down");
        assert_eq!((down.x, down.y), (2559.0, 0.0));
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn a_digitizer_scanned_sideways_turns_the_lean_and_not_the_place() {
        // The Nomad (screen.rs, SCAN_TURN): the lean comes in the driver's landscape frame, the place
        // upright. Held upright, a lean of (10, -5) as reported is (5, 10) on the screen, as MonoPaint
        // turns it (tiltX = -tiltY, tiltY = the reported x); held otherwise, that and the hold's turn.
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1404.0, h: 1872.0, base: crate::screen::SCAN_TURN, ..Pens::default() };
        assert_eq!(p.open(), 0);
        for (rot, lean) in [(0, (5.0, 10.0)), (1, (-10.0, 5.0)), (2, (-5.0, -10.0)), (3, (10.0, -5.0))] {
            p.rot = rot;
            let pen = |action| Record::Pen(Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 100.0, y: 1500.0, pressure: 0.5, tilt_x: 10.0, tilt_y: -5.0, t_ns: 1_000_000 });
            send(w, &[pen(wire::PEN_DOWN), pen(wire::PEN_UP)]);
            let ev = drain(&mut p);
            assert_eq!(ev[0].type_, InType::PenDown, "rot {rot}");
            assert_eq!((ev[0].x, ev[0].y), p.to_logical(100.0, 1500.0), "rot {rot}: the place as on any panel");
            assert_eq!((ev[0].tilt_x, ev[0].tilt_y), lean, "rot {rot}");
        }
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn a_keyboard_and_a_controller_reach_the_core_as_its_own_devices_do() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        let key = |device, scan, down| Record::Key { down, from: wire::FROM_KEYBOARD, repeat: 0, code: 0, scan, t_ns: 0, device };
        // Shortcuts off: the devices are known, and nothing of them is an event.
        send(w, &[
            Record::Hid { device: 4, came: true, controller: false, vendor: 0x05ac, product: 0x024f, name: b"  A  keyboard\x01".to_vec() },
            key(4, 30, true),
            key(4, 30, false),
        ]);
        assert!(drain(&mut p).is_empty());
        let mut list = [InputHid::default(); 4];
        assert_eq!(p.hid_list(&mut list), 1);
        assert!(!list[0].gamepad && list[0].vendor == 0x05ac);
        // On: the core hears of what is attached, then of what comes.
        p.set_keys_on(true);
        send(w, &[Record::Hid { device: 9, came: true, controller: true, vendor: 0, product: 0, name: b"Pad".to_vec() }]);
        let ev = drain(&mut p);
        assert_eq!(ev.iter().map(|e| (e.type_, e.gamepad)).collect::<Vec<_>>(), vec![(InType::HidAttach, false), (InType::HidAttach, true)]);
        assert_eq!(ev[1].hid_name.as_str(), "Pad");
        // Shift is a key of its own (only an open app takes it); the key under it carries it, and so does a pen that lands.
        send(w, &[
            key(4, 42, true),
            key(4, 30, true),
            Record::Key { down: true, from: wire::FROM_KEYBOARD, repeat: 1, code: 0, scan: 30, t_ns: 0, device: 4 },
            key(4, 30, false),
            Record::Pen(Pen { action: wire::PEN_DOWN, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 5.0, y: 5.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 }),
            key(4, 42, false),
        ]);
        let ev = drain(&mut p);
        assert_eq!(ev.iter().map(|e| e.type_).collect::<Vec<_>>(), vec![InType::Key, InType::Key, InType::KeyUp, InType::PenDown, InType::KeyUp]);
        assert_eq!((ev[0].value, ev[4].value), (42, 42));
        assert_eq!((ev[1].value, ev[1].key_mods, ev[1].gamepad), (30, KEYMOD_SHIFT as u32, false));
        assert_eq!(ev[1].hid_vendor, 0x05ac);
        assert_eq!(ev[3].key_mods, KEYMOD_SHIFT as u32);
        // Each key carries the system's time of it, in the core's milliseconds (an app's KEY event
        // passes it on); none came with these, so 0.
        assert_eq!((ev[0].k_ms, ev[1].k_ms, ev[2].k_ms, ev[4].k_ms), (0, 0, 0, 0));
        send(w, &[
            Record::Key { down: true, from: wire::FROM_KEYBOARD, repeat: 0, code: 0, scan: 30, t_ns: 7_000_123_456, device: 4 },
            Record::Key { down: false, from: wire::FROM_KEYBOARD, repeat: 0, code: 0, scan: 30, t_ns: 7_064_999_999, device: 4 },
        ]);
        let ev = drain(&mut p);
        assert_eq!(ev.iter().map(|e| (e.type_, e.k_ms)).collect::<Vec<_>>(), vec![(InType::Key, 7_000), (InType::KeyUp, 7_064)]);
        // A controller's button, its direction pad as an axis, and its going.
        send(w, &[
            key(9, 304, true),
            key(9, 304, false),
            Record::Hat { device: 9, axis: 1, value: -1 },
            Record::Hat { device: 9, axis: 1, value: 0 },
            key(77, 30, true), // (a device nobody announced)
            Record::Hid { device: 9, came: false, controller: true, vendor: 0, product: 0, name: Vec::new() },
        ]);
        let ev = drain(&mut p);
        assert_eq!(
            ev.iter().map(|e| (e.type_, e.value, e.gamepad)).collect::<Vec<_>>(),
            vec![(InType::Key, 304, true), (InType::KeyUp, 304, true), (InType::Key, 544, true), (InType::KeyUp, 544, true), (InType::HidDetach, 0, true)]
        );
        // (the direction pad's axis comes with no time of its own)
        assert_eq!(ev[2].k_ms, 0);
        assert_eq!(p.hid_list(&mut list), 1);
        hidkeys_set_mods_held(0);
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    /// A paired keyboard's letter as the shell sends it (FROM_KEYBOARD, the key's Linux code): it reaches the core as
    /// a key of a keyboard (not a controller's button), which a text note types as its character, the capital with
    /// Shift (textnote.rs note_key, keyboard_key_input; app.rs gives a note no button of a controller's). A device
    /// announced as a controller (the owner's keyboard of 2026-12-08, merged by the system with its media keys'
    /// joystick bits, was) still sends a letter as a keyboard's key: the core marks a press a controller's only for
    /// the button codes, 256 and up (hidkeys.rs, key).
    #[test]
    fn a_keyboards_letter_reaches_a_text_note_as_its_character() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        p.set_keys_on(true);
        let key = |device, scan, down| Record::Key { down, from: wire::FROM_KEYBOARD, repeat: 0, code: 29, scan, t_ns: 0, device };
        send(w, &[
            Record::Hid { device: 9, came: true, controller: false, vendor: 0x1234, product: 0x5678, name: b"Keyboard Mouse".to_vec() },
            key(9, 30, true),
            key(9, 30, false),
            key(9, 42, true),
            key(9, 30, true),
            key(9, 30, false),
            key(9, 42, false),
        ]);
        let ev = drain(&mut p);
        // (Shift alone is a key too, which only an open app takes: left out here)
        let keys: Vec<_> = ev.iter().filter(|e| e.type_ == InType::Key && !hidkeys_modifier(e.value)).collect();
        assert_eq!(keys.len(), 2, "{ev:?}");
        for (e, want) in keys.iter().zip(['a', 'A']) {
            assert!(!e.gamepad && e.value == 30 && e.hid_name.as_str() == "Keyboard Mouse", "{e:?}");
            assert_eq!(keyboard_key_input(e.value, e.key_mods), Some(KbInput::Char(want as u32)));
        }
        // announced as a controller: its letter is still a keyboard's key, and its button a controller's
        send(w, &[
            Record::Hid { device: 9, came: false, controller: false, vendor: 0, product: 0, name: Vec::new() },
            Record::Hid { device: 9, came: true, controller: true, vendor: 0x1234, product: 0x5678, name: b"Keyboard Mouse".to_vec() },
            Record::Key { down: true, from: wire::FROM_CONTROLLER, repeat: 0, code: 29, scan: 30, t_ns: 0, device: 9 },
            Record::Key { down: true, from: wire::FROM_CONTROLLER, repeat: 0, code: 96, scan: 304, t_ns: 0, device: 9 },
        ]);
        let ev = drain(&mut p);
        let keys: Vec<_> = ev.iter().filter(|e| e.type_ == InType::Key).map(|e| (e.value, e.gamepad)).collect();
        assert_eq!(keys, vec![(30, false), (304, true)], "{ev:?}");
        hidkeys_set_mods_held(0);
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn one_finger_taps_and_a_second_finger_takes_the_touch_away() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        let f = |id, x: f32| Finger { id, x, y: 500.0, major: 60.0, pressure: 0.5 };
        let touch = |action, fingers: Vec<Finger>| Record::Touch(Touch { action, index: 0, t_ns: 5_000_000, fingers });
        assert!(!p.warm_wanted(), "nothing has touched yet");
        send(w, &[
            touch(wire::TOUCH_DOWN, vec![f(0, 100.0)]),
            touch(wire::TOUCH_MOVE, vec![f(0, 120.0)]),
            touch(wire::TOUCH_UP, vec![f(0, 130.0)]),
            touch(wire::TOUCH_DOWN, vec![f(4, 300.0)]),
            touch(wire::TOUCH_MORE, vec![f(4, 300.0), f(5, 900.0)]),
            touch(wire::TOUCH_MOVE, vec![f(4, 310.0), f(5, 910.0)]),
            touch(wire::TOUCH_LESS, vec![f(4, 310.0), f(5, 910.0)]),
            touch(wire::TOUCH_UP, vec![f(5, 910.0)]),
        ]);
        let ev = drain(&mut p);
        assert!(p.warm_wanted(), "a finger keeps the driver awake too: the palm often lands before the tip");
        let types: Vec<InType> = ev.iter().map(|e| e.type_).collect();
        // one finger: the stream as it always was (a lift that comes with a last place is a move
        // there, then the lift)
        assert_eq!(types[..4], [InType::TouchDown, InType::TouchMove, InType::TouchMove, InType::TouchUp], "{types:?}");
        assert_eq!((ev[1].x, ev[3].x, ev[3].value), (120.0, 130.0, 0));
        // a second finger: the first one's stream ends with the off-screen cancel, and the core's
        // recognizer opens a two-finger session and closes it when the fingers lift
        assert_eq!(types[4..7], [InType::TouchDown, InType::TouchUp, InType::PinchBegin], "{types:?}");
        assert!(touch_cancelled(&ev[5]) && ev[5].x == -10000.0);
        assert!(types.contains(&InType::PinchEnd), "{types:?}");
        assert!(!types[7..].contains(&InType::TouchDown), "{types:?}");
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn a_touch_goes_into_the_trace_in_the_cores_lines_and_its_summary_into_the_log() {
        let dir = std::env::temp_dir().join(format!("grimoire-pens-trace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("touch-trace.txt").to_string_lossy().into_owned();
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, dpi: 300.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        p.trace_to(Some(&path));
        // a fingertip and a palm-sized contact beside it (the system's sizes, about 12.5 to the
        // panel's unit), moving together, then lifting
        let f = |id, x: f32, major| Finger { id, x, y: 1500.0, major, pressure: 0.5 };
        let touch = |action, index, fingers: Vec<Finger>| Record::Touch(Touch { action, index, t_ns: 5_000_000, fingers });
        send(w, &[
            touch(wire::TOUCH_DOWN, 0, vec![f(0, 700.0, 60.0)]),
            touch(wire::TOUCH_MORE, 1, vec![f(0, 700.0, 60.0), f(1, 1000.0, 2510.0)]),
            touch(wire::TOUCH_MOVE, 0, vec![f(0, 700.0, 60.0), f(1, 1010.0, 2510.0)]),
            touch(wire::TOUCH_UP, 0, vec![f(0, 700.0, 60.0), f(1, 1010.0, 2510.0)]),
        ]);
        drain(&mut p);
        // turned: a header again, with the logical screen's sides swapped
        p.set_rotation(1);
        p.trace_to(None);
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<TgTraceLine> = text.lines().map(|l| touchgest_trace_parse_line(l).unwrap_or_else(|e| panic!("{l:?}: {e:?}"))).collect();
        assert!(matches!(lines[0], TgTraceLine::Header { rotation: 0, width: 1920, height: 2560, dpi: 300 }), "{text}");
        assert!(matches!(lines.last(), Some(TgTraceLine::Header { rotation: 1, width: 2560, height: 1920, .. })), "{text}");
        let majors: Vec<i32> = lines.iter().filter_map(|l| match l {
            TgTraceLine::Frame(f) => Some(f.c[..f.n].iter().map(|c| c.major).max().unwrap_or(0)),
            _ => None,
        }).collect();
        assert_eq!(majors, [5, 200, 200, 0], "{text}");
        assert_eq!(p.touches_told, 1);
        assert!(p.touch_now.is_none());
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_touchs_line_says_its_contacts_size_time_pen_and_end() {
        let t = TouchSummary { began: 100, most: 2, major: 200, pen: false, moved: 2, outcome: TgOutcome::Rejected(TgReject::Hand), ..TouchSummary::default() };
        assert_eq!(
            touch_line(3, &t, 450, false),
            "touch: #3, 2 contacts at once at most, the largest 200 (the panel's 0..255), 350 ms, the pen away, panned, refused (hand)"
        );
        let t = TouchSummary { began: 0, most: 1, major: 5, pen: true, ..TouchSummary::default() };
        assert_eq!(
            touch_line(1, &t, 80, true),
            "touch: #1, 1 contact at most, the largest 5 (the panel's 0..255), 80 ms, the pen near, moved nothing, ended by the system's cancel"
        );
        // fingers held still that armed a chord
        let t = TouchSummary { began: 0, most: 2, major: 5, pen: true, outcome: TgOutcome::Chord(CHORD_EDGE), ..TouchSummary::default() };
        assert_eq!(
            touch_line(2, &t, 900, false),
            "touch: #2, 2 contacts at once at most, the largest 5 (the panel's 0..255), 900 ms, the pen near, moved nothing, chord (edge)"
        );
    }

    #[test]
    fn a_ruled_touchs_line_says_why_and_what_its_pair_was() {
        let v = hand::Verdict { score: 7, why: 0b1011, after_ms: 0 };
        let pair = hand::Landing { edge_mm: 5.0, sizes: (18, 18), apart_mm: 113.0, gap_ms: 0 };
        let t = TouchSummary { began: 0, most: 2, major: 18, outcome: TgOutcome::Rejected(TgReject::Hand), hand: Some(v), pair: Some(pair), ..TouchSummary::default() };
        assert_eq!(
            touch_line(4, &t, 900, false),
            "touch: #4, 2 contacts at once at most, the largest 18 (the panel's 0..255), 900 ms, the pen away, moved nothing, refused (hand: edge+big+wide 7, +0 ms), the pair: 5 mm from the bottom, sizes 18/18, 113 mm apart, landed 0 ms apart"
        );
        // a pair that was not ruled still says what it was
        let t = TouchSummary { most: 2, major: 9, moved: 1, pair: Some(hand::Landing { edge_mm: 80.0, sizes: (9, 8), apart_mm: 45.0, gap_ms: 13 }), ..TouchSummary::default() };
        assert!(touch_line(5, &t, 400, false).ends_with("zoomed, the pair: 80 mm from the bottom, sizes 9/8, 45 mm apart, landed 13 ms apart"));
    }

    #[test]
    fn the_logical_screen_turns_with_the_tablet() {
        let mut p = Pens { w: 1920.0, h: 2560.0, ..Pens::default() };
        for (rot, size) in [(0, (1920.0, 2560.0)), (1, (2560.0, 1920.0)), (2, (1920.0, 2560.0)), (3, (2560.0, 1920.0))] {
            p.rot = rot;
            assert_eq!(p.logical_size(), size, "rot {rot}");
        }
    }

    /// The owner's grip as the shell sends it, in the panel's px: a heel at `heel`, ring and
    /// pinky landing in the same ms at `ring`, both settling and the heel sliding a little.
    fn grip_records(heel: (f32, f32), ring: (f32, f32), slide: (f32, f32)) -> Vec<Record> {
        let ms = |t: i64| 5_000_000_000 + t * 1_000_000;
        let f = |id, (x, y): (f32, f32), size: f32| Finger { id, x, y, major: size * 12.55, pressure: 0.3 };
        let touch = |action, index, t, fingers: Vec<Finger>| Record::Touch(Touch { action, index, t_ns: ms(t), fingers });
        let mut r = vec![touch(wire::TOUCH_DOWN, 0, 0, vec![f(0, heel, 18.0)]), touch(wire::TOUCH_MORE, 1, 0, vec![f(0, heel, 18.0), f(1, ring, 18.0)])];
        for i in 1..=40i64 {
            let u = i as f32 / 40.0;
            let h = (heel.0 + slide.0 * u, heel.1 + slide.1 * u);
            r.push(touch(wire::TOUCH_MOVE, 0, i * 15, vec![f(0, h, 15.0), f(1, ring, 14.0)]));
        }
        let h = (heel.0 + slide.0, heel.1 + slide.1);
        r.push(touch(wire::TOUCH_UP, 0, 615, vec![f(0, h, 15.0), f(1, ring, 14.0)]));
        r
    }

    /// The records through Pens: its events, and the trace's lines.
    fn through_pens(rot: i32, records: &[Record]) -> (Vec<InEvent>, Vec<String>) {
        through_pens_in(TgView { zoom_ok: true, gestures_on: true, ink: true, ..TgView::default() }, rot, records)
    }

    /// The same under the core's view v (what the screen in front tells the recognizer).
    fn through_pens_in(v: TgView, rot: i32, records: &[Record]) -> (Vec<InEvent>, Vec<String>) {
        let (ev, lines, _) = through_pens_said(v, rot, records);
        (ev, lines)
    }

    /// The same, and the touch lines it wrote to the log.
    fn through_pens_said(v: TgView, rot: i32, records: &[Record]) -> (Vec<InEvent>, Vec<String>, Vec<String>) {
        static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("grimoire-pens-hand-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("touch-trace.txt").to_string_lossy().into_owned();
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, dpi: 300.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        p.set_view(v);
        p.set_rotation(rot);
        p.trace_to(Some(&path));
        send(w, records);
        let ev = drain(&mut p);
        p.trace_to(None);
        let lines = std::fs::read_to_string(&path).unwrap().lines().map(str::to_owned).collect();
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
        let _ = std::fs::remove_dir_all(&dir);
        (ev, lines, std::mem::take(&mut p.said))
    }

    /// The trace's frames with two contacts: whether both were flagged palms.
    fn palms(lines: &[String]) -> Vec<bool> {
        lines.iter().filter_map(|l| match touchgest_trace_parse_line(l) {
            Ok(TgTraceLine::Frame(f)) if f.n == 2 => Some(f.c[..2].iter().all(|c| c.tool == 2)),
            _ => None,
        }).collect()
    }

    #[test]
    fn the_grip_sent_as_records_moves_nothing_and_its_trace_says_it_was_a_hand() {
        let (ev, lines) = through_pens(0, &grip_records((1300.0, 2500.0), (1000.0, 1200.0), (-350.0, 0.0)));
        assert!(!ev.iter().any(|e| e.type_ == InType::PinchMove && e.value > 0 || e.type_ == InType::Gesture), "{ev:?}");
        // flagged from the frame the ring finger landed in, the ruling right after it
        let flags = palms(&lines);
        assert!(flags.len() > 30 && flags.iter().all(|&p| p), "{lines:?}");
        let first = lines.iter().position(|l| l.starts_with("F ") && l.split(' ').count() == 4).unwrap();
        assert!(lines[first + 1].ends_with(" rejected hand"), "{lines:?}");
    }

    #[test]
    fn the_bottom_band_follows_the_tablet_turned() {
        // the heel 5 mm from the panel's right edge, mid-height; ring and pinky 110 mm across
        let grip = grip_records((1860.0, 1300.0), (561.0, 1300.0), (0.0, -150.0));
        // turned a quarter, the panel's right edge is the logical bottom: a hand
        let (ev, lines) = through_pens(1, &grip);
        let flags = palms(&lines);
        assert!(flags.len() > 30 && flags.iter().all(|&p| p), "{lines:?}");
        assert!(lines.iter().any(|l| l.ends_with(" rejected hand")), "{lines:?}");
        assert!(!ev.iter().any(|e| e.type_ == InType::PinchMove && e.value > 0), "{ev:?}");
        // upright, the same contacts are mid-screen (big and wide, 4): not ruled
        let (_, lines) = through_pens(0, &grip);
        let flags = palms(&lines);
        assert!(flags.len() > 30 && flags.iter().all(|&p| !p), "{lines:?}");
        assert!(!lines.iter().any(|l| l.ends_with(" rejected hand")), "{lines:?}");
    }

    /// The Library's and Files' page swipe (the core's 2.4, ui.rs PageSwipe over fingershape.rs, from the contact's own
    /// down, moves and lift): one finger swiped sideways as the shell sends it reaches the core as a touch that reads as
    /// a swipe that way, upright and with the tablet turned; one swiped along the other axis turns no page.
    #[test]
    fn a_one_finger_swipe_sent_as_records_reads_as_the_librarys_page_swipe() {
        let ms = |t: i64| 5_000_000_000 + t * 1_000_000;
        let f = |x: f32, y: f32| Finger { id: 0, x, y, major: 9.0 * 12.55, pressure: 0.3 };
        let touch = |action, t, fingers: Vec<Finger>| Record::Touch(Touch { action, index: 0, t_ns: ms(t), fingers });
        let mm = 300.0 / 25.4;
        // 50 mm in 200 ms, from `from` by (dx, dy) mm of the panel
        let stroke = |from: (f32, f32), (dx, dy): (f32, f32)| {
            let mut r = vec![touch(wire::TOUCH_DOWN, 0, vec![f(from.0, from.1)])];
            for i in 1..=20i64 {
                let u = i as f32 / 20.0;
                r.push(touch(wire::TOUCH_MOVE, i * 10, vec![f(from.0 + dx * mm * u, from.1 + dy * mm * u)]));
            }
            r.push(touch(wire::TOUCH_UP, 210, vec![f(from.0 + dx * mm, from.1 + dy * mm)]));
            r
        };
        let swiped = |rot: i32, records: &[Record]| {
            // (the Library's and Files' view: gestures on, no page of ink in front)
            let (ev, _) = through_pens_in(TgView { gestures_on: true, ..TgView::default() }, rot, records);
            let mut sw = PageSwipe::default();
            let mut got = None;
            for e in &ev {
                match e.type_ {
                    InType::TouchDown => sw.down(e, 300.0, true),
                    InType::TouchMove | InType::TouchUp => got = sw.track(e).or(got),
                    _ => {}
                }
            }
            (got, ev.iter().map(|e| e.type_).collect::<Vec<_>>())
        };
        let (got, types) = swiped(0, &stroke((1500.0, 1300.0), (-50.0, 0.0)));
        assert_eq!(got, Some(FsSwipe::Left), "{types:?}");
        assert_eq!((types.first(), types.last()), (Some(&InType::TouchDown), Some(&InType::TouchUp)), "{types:?}");
        assert!(!types.contains(&InType::Gesture) && !types.contains(&InType::PinchBegin), "{types:?}");
        assert_eq!(swiped(0, &stroke((400.0, 1300.0), (50.0, 0.0))).0, Some(FsSwipe::Right));
        // turned a quarter, the panel's y is the logical x, falling
        assert_eq!(swiped(1, &stroke((960.0, 700.0), (0.0, 50.0))).0, Some(FsSwipe::Left));
        assert_eq!(swiped(1, &stroke((960.0, 1900.0), (0.0, -50.0))).0, Some(FsSwipe::Right));
        // along the other axis: no page turns (Up or Down, which no list turns by)
        assert!(matches!(swiped(1, &stroke((300.0, 1300.0), (50.0, 0.0))).0, Some(FsSwipe::Up | FsSwipe::Down) | None));
    }

    #[test]
    fn a_two_finger_swipe_sent_as_records_still_fires() {
        let ms = |t: i64| 5_000_000_000 + t * 1_000_000;
        let f = |id, x: f32, y: f32| Finger { id, x, y, major: 9.0 * 12.55, pressure: 0.3 };
        let touch = |action, index, t, fingers: Vec<Finger>| Record::Touch(Touch { action, index, t_ns: ms(t), fingers });
        let mut r = vec![touch(wire::TOUCH_DOWN, 0, 0, vec![f(0, 1200.0, 1300.0)]), touch(wire::TOUCH_MORE, 1, 5, vec![f(0, 1200.0, 1300.0), f(1, 1200.0, 1650.0)])];
        for i in 1..=10i64 {
            let x = 1200.0 - i as f32 * 80.0;
            r.push(touch(wire::TOUCH_MOVE, 0, 5 + i * 13, vec![f(0, x, 1300.0), f(1, x, 1650.0)]));
        }
        r.push(touch(wire::TOUCH_UP, 0, 150, vec![f(0, 400.0, 1300.0), f(1, 400.0, 1650.0)]));
        let (ev, lines) = through_pens(0, &r);
        assert!(ev.iter().any(|e| e.type_ == InType::Gesture && e.value == G_2_LEFT), "{ev:?} {lines:?}");
        assert!(palms(&lines).iter().all(|&p| !p));
    }

    // ---- fingers and pen -----------------------------------------------------------------------

    /// The chords' view: the notebook's page in front, gestures on, both two-finger slots on, the
    /// Manta's logical screen.
    fn chord_view() -> TgView {
        TgView { zoom_ok: true, gestures_on: true, ink: true, chords: TG_CHORD_PAGE | TG_CHORD_EDGE, w: 1920, h: 2560, ..TgView::default() }
    }

    /// Record times for the chords' tests (ns), `ms` after a start ten minutes ahead of now_ms(): the
    /// read's own tick (at now_ms()) then comes before every record and decides nothing, and the
    /// recognizer's windows run on the records' clock alone.
    fn chord_clock() -> impl Fn(u32) -> i64 + Copy {
        let t0 = now_ms().wrapping_add(600_000);
        move |ms| t0.wrapping_add(ms) as i64 * 1_000_000
    }

    const MM: f32 = 300.0 / 25.4;
    /// Two fingertips 30 mm apart on the left of the page (out of the edge band), and the pen far to
    /// their right.
    const FA: (f32, f32) = (400.0, 1100.0);
    const FB: (f32, f32) = (400.0, 1100.0 + 30.0 * MM);
    const FAR: (f32, f32) = (1500.0, 1300.0);

    fn finger(id: i32, (x, y): (f32, f32)) -> Finger {
        Finger { id, x, y, major: 60.0, pressure: 0.3 }
    }

    /// Records for the chords' tests on the clock `at`: touches with their fingers, and the pen.
    struct Rec<C: Fn(u32) -> i64> {
        at: C,
    }

    impl<C: Fn(u32) -> i64> Rec<C> {
        fn touch(&self, action: u8, index: u8, ms: u32, fingers: &[(i32, (f32, f32))]) -> Record {
            Record::Touch(Touch { action, index, t_ns: (self.at)(ms), fingers: fingers.iter().map(|&(id, p)| finger(id, p)).collect() })
        }
        fn pen(&self, action: u8, (x, y): (f32, f32), ms: u32) -> Record {
            Record::Pen(Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x, y, pressure: 0.3, tilt_x: 0.0, tilt_y: 0.0, t_ns: (self.at)(ms) })
        }
        /// Two fingers landing 20 ms apart at a and b and held still through `until` (a frame every
        /// 50 ms from 70): the chord arms at the frame of 470, 450 ms after the second landed.
        fn held(&self, a: (f32, f32), b: (f32, f32), until: u32) -> Vec<Record> {
            let mut r = vec![self.touch(wire::TOUCH_DOWN, 0, 0, &[(0, a)]), self.touch(wire::TOUCH_MORE, 1, 20, &[(0, a), (1, b)])];
            r.extend((70..=until).step_by(50).map(|ms| self.touch(wire::TOUCH_MOVE, 0, ms, &[(0, a), (1, b)])));
            r
        }
        /// A stroke from `from`, down at `ms`, lifted 40 ms later.
        fn stroke(&self, from: (f32, f32), ms: u32) -> Vec<Record> {
            vec![self.pen(wire::PEN_DOWN, from, ms), self.pen(wire::PEN_MOVE, (from.0 + 100.0, from.1 + 50.0), ms + 20), self.pen(wire::PEN_UP, (from.0 + 100.0, from.1 + 50.0), ms + 40)]
        }
    }

    fn types(ev: &[InEvent]) -> Vec<InType> {
        ev.iter().map(|e| e.type_).collect()
    }

    /// Where the first event of type `t` (and value `v`, when given) is in `ev`.
    fn at_of(ev: &[InEvent], t: InType, v: Option<i32>) -> usize {
        ev.iter().position(|e| e.type_ == t && v.is_none_or(|v| e.value == v)).unwrap_or_else(|| panic!("no {t:?} {v:?} in {:?}", types(ev)))
    }

    fn off_screen_cancels(ev: &[InEvent]) -> usize {
        ev.iter().filter(|e| touch_cancelled(e)).count()
    }

    /// The held path (the fingers' contacts keep coming): two fingers held still arm a chord, the
    /// pen's arrival on their far side keeps them (no cancel), the pen writes under the chord for as
    /// long as they are held, and the first finger's lift ends it.
    #[test]
    fn two_fingers_held_still_arm_a_chord_and_the_pens_arrival_keeps_them() {
        let r = Rec { at: chord_clock() };
        let mut records = r.held(FA, FB, 520);
        records.push(r.pen(wire::PEN_HOVER, FAR, 600));
        records.extend(r.stroke(FAR, 620));
        records.push(r.touch(wire::TOUCH_MOVE, 0, 680, &[(0, FA), (1, FB)]));
        records.extend(r.stroke((FAR.0, FAR.1 + 300.0), 700));
        records.push(r.touch(wire::TOUCH_LESS, 0, 800, &[(0, FA), (1, FB)]));
        records.push(r.touch(wire::TOUCH_UP, 0, 850, &[(1, FB)]));
        records.push(r.pen(wire::PEN_LEAVE, FAR, 900));
        let (ev, trace, said) = through_pens_said(chord_view(), 0, &records);
        let t = types(&ev);
        // the second finger ended the first one's stream (as always), and the arm ended the pinch
        // the pair had opened
        let begin = at_of(&ev, InType::ChordBegin, Some(CHORD_PAGE));
        assert_eq!(t[..3], [InType::TouchDown, InType::TouchUp, InType::PinchBegin], "{t:?}");
        assert_eq!(t[begin - 1], InType::PinchEnd, "{t:?}");
        assert_eq!((ev[begin].x, ev[begin].y, ev[begin].x2, ev[begin].y2), (FA.0, FA.1, FB.0, FB.1));
        // the pen's arrival cancelled nothing: one off-screen cancel (the second finger's), one PinchEnd
        assert_eq!(off_screen_cancels(&ev), 1, "{t:?}");
        assert_eq!(t.iter().filter(|&&x| x == InType::PinchEnd).count(), 1, "{t:?}");
        // both strokes under the chord, which ends at the first finger's lift, after them
        let end = at_of(&ev, InType::ChordEnd, None);
        assert_eq!(ev[end].value, CHORD_END_LIFTED);
        let pen: Vec<InType> = t[begin + 1..end].iter().copied().filter(|x| !matches!(x, InType::PenButton)).collect();
        assert_eq!(pen, [InType::PenHover, InType::PenDown, InType::PenMove, InType::PenUp, InType::PenDown, InType::PenMove, InType::PenUp], "{t:?}");
        assert_eq!(t[end + 1..], [InType::PenLeave], "{t:?}");
        // the log, in the core's words, and the touch's line
        for want in [
            "touch: chord: armed: two fingers on the page, 30 mm apart, held still 450 ms (0.0 mm at most)",
            "touch: chord: the pen came near: the fingers kept",
            "touch: chord: ended (the fingers lifted) after 2 strokes",
        ] {
            assert!(said.iter().any(|l| l == want), "{want:?} not in {said:#?}");
        }
        assert!(said.iter().any(|l| l.starts_with("touch: #1, 2 contacts") && l.contains(", chord (page)")), "{said:#?}");
        assert!(!said.iter().any(|l| l.starts_with("touch: the system's cancel")), "{said:#?}");
        // the trace: the arm, the judge's word on the pen's arrival, the end
        for want in [" chord page", " prox far", " chord-end lifted"] {
            assert!(trace.iter().any(|l| l.ends_with(want)), "{want:?} not in {trace:#?}");
        }
    }

    /// Fingers held still may send no frame after the second lands: the read's own tick arms the
    /// chord (at now_ms(), the records' clock on the tablet: here the records are a second old).
    #[test]
    fn the_reads_tick_arms_a_chord_when_still_fingers_send_nothing() {
        let t0 = now_ms().wrapping_sub(1000);
        let r = Rec { at: move |ms: u32| t0.wrapping_add(ms) as i64 * 1_000_000 };
        let records = [r.touch(wire::TOUCH_DOWN, 0, 0, &[(0, FA)]), r.touch(wire::TOUCH_MORE, 1, 20, &[(0, FA), (1, FB)])];
        let (ev, trace, said) = through_pens_said(chord_view(), 0, &records);
        let begin = at_of(&ev, InType::ChordBegin, Some(CHORD_PAGE));
        assert_eq!(types(&ev)[begin - 1], InType::PinchEnd);
        assert!(said.iter().any(|l| l.starts_with("touch: chord: armed: two fingers on the page, 30 mm apart, held still ")), "{said:#?}");
        // (the core's readers trace a frame's decision, not a tick's)
        assert!(!trace.iter().any(|l| l.starts_with("E ")), "{trace:#?}");
    }

    /// The loose path (the system takes the fingers as the pen comes): the chord is kept for the pen's
    /// next stroke and ends as it lifts, after the PenUp; the next stroke is the pen's own. Whichever
    /// comes first, the pen or the cancel, and with the pen too near the fingers the chord ends at
    /// once.
    #[test]
    fn the_systems_cancel_keeps_an_armed_chord_for_the_pens_next_stroke() {
        // the pen first (the judge keeps the fingers), then the system's cancel
        let r = Rec { at: chord_clock() };
        let mut records = r.held(FA, FB, 520);
        records.push(r.pen(wire::PEN_HOVER, FAR, 600));
        records.push(r.touch(wire::TOUCH_CANCEL, 0, 610, &[]));
        records.extend(r.stroke(FAR, 650));
        records.extend(r.stroke((FAR.0, FAR.1 + 300.0), 750));
        records.push(r.pen(wire::PEN_LEAVE, FAR, 850));
        let (ev, trace, said) = through_pens_said(chord_view(), 0, &records);
        let t = types(&ev);
        let begin = at_of(&ev, InType::ChordBegin, Some(CHORD_PAGE));
        let end = at_of(&ev, InType::ChordEnd, None);
        assert_eq!(ev[end].value, CHORD_END_STROKE);
        assert_eq!(t[begin + 1..], [
            InType::PenHover, InType::PenDown, InType::PenMove, InType::PenUp, InType::ChordEnd,
            InType::PenDown, InType::PenMove, InType::PenUp, InType::PenLeave,
        ], "{t:?}");
        assert_eq!(off_screen_cancels(&ev), 1, "{t:?}");
        for want in [
            "touch: chord: the pen came near: the fingers kept",
            "touch: chord: the system took the fingers 140 ms into the chord: kept for the pen's next stroke",
            "touch: the system's cancel #1: 2 contacts, held 590 ms, still (0.0 mm at most), the pen hovering (its last sample 10 ms before), a chord armed 140 ms before (page): kept for the pen's next stroke",
            "touch: chord: ended (the pen's stroke ended) after 1 stroke",
        ] {
            assert!(said.iter().any(|l| l == want), "{want:?} not in {said:#?}");
        }
        assert!(said.iter().any(|l| l.starts_with("touch: #1, 2 contacts") && l.contains(", chord (page)") && l.ends_with(", ended by the system's cancel")), "{said:#?}");
        let c = trace.iter().position(|l| l.starts_with("C ") && l.ends_with(" system")).expect("the C line");
        let e = trace.iter().position(|l| l.ends_with(" chord-end stroke")).expect("the chord's end");
        assert!(c < e, "{trace:#?}");
        assert!(!trace[c + 1..].iter().any(|l| l.starts_with("F ")), "no empty frame after the C line: {trace:#?}");

        // the system's cancel first (the pen not seen yet), then the pen on the far side
        let r = Rec { at: chord_clock() };
        let mut records = r.held(FA, FB, 520);
        records.push(r.touch(wire::TOUCH_CANCEL, 0, 600, &[]));
        records.push(r.pen(wire::PEN_HOVER, FAR, 650));
        records.extend(r.stroke(FAR, 700));
        let (ev, _, said) = through_pens_said(chord_view(), 0, &records);
        let t = types(&ev);
        let begin = at_of(&ev, InType::ChordBegin, Some(CHORD_PAGE));
        assert_eq!(t[begin + 1..], [InType::PenHover, InType::PenDown, InType::PenMove, InType::PenUp, InType::ChordEnd], "{t:?}");
        assert!(said.iter().any(|l| l == "touch: the system's cancel #1: 2 contacts, held 580 ms, still (0.0 mm at most), the pen not seen yet, a chord armed 130 ms before (page): kept for the pen's next stroke"), "{said:#?}");

        // the pen comes too near the fingers: the chord ends at its arrival, and its stroke is ink
        let r = Rec { at: chord_clock() };
        let mut records = r.held(FA, FB, 520);
        records.push(r.touch(wire::TOUCH_CANCEL, 0, 600, &[]));
        let near = (FA.0 + 20.0 * MM, FA.1);
        records.push(r.pen(wire::PEN_HOVER, near, 650));
        records.extend(r.stroke(near, 700));
        let (ev, trace, said) = through_pens_said(chord_view(), 0, &records);
        let t = types(&ev);
        let end = at_of(&ev, InType::ChordEnd, None);
        assert_eq!(ev[end].value, CHORD_END_NEAR);
        assert_eq!(t[end + 1..], [InType::PenHover, InType::PenDown, InType::PenMove, InType::PenUp], "{t:?}");
        assert!(said.iter().any(|l| l == "touch: chord: ended (the pen came too near the fingers) after 0 strokes"), "{said:#?}");
        assert!(trace.iter().any(|l| l.ends_with(" prox near")), "{trace:#?}");
    }

    /// With no chord armed, the system's cancel gives what the port always gave (the recognizer's
    /// cancel, then a frame with nothing down), event for event, with every chord slot off or on: one
    /// finger, and a pair that the system takes before the arm.
    #[test]
    fn the_systems_cancel_with_no_chord_is_what_it_always_was() {
        let off = TgView { chords: 0, ..chord_view() };
        for (view, n) in [(off, 1), (off, 2), (chord_view(), 1), (chord_view(), 2)] {
            let r = Rec { at: chord_clock() };
            let fingers: Vec<(i32, (f32, f32))> = [(0, FA), (1, FB)][..n].to_vec();
            let mut records = vec![r.touch(wire::TOUCH_DOWN, 0, 0, &fingers[..1])];
            if n == 2 {
                records.push(r.touch(wire::TOUCH_MORE, 1, 20, &fingers));
            }
            records.extend((70..=270).step_by(50).map(|ms| r.touch(wire::TOUCH_MOVE, 0, ms, &fingers)));
            records.push(r.touch(wire::TOUCH_CANCEL, 0, 310, &[]));
            let (ev, _, said) = through_pens_said(view, 0, &records);
            // the same frames into a recognizer of its own, then the pair the port used to send
            let q = Pens { w: 1920.0, h: 2560.0, ..Pens::default() };
            let mut g = TouchGest::default();
            touchgest_init(&mut g, 300.0);
            touchgest_set_slots(&mut g, 10);
            touchgest_set_view(&mut g, view);
            let mut want = Vec::new();
            let mut take = |out: &TgOut| want.extend(out.ev[..out.n].iter().map(|e| (e.type_, e.value, e.x, e.y)));
            for rec in &records[..records.len() - 1] {
                let Record::Touch(t) = rec else { unreachable!() };
                let mut f = TgFrame { k_ms: kernel_times(t.t_ns).0, ..TgFrame::default() };
                for c in &t.fingers {
                    f.c[f.n] = q.contact(c);
                    f.n += 1;
                }
                let mut out = TgOut::default();
                touchgest_frame(&mut g, &f, &TgPen::default(), &mut out);
                take(&out);
            }
            let k = (r.at)(310) / 1_000_000;
            let mut out = TgOut::default();
            touchgest_cancel(&mut g, k as u32, &mut out);
            take(&out);
            touchgest_frame(&mut g, &TgFrame { k_ms: k as u32, ..TgFrame::default() }, &TgPen::default(), &mut out);
            take(&out);
            let got: Vec<_> = ev.iter().map(|e| (e.type_, e.value, e.x, e.y)).collect();
            assert_eq!(got, want, "{n} finger(s), chords {}", view.chords);
            assert!(!touchgest_busy(&g));
            // the cancel's own line, with no chord; and with the slots on, why the pair armed none
            assert!(said.iter().any(|l| l == &format!("touch: the system's cancel #1: {n} contact{}, held {} ms, still (0.0 mm at most), the pen not seen yet, no chord", if n == 1 { "" } else { "s" }, if n == 1 { 310 } else { 290 })), "{said:#?}");
            let missed = said.iter().any(|l| l == "touch: chord: not armed: the system took the fingers 290 ms in");
            assert_eq!(missed, n == 2 && view.chords != 0, "{said:#?}");
        }
    }

    /// Every system cancel of contacts held still is told, after the first TOUCHES_TOLD touches as
    /// well, with the pen's state; a short touch or one that moved is not.
    #[test]
    fn every_system_cancel_of_contacts_held_still_is_told_past_the_first_touches() {
        let r = Rec { at: chord_clock() };
        let mut records = Vec::new();
        for i in 0..=TOUCHES_TOLD {
            let ms = i * 100;
            records.push(r.touch(wire::TOUCH_DOWN, 0, ms, &[(0, FA)]));
            records.push(r.touch(wire::TOUCH_UP, 0, ms + 30, &[(0, FA)]));
        }
        let t0 = (TOUCHES_TOLD + 1) * 100 + 1000;
        // held still 170 ms, the pen near as the system takes it
        records.push(r.touch(wire::TOUCH_DOWN, 0, t0, &[(0, FA)]));
        records.push(r.touch(wire::TOUCH_MOVE, 0, t0 + 150, &[(0, (FA.0 + 1.0, FA.1))]));
        records.push(r.pen(wire::PEN_HOVER, FAR, t0 + 160));
        records.push(r.touch(wire::TOUCH_CANCEL, 0, t0 + 170, &[]));
        records.push(r.pen(wire::PEN_LEAVE, FAR, t0 + 300));
        // down 50 ms, then moved 4 mm in 300: neither is told
        records.push(r.touch(wire::TOUCH_DOWN, 0, t0 + 1000, &[(0, FA)]));
        records.push(r.touch(wire::TOUCH_CANCEL, 0, t0 + 1050, &[]));
        records.push(r.touch(wire::TOUCH_DOWN, 0, t0 + 2000, &[(0, FA)]));
        records.push(r.touch(wire::TOUCH_MOVE, 0, t0 + 2300, &[(0, (FA.0 + 4.0 * MM, FA.1))]));
        records.push(r.touch(wire::TOUCH_CANCEL, 0, t0 + 2310, &[]));
        // and once the pen has gone, held still 400 ms
        records.push(r.touch(wire::TOUCH_DOWN, 0, t0 + 3000, &[(0, FA)]));
        records.push(r.touch(wire::TOUCH_CANCEL, 0, t0 + 3400, &[]));
        let (_, _, said) = through_pens_said(chord_view(), 0, &records);
        let cancels: Vec<&String> = said.iter().filter(|l| l.starts_with("touch: the system's cancel")).collect();
        assert_eq!(cancels, [
            "touch: the system's cancel #1: 1 contact, held 170 ms, still (0.1 mm at most), the pen hovering (its last sample 10 ms before), no chord",
            "touch: the system's cancel #2: 1 contact, held 400 ms, still (0.0 mm at most), the pen away (left 3100 ms before), no chord",
        ], "{said:#?}");
        assert!(said.iter().any(|l| l.starts_with(&format!("touch: #{TOUCHES_TOLD},"))), "{said:#?}");
        assert!(!said.iter().any(|l| l.starts_with(&format!("touch: #{},", TOUCHES_TOLD + 1))), "{said:#?}");
    }

    /// The cancel's lines stop at CANCELS_A_MINUTE in a minute of the records' clock; the first of a
    /// later minute says how many were not written, and the count goes on through them.
    #[test]
    fn the_systems_cancel_lines_stop_at_their_limit_a_minute_and_say_how_many_were_not_written() {
        let (rd, w) = pipe();
        let mut p = Pens { fd: rd, w: 1920.0, h: 2560.0, dpi: 300.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        p.set_view(chord_view());
        let r = Rec { at: chord_clock() };
        let held = |ms: u32| [r.touch(wire::TOUCH_DOWN, 0, ms, &[(0, FA)]), r.touch(wire::TOUCH_CANCEL, 0, ms + 150, &[])];
        for i in 0..CANCELS_A_MINUTE + 5 {
            send(w, &held(i * 200));
            drain(&mut p);
        }
        send(w, &held(61_000));
        drain(&mut p);
        let said: Vec<&String> = p.said.iter().filter(|l| !l.starts_with("touch: #")).collect();
        assert_eq!(said.len(), CANCELS_A_MINUTE as usize + 2, "{said:#?}");
        assert!(said[0].starts_with("touch: the system's cancel #1: "), "{}", said[0]);
        assert!(said[CANCELS_A_MINUTE as usize - 1].starts_with(&format!("touch: the system's cancel #{CANCELS_A_MINUTE}: ")));
        assert_eq!(said[CANCELS_A_MINUTE as usize], "touch: 5 more of the system's cancels not written (at most 120 lines a minute)");
        assert!(said[CANCELS_A_MINUTE as usize + 1].starts_with(&format!("touch: the system's cancel #{}: ", CANCELS_A_MINUTE + 6)));
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(rd); libc::close(w); }
    }

    /// The chord notes' lines have the cancels' guard: NOTES_A_MINUTE in a minute of the records'
    /// clock, then the first of a later minute says how many were not written. A call with no note
    /// writes nothing and counts for nothing.
    #[test]
    fn the_chord_notes_stop_at_their_limit_a_minute_and_say_how_many_were_not_written() {
        let mut p = Pens::default();
        let t0 = 5_000u32;
        let note = |i: u32| TgOut {
            note: if i % 2 == 0 {
                TgNote::Armed { slot: CHORD_PAGE, apart_mm: 30.0, held_ms: 450, far_mm: 0.5 }
            } else {
                TgNote::Ended { reason: CHORD_END_LIFTED, strokes: 0 }
            },
            ..TgOut::default()
        };
        for i in 0..NOTES_A_MINUTE + 7 {
            p.tg_note(t0 + i * 250, &note(i));
            p.tg_note(t0 + i * 250 + 1, &TgOut::default());
        }
        p.tg_note(t0 + 61_000, &note(0));
        let said: Vec<&String> = p.said.iter().filter(|l| l.starts_with("touch: ")).collect();
        assert_eq!(said.len(), NOTES_A_MINUTE as usize + 2, "{said:#?}");
        assert!(said[0].starts_with("touch: chord: armed: two fingers"), "{}", said[0]);
        assert!(said[1].starts_with("touch: chord: ended (the fingers lifted)"), "{}", said[1]);
        assert_eq!(said[NOTES_A_MINUTE as usize], "touch: 7 more chord notes not written (at most 120 lines a minute)");
        assert!(said[NOTES_A_MINUTE as usize + 1].starts_with("touch: chord: armed"), "{}", said[NOTES_A_MINUTE as usize + 1]);
    }

    #[test]
    fn the_pen_and_the_fingers_as_the_flashs_gate_sees_them() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        let now = || now_ms();
        assert_eq!(p.pen_now(now()), PenNow::default(), "no pen and no finger yet");
        let pen = |action| Record::Pen(Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 100.0, y: 900.0, pressure: 0.3, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 });
        send(w, &[pen(wire::PEN_HOVER)]);
        drain(&mut p);
        let g = p.pen_now(now());
        assert!(g.near && !g.touching && g.quiet_ms.is_some_and(|q| q < 100) && g.touch_ms.is_none(), "{g:?}");
        assert!(p.take_downs().is_empty());
        send(w, &[pen(wire::PEN_DOWN), pen(wire::PEN_MOVE)]);
        drain(&mut p);
        let g = p.pen_now(now());
        assert!(g.touching && !g.near && g.touch_ms.is_some_and(|t| t < 100), "{g:?}");
        // the tip's coming down, with its time, once (the flash's window counts it)
        let downs = p.take_downs();
        assert!(downs.len() == 1 && now().wrapping_sub(downs[0]) < 100, "{downs:?}");
        assert!(p.take_downs().is_empty());
        // lifted: near until it leaves, then neither; the times go on from its last records
        send(w, &[pen(wire::PEN_UP)]);
        drain(&mut p);
        let g = p.pen_now(now());
        assert!(g.near && !g.touching, "{g:?}");
        send(w, &[pen(wire::PEN_LEAVE)]);
        drain(&mut p);
        let g = p.pen_now(now().wrapping_add(700));
        assert!(!g.near && !g.touching && g.quiet_ms.is_some_and(|q| (700..800).contains(&q)) && g.touch_ms.is_some_and(|t| t >= 700), "{g:?}");
        // a finger: down through a second one's lift, up at the last lift or the system's cancel
        let f = |id, x: f32| Finger { id, x, y: 500.0, major: 60.0, pressure: 0.5 };
        let touch = |action, fingers: Vec<Finger>| Record::Touch(Touch { action, index: 1, t_ns: 5_000_000, fingers });
        send(w, &[touch(wire::TOUCH_DOWN, vec![f(0, 100.0)]), touch(wire::TOUCH_MORE, vec![f(0, 100.0), f(1, 900.0)]), touch(wire::TOUCH_LESS, vec![f(0, 100.0), f(1, 900.0)])]);
        drain(&mut p);
        assert!(p.pen_now(now()).finger);
        send(w, &[touch(wire::TOUCH_UP, vec![f(0, 100.0)])]);
        drain(&mut p);
        assert!(!p.pen_now(now()).finger);
        send(w, &[touch(wire::TOUCH_DOWN, vec![f(0, 100.0)]), touch(wire::TOUCH_CANCEL, vec![])]);
        drain(&mut p);
        assert!(!p.pen_now(now()).finger);
        // after a wake nothing is held from before the sleep
        send(w, &[touch(wire::TOUCH_DOWN, vec![f(0, 100.0)]), pen(wire::PEN_DOWN)]);
        drain(&mut p);
        p.reset();
        let g = p.pen_now(now());
        assert!(!g.finger && !g.touching && !g.near, "{g:?}");
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn a_fingers_lift_and_a_touch_at_the_right_edge_as_the_flashs_gate_sees_them() {
        let f = |id, x: f32| Finger { id, x, y: 900.0, major: 60.0, pressure: 0.5 };
        let touch = |action, index, fingers: Vec<Finger>| Record::Touch(Touch { action, index, t_ns: 5_000_000, fingers });
        let tap = |x: f32| vec![touch(wire::TOUCH_DOWN, 0, vec![f(0, x)]), touch(wire::TOUCH_UP, 0, vec![f(0, x)])];
        // Pens on an upright window `w` wide at `dpi`, after `records`: the gate's view, read now
        let after = |w: f32, dpi: f32, records: &[Record]| {
            let (r, wr) = pipe();
            let mut p = Pens { fd: r, w, h: 2560.0, dpi, ..Pens::default() };
            assert_eq!(p.open(), 0);
            send(wr, records);
            drain(&mut p);
            // SAFETY: closing the two descriptors this closure made.
            unsafe { libc::close(r); libc::close(wr); }
            (p.pen_now(now_ms()), p)
        };
        // a tap mid-screen: the lift's time, no right edge's; counted on from when the lift was read
        let (g, p) = after(1920.0, 300.0, &tap(960.0));
        assert!(!g.finger && g.finger_ms.is_some() && g.edge_ms.is_none(), "{g:?}");
        let (lifted, edge) = p.lifts.last().expect("the lift");
        assert!(!edge);
        assert_eq!(p.pen_now(lifted.wrapping_add(250)).finger_ms, Some(250));
        // the band, 60 pixels at 300 dpi: x 1860 and up of 1920
        for (x, edge) in [(1859.0, false), (1859.9, false), (1860.0, true), (1912.0, true), (1919.0, true)] {
            let (g, p) = after(1920.0, 300.0, &tap(x));
            assert_eq!((g.edge_ms.is_some(), p.lifts.last().map(|(_, e)| e)), (edge, Some(edge)), "x {x}: {g:?}");
            assert!(g.finger_ms.is_some(), "x {x}: {g:?}");
        }
        // a Nomad's 1404 pixels: 1344 and up; and at a density of 320, 64 pixels
        assert!(after(1404.0, 300.0, &tap(1344.0)).0.edge_ms.is_some());
        assert!(after(1404.0, 300.0, &tap(1343.0)).0.edge_ms.is_none());
        assert!(after(1920.0, 320.0, &tap(1856.0)).0.edge_ms.is_some());
        assert!(after(1920.0, 320.0, &tap(1855.0)).0.edge_ms.is_none());
        // a contact that only moves into the band counts (a slide's may land just short of it), a
        // second finger there too, and the system's cancel ends such a touch as a lift does
        let moved = [touch(wire::TOUCH_DOWN, 0, vec![f(0, 1200.0)]), touch(wire::TOUCH_MOVE, 0, vec![f(0, 1890.0)]), touch(wire::TOUCH_UP, 0, vec![f(0, 1890.0)])];
        assert!(after(1920.0, 300.0, &moved).0.edge_ms.is_some());
        let second = [
            touch(wire::TOUCH_DOWN, 0, vec![f(0, 900.0)]),
            touch(wire::TOUCH_MORE, 1, vec![f(0, 900.0), f(1, 1900.0)]),
            touch(wire::TOUCH_UP, 0, vec![f(0, 900.0), f(1, 1900.0)]),
        ];
        assert!(after(1920.0, 300.0, &second).0.edge_ms.is_some());
        let (g, _) = after(1920.0, 300.0, &[touch(wire::TOUCH_DOWN, 0, vec![f(0, 1900.0)]), touch(wire::TOUCH_CANCEL, 0, vec![])]);
        assert!(!g.finger && g.finger_ms.is_some() && g.edge_ms.is_some(), "{g:?}");
        // a finger down: its own hold and no lift's time; the right edge's from before stays, and a
        // touch elsewhere after it does not end that one sooner
        let (g, _) = after(1920.0, 300.0, &[tap(1900.0), vec![touch(wire::TOUCH_DOWN, 0, vec![f(0, 500.0)])]].concat());
        assert!(g.finger && g.finger_ms.is_none() && g.edge_ms.is_some(), "{g:?}");
        let (g, _) = after(1920.0, 300.0, &[tap(1900.0), tap(500.0)].concat());
        assert!(g.edge_ms.is_some() && g.finger_ms.is_some(), "{g:?}");
        // a hand resting on the side strip: neither
        let keys: Vec<Record> = (0..40)
            .flat_map(|_| [true, false])
            .map(|down| Record::Key { down, from: wire::FROM_STRIP, repeat: 0, code: 309, scan: 199, t_ns: 1, device: 5 })
            .collect();
        let (g, p) = after(1920.0, 300.0, &keys);
        assert_eq!((g.finger_ms, g.edge_ms, p.strip_keys), (None, None, 80));
        // after a wake, a touch at the right edge from before the sleep is nobody's
        let (_, mut p) = after(1920.0, 300.0, &[touch(wire::TOUCH_DOWN, 0, vec![f(0, 1900.0)])]);
        p.reset();
        let g = p.pen_now(now_ms());
        assert!(!g.finger && g.edge_ms.is_none(), "{g:?}");
    }

    #[test]
    fn the_touches_at_the_right_edge_and_the_top_edge_as_the_second_look_sees_them() {
        let at = |id, x: f32, y: f32| Finger { id, x, y, major: 60.0, pressure: 0.5 };
        let touch = |action, index, fingers: Vec<Finger>| Record::Touch(Touch { action, index, t_ns: 5_000_000, fingers });
        let down = |x: f32, y: f32| vec![touch(wire::TOUCH_DOWN, 0, vec![at(0, x, y)])];
        let tap = |x: f32, y: f32| vec![touch(wire::TOUCH_DOWN, 0, vec![at(0, x, y)]), touch(wire::TOUCH_UP, 0, vec![at(0, x, y)])];
        // Pens on an upright window `w` x 2560 at `dpi`, after `records`: the second look's view
        let after = |w: f32, dpi: f32, records: &[Record]| {
            let (r, wr) = pipe();
            let mut p = Pens { fd: r, w, h: 2560.0, dpi, ..Pens::default() };
            assert_eq!(p.open(), 0);
            send(wr, records);
            drain(&mut p);
            // SAFETY: closing the two descriptors this closure made.
            unsafe { libc::close(r); libc::close(wr); }
            p.at_edges(now_ms())
        };
        // a finger mid-panel, down or lifted: none of them (a palm before the tip, a page's tap)
        assert_eq!(after(1920.0, 300.0, &down(960.0, 1300.0)), AtEdges::default());
        assert_eq!(after(1920.0, 300.0, &tap(960.0, 1300.0)), AtEdges::default());
        // the top edge, 60 pixels at 300 dpi (the status bars' fingers of 2026-12-01 landed at y 3
        // to 17), and 64 at 320
        for (y, top) in [(3.0, true), (17.0, true), (59.9, true), (60.0, false), (99.0, false)] {
            let e = after(1920.0, 300.0, &down(1329.0, y));
            assert_eq!((e.down, e.began_ms.is_some()), (top, top), "y {y}: {e:?}");
            let e = after(1920.0, 300.0, &tap(1329.0, y));
            assert_eq!((e.down, e.top_ms.is_some(), e.right_ms), (false, top, None), "y {y}: {e:?}");
        }
        assert!(after(1404.0, 320.0, &down(700.0, 63.0)).down);
        assert!(!after(1404.0, 320.0, &down(700.0, 64.0)).down);
        // the right-edge band, as the gate has it
        let e = after(1920.0, 300.0, &down(1912.0, 673.0));
        assert!(e.down && e.began_ms.is_some() && e.right_ms.is_none(), "{e:?}");
        let e = after(1920.0, 300.0, &tap(1912.0, 673.0));
        assert!(!e.down && e.right_ms.is_some() && e.top_ms.is_none(), "{e:?}");
        assert!(!after(1404.0, 300.0, &down(1343.0, 673.0)).down);
        // a tap mid-panel after one at the right edge: its end is kept, and a finger down elsewhere
        // is none of them
        let e = after(1920.0, 300.0, &[tap(1912.0, 673.0), down(960.0, 1300.0)].concat());
        assert!(!e.down && e.right_ms.is_some(), "{e:?}");
        // the system's cancel ends one as a lift does
        let e = after(1920.0, 300.0, &[down(1329.0, 11.0), vec![touch(wire::TOUCH_CANCEL, 0, vec![])]].concat());
        assert!(!e.down && e.top_ms.is_some(), "{e:?}");
    }

    #[test]
    fn a_cover_and_an_exposure_are_news_for_the_flashes_once() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 100.0, h: 100.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        send(w, &[Record::Life(wire::LIFE_COVERED)]);
        drain(&mut p);
        assert!(p.cover_news && p.covered);
        p.cover_news = false;
        send(w, &[Record::Life(wire::LIFE_COVERED)]);
        drain(&mut p);
        assert!(!p.cover_news, "covered already: no news");
        send(w, &[Record::Life(wire::LIFE_EXPOSED)]);
        drain(&mut p);
        assert!(p.exposed_news && !p.covered);
        p.exposed_news = false;
        // away, neither is news (the wake draws everything again)
        send(w, &[Record::Life(wire::LIFE_PAUSE), Record::Life(wire::LIFE_COVERED), Record::Life(wire::LIFE_EXPOSED)]);
        drain(&mut p);
        assert!(!p.cover_news && !p.exposed_news);
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn a_scripted_run_of_strokes_is_summed_up_in_one_line_at_the_pause() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        // 20 strokes of a down and four moves: pressure k/100 and an x lean of k/2 degrees for the
        // kth sample of the run (1 to 100), a hover and a leave around them (no samples), and each
        // stroke settled 100 + 10 i ms after its lift
        let ink = Rect { x: 50, y: 50, w: 30, h: 30 };
        let mut k = 0;
        for i in 0..20u32 {
            let mut records = vec![Record::Pen(Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 60.0, y: 60.0, pressure: 0.0, tilt_x: 70.0, tilt_y: 0.0, t_ns: 1 })];
            for action in [wire::PEN_DOWN, wire::PEN_MOVE, wire::PEN_MOVE, wire::PEN_MOVE, wire::PEN_MOVE] {
                k += 1;
                records.push(Record::Pen(Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 60.0, y: 60.0, pressure: k as f32 / 100.0, tilt_x: (k - 1) as f32 * 0.5, tilt_y: 0.0, t_ns: 1 }));
            }
            records.push(Record::Pen(Pen { action: wire::PEN_UP, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 60.0, y: 60.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 }));
            records.push(Record::Pen(Pen { action: wire::PEN_LEAVE, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 60.0, y: 60.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 }));
            send(w, &records);
            drain(&mut p);
            // (lib.rs tells the stats of the fast presents and of the refreshes)
            p.stats.inked(ink);
            let lifted = p.stats.lifted_at.expect("lifted");
            p.stats.presented(ink, false, lifted.wrapping_add(100 + 10 * i));
            // every fifth stroke is followed by one of the eraser end, harder and leaning far:
            // counted, and in nothing else
            if i % 5 == 4 {
                let eraser = |action, pressure| Record::Pen(Pen { action, tool: wire::TOOL_ERASER, buttons: 0, flags: 0, x: 60.0, y: 60.0, pressure, tilt_x: 80.0, tilt_y: 0.0, t_ns: 1 });
                send(w, &[eraser(wire::PEN_DOWN, 0.99), eraser(wire::PEN_MOVE, 0.99), eraser(wire::PEN_UP, 0.0), eraser(wire::PEN_LEAVE, 0.0)]);
                drain(&mut p);
                p.stats.inked(ink);
                assert_eq!(p.stats.lifted_at, None);
            }
        }
        let quiet = now_ms();
        assert_eq!(p.stats.line_due(quiet), None, "not a pause yet");
        assert_eq!(
            p.stats.line_due(quiet.wrapping_add(crate::penstats::STATS_PAUSE_MS)).as_deref(),
            Some("pen: 20 strokes, 100 samples, pressure p10 0.100 p25 0.250 p50 0.500 p75 0.750 p90 0.900 max 1.000 (raw), p10 0.143 p50 0.959 p90 1.000 (fitted to the Kindle's), tilt p10 4.5 p50 24.5 p90 44.5 deg; settle p50 190 ms after the pen lifted; 4 strokes of the eraser end left out")
        );
        // SAFETY: closing the two descriptors this test made.
        unsafe { libc::close(r); libc::close(w); }
    }

    #[test]
    fn a_poll_says_when_the_cores_descriptor_woke_it_and_records_that_are_no_event_do_not() {
        let (r, w) = pipe();
        let (wr, ww) = pipe();
        let mut p = Pens { fd: r, watch_fd: wr, w: 100.0, h: 100.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        let mut e = InEvent::default();
        // a battery record: read, no event, and not the core's descriptor
        send(w, &[Record::Battery { percent: 50, charging: false }]);
        assert_eq!(p.poll(&mut e, 1000), 0);
        assert!(!p.watched && p.battery.percent == 50);
        // the radios as the shell says them: read, no event (Wi-Fi on, Bluetooth not known)
        send(w, &[Record::Radios { wifi: Some(true), bluetooth: None }]);
        assert_eq!(p.poll(&mut e, 1000), 0);
        assert_eq!((p.wifi, p.bluetooth), (Some(true), None));
        send(w, &[Record::Radios { wifi: Some(false), bluetooth: Some(true) }]);
        assert_eq!(p.poll(&mut e, 1000), 0);
        assert_eq!((p.wifi, p.bluetooth), (Some(false), Some(true)));
        // whether there is a browser, as the shell found it at a resume: read, no event
        assert_eq!(p.links, None);
        send(w, &[Record::Links(false)]);
        assert_eq!(p.poll(&mut e, 1000), 0);
        assert_eq!(p.links, Some(false));
        // the core's descriptor readable: back at once, and said
        // SAFETY: write reads the byte we own.
        assert_eq!(unsafe { libc::write(ww, b"x".as_ptr() as *const libc::c_void, 1) }, 1);
        let asked = std::time::Instant::now();
        assert_eq!(p.poll(&mut e, 5000), 0);
        assert!(p.watched && asked.elapsed().as_millis() < 1000);
        // (the core reads what woke it)
        let mut byte = [0u8; 1];
        // SAFETY: a read into a buffer we own; the byte is there, so it does not wait.
        assert_eq!(unsafe { libc::read(wr, byte.as_mut_ptr() as *mut libc::c_void, 1) }, 1);
        // events queued come first: no poll, nothing said of the descriptor
        let hover = Record::Pen(Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 10.0, y: 10.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 });
        send(w, &[hover.clone(), hover]);
        assert_eq!(p.poll(&mut e, 0), 1);
        assert!(!p.watched);
        // SAFETY: write reads the byte we own.
        assert_eq!(unsafe { libc::write(ww, b"x".as_ptr() as *const libc::c_void, 1) }, 1);
        assert_eq!(p.poll(&mut e, 0), 1);
        assert!(!p.watched);
        // SAFETY: closing the four descriptors this test made.
        unsafe { libc::close(r); libc::close(w); libc::close(wr); libc::close(ww); }
    }

    #[test]
    fn the_shell_going_away_is_a_quit_and_a_record_may_come_in_pieces() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 100.0, h: 100.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        let mut bytes = Vec::new();
        encode(&Record::Life(wire::LIFE_PAUSE), &mut bytes);
        encode(&Record::Battery { percent: 80, charging: true }, &mut bytes);
        // SAFETY: write reads the bytes we own.
        unsafe { libc::write(w, bytes.as_ptr() as *const libc::c_void, 3) };
        assert!(drain(&mut p).is_empty());
        // SAFETY: the same.
        unsafe { libc::write(w, bytes[3..].as_ptr() as *const libc::c_void, bytes.len() - 3) };
        let ev = drain(&mut p);
        assert_eq!(ev.iter().map(|e| e.type_).collect::<Vec<_>>(), vec![InType::Sleep]);
        assert!(p.away);
        assert_eq!((p.battery.percent, p.battery.charging), (80, true));
        // SAFETY: closing the write end this test made.
        unsafe { libc::close(w) };
        let ev = drain(&mut p);
        assert_eq!(ev.iter().map(|e| e.type_).collect::<Vec<_>>(), vec![InType::Quit]);
        assert!(drain(&mut p).is_empty());
        // SAFETY: closing the read end this test made.
        unsafe { libc::close(r) };
    }
}
