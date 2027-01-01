//! The hand judge (port issue #2): the heel of a hand resting on the glass with its ring and pinky
//! fingers, told from two fingers meant, before the core's recognizer moves the page for it.
//!
//! The core's recognizer (touchgest.rs) leaves a contact flagged a palm (tool 2) out of the count,
//! and ends a session one joins. Nothing here flagged one: the shell sends every contact as a finger,
//! the system cancels contacts only while the pen is near, and the core's size rule (palm_major) is
//! off. The owner's grip, the heel on the glass and ring and pinky barely on with the pen put away,
//! then lands as two contacts the recognizer takes for a pinch, a pan or a swipe. On his touch trace
//! of 2026-12-01, 4 of 6 such touches moved the page, some within a frame of the second contact's
//! landing: no rule that waits for the hand to show itself by moving can be in time.
//!
//! So every touch frame comes here just before the recognizer (pens.rs, `touch`). Once two contacts
//! form a pair, it is scored on every frame, on what told the hand from fingers on that trace
//! (FEATURES; the numbers are in the PR of issue #2):
//! - edge: a contact within EDGE_MM of the logical screen's bottom edge (it turns with the tablet).
//!   The heel sits there; no meant gesture on the trace came near it.
//! - big, or else thumb: the largest landing size. A palm lands at 18 or 19, a thumb at 13 to 15, a
//!   fingertip at 6 to 11. Only the first frame's size counts: a thumb pressing on in a pinch grows.
//! - wide, or else mid: the pair's spread when it formed (heel to ring finger is wider than any
//!   pinch on the trace).
//! - late: the two landed LATE_MS apart or more (meant pairs land closer together).
//! - incoherent: both moved INCOHERENT_MM, neither together (a drag) nor against each other (a
//!   pinch).
//! - jump: a pair contact's step between two frames as fast as JUMP_MM_MS: a large contact's centre
//!   as it lands, which the recognizer took for a spread.
//!
//! A pair that lands high up the page (HIGH_MM) is more likely a pinch: a thumb and a finger that
//! land wide apart and close on each other in two curves were ruled a hand by "big, wide and
//! incoherent" (the owner's log of 2026-12-28: 11 of 19 pinches refused, 52 to 74 mm up, and four
//! more at 36 to 47 mm, whose paths went toward each other by 0.70 to 0.98). There two
//! paths that both close or both open are never incoherent, the paths are read only after HIGH_PATH_MM,
//! and "late" and "jump" ask for more. A second such try within AGAIN_MS of a refused one is taken
//! for a hand only at AGAIN_AT: a hand at rest lies, a person who meant it does it again.
//!
//! No one feature reaches HAND_AT: the edge needs another sign, a big contact far from another needs
//! a third, a twisted motion needs two more. At HAND_AT every contact is flagged a palm from that
//! frame on until the whole hand lifts, and the recognizer's own palm paths end the touch with
//! nothing moved: a lone finger's stream with its cancel (no tap), a session with its end before any
//! move (it reads the flag before its commit in the same frame), and every landing after that is a
//! palm too. Judging stops for good once the recognizer has moved something or decided, so a gesture
//! under way is never cut off by a hand coming to rest beside it.
//!
//! The judge keeps to what the recognizer keeps: contacts that rest (a grip thumb, still since
//! before the gesture's fingers landed) are left out, and two fingers landing on the on-screen
//! keyboard are typing (roll-over), never judged.

use grimoire::input::InType;
use grimoire::prelude::*;
use grimoire::util::rect_contains;
use std::fmt;

/// The features (the log names them in this order) and their points: a bit each in `Verdict::why`.
const FEATURES: [(&str, i32); 8] = [("edge", 3), ("big", 2), ("thumb", 1), ("wide", 2), ("mid", 1), ("late", 1), ("incoherent", 3), ("jump", 1)];
const EDGE: usize = 0;
const BIG: usize = 1;
const THUMB: usize = 2;
const WIDE: usize = 3;
const MID: usize = 4;
const LATE: usize = 5;
const INCOHERENT: usize = 6;
const JUMP: usize = 7;
/// edge: a contact of the touch this close to the logical screen's bottom edge (mm; the bottom turns
/// with the screen). The heel sat 4 to 6 mm from it.
const EDGE_MM: f32 = 13.0;
/// big: the largest landing size of the touch's contacts, in the panel's units (pens.rs, `contact`);
/// thumb, when not big, from THUMB_SIZE
const BIG_SIZE: i32 = 16;
const THUMB_SIZE: i32 = 13;
/// wide: the pair's spread when it formed (mm); mid, when not wide, from MID_MM
const WIDE_MM: f32 = 90.0;
const MID_MM: f32 = 75.0;
/// late: the pair's two landings this far apart (ms)
const LATE_MS: u32 = 60;
/// incoherent: both of the pair moved this far from where it formed (mm), and their two paths are
/// more than 30 degrees from parallel either way (|cos| under INCOHERENT_COS)
const INCOHERENT_MM: f32 = 2.0;
const INCOHERENT_COS: f32 = 0.866;
/// jump: a pair contact's step between two frames this fast (mm per ms; 8 px per ms at 300 dpi)
const JUMP_MM_MS: f32 = 0.68;
/// The score that is a hand.
const HAND_AT: i32 = 5;
/// high: both of a pair landed farther from the bottom edge than this (mm). The heels of the owner's
/// trace landed 3 to 18 mm up, the pinches of the owner's logs from 36 mm on. (One touch of the
/// trace at 46 mm was read as a heel; it was a thumb and a finger closing by 0.89 and 0.78, just
/// after a hand had zoomed the page.)
const HIGH_MM: f32 = 27.0;
/// What a high pair's features ask for instead: both paths this long (mm; a thumb rolls as it
/// starts, so the first two millimetres say little), a jump this fast (a quick pinch steps 0.7, a
/// heel's centre as it lands 1.9), landings this far apart (ms; pinches came up to 68).
const HIGH_PATH_MM: f32 = 4.0;
const HIGH_JUMP_MM_MS: f32 = 1.2;
const HIGH_LATE_MS: u32 = 120;
/// A high pair pinches when both paths go toward each other, or both away, by at least this part
/// of their length (each within about 70 degrees of the line between the two).
const PINCH_ALONG: f32 = 0.35;
/// After a high pair was ruled a hand and all lifted: another one that forms within this time is
/// ruled only from this score on.
const AGAIN_MS: u32 = 3000;
const AGAIN_AT: i32 = 8;
/// A contact that landed this long before the newest one (ms) and kept within REST_MM of where it
/// landed rests, as the recognizer's rest rule has it (touchgest.rs, rest_ok): left out.
const REST_MS: u32 = 300;
const REST_MM: f32 = 3.0;
/// On a screen whose short side is under this (mm), nothing is judged (a stand-in screen in a test).
const MIN_SCREEN_MM: f32 = 50.0;

/// Pixels to the millimetre at the screen's dpi; the recognizer's own fallback (touchgest.rs, Thr)
/// when the dpi is not known.
fn px_per_mm(dpi: f32) -> f32 {
    (if dpi > 50.0 { dpi } else { 300.0 }) / 25.4
}

fn dist(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    (ax - bx).hypot(ay - by)
}

/// The judge's ruling on a touch: its score, the features that made it (bits in FEATURES' order),
/// and when, from the frame its pair formed (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Verdict {
    pub score: i32,
    pub why: u32,
    pub after_ms: u32,
}

/// "edge+big+wide 7, +0 ms"
impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut first = true;
        for (i, (name, _)) in FEATURES.iter().enumerate() {
            if self.why & (1 << i) != 0 {
                f.write_str(if first { "" } else { "+" })?;
                f.write_str(name)?;
                first = false;
            }
        }
        write!(f, " {}, +{} ms", self.score, self.after_ms)
    }
}

/// A pair as it formed, for the log: the nearer one's distance from the bottom edge (mm), the two
/// landing sizes (the larger first), the spread (mm) and the time between their landings (ms). The
/// testers' logs carry these where no trace is kept, so the numbers can be checked on their tablets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Landing {
    pub edge_mm: f32,
    pub sizes: (i32, i32),
    pub apart_mm: f32,
    pub gap_ms: u32,
    /// how the two had gone when the judge last looked, once both had moved 1 mm
    pub went: Option<Went>,
}

/// The two paths of a pair: how far each went (mm), and how much of that was toward the other (1 all
/// of it, -1 straight away from it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Went {
    pub mm: (f32, f32),
    pub closing: (f32, f32),
}

/// "the pair: 5 mm from the bottom, sizes 18/9, 127 mm apart, landed 161 ms apart"
impl fmt::Display for Landing {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "the pair: {:.0} mm from the bottom, sizes {}/{}, {:.0} mm apart, landed {} ms apart",
            self.edge_mm, self.sizes.0, self.sizes.1, self.apart_mm, self.gap_ms
        )?;
        match self.went {
            Some(w) => write!(f, ", went {:.1}/{:.1} mm, closing {:.2}/{:.2}", w.mm.0, w.mm.1, w.closing.0, w.closing.1),
            None => Ok(()),
        }
    }
}

/// One contact down, by its id and slot as the recognizer follows it.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    on: bool,
    id: i32,
    slot: i32,
    /// its landing: when, its size then (never a later one), where
    k0: u32,
    m0: i32,
    x0: f32,
    y0: f32,
    /// where it is now
    x: f32,
    y: f32,
    /// where it was at the last frame with another time than this one's (a step's start)
    jx: f32,
    jy: f32,
    jk: u32,
    /// the farthest it has been from its landing (px)
    far: f32,
    /// the nearest it has been to the bottom edge (mm)
    edge: f32,
}

#[derive(Debug, Default)]
pub(crate) struct HandJudge {
    s: [Seen; TG_MAX],
    /// the pair judged: the first two contacts down together that do not rest
    pair: Option<[usize; 2]>,
    /// where the two were when it formed, their spread then (px), the time between their landings
    /// (ms), the frame it formed at, and the fastest step of either since (mm per ms)
    start: [(f32, f32); 2],
    d0: f32,
    gap: u32,
    pair_k: u32,
    jump: f32,
    /// ruled a hand: every contact is a palm until all have lifted
    hand: bool,
    /// the recognizer moved something or decided (or the pen came): nothing more is judged in
    /// this touch
    done: bool,
    verdict: Option<Verdict>,
    landing: Option<Landing>,
    /// a high pair was ruled a hand, and all lifted then (AGAIN_MS)
    again: Option<u32>,
    /// the last score, and its features (for the tests)
    scored: Option<(i32, u32)>,
}

impl HandJudge {
    /// A frame, just before the recognizer is given it: its contacts are flagged palms when the
    /// touch is a hand (the ruling, in the frame that made it). `keys` is the on-screen keyboard's
    /// (TgView.keys), `w` and `h` the logical screen's size (px).
    pub(crate) fn judge(&mut self, f: &mut TgFrame, keys: Rect, w: f32, h: f32, dpi: f32) -> Option<Verdict> {
        let mm = px_per_mm(dpi);
        if w.min(h) < MIN_SCREEN_MM * mm {
            return None;
        }
        let k = f.k_ms;
        let mut present = [false; TG_MAX];
        for c in &f.c[..f.n.min(TG_MAX)] {
            let edge = ((h - 1.0) - c.y).max(0.0) / mm;
            let i = match self.s.iter().position(|s| s.on && s.id == c.id && s.slot == c.slot) {
                Some(i) => i,
                None => {
                    let Some(i) = self.s.iter().position(|s| !s.on) else { continue };
                    self.s[i] = Seen {
                        on: true,
                        id: c.id,
                        slot: c.slot,
                        k0: k,
                        m0: c.major,
                        x0: c.x,
                        y0: c.y,
                        x: c.x,
                        y: c.y,
                        jx: c.x,
                        jy: c.y,
                        jk: k,
                        far: 0.0,
                        edge,
                    };
                    i
                }
            };
            present[i] = true;
            let member = self.pair.is_some_and(|p| p.contains(&i));
            let s = &mut self.s[i];
            if s.jk != k {
                if member {
                    let step = dist(s.jx, s.jy, c.x, c.y) / k.wrapping_sub(s.jk).max(1) as f32 / mm;
                    self.jump = self.jump.max(step);
                }
                (s.jx, s.jy, s.jk) = (c.x, c.y, k);
            }
            (s.x, s.y) = (c.x, c.y);
            s.far = s.far.max(dist(s.x0, s.y0, c.x, c.y));
            s.edge = s.edge.min(edge);
        }
        // (a contact the frame does not hold has lifted: in frame.ended, or gone from the record)
        for i in 0..TG_MAX {
            if self.s[i].on && !present[i] {
                self.s[i].on = false;
                if self.pair.is_some_and(|p| p.contains(&i)) {
                    self.pair = None;
                }
            }
        }
        if self.hand {
            flag(f);
            if f.n == 0 {
                let high = self.landing.is_some_and(|l| l.edge_mm > HIGH_MM);
                self.reset();
                self.again = high.then_some(k);
            }
            return None;
        }
        if f.n == 0 {
            self.reset();
            return None;
        }
        if self.done {
            return None;
        }
        let newest = self.s.iter().filter(|s| s.on).map(|s| s.k0).max_by_key(|&k0| k0.wrapping_sub(k) as i32).unwrap_or(k);
        let mut cand = [0usize; TG_MAX];
        let mut n = 0;
        for (i, s) in self.s.iter().enumerate() {
            let rests = newest.wrapping_sub(s.k0) as i32 >= REST_MS as i32 && s.far <= REST_MM * mm;
            if s.on && !rests {
                cand[n] = i;
                n += 1;
            }
        }
        let cand = &cand[..n];
        if self.pair.is_none() && n == 2 {
            let (a, b) = (self.s[cand[0]], self.s[cand[1]]);
            self.pair = Some([cand[0], cand[1]]);
            self.start = [(a.x, a.y), (b.x, b.y)];
            self.d0 = dist(a.x, a.y, b.x, b.y);
            self.gap = (a.k0.wrapping_sub(b.k0) as i32).unsigned_abs();
            self.pair_k = k;
            self.jump = 0.0;
            self.landing = Some(Landing {
                edge_mm: a.edge.min(b.edge),
                sizes: (a.m0.max(b.m0), a.m0.min(b.m0)),
                apart_mm: self.d0 / mm,
                gap_ms: self.gap,
                went: None,
            });
            let on_keys = |s: &Seen| rect_contains(keys, s.x0.round() as i32, s.y0.round() as i32);
            if on_keys(&a) && on_keys(&b) {
                // (typing: the next key lands before the last lifts)
                self.done = true;
                return None;
            }
        }
        let p = self.pair?;
        let (score, why) = self.score(p, cand, mm);
        self.scored = Some((score, why));
        let high = self.high(why);
        let went = self.went(p, mm);
        if let (Some(l), Some(_)) = (&mut self.landing, went) {
            l.went = went;
        }
        let again = high && self.again.is_some_and(|k0| self.pair_k.wrapping_sub(k0) <= AGAIN_MS);
        if score < if again { AGAIN_AT } else { HAND_AT } {
            return None;
        }
        self.hand = true;
        let v = Verdict { score, why, after_ms: k.wrapping_sub(self.pair_k) };
        self.verdict = Some(v);
        flag(f);
        Some(v)
    }

    /// The pair landed high up the page, and none of the touch's contacts has come to the edge since.
    fn high(&self, why: u32) -> bool {
        why & (1 << EDGE) == 0 && self.landing.is_some_and(|l| l.edge_mm > HIGH_MM)
    }

    /// The pair's two paths since it formed, once both are 1 mm long.
    fn went(&self, p: [usize; 2], mm: f32) -> Option<Went> {
        let (a, b) = (&self.s[p[0]], &self.s[p[1]]);
        let [(x0, y0), (x1, y1)] = self.start;
        let (ax, ay, bx, by) = (a.x - x0, a.y - y0, b.x - x1, b.y - y1);
        let (al, bl) = (ax.hypot(ay), bx.hypot(by));
        if al < mm || bl < mm || self.d0 < mm {
            return None;
        }
        let (ux, uy) = ((x1 - x0) / self.d0, (y1 - y0) / self.d0);
        Some(Went { mm: (al / mm, bl / mm), closing: ((ax * ux + ay * uy) / al, -(bx * ux + by * uy) / bl) })
    }

    /// The pair's score over the contacts that do not rest (`cand`, the pair among them).
    fn score(&self, p: [usize; 2], cand: &[usize], mm: f32) -> (i32, u32) {
        let all = || cand.iter().chain(&p).map(|&i| &self.s[i]);
        let edge = all().map(|s| s.edge).fold(f32::MAX, f32::min);
        let big = all().map(|s| s.m0).max().unwrap_or(0);
        let d0 = self.d0 / mm;
        let (a, b) = (&self.s[p[0]], &self.s[p[1]]);
        let (ax, ay) = (a.x - self.start[0].0, a.y - self.start[0].1);
        let (bx, by) = (b.x - self.start[1].0, b.y - self.start[1].1);
        let (al, bl) = (ax.hypot(ay), bx.hypot(by));
        let high = self.high(if edge <= EDGE_MM { 1 << EDGE } else { 0 });
        let (path, late, jump) = if high { (HIGH_PATH_MM, HIGH_LATE_MS, HIGH_JUMP_MM_MS) } else { (INCOHERENT_MM, LATE_MS, JUMP_MM_MS) };
        let pinches = high
            && self.went(p, mm).is_some_and(|w| {
                let (c, d) = w.closing;
                (c >= PINCH_ALONG && d >= PINCH_ALONG) || (c <= -PINCH_ALONG && d <= -PINCH_ALONG)
            });
        let incoherent = !pinches && al >= path * mm && bl >= path * mm && ((ax * bx + ay * by) / (al * bl)).abs() < INCOHERENT_COS;
        let mut why = 0u32;
        let mut add = |on: bool, feature: usize| {
            if on {
                why |= 1 << feature;
            }
        };
        add(edge <= EDGE_MM, EDGE);
        add(big >= BIG_SIZE, BIG);
        add(big < BIG_SIZE && big >= THUMB_SIZE, THUMB);
        add(d0 >= WIDE_MM, WIDE);
        add(d0 < WIDE_MM && d0 >= MID_MM, MID);
        add(self.gap >= late, LATE);
        add(incoherent, INCOHERENT);
        add(self.jump >= jump, JUMP);
        let score = FEATURES.iter().enumerate().filter(|(i, _)| why & (1 << i) != 0).map(|(_, (_, pts))| pts).sum();
        (score, why)
    }

    /// What the recognizer answered a frame or a tick with: once it moved something (a PinchMove of
    /// a zoom, a pan or a swipe) or decided (fired or refused), nothing more is judged in this touch.
    pub(crate) fn answered(&mut self, out: &TgOut) {
        // (the answer to the frame that lifted the last contact belongs to no touch to come)
        if !self.s.iter().any(|s| s.on) {
            return;
        }
        let moved = out.ev[..out.n.min(out.ev.len())].iter().any(|e| e.type_ == InType::PinchMove && e.value > 0);
        if moved || out.outcome != TgOutcome::None {
            self.done = true;
        }
    }

    /// The pen came while a contact was down (the recognizer cancelled the touch): nothing more is
    /// judged in it.
    pub(crate) fn stop(&mut self) {
        self.done = true;
    }

    /// The system took every contact away, or the tablet woke: nothing is kept.
    pub(crate) fn clear(&mut self) {
        *self = HandJudge::default();
    }

    /// The ruling in the touch going on, if any.
    pub(crate) fn verdict(&self) -> Option<Verdict> {
        self.verdict
    }

    /// The pair of the touch going on as it formed, if one did.
    pub(crate) fn landing(&self) -> Option<Landing> {
        self.landing
    }

    /// The last contact lifted.
    fn reset(&mut self) {
        self.pair = None;
        self.hand = false;
        self.done = false;
        self.jump = 0.0;
        self.verdict = None;
        self.landing = None;
        self.scored = None;
    }
}

/// Every contact of the frame is a palm, the ones it lifts too (the recognizer reads their tool as
/// they lift: touchgest.rs, the ended contacts).
fn flag(f: &mut TgFrame) {
    for c in f.c[..f.n.min(TG_MAX)].iter_mut().chain(f.ended[..f.ended_n.min(TG_MAX)].iter_mut()) {
        c.tool = 2;
    }
}

#[cfg(test)]
mod tests {
    //! Synthetic touches only, shaped on what the owner's trace showed of his grip and of his meant
    //! gestures (sizes, spreads, timing, motion), never its points. Each runs through the core's
    //! real recognizer with the judge in front of it and without, as pens.rs runs them.
    use super::*;
    use grimoire::input::{InType, TOUCH_F_CANCEL};

    const W: f32 = 1920.0;
    const H: f32 = 2560.0;
    const MM: f32 = 300.0 / 25.4;

    /// the y this far above the bottom edge (mm)
    fn up(mm: f32) -> f32 {
        (H - 1.0) - mm * MM
    }

    /// a point `mm` from (x, y) toward `deg` (0 to the right, 90 down the screen)
    fn toward(x: f32, y: f32, mm: f32, deg: f32) -> (f32, f32) {
        let r = deg.to_radians();
        (x + mm * MM * r.cos(), y + mm * MM * r.sin())
    }

    #[derive(Clone, Copy, Debug)]
    struct Ct {
        id: i32,
        x: f32,
        y: f32,
        size: i32,
    }

    fn ct(id: i32, (x, y): (f32, f32), size: i32) -> Ct {
        Ct { id, x, y, size }
    }

    /// The contacts down at each frame (ms from the touch's start); a contact gone from one frame
    /// to the next lifted there, and after the last frame all lift.
    type Script = Vec<(u32, Vec<Ct>)>;

    /// frames every `step` ms through `dur`
    fn script(dur: u32, step: u32, at: impl Fn(u32) -> Vec<Ct>) -> Script {
        (0..=dur / step).map(|i| (i * step, at(i * step))).collect()
    }

    /// `a` to `b` linearly over [t0, t1], held at either end
    fn lerp(a: f32, b: f32, t: u32, t0: u32, t1: u32) -> f32 {
        let u = if t <= t0 { 0.0 } else if t >= t1 { 1.0 } else { (t - t0) as f32 / (t1 - t0) as f32 };
        a + (b - a) * u
    }

    fn view(scrolls: bool) -> TgView {
        TgView { scrolls_v: scrolls, scrolls_h: scrolls, zoom_ok: true, gestures_on: true, ink: true, ..TgView::default() }
    }

    fn pen_away() -> TgPen {
        TgPen { left_ms: 0u32.wrapping_sub(10000), last: (-1e6, -1e6), ..TgPen::default() }
    }

    #[derive(Clone, Copy)]
    struct Play {
        judge: bool,
        view: TgView,
        pen: TgPen,
        w: f32,
        h: f32,
    }

    fn play(judge: bool, scrolls: bool) -> Play {
        Play { judge, view: view(scrolls), pen: pen_away(), w: W, h: H }
    }

    /// What came of a script: the recognizer's events (ms, type, value), its decisions, its
    /// result at the end, and the judge's ruling.
    #[derive(Debug, Default, PartialEq)]
    struct Run {
        events: Vec<(u32, InType, i32)>,
        outcomes: Vec<TgOutcome>,
        result: String,
        verdict: Option<Verdict>,
    }

    impl Run {
        /// the most a PinchMove said: 0 nothing, 1 zoom, 2 pan, 3 swipe
        fn moved(&self) -> i32 {
            self.events.iter().filter(|e| e.1 == InType::PinchMove).map(|e| e.2).max().unwrap_or(0)
        }
        fn fired(&self) -> Vec<i32> {
            self.events.iter().filter(|e| e.1 == InType::Gesture).map(|e| e.2).collect()
        }
        fn count(&self, t: InType) -> usize {
            self.events.iter().filter(|e| e.1 == t).count()
        }
        /// a lone finger's stream ended with the off-screen cancel
        fn cancels(&self) -> usize {
            self.events.iter().filter(|e| e.1 == InType::TouchUp && e.2 & TOUCH_F_CANCEL != 0).count()
        }
        /// a lone finger's real lift (a tap or the end of a drag)
        fn lifts(&self) -> usize {
            self.events.iter().filter(|e| e.1 == InType::TouchUp && e.2 & TOUCH_F_CANCEL == 0).count()
        }
    }

    fn contact(c: &Ct) -> TgContact {
        TgContact { id: c.id, slot: c.id, x: c.x, y: c.y, nx: c.x / W, ny: c.y / H, major: c.size, tool: 0, pressure: 128 }
    }

    fn run(s: &Script, p: Play) -> Run {
        let mut g = TouchGest::default();
        touchgest_init(&mut g, 300.0);
        touchgest_set_slots(&mut g, 10);
        touchgest_set_view(&mut g, p.view);
        let mut j = HandJudge::default();
        let mut r = Run::default();
        let base = 1_000_000u32;
        let mut clock = base;
        let mut last: Vec<Ct> = vec![];
        let end = s.last().map_or(0, |f| f.0 + 13);
        let take = |r: &mut Run, o: &TgOut, k: u32| {
            for e in &o.ev[..o.n] {
                r.events.push((k - base, e.type_, e.value));
            }
            if o.outcome != TgOutcome::None {
                r.outcomes.push(o.outcome);
            }
        };
        for (t, cs) in s.iter().cloned().chain([(end, vec![])]) {
            let k = base + t;
            while k.wrapping_sub(clock) >= 10 {
                clock += 10;
                let mut o = TgOut::default();
                touchgest_tick(&mut g, clock, &mut o);
                if p.judge {
                    j.answered(&o);
                }
                take(&mut r, &o, clock);
            }
            clock = k;
            let mut f = TgFrame { k_ms: k, ..TgFrame::default() };
            for c in &cs {
                f.c[f.n] = contact(c);
                f.n += 1;
            }
            for c in last.iter().filter(|c| !cs.iter().any(|d| d.id == c.id)) {
                f.ended[f.ended_n] = contact(c);
                f.ended_n += 1;
            }
            last = cs;
            let v = if p.judge { j.judge(&mut f, p.view.keys, p.w, p.h, 300.0) } else { None };
            let mut o = TgOut::default();
            touchgest_frame(&mut g, &f, &p.pen, &mut o);
            if p.judge {
                j.answered(&o);
            }
            r.verdict = r.verdict.or(v);
            take(&mut r, &o, k);
        }
        for _ in 0..100 {
            clock += 10;
            let mut o = TgOut::default();
            touchgest_tick(&mut g, clock, &mut o);
            take(&mut r, &o, clock);
        }
        touchgest_result_name(&g, &mut r.result);
        r
    }

    /// A hand: in both scroll states nothing moves and nothing fires with the judge, it rules, and
    /// the core ends the touch as a palm. Returns the ruling and the runs without the judge.
    fn a_hand(name: &str, s: &Script) -> (Verdict, [Run; 2]) {
        let mut v = None;
        let mut off = vec![];
        for scrolls in [false, true] {
            let on = run(s, play(true, scrolls));
            assert_eq!(on.moved(), 0, "{name} (scrolls {scrolls}) moved the page: {on:?}");
            assert!(on.fired().is_empty() && on.lifts() == 0, "{name} (scrolls {scrolls}) fired or tapped: {on:?}");
            assert_eq!(on.result, "palm", "{name} (scrolls {scrolls}): {on:?}");
            assert!(on.verdict.is_some(), "{name} (scrolls {scrolls}) not ruled a hand: {on:?}");
            v = on.verdict;
            off.push(run(s, play(false, scrolls)));
        }
        (v.unwrap(), off.try_into().unwrap())
    }

    /// Meant: in both scroll states the judge never rules, and the touch comes out exactly as it
    /// does without it. Returns the runs [no scrolling, scrolling].
    fn meant(name: &str, s: &Script) -> [Run; 2] {
        meant_in(name, s, |scrolls| play(true, scrolls))
    }

    fn meant_in(name: &str, s: &Script, p: impl Fn(bool) -> Play) -> [Run; 2] {
        [false, true].map(|scrolls| {
            let on = run(s, p(scrolls));
            let off = run(s, Play { judge: false, ..p(scrolls) });
            assert_eq!(on.verdict, None, "{name} (scrolls {scrolls}) ruled a hand: {on:?}");
            assert_eq!(on, Run { verdict: None, ..off }, "{name} (scrolls {scrolls}) came out otherwise");
            on
        })
    }

    // ---- the grip ------------------------------------------------------------------------------

    /// The heel 5 mm from the bottom edge (a landing size of 18 settling to 15, jittering 13 px),
    /// sliding 30 mm sideways; ring and pinky landing in the same ms as a second record, 110 mm
    /// up, still for 1.3 s and then drifting.
    fn the_grip(heel_mm: f32) -> Script {
        let heel = |t: u32| {
            let size = if t < 16 { 18 } else if t < 48 { 16 } else { 15 };
            let jitter = 13.0 * ((t as f32) / 23.0).sin();
            ct(0, (lerp(1300.0, 1300.0 - 30.0 * MM, t, 0, 1500), up(heel_mm) + jitter), size)
        };
        let ring = |t: u32| {
            let size = if t < 16 { 18 } else { 14 };
            ct(1, (lerp(1000.0, 1000.0 + 50.0 * MM, t, 1300, 2000), up(heel_mm + 110.0)), size)
        };
        let mut s = vec![(0, vec![heel(0)])];
        s.extend(script(2000, 14, |t| vec![heel(t), ring(t)]));
        s
    }

    #[test]
    fn the_grip_moves_nothing_and_is_ruled_where_the_ring_finger_lands() {
        let (v, off) = a_hand("the grip", &the_grip(5.0));
        assert_eq!((v.why, v.score, v.after_ms), (1 << EDGE | 1 << BIG | 1 << WIDE, 7, 0), "{v}");
        // (without the judge the same touch moves the page in both scroll states)
        assert!(off.iter().all(|r| r.moved() > 0), "{off:?}");
    }

    #[test]
    fn a_heel_whose_centre_jumps_as_it_lands_is_ruled_before_the_spread_counts() {
        // both 18, 100 mm apart; one centre jumps 330 px at +15 ms
        let s = |heel_mm: f32| {
            let heel = (1400.0, up(heel_mm));
            let ring = toward(heel.0, heel.1, 100.0, 233.0);
            script(600, 15, move |t| {
                let r = if t >= 15 { toward(ring.0, ring.1, 330.0 / MM, 233.0) } else { ring };
                vec![ct(0, heel, 18), ct(1, r, 18)]
            })
        };
        let (v, _) = a_hand("a jump at the edge", &s(5.0));
        assert_eq!((v.score, v.after_ms), (7, 0), "{v}");
        // 25 mm up there is no edge: big, wide and the jump, in the jump's frame
        let (v, off) = a_hand("a jump 25 mm up", &s(25.0));
        assert_eq!((v.why, v.after_ms), (1 << BIG | 1 << WIDE | 1 << JUMP, 15), "{v}");
        assert!(off.iter().any(|r| r.moved() > 0), "the shape moves the page without the judge: {off:?}");
    }

    #[test]
    fn a_heel_snapping_into_the_band_in_the_frame_the_core_would_commit_moves_nothing() {
        // a small heel 18.5 mm up; a thumb-sized contact 112 mm away lands 16 ms later; in the
        // next frame the heel snaps to 5 mm while the other moves 8 mm at 80 degrees to it
        let heel = (1500.0, up(18.5));
        let ring = toward(heel.0, heel.1, 112.0, 240.0);
        let s: Script = vec![
            (0, vec![ct(0, heel, 8)]),
            (16, vec![ct(0, heel, 8), ct(1, ring, 13)]),
            (32, vec![ct(0, (heel.0, up(5.0)), 12), ct(1, toward(ring.0, ring.1, 8.0, 90.0 - 80.0), 13)]),
            (48, vec![ct(0, (heel.0, up(5.0)), 14), ct(1, toward(ring.0, ring.1, 12.0, 10.0), 13)]),
            (300, vec![ct(0, (heel.0, up(5.0)), 14), ct(1, toward(ring.0, ring.1, 30.0, 10.0), 13)]),
        ];
        let (v, off) = a_hand("the snap", &s);
        assert_eq!(v.after_ms, 16, "{v}");
        assert!(v.why & (1 << EDGE) != 0 && v.why & (1 << INCOHERENT) != 0, "{v}");
        assert!(off.iter().any(|r| r.moved() > 0), "the shape moves the page without the judge: {off:?}");
        // (the core's palm path runs before its commit in the same frame: a begin, an end, no move)
        let on = run(&s, play(true, false));
        assert_eq!((on.count(InType::PinchBegin), on.count(InType::PinchEnd), on.count(InType::PinchMove)), (1, 1, 0), "{on:?}");
    }

    #[test]
    fn a_whole_hand_sliding_with_its_heel_in_the_corner_does_not_pan() {
        // the heel in the bottom-right corner, the other 124 mm away; both slide left, 6 degrees
        // apart, 57 and 136 px by +102 ms
        let heel = (1880.0, up(5.0));
        let ring = toward(heel.0, heel.1, 124.0, 233.0);
        let s = script(400, 17, |t| {
            vec![
                ct(0, (lerp(heel.0, heel.0 - 57.0, t, 0, 102), heel.1), 18),
                ct(1, toward(ring.0, ring.1, lerp(0.0, 136.0 / MM, t, 0, 102), 186.0), 18),
            ]
        });
        let (v, off) = a_hand("the slide", &s);
        assert_eq!((v.score, v.after_ms), (7, 0), "{v}");
        assert!(off.iter().all(|r| r.moved() > 0), "the shape moves the page without the judge: {off:?}");
    }

    /// A heel `edge` mm up the page, landing at 15, a fingertip at 9 84 mm away: the fingertip
    /// closes 9 mm at 117 degrees to the heel's drift.
    fn the_high_heel(drift_mm: f32, edge: f32) -> Script {
        let heel = (1400.0, up(edge));
        let tip = toward(heel.0, heel.1, 84.0, 217.0);
        script(400, 14, move |t| {
            vec![
                ct(0, toward(heel.0, heel.1, lerp(0.0, drift_mm, t, 0, 56), 37.0 + 117.0), 15),
                ct(1, toward(tip.0, tip.1, lerp(0.0, 9.0, t, 0, 126), 37.0), 9),
            ]
        })
    }

    #[test]
    fn a_heel_up_the_page_moving_askew_to_its_fingers_is_ruled_before_the_commit() {
        let (v, off) = a_hand("the high heel", &the_high_heel(2.5, 25.0));
        assert_eq!((v.why, v.score), (1 << THUMB | 1 << MID | 1 << INCOHERENT, 5), "{v}");
        assert!(off.iter().all(|r| r.moved() == 1), "the shape zooms without the judge: {off:?}");
    }

    #[test]
    fn a_large_contact_alone_then_a_heel_ends_its_stream_with_the_cancel_and_no_tap() {
        // a 19 alone for 161 ms (its TouchDown goes out), then the heel at the edge
        let first = (1000.0, up(115.0));
        let heel = (1300.0, up(5.0));
        let s = script(800, 16, |t| {
            let mut c = vec![ct(0, first, 19)];
            if t >= 161 {
                c.push(ct(1, heel, 18));
            }
            c
        });
        let mut s: Script = s.into_iter().chain([(161, vec![ct(0, first, 19), ct(1, heel, 18)])]).collect();
        s.sort_by_key(|f| f.0);
        let (v, _) = a_hand("the late heel", &s);
        assert!(v.why & (1 << LATE) != 0 && v.score >= 7, "{v}");
        for scrolls in [false, true] {
            let on = run(&s, play(true, scrolls));
            assert_eq!((on.count(InType::TouchDown), on.cancels(), on.lifts()), (1, 1, 0), "{on:?}");
        }
    }

    #[test]
    fn after_a_ruling_relandings_stay_quiet_until_the_hand_lifts_then_two_fingers_work_again() {
        let mut s = the_grip(5.0);
        s.retain(|f| f.0 <= 500);
        // ring and pinky lift and land again 5 times over 3 s while the heel stays
        for i in 0..5u32 {
            let t0 = 500 + i * 600;
            s.extend(script(280, 14, |_| vec![ct(0, (1300.0, up(5.0)), 15)]).into_iter().map(|(t, c)| (t0 + t, c)));
            s.extend(script(280, 14, |t| vec![ct(0, (1300.0, up(5.0)), 15), ct(2 + i as i32, (1000.0 + t as f32, up(115.0)), 14)]).into_iter().map(|(t, c)| (t0 + 300 + t, c)));
        }
        // everything lifts; a fingertip swipe left mid-page
        s.push((3600, vec![]));
        let swipe = |t: u32| vec![ct(10, (lerp(1200.0, 400.0, t, 0, 200), 1300.0), 9), ct(11, (lerp(1200.0, 400.0, t, 0, 200), 1300.0 + 30.0 * MM), 10)];
        s.extend(script(260, 13, swipe).into_iter().map(|(t, c)| (3800 + t, c)));
        let on = run(&s, play(true, false));
        let v = on.verdict.expect("ruled");
        assert_eq!(v.after_ms, 0);
        let quiet = on.events.iter().filter(|e| e.0 > 0 && e.0 < 3800).filter(|e| matches!(e.1, InType::TouchDown | InType::PinchBegin | InType::PinchMove | InType::Gesture)).count();
        assert_eq!(quiet, 0, "{on:?}");
        assert_eq!(on.fired(), [G_2_LEFT], "{on:?}");
    }

    #[test]
    fn a_heel_landing_beside_two_curled_fingers_is_ruled() {
        let a = (900.0, up(60.0));
        let b = toward(a.0, a.1, 20.0, 0.0);
        let s = script(700, 15, |t| {
            let mut c = vec![ct(0, a, 10), ct(1, b, 11)];
            if t >= 195 {
                c.push(ct(2, (1500.0, up(5.0)), 18));
            }
            c
        });
        for scrolls in [false, true] {
            let on = run(&s, play(true, scrolls));
            assert!(on.moved() == 0 && on.fired().is_empty(), "{on:?}");
        }
    }

    #[test]
    fn the_grip_with_the_pen_near_moves_nothing() {
        let near = TgPen { prox: true, ..pen_away() };
        for scrolls in [false, true] {
            let on = run(&the_grip(5.0), Play { pen: near, ..play(true, scrolls) });
            assert!(on.moved() == 0 && on.fired().is_empty(), "{on:?}");
        }
    }

    // ---- meant gestures ------------------------------------------------------------------------

    /// Two fingers `apart` mm side by side mid-page, the second landing `gap` ms after the first,
    /// both moving `mm` toward `deg` over `ms`, `twist` degrees apart.
    fn two(sizes: (i32, i32), apart: f32, gap: u32, mm: f32, deg: f32, ms: u32, twist: f32, y: f32) -> Script {
        let a = (700.0, y);
        let b = toward(a.0, a.1, apart, 0.0);
        let mut s: Script = vec![];
        for (t, _) in script(ms + 200, 13, |_| vec![]) {
            let mut c = vec![ct(0, toward(a.0, a.1, lerp(0.0, mm, t, 40, 40 + ms), deg), sizes.0)];
            if t >= gap {
                c.push(ct(1, toward(b.0, b.1, lerp(0.0, mm, t, 40, 40 + ms), deg + twist), sizes.1));
            }
            s.push((t, c));
        }
        if gap > 0 && gap % 13 != 0 {
            s.push((gap, vec![s.iter().find(|f| f.0 < gap).map(|f| f.1[0]).unwrap(), ct(1, b, sizes.1)]));
            s.sort_by_key(|f| f.0);
        }
        s
    }

    const FINGERTIPS: [(i32, i32); 8] = [(8, 10), (9, 9), (13, 13), (14, 15), (15, 13), (16, 16), (17, 17), (17, 13)];

    #[test]
    fn two_finger_swipes_fire_and_pan_as_before_whatever_the_fingertips_size() {
        for sizes in FINGERTIPS {
            for (gap, twist) in [(0, 2.0), (13, 10.0)] {
                for (deg, g) in [(180.0, G_2_LEFT), (0.0, G_2_RIGHT)] {
                    let name = format!("a swipe {deg} of {sizes:?}, {gap} ms apart");
                    let s = two(sizes, 30.0, gap, 70.0, deg, 120, twist, 1300.0);
                    let [still, scrolls] = meant(&name, &s);
                    assert_eq!(still.fired(), [g], "{name}: {still:?}");
                    assert!(scrolls.moved() >= 2, "{name}: {scrolls:?}");
                }
            }
        }
    }

    #[test]
    fn two_finger_drags_pan_as_before() {
        for sizes in FINGERTIPS {
            let name = format!("a drag of {sizes:?}");
            let [_, scrolls] = meant(&name, &two(sizes, 35.0, 0, 40.0, 90.0, 700, 3.0, 900.0));
            assert_eq!(scrolls.moved(), 2, "{name}: {scrolls:?}");
        }
    }

    /// A pinch: two contacts `apart` mm on a diagonal, the second `gap` ms later, spreading `mm`
    /// each way over `ms`; the first's size from `size0(t)`.
    fn pinch(size0: impl Fn(u32) -> i32, size1: i32, apart: f32, gap: u32, mm: f32, ms: u32) -> Script {
        let a = (600.0, 1500.0);
        let b = toward(a.0, a.1, apart, -40.0);
        script(ms + 200, 13, |t| {
            let mut c = vec![ct(0, toward(a.0, a.1, lerp(0.0, mm, t, 30 + gap, 30 + gap + ms), 140.0), size0(t))];
            if t >= gap {
                c.push(ct(1, toward(b.0, b.1, lerp(0.0, mm, t, 30 + gap, 30 + gap + ms), -40.0), size1));
            }
            c
        })
    }

    #[test]
    fn pinches_zoom_as_before() {
        let cases: [(&str, Script); 8] = [
            ("fingertips 11/10 at 45 mm", pinch(|_| 11, 10, 45.0, 0, 15.0, 400)),
            ("a thumb 13 and 8 at 62 mm, 39 ms apart, growing to 17", pinch(|t| if t < 500 { 13 } else { 17 }, 8, 62.0, 39, 25.0, 1000)),
            ("13/10 at 79 mm", pinch(|_| 13, 10, 79.0, 0, 15.0, 400)),
            ("15/9 at 80 mm", pinch(|_| 15, 9, 80.0, 0, 15.0, 400)),
            ("16/14 at 55 mm", pinch(|_| 16, 14, 55.0, 0, 15.0, 400)),
            ("17/15 at 60 mm, 26 ms apart", pinch(|_| 17, 15, 60.0, 26, 15.0, 400)),
            ("17/17 at 40 mm closing", pinch(|_| 17, 17, 40.0, 0, -10.0, 400)),
            ("16/9 at 85 mm", pinch(|_| 16, 9, 85.0, 0, 15.0, 400)),
        ];
        for (name, s) in &cases {
            let runs = meant(name, s);
            assert!(runs.iter().all(|r| r.moved() == 1), "{name}: {runs:?}");
        }
        // the thumb that grew zooms to its end
        let s = &cases[1].1;
        let on = run(s, play(true, false));
        let last_move = on.events.iter().filter(|e| e.1 == InType::PinchMove).map(|e| e.0).max().unwrap();
        assert!(last_move >= 1000, "{on:?}");
    }

    #[test]
    fn a_pivot_pinch_and_a_twisted_thumb_pinch_zoom_as_before() {
        // a still thumb at 15 and an index moving 10 mm away from it, 70 mm apart
        let thumb = (700.0, 1600.0);
        let index = toward(thumb.0, thumb.1, 70.0, -50.0);
        let s = script(600, 13, |t| vec![ct(0, thumb, 15), ct(1, toward(index.0, index.1, lerp(0.0, 10.0, t, 30, 400), -50.0), 9)]);
        meant("a pivot pinch", &s);
        // a thumb pinch at 60 mm, its two paths 140 degrees apart (thumb + incoherent, 4)
        let s = script(600, 13, |t| {
            let m = lerp(0.0, 8.0, t, 30, 400);
            vec![ct(0, toward(thumb.0, thumb.1, m, 130.0 + 140.0), 14), ct(1, toward(index.0 - 120.0, index.1 + 200.0, m, 130.0), 9)]
        });
        let on = run(&s, play(true, false));
        assert!(on.verdict.is_none());
        meant("a twisted thumb pinch", &s);
    }

    /// A thumb and a finger landing wide apart, the thumb `edge` mm above the bottom; from 13 ms on
    /// each goes `mm` in `ms`, `curve` degrees off the straight way to the other (the finger 0.6 of
    /// it, to the same side), or straight away when `mm` is negative.
    fn wide_pinch(sizes: (i32, i32), apart: f32, edge: f32, gap: u32, mm: f32, ms: u32, curve: (f32, f32)) -> Script {
        let thumb = (500.0, up(edge));
        let finger = toward(thumb.0, thumb.1, apart, -52.0);
        let to = if mm < 0.0 { 180.0 } else { 0.0 };
        script(ms + 120, 13, move |t| {
            let m = lerp(0.0, mm.abs(), t, 13 + gap, 13 + gap + ms);
            let mut c = vec![ct(0, toward(thumb.0, thumb.1, m, -52.0 + to + curve.0), sizes.0)];
            if t >= gap {
                c.push(ct(1, toward(finger.0, finger.1, m, 128.0 + to + curve.1), sizes.1));
            }
            c
        })
    }

    /// The landings of the owner's log of 2026-12-28 whose pinches were ruled hands ("big+wide+incoherent
    /// 7" and the like): sizes, spread, height, the time between the landings.
    const REFUSED_PINCHES: [((i32, i32), f32, f32, u32); 15] = [
        ((19, 9), 100.0, 72.0, 27),
        ((17, 10), 110.0, 74.0, 14),
        ((19, 10), 120.0, 70.0, 14),
        ((15, 13), 138.0, 53.0, 68),
        ((19, 9), 117.0, 62.0, 0),
        ((19, 10), 90.5, 68.0, 28),
        ((18, 9), 94.0, 52.0, 0),
        ((19, 11), 124.0, 63.0, 14),
        ((19, 11), 111.0, 65.0, 14),
        ((19, 10), 103.0, 72.0, 14),
        ((19, 15), 125.0, 53.0, 13),
        // (the second build of that day, whose line stood at 48 mm)
        ((15, 10), 115.0, 37.0, 13),
        ((18, 11), 116.0, 39.0, 42),
        ((19, 9), 137.0, 36.0, 68),
        ((19, 11), 134.0, 47.0, 27),
    ];

    #[test]
    fn wide_pinches_of_a_thumb_and_a_finger_zoom_whichever_way_they_curve() {
        for (sizes, apart, edge, gap) in REFUSED_PINCHES {
            for mm in [35.0, -20.0] {
                for (ms, curve) in [(300, (55.0, 20.0)), (300, (-40.0, 40.0)), (300, (60.0, -60.0)), (120, (30.0, 10.0)), (700, (65.0, 0.0))] {
                    let name = format!("a pinch of {sizes:?} {apart} mm apart, {edge} mm up, {mm} mm in {ms} ms, curved {curve:?}");
                    let runs = meant(&name, &wide_pinch(sizes, apart, edge, gap, mm, ms, curve));
                    assert!(runs.iter().all(|r| r.moved() == 1), "{name}: {runs:?}");
                }
            }
        }
    }

    #[test]
    fn the_same_wide_shape_low_on_the_page_is_still_a_hand() {
        for edge in [5.0, 12.0, 18.0, 25.0] {
            let (v, _) = a_hand("a wide shape low down", &wide_pinch((19, 10), 110.0, edge, 14, 35.0, 300, (55.0, 20.0)));
            assert!(v.score >= HAND_AT, "{v}");
        }
        // and one that starts high and comes down to the edge as it is judged
        let s = script(300, 13, |t| {
            vec![ct(0, (900.0, up(lerp(50.0, 6.0, t, 13, 60))), 18), ct(1, (900.0 - lerp(0.0, 6.0, t, 13, 120) * MM, up(150.0)), 18)]
        });
        let mut j = HandJudge::default();
        let ruled = s.iter().find_map(|(t, cs)| {
            let mut f = TgFrame { k_ms: 5000 + t, ..TgFrame::default() };
            for c in cs {
                f.c[f.n] = contact(c);
                f.n += 1;
            }
            j.judge(&mut f, Rect::default(), W, H, 300.0)
        });
        assert!(ruled.is_some_and(|v| v.why & (1 << EDGE) != 0), "{ruled:?}");
    }

    #[test]
    fn a_hand_high_on_the_page_that_slides_askew_is_ruled_and_a_second_try_is_not() {
        // both go the same way along the line between them or across it: no pinch
        let askew = |k0: u32| -> Script {
            let (heel, tip) = ((1400.0, up(70.0)), (700.0, up(140.0)));
            script(300, 13, |t| {
                let m = lerp(0.0, 9.0, t, 13, 150);
                vec![ct(0, toward(heel.0, heel.1, m, 0.0), 18), ct(1, toward(tip.0, tip.1, m, 80.0), 18)]
            })
            .into_iter()
            .map(|(t, c)| (k0 + t, c))
            .collect()
        };
        let (v, _) = a_hand("askew", &askew(0));
        assert_eq!(v.why, 1 << BIG | 1 << INCOHERENT | if v.score == 7 { 1 << WIDE } else { 1 << MID }, "{v}");
        // the judge alone: ruled, lifted, and again after `wait` ms
        let ruled = |wait: u32, low: bool| {
            let mut j = HandJudge::default();
            let mut n = 0;
            let mut second = askew(301 + wait);
            if low {
                second.iter_mut().for_each(|f| f.1.iter_mut().for_each(|c| c.y += 60.0 * MM));
            }
            for (t, cs) in askew(0).into_iter().chain([(300, vec![])]).chain(second) {
                let mut f = TgFrame { k_ms: 5000 + t, ..TgFrame::default() };
                for c in &cs {
                    f.c[f.n] = contact(c);
                    f.n += 1;
                }
                n += j.judge(&mut f, Rect::default(), W, H, 300.0).is_some() as i32;
            }
            n
        };
        assert_eq!((ruled(400, false), ruled(2900, false), ruled(3200, false)), (1, 1, 2));
        // (at the edge it is a hand each time)
        assert_eq!(ruled(400, true), 2);
    }

    #[test]
    fn two_finger_taps_and_lone_taps_come_out_as_before() {
        for sizes in [(9, 10), (15, 16), (17, 17)] {
            let [still, _] = meant("a two-finger tap", &two(sizes, 30.0, 0, 0.0, 0.0, 0, 0.0, 1300.0).into_iter().filter(|f| f.0 <= 78).collect());
            assert_eq!(still.fired(), [G_2_TAP], "{still:?}");
            // near the bottom edge too
            meant("a two-finger tap low", &two(sizes, 30.0, 0, 0.0, 0.0, 0, 0.0, up(20.0)).into_iter().filter(|f| f.0 <= 78).collect());
        }
        for (size, y) in [(9, 1300.0), (15, up(4.0)), (18, up(4.0))] {
            let [still, _] = meant("a tap", &script(78, 13, |_| vec![ct(0, (900.0, y), size)]));
            assert_eq!(still.count(InType::TouchDown), 1, "{still:?}");
        }
    }

    #[test]
    fn a_fingertip_swipe_up_from_the_bottom_band_is_kept() {
        // the edge alone scores 3
        let [still, _] = meant("a swipe up from the edge", &two((9, 10), 30.0, 0, 70.0, 270.0, 150, 3.0, up(8.0)));
        assert_eq!(still.fired(), [G_2_UP], "{still:?}");
    }

    #[test]
    fn a_grip_thumb_resting_at_the_edge_is_left_out_of_a_pinch_beside_it() {
        let s = script(2000, 13, |t| {
            let mut c = vec![ct(0, (200.0, up(5.0)), 15)];
            if t >= 403 {
                let m = lerp(0.0, 12.0, t, 450, 900);
                c.push(ct(1, toward(800.0, 1200.0, m, 140.0), 10));
                c.push(ct(2, toward(800.0 + 450.0, 1200.0 - 350.0, m, -40.0), 9));
            }
            c
        });
        meant("a resting thumb", &s);
    }

    #[test]
    fn keys_rolling_over_on_the_keyboard_are_typing_never_judged() {
        // the next key, a thumb at 14 on the bottom row 80 ms after the last (edge + thumb + late
        // would be 5)
        let keys = Rect { x: 0, y: 1900, w: 1920, h: 660 };
        let s: Script = script(240, 16, |t| {
            let mut c = vec![];
            if t < 128 {
                c.push(ct(0, (500.0, 2150.0), 10));
            }
            if t >= 80 {
                c.push(ct(1, (1200.0, up(8.0)), 14));
            }
            c
        });
        let p = |scrolls| Play { view: TgView { keys, keyboard_open: true, ..view(scrolls) }, ..play(true, scrolls) };
        let [still, _] = meant_in("roll-over", &s, p);
        assert!(still.count(InType::TouchDown) >= 1, "{still:?}");
        // (the same two off the keyboard are ruled: the skip is what keeps them)
        assert!(run(&s, play(true, false)).verdict.is_some());
    }

    #[test]
    fn a_gesture_with_the_pen_near_comes_out_as_before() {
        let near = TgPen { prox: true, ..pen_away() };
        meant_in("a swipe with the pen near", &two((9, 10), 30.0, 0, 70.0, 180.0, 120, 2.0, 1300.0), |scrolls| Play { pen: near, ..play(true, scrolls) });
    }

    #[test]
    fn a_pan_dragged_into_the_bottom_band_after_it_committed_keeps_panning() {
        // a thumb-sized contact and a fingertip landing 60 ms apart (thumb + late, 2) panning down
        // into the bottom 13 mm (+ edge: 5). Judging stopped at the commit, so it keeps going; this
        // fails when `answered` no longer stops the judging.
        let s = two((13, 9), 30.0, 60, 55.0, 90.0, 900, 0.0, up(60.0));
        let [_, scrolls] = meant("a pan into the band", &s);
        assert_eq!(scrolls.moved(), 2, "{scrolls:?}");
        let last_move = scrolls.events.iter().filter(|e| e.1 == InType::PinchMove).map(|e| e.0).max().unwrap();
        assert!(last_move >= 900, "{scrolls:?}");
    }

    // ---- the costs it accepts (pinned: changing one is a decision) -----------------------------

    #[test]
    fn known_cost_a_thumb_sized_two_finger_gesture_landing_unevenly_in_the_bottom_band_is_refused() {
        let s = two((13, 9), 30.0, 60, 70.0, 180.0, 150, 2.0, up(8.0));
        let (v, _) = a_hand("a low uneven swipe", &s);
        assert_eq!(v.why, 1 << EDGE | 1 << THUMB | 1 << LATE, "{v}");
    }

    #[test]
    fn known_cost_a_wide_thumb_pinch_twisted_to_100_degrees_is_refused() {
        let thumb = (500.0, 1700.0);
        let s = script(500, 13, |t| {
            let m = lerp(0.0, 8.0, t, 30, 300);
            vec![ct(0, toward(thumb.0, thumb.1, m, 140.0), 15), ct(1, toward(thumb.0 + 80.0 * MM * 0.8, thumb.1 - 80.0 * MM * 0.6, m, 140.0 - 100.0), 9)]
        });
        let (v, _) = a_hand("a twisted wide thumb pinch", &s);
        assert_eq!(v.why, 1 << THUMB | 1 << MID | 1 << INCOHERENT, "{v}");
    }

    #[test]
    fn known_miss_a_whole_hand_sliding_with_its_heel_25_mm_up_moves_the_page() {
        let heel = (1880.0, up(25.0));
        let ring = toward(heel.0, heel.1, 124.0, 233.0);
        let s = script(400, 17, |t| {
            vec![
                ct(0, (lerp(heel.0, heel.0 - 57.0, t, 0, 102), heel.1), 18),
                ct(1, toward(ring.0, ring.1, lerp(0.0, 136.0 / MM, t, 0, 102), 186.0), 18),
            ]
        });
        let on = run(&s, play(true, true));
        assert!(on.verdict.is_none() && on.moved() > 0, "{on:?}");
    }

    #[test]
    fn known_miss_the_high_heel_drifting_only_1_5_mm_zooms() {
        let on = run(&the_high_heel(1.5, 25.0), play(true, false));
        assert_eq!((on.verdict, on.moved()), (None, 1), "{on:?}");
    }

    // ---- the score's edges -------------------------------------------------------------------

    /// The judge's last score over a script (frames straight into it, no recognizer).
    fn scored(s: &Script, w: f32, h: f32, dpi: f32) -> (i32, u32) {
        let mut j = HandJudge::default();
        let mut last: Vec<Ct> = vec![];
        for (t, cs) in s {
            let mut f = TgFrame { k_ms: 5000 + t, ..TgFrame::default() };
            for c in cs {
                f.c[f.n] = contact(c);
                f.n += 1;
            }
            for c in last.iter().filter(|c| !cs.iter().any(|d| d.id == c.id)) {
                f.ended[f.ended_n] = contact(c);
                f.ended_n += 1;
            }
            last = cs.clone();
            j.judge(&mut f, Rect::default(), w, h, dpi);
        }
        j.scored.unwrap_or((0, 0))
    }

    /// Two contacts landing together, (`size0`, 9), `apart` mm on a line `deg` from the first,
    /// the first `edge` mm above the bottom
    fn pair(size0: i32, apart: f32, edge: f32) -> Script {
        let a = (300.0, up(edge));
        vec![(0, vec![ct(0, a, size0), ct(1, toward(a.0, a.1, apart, -90.0), 9)])]
    }

    #[test]
    fn the_scores_edges() {
        let at = |s: &Script| scored(s, W, H, 300.0);
        let has = |s: &Script, f: usize| at(s).1 & (1 << f) != 0;
        // the bottom band
        assert!(has(&pair(9, 30.0, 12.95), EDGE) && !has(&pair(9, 30.0, 13.1), EDGE));
        // landing sizes: 12 nothing, 13 to 15 thumb, 16 big; a size that grows after landing is
        // the landing's
        assert_eq!(at(&pair(12, 30.0, 100.0)).1, 0);
        assert_eq!((at(&pair(13, 30.0, 100.0)).1, at(&pair(15, 30.0, 100.0)).1), (1 << THUMB, 1 << THUMB));
        assert_eq!(at(&pair(16, 30.0, 100.0)).1, 1 << BIG);
        let mut grows = pair(13, 30.0, 100.0);
        grows.push((16, vec![ct(0, (300.0, up(100.0)), 17), grows[0].1[1]]));
        assert_eq!(at(&grows).1, 1 << THUMB);
        // the spread when the pair formed
        assert_eq!(at(&pair(9, 74.9, 120.0)).1, 0);
        assert_eq!((at(&pair(9, 75.1, 120.0)).1, at(&pair(9, 89.9, 120.0)).1), (1 << MID, 1 << MID));
        assert_eq!(at(&pair(9, 90.1, 120.0)).1, 1 << WIDE);
        // the landings' gap
        let gap = |ms, y: f32| vec![(0, vec![ct(0, (300.0, y), 9)]), (ms, vec![ct(0, (300.0, y), 9), ct(1, (700.0, y), 9)])];
        let (low, high) = (up(26.0), up(28.0));
        assert_eq!((at(&gap(59, low)).1, at(&gap(60, low)).1), (0, 1 << LATE));
        assert_eq!((at(&gap(119, high)).1, at(&gap(120, high)).1), (0, 1 << LATE));
        // motion: both 2 mm or more from where the pair formed, 30 to 150 degrees apart
        let went = |mm0: f32, deg0: f32, mm1: f32, deg: f32, y: f32| {
            let (a, b) = ((300.0, y), (700.0, y));
            vec![(0, vec![ct(0, a, 9), ct(1, b, 9)]), (200, vec![ct(0, toward(a.0, a.1, mm0, deg0), 9), ct(1, toward(b.0, b.1, mm1, deg), 9)])]
        };
        let moves = |mm0, mm1, deg| went(mm0, 0.0, mm1, deg, low);
        assert_eq!((at(&moves(1.9, 5.0, 90.0)).1, at(&moves(5.0, 1.9, 90.0)).1, at(&moves(2.05, 2.05, 90.0)).1), (0, 0, 1 << INCOHERENT));
        for (deg, on) in [(29.0, false), (31.0, true), (149.0, true), (151.0, false), (-90.0, true), (180.0, false), (0.0, false)] {
            assert_eq!(has(&moves(5.0, 5.0, deg), INCOHERENT), on, "{deg} degrees");
        }
        // high up: 4 mm, and never two paths that both close or both open (70 degrees off the line
        // between the two at most, so 35 parts in a hundred of the path go along it)
        let high_moves = |mm0, deg0, mm1, deg1| has(&went(mm0, deg0, mm1, deg1, high), INCOHERENT);
        assert!(!high_moves(3.9, 0.0, 5.0, 90.0) && high_moves(4.1, 0.0, 4.1, 90.0));
        assert!(!high_moves(5.0, 60.0, 5.0, 180.0) && !high_moves(5.0, 60.0, 5.0, 120.0) && !high_moves(5.0, 120.0, 5.0, 0.0));
        assert!(high_moves(5.0, 75.0, 5.0, 180.0) && high_moves(5.0, 60.0, 5.0, 0.0) && !high_moves(5.0, 0.0, 5.0, 0.0));
        // a step between two frames: 0.67 mm per ms is no jump, 0.69 is
        let step = |mm_ms: f32, y: f32| {
            let (a, b) = ((300.0, y), (700.0, y));
            vec![(0, vec![ct(0, a, 9), ct(1, b, 9)]), (10, vec![ct(0, a, 9), ct(1, (b.0 + mm_ms * 10.0 * MM, b.1), 9)])]
        };
        assert_eq!((at(&step(0.67, low)).1, at(&step(0.69, low)).1), (0, 1 << JUMP));
        assert_eq!((at(&step(1.19, high)).1, at(&step(1.21, high)).1), (0, 1 << JUMP));
        // no dpi is the recognizer's 300; a stand-in screen judges nothing
        assert_eq!(scored(&pair(18, 100.0, 4.0), W, H, 0.0), at(&pair(18, 100.0, 4.0)));
        assert_eq!(at(&pair(18, 100.0, 4.0)), (7, 1 << EDGE | 1 << BIG | 1 << WIDE));
        let mut f = TgFrame { k_ms: 1, n: 2, ..TgFrame::default() };
        f.c[0] = contact(&ct(0, (10.0, 99.0), 18));
        f.c[1] = contact(&ct(1, (90.0, 10.0), 18));
        let mut j = HandJudge::default();
        assert_eq!(j.judge(&mut f, Rect::default(), 100.0, 100.0, 300.0), None);
        assert!(f.c[..2].iter().all(|c| c.tool == 0) && j.scored.is_none());
    }

    // ---- a touch trace, replayed (local only) --------------------------------------------------

    /// What a touch of a replayed trace came to.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Touch {
        k0: u32,
        most: usize,
        moved: i32,
        outcome: String,
        result: String,
        verdict: Option<Verdict>,
    }

    /// A touch trace (the core's format) through the recognizer, with the judge in front of it or
    /// not. Its flags are cleared first: a trace written with the judge carries its palms. (A trace
    /// keeps no ended contacts, no pen hover and no view: the view here is the notebook's page.)
    fn replay(text: &str, judge: bool, scrolls: bool) -> Vec<Touch> {
        let (mut w, mut h, mut dpi) = (W, H, 300.0);
        for l in text.lines() {
            if let Ok(TgTraceLine::Header { width, height, dpi: d, .. }) = touchgest_trace_parse_line(l) {
                (w, h, dpi) = (width as f32, height as f32, d as f32);
                break;
            }
        }
        let mut g = TouchGest::default();
        touchgest_init(&mut g, dpi);
        touchgest_set_slots(&mut g, 10);
        let v = view(scrolls);
        touchgest_set_view(&mut g, v);
        let mut pen = pen_away();
        let mut j = HandJudge::default();
        let (mut clock, mut now, mut touches) = (None::<u32>, None::<Touch>, vec![]);
        let note = |now: &mut Option<Touch>, o: &TgOut| {
            if let Some(t) = now.as_mut() {
                for e in &o.ev[..o.n] {
                    if e.type_ == InType::PinchMove && e.value > 0 {
                        t.moved = t.moved.max(e.value);
                    }
                }
                match o.outcome {
                    TgOutcome::Fired(id) => t.outcome = format!("fired {}", touchgest_gesture_name(id)),
                    TgOutcome::Rejected(r) => t.outcome = format!("refused {}", touchgest_reject_name(r)),
                    TgOutcome::None => {}
                }
            }
        };
        for l in text.lines() {
            let line = touchgest_trace_parse_line(l);
            let k = match line {
                Ok(TgTraceLine::Frame(f)) => f.k_ms,
                Ok(TgTraceLine::Pen { k_ms, .. }) => k_ms,
                _ => continue,
            };
            if let Some(c) = clock {
                let mut t = c;
                while k.wrapping_sub(t) >= 10 && k.wrapping_sub(t) < 1 << 31 {
                    t += 10;
                    let mut o = TgOut::default();
                    touchgest_tick(&mut g, t, &mut o);
                    if judge {
                        j.answered(&o);
                    }
                    note(&mut now, &o);
                }
            }
            clock = Some(k);
            match line {
                Ok(TgTraceLine::Pen { k_ms, what }) => {
                    let (near, touching) = match what {
                        TgTracePen::Prox => (true, false),
                        TgTracePen::Down => (true, true),
                        TgTracePen::Up => (true, false),
                        TgTracePen::Leave => (false, false),
                    };
                    if ((near && !pen.prox) || (touching && !pen.touching)) && touchgest_busy(&g) {
                        let mut o = TgOut::default();
                        touchgest_cancel(&mut g, k_ms, &mut o);
                        note(&mut now, &o);
                        j.stop();
                    }
                    if !near && pen.prox {
                        pen.left_ms = k_ms;
                    }
                    (pen.prox, pen.touching) = (near, touching);
                }
                Ok(TgTraceLine::Frame(mut f)) => {
                    for c in f.c[..f.n].iter_mut() {
                        c.tool = 0;
                    }
                    if now.is_none() && f.n > 0 {
                        now = Some(Touch { k0: f.k_ms, ..Touch::default() });
                    }
                    let ruled = if judge { j.judge(&mut f, v.keys, w, h, dpi) } else { None };
                    let mut o = TgOut::default();
                    touchgest_frame(&mut g, &f, &pen, &mut o);
                    if judge {
                        j.answered(&o);
                    }
                    note(&mut now, &o);
                    if let Some(t) = now.as_mut() {
                        t.most = t.most.max(f.n);
                        t.verdict = t.verdict.or(ruled);
                    }
                    if f.n == 0 && !touchgest_busy(&g) {
                        if let Some(mut t) = now.take() {
                            touchgest_result_name(&g, &mut t.result);
                            touches.push(t);
                        }
                    }
                }
                _ => {}
            }
        }
        touches
    }

    /// The owner's trace, on the Mac it was copied to and nowhere else: GRIMOIRE_TOUCH_TRACE names
    /// it, and `<trace>.labels` beside it the touches meant as a hand and as gestures, by the
    /// ranges of their first frames' times (lines "palm <k> <k>", "deliberate <k> <k>"). Neither is
    /// ever committed. Run with `cargo test -p grimoire-platform the_owners_trace -- --ignored
    /// --nocapture`. It prints features and outcomes, never points.
    #[test]
    #[ignore]
    fn the_owners_trace_replays() {
        let Ok(path) = std::env::var("GRIMOIRE_TOUCH_TRACE") else { return };
        let text = std::fs::read_to_string(&path).unwrap();
        let labels = std::fs::read_to_string(format!("{path}.labels")).unwrap();
        let ranges: Vec<(String, u32, u32)> = labels
            .lines()
            .filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                Some((w.first()?.to_string(), w.get(1)?.parse().ok()?, w.get(2)?.parse().ok()?))
            })
            .collect();
        let label = |k: u32| ranges.iter().find(|r| (r.1..=r.2).contains(&k)).map_or("other", |r| r.0.as_str());
        for scrolls in [false, true] {
            let (on, off) = (replay(&text, true, scrolls), replay(&text, false, scrolls));
            assert_eq!(on.len(), off.len());
            let (mut palm, mut palm_stopped, mut palm_before) = (0, 0, 0);
            let (mut meant, mut meant_kept, mut other, mut other_same) = (0, 0, 0, 0);
            println!("scrolls {scrolls}: {} touches", on.len());
            for (i, (a, b)) in on.iter().zip(&off).enumerate() {
                let what = label(a.k0);
                let said = |t: &Touch| format!("{} {} {}", ["moved nothing", "zoomed", "panned", "swiped"][t.moved as usize], t.outcome, t.result);
                if what != "other" || a != b {
                    println!(
                        "  #{:2} {what:10} {} contact(s): before [{}] after [{}]{}",
                        i + 1,
                        a.most,
                        said(b),
                        said(a),
                        a.verdict.map_or(String::new(), |v| format!(" ruled ({v})"))
                    );
                }
                let stopped = |t: &Touch| t.moved == 0 && !t.outcome.starts_with("fired");
                match what {
                    "palm" if a.most >= 2 => {
                        palm += 1;
                        palm_stopped += stopped(a) as usize;
                        palm_before += stopped(b) as usize;
                    }
                    "palm" => {}
                    "deliberate" => {
                        meant += 1;
                        meant_kept += (a.verdict.is_none() && a == b) as usize;
                    }
                    _ => {
                        other += 1;
                        other_same += (a == b) as usize;
                    }
                }
            }
            println!(
                "scrolls {scrolls}: palm touches of 2+ contacts stopped {palm_stopped}/{palm} (before {palm_before}/{palm}); deliberate unchanged {meant_kept}/{meant}; others unchanged {other_same}/{other}"
            );
            assert_eq!((palm_stopped, meant_kept, other_same), (palm, meant, other));
        }
    }

    #[test]
    fn the_log_says_why_and_what_the_pair_was() {
        let v = Verdict { score: 7, why: 1 << EDGE | 1 << BIG | 1 << WIDE, after_ms: 0 };
        assert_eq!(v.to_string(), "edge+big+wide 7, +0 ms");
        let v = Verdict { score: 5, why: 1 << THUMB | 1 << MID | 1 << INCOHERENT, after_ms: 98 };
        assert_eq!(v.to_string(), "thumb+mid+incoherent 5, +98 ms");
        let l = Landing { edge_mm: 5.4, sizes: (19, 9), apart_mm: 127.2, gap_ms: 161, went: None };
        assert_eq!(l.to_string(), "the pair: 5 mm from the bottom, sizes 19/9, 127 mm apart, landed 161 ms apart");
        let l = Landing { went: Some(Went { mm: (4.04, 5.2), closing: (0.913, -0.4) }), ..l };
        assert!(l.to_string().ends_with("landed 161 ms apart, went 4.0/5.2 mm, closing 0.91/-0.40"), "{l}");
    }
}
