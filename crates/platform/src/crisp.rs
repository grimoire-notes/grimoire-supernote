//! Crisp ink: the display lab's Ink (lab.rs), the pen's strokes darker and harder edged when they
//! settle, on the ink's own pixels only.
//!
//! Why: the owner, after the 0.30 Lab, found the tone fine and the pens not as crisp and wet black
//! as the system's notes app's. That app hands its strokes to a pen daemon that writes every pen
//! pixel that is not transparent as black, in mode 9: no gray rim at all (the firmware's display
//! library, read on the Mac). The port draws live ink as dots and then settles the stroke in mode
//! 7 as the core's anti-aliased grays, cut to 16 levels. At the owner's pressure (about 0.6, the
//! port's fit) the ballpoint's body never reaches level 0: a column across a straight line is
//! levels 15 6 2 2 3 11, as dark as the Seyes margin (34, level 2), and the marker's body is
//! levels 2 to 5 with its grain. Measured in a simulation outside the repository with the core's
//! own brush, canvas and fbpack (2026-11-26); the constants below, and the gate, are its findings.
//!
//! The rule works on relative darkness: a = (base - v) / base, where v is the core's gray at a pixel
//! and base the gray that was under the ink there (the record kept here). So ink over a gray
//! ruling is judged against the ruling, and the paper and rulings themselves are never ink.
//!
//! Which pixels are ink: those the pen's live ink changed (`touch`, screen.rs: a pen update while
//! the core's pen mode is on, or the frame that follows its end, since the core flushes a stroke's
//! last frame after the lift) and that a gray update then finds darker than their base. An erase
//! stroke is live ink without the pen mode, so what it lightens is never ink: like anything else
//! that changes a pixel that is ink (an undo, a page drawn whole), it stops being ink, and the
//! core's own gray shows there from then on. A pixel that stays ink and is darkened again by live
//! ink (a second stroke across the first) stays ink over the same base.
//!
//! The gate keeps pencil gray: one verdict per gray update, over all of its new ink (one stroke,
//! or a few of one tool: the core settles at a pause, and a tap on the toolbar settles first). It
//! is taken when its 10th-percentile gray is at most GATE_P10 and at most GATE_HOLES_PERCENT of
//! its half-dark pixels are tooth holes. Darkness alone cannot tell graphite from a pen: a straight
//! ballpoint line at 0.6 bottoms out at 38, which is exactly graphite's floor. Graphite's paper
//! tooth can: pencil 7 to 25 % holes, mechanical pencil 1.8 to 13 %, charcoal 1.4 to 3.7 %, while
//! ballpoint, fineliner, fountain pen, marker and calligraphy have 0 to 0.6 % at every pressure
//! from 0.2 to 1.0, upright or leaning. The highlighter's ink is 110 at its darkest: never taken.
//! Older ink a taken stroke darkens again is taken too (an ink stroke across pencil is crisp where
//! it crosses).
//!
//! The records are the core's picture's, not the panel's (that is screen.rs, Shadow): base, the
//! core's gray at the last gray update (`last`), and the flags. They are lost (`lose`) when the
//! picture moves under them (a large fast frame, a turn, an inversion) and start afresh at the next
//! whole gray picture; a whole gray picture that changed more than half of the ink under the
//! records is a new picture (a page turned, a zoom settled, a page opened) and starts them afresh
//! too. So ink is crisp only when it was written live since then: a page opened or turned back to
//! shows its strokes as the core's grays, and so does a page made on the Kindle. Making that exact
//! would need the core (it knows the tool and the paper of every stroke it draws): a proposal for
//! the owner, not done here.

use crate::lab::Ink;
use grimoire::prelude::*;

/// A pixel is ink.
pub(crate) const INK: u8 = 1;
/// Its stroke passed the gate: it is shown by the rule.
pub(crate) const TREAT: u8 = 2;
/// The pen's live ink changed the core's gray there since the last gray update.
pub(crate) const TOUCHED: u8 = 4;
/// (within `settle`) new ink, and ink darkened again
const NEW: u8 = 8;
const DARKENED: u8 = 16;

/// Crisp's black point: an ink pixel at least 1 - CURVE_BLACK/255 = 0.624 dark (relative) goes
/// black. Over white that is a gray of 96 or darker, the panel's level 5 (6 at 96 itself), which
/// the bodies of the ballpoint (38 at 0.6), the fineliner, the fountain pen and the marker all
/// reach: their bodies come out solid black, as the notes app's strokes are. 64 left the marker's
/// grain gray (21 to 33 % of its pixels).
pub const CURVE_BLACK: u32 = 96;
/// Crisp's paper point: an ink pixel less than 0.35 dark goes back to the gray under it. Over white
/// that is a gray lighter than 166, levels 10 to 14: the faint outer rim. Between the two points
/// darkness is a straight line. 0.15 left a faint level 11 to 14 fringe (4 to 5 % of the stroke).
pub const CURVE_PAPER: f32 = 0.35;
/// Extrude: after the curve, an ink pixel at least this dark beside a black one (left, right,
/// above or below) goes black too, one pixel more of the stroke's own edge: a straight ballpoint
/// line becomes 5 px of solid black, a fineliner 3. Any ink pixel (0) made the fineliner 1.44
/// times as heavy; the 8 neighbours instead of 4 differed on the marker only.
pub const EXTRUDE_FROM: f32 = 0.25;
/// Binary: black from half dark, else the gray under it, no rim at all.
pub const BINARY_FROM: f32 = 0.5;
/// The gate's darkness: the new ink's 10th-percentile gray. 96 takes the ballpoint at every
/// pressure down to 0.2 and keeps the highlighter (110 at its darkest) out.
pub const GATE_P10: u8 = 96;
/// The gate's tooth: at most this percentage of the new ink's half-dark pixels may be holes.
pub const GATE_HOLES_PERCENT: u32 = 1;
/// A tooth hole: an ink pixel less than HOLE_SHARE as dark as both of its neighbours across it (left
/// and right, or above and below), those at least HOLE_SIDE dark. An anti-aliased ramp is never
/// one (one side is lighter), and neither is the marker's grain (it keeps 0.85 of the darkness at
/// worst).
pub const HOLE_SIDE: f32 = 0.5;
pub const HOLE_SHARE: f32 = 0.7;

/// What became of a gray update (`settle`), for the log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Settled {
    /// no records are kept
    Nothing,
    /// lost, and this was not a whole picture: nothing is ink until one
    Lost,
    /// the records start with this whole picture: nothing is ink yet
    Started,
    /// a whole picture that changed more than half of the ink under the records: a new picture
    Afresh { changed: u32, ink: u32 },
    /// no new ink in it
    NoNew,
    /// its new ink, judged by the gate
    Judged(Verdict),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Verdict {
    /// how many pixels are new ink
    pub new: u32,
    /// their 10th-percentile gray
    pub p10: u8,
    /// tooth holes, and the half-dark pixels they are counted against
    pub holes: u32,
    pub half_dark: u32,
    pub taken: bool,
}

impl Verdict {
    /// Why the gate left it gray, or None when it took it.
    pub fn left_why(&self) -> Option<&'static str> {
        if self.taken {
            None
        } else if self.p10 > GATE_P10 {
            Some("light ink: its darkest tenth is lighter than 96")
        } else {
            Some("graphite's tooth: more than 1 % of its dark pixels are holes")
        }
    }
}

/// The records over a panel of w x h pixels (row after row), empty while the lab's Ink is off.
#[derive(Default)]
pub(crate) struct Records {
    w: usize,
    h: usize,
    /// the gray that was under the ink (for a pixel that is not ink, its gray at the last gray update)
    base: Vec<u8>,
    /// the core's gray at the last gray update
    last: Vec<u8>,
    flags: Vec<u8>,
    /// lost: nothing is ink, and no touch is taken, until the next whole gray picture
    lost: bool,
}

impl Records {
    pub fn on(&self) -> bool {
        !self.flags.is_empty()
    }
    /// Kept from now on, over a panel of w x h whose core grays are `v` as far as anyone knows: lost
    /// until the next whole gray picture, which is the first the records can trust.
    pub fn start(&mut self, w: usize, h: usize, v: &[u8]) {
        let n = w * h;
        *self = Records { w, h, base: v[..n].to_vec(), last: v[..n].to_vec(), flags: vec![0; n], lost: true };
    }
    pub fn stop(&mut self) {
        *self = Records::default();
    }
    /// The core's picture moved under the records (a large fast frame, a turn, an inversion).
    pub fn lose(&mut self) {
        if self.on() {
            self.lost = true;
        }
    }
    /// Whether the pen's live ink is taken down now (`touch`).
    pub fn takes_touches(&self) -> bool {
        self.on() && !self.lost
    }
    /// The pen's live ink changed the core's gray at panel pixel p.
    #[inline]
    pub fn touch(&mut self, p: usize) {
        self.flags[p] |= TOUCHED;
    }
    #[cfg(test)]
    pub fn flags_at(&self, p: usize) -> u8 {
        self.flags[p]
    }
    #[cfg(test)]
    pub fn base_at(&self, p: usize) -> u8 {
        self.base[p]
    }

    /// A gray update of panel rect `area` went out (or is owed) with the core's grays `v` (the
    /// whole panel's, row after row: screen.rs's record of what was staged). The records take it:
    /// new ink, judged by the gate; ink that changed otherwise is not ink any more.
    #[allow(clippy::needless_range_loop)]
    pub fn settle(&mut self, area: Rect, v: &[u8]) -> Settled {
        if !self.on() || area.w <= 0 || area.h <= 0 {
            return Settled::Nothing;
        }
        let (w, h, n) = (self.w, self.h, self.w * self.h);
        let whole = area.x == 0 && area.y == 0 && area.w as usize == w && area.h as usize == h;
        if self.lost {
            if !whole {
                return Settled::Lost;
            }
            self.afresh(v);
            return Settled::Started;
        }
        let (mut ink, mut changed) = (0u32, 0u32);
        let mut hist = [0u32; 256];
        let mut news: Vec<u32> = Vec::new();
        for row in area.y as usize..(area.y + area.h) as usize {
            let at = row * w + area.x as usize;
            for p in at..at + area.w as usize {
                let x = v[p];
                let mut f = self.flags[p];
                let touched = f & TOUCHED != 0;
                f &= !TOUCHED;
                if f & INK != 0 {
                    ink += 1;
                    if x == self.last[p] {
                        // unchanged: still ink
                    } else if touched && x < self.last[p] {
                        // live ink across it: still ink, over the same base
                        f |= DARKENED;
                    } else {
                        // lighter (an erase, an undo) or changed by anything but live ink (a page
                        // drawn whole): the core's gray from now on
                        f &= !(INK | TREAT);
                        self.base[p] = x;
                        changed += 1;
                    }
                } else if touched && x < self.base[p] {
                    f |= NEW;
                    hist[x as usize] += 1;
                    news.push(p as u32);
                } else {
                    self.base[p] = x;
                }
                self.last[p] = x;
                self.flags[p] = f;
            }
        }
        if whole && ink > 0 && changed * 2 > ink {
            self.afresh(v);
            return Settled::Afresh { changed, ink };
        }
        if news.is_empty() {
            self.finish(area, false);
            return Settled::NoNew;
        }
        // the 10th-percentile gray of the new ink
        let tenth = (news.len() / 10) as u32;
        let (mut p10, mut seen) = (255u8, 0u32);
        for (g, count) in hist.iter().enumerate() {
            seen += count;
            if seen > tenth {
                p10 = g as u8;
                break;
            }
        }
        // the tooth holes among it (the panel's edge pixels have no neighbours across)
        let (mut holes, mut half_dark) = (0u32, 0u32);
        {
            let (flags, base) = (&self.flags, &self.base);
            let a_of = |q: usize| -> f32 {
                if flags[q] & (NEW | INK) != 0 && v[q] < base[q] {
                    (base[q] - v[q]) as f32 / base[q] as f32
                } else {
                    0.0
                }
            };
            for &p in &news {
                let p = p as usize;
                let (x, y) = (p % w, p / w);
                if x < 1 || y < 1 || x + 1 >= w || y + 1 >= h {
                    continue;
                }
                let a = a_of(p);
                if a >= HOLE_SIDE {
                    half_dark += 1;
                }
                let across = |l: f32, r: f32| l.min(r) >= HOLE_SIDE && a < HOLE_SHARE * l.min(r);
                if across(a_of(p - 1), a_of(p + 1)) || across(a_of(p - w), a_of(p + w)) {
                    holes += 1;
                }
            }
        }
        debug_assert!(news.iter().all(|&p| (p as usize) < n));
        let taken = p10 <= GATE_P10 && (half_dark == 0 || holes * 100 <= half_dark * GATE_HOLES_PERCENT);
        self.finish(area, taken);
        Settled::Judged(Verdict { new: news.len() as u32, p10, holes, half_dark, taken })
    }

    /// Nothing is ink, and the base of every pixel is its gray now.
    fn afresh(&mut self, v: &[u8]) {
        let n = self.w * self.h;
        self.base.copy_from_slice(&v[..n]);
        self.last.copy_from_slice(&v[..n]);
        self.flags.fill(0);
        self.lost = false;
    }

    /// The verdict into the flags of `area`: new ink is ink, shown by the rule when `taken`; ink
    /// darkened again is shown by it from now on when `taken`, as it was before otherwise.
    fn finish(&mut self, area: Rect, taken: bool) {
        let treat = if taken { TREAT } else { 0 };
        for row in area.y as usize..(area.y + area.h) as usize {
            let at = row * self.w + area.x as usize;
            for f in &mut self.flags[at..at + area.w as usize] {
                if *f & NEW != 0 {
                    *f = (*f & !NEW) | INK | treat;
                }
                if *f & DARKENED != 0 {
                    *f = (*f & !DARKENED) | treat;
                }
            }
        }
    }

    /// Whether panel pixel q is ink the gate took, at the curve's black: what extrude grows from.
    #[inline]
    fn black(&self, q: usize) -> bool {
        self.flags[q] & (INK | TREAT) == INK | TREAT && curve(self.base[q], self.last[q]) == 0
    }

    /// The gray to show at panel pixel p (the core's kind: before inversion and tone) for `ink`:
    /// None where the core's own gray shows (no ink, ink the gate left, the records lost, Ink off).
    pub fn shown(&self, p: usize, ink: Ink) -> Option<u8> {
        if self.lost || self.flags[p] & (INK | TREAT) != INK | TREAT {
            return None;
        }
        let (base, v) = (self.base[p], self.last[p]);
        match ink {
            Ink::Off => None,
            Ink::Crisp => Some(curve(base, v)),
            Ink::CrispExtrude => {
                let out = curve(base, v);
                if out == 0 || darkness(base, v) < EXTRUDE_FROM {
                    return Some(out);
                }
                let (x, w) = (p % self.w, self.w);
                let beside = (x > 0 && self.black(p - 1))
                    || (x + 1 < w && self.black(p + 1))
                    || (p >= w && self.black(p - w))
                    || (p + w < self.flags.len() && self.black(p + w));
                Some(if beside { 0 } else { out })
            }
            Ink::Binary => Some(binary(base, v)),
        }
    }
}

/// Relative darkness: how far v is from `base` toward black, 0 to 1 (0 where it is not darker).
#[inline]
pub fn darkness(base: u8, v: u8) -> f32 {
    if v >= base || base == 0 {
        0.0
    } else {
        (base - v) as f32 / base as f32
    }
}

/// Crisp's curve on an ink pixel: black from 1 - CURVE_BLACK/255 of relative darkness (in whole
/// numbers: 255 v <= CURVE_BLACK base), its base below CURVE_PAPER, a straight line in darkness
/// between. Never lighter than its base.
#[inline]
pub fn curve(base: u8, v: u8) -> u8 {
    if v >= base {
        return v;
    }
    if 255 * v as u32 <= CURVE_BLACK * base as u32 {
        return 0;
    }
    let black_from = 1.0 - CURVE_BLACK as f32 / 255.0;
    let k = ((darkness(base, v) - CURVE_PAPER) / (black_from - CURVE_PAPER)).clamp(0.0, 1.0);
    (base as f32 * (1.0 - k)).round() as u8
}

/// Binary on an ink pixel: black from BINARY_FROM of relative darkness, else its base.
#[inline]
pub fn binary(base: u8, v: u8) -> u8 {
    if v >= base {
        v
    } else if darkness(base, v) >= BINARY_FROM {
        0
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn the_curve_is_black_from_level_5_paper_below_a_third_and_never_lighter_than_its_base() {
        // over white: 96 and darker black, lighter than 166 back to white
        for v in 0..=96u8 {
            assert_eq!(curve(255, v), 0, "{v}");
        }
        assert!(curve(255, 97) > 0);
        assert_eq!(curve(255, 166), 255);
        assert!(curve(255, 165) < 255);
        for v in 166..=255u8 {
            assert_eq!(curve(255, v), 255, "{v}");
        }
        // the ballpoint's column at 0.6 (254 106 42 38 54 186, levels 15 6 2 2 3 11): its body solid
        // black, the rim pixel above it level 2, the faint one below it paper
        assert_eq!([254u8, 106, 42, 38, 54, 186].map(|v| curve(255, v)), [255, 37, 0, 0, 0, 255]);
        // over a gray ruling (68, the Seyes strong line) the ink is judged against the ruling
        assert_eq!(curve(68, 68), 68);
        assert_eq!(curve(68, 50), 68, "0.26 dark: the ruling's gray");
        assert_eq!(curve(68, 25), 0, "0.63 dark: black");
        // monotone in v, never lighter than the base, never darker than black
        for base in [255u8, 200, 160, 68, 34, 1] {
            for v in 1..base {
                assert!(curve(base, v) >= curve(base, v - 1), "{base}/{v}");
                assert!(curve(base, v) <= base, "{base}/{v}");
            }
        }
        // the points' derivation
        assert_eq!(((1.0 - CURVE_BLACK as f32 / 255.0) * 1000.0).round(), 624.0);
        assert_eq!(255 - (CURVE_PAPER * 255.0).ceil() as u32, 165);
    }

    #[test]
    fn binary_is_black_from_half_dark_else_the_base() {
        assert_eq!([0u8, 100, 127, 128, 200, 255].map(|v| binary(255, v)), [0, 0, 0, 255, 255, 255]);
        assert_eq!([0u8, 34, 35, 60].map(|v| binary(68, v)), [0, 0, 68, 68]);
        assert_eq!(binary(68, 90), 90, "not ink: its own gray");
    }

    /// A panel of w x h of one gray, its records started and trusted.
    fn records(w: usize, h: usize, v: &[u8]) -> Records {
        let mut r = Records::default();
        r.start(w, h, v);
        assert!(!r.takes_touches(), "lost until the first whole picture");
        assert_eq!(r.settle(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, v), Settled::Started);
        assert!(r.takes_touches());
        r
    }

    /// The pixels of `after` that differ from `before`, touched (live ink with the pen mode on).
    fn touch_changes(r: &mut Records, before: &[u8], after: &[u8]) {
        for p in 0..before.len() {
            if before[p] != after[p] {
                r.touch(p);
            }
        }
    }

    const DPI: f32 = 300.0;

    fn canvas(w: i32, h: i32, seyes: bool) -> Canvas {
        let mut c = Canvas::default();
        assert_eq!(canvas_init(&mut c, w, h), 0);
        if seyes {
            paper_render(&mut c, PAPER_SEYES, Rect { x: 0, y: 0, w, h }, DPI);
        }
        c
    }

    /// One stroke through the core's own brush, from (x0, y0) to (x1, y1) with a wave across it, at
    /// pressure p, leaning as the owner holds the pen (30 and 20 degrees: about 35), or upright.
    #[allow(clippy::too_many_arguments)]
    fn stroke(c: &mut Canvas, tool: ToolKind, seed: u32, (x0, y0): (f32, f32), (x1, y1): (f32, f32), p: f32, lean: bool, paper: Option<Rc<Vec<u8>>>) {
        let mut prm = ToolParams::default();
        tool_params_default(tool, &mut prm);
        let mut st = stroke_new(tool, &prm, seed);
        stroke_mark_tip(&mut st);
        let len = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        let (nx, ny) = (-(y1 - y0) / len, (x1 - x0) / len);
        let n = (len / 2.0).ceil() as i32;
        let (tx, ty) = if lean { (30.0, 20.0) } else { (0.0, 0.0) };
        let mut pts = Vec::new();
        for i in 0..=n {
            let f = i as f32 / n as f32;
            let wave = 9.0 * (f * len / 19.0).sin();
            let mut s = PenSample { x: x0 + (x1 - x0) * f + nx * wave, y: y0 + (y1 - y0) * f + ny * wave, pressure: p, tilt_x: tx, tilt_y: ty, t_ms: 2 * i as u32 };
            sample_as_stored(&mut s);
            pts.push(s);
        }
        for s in &pts {
            stroke_append(&mut st, s, DPI);
        }
        let mut bs = BrushState::default();
        stroke_brush_begin(&mut bs, &st, DPI, paper, 0, 0, c.stride);
        for s in &pts {
            brush_add(&mut bs, c, s);
        }
    }

    fn whole(w: i32, h: i32) -> Rect {
        Rect { x: 0, y: 0, w, h }
    }

    #[test]
    fn pens_pass_the_gate_and_graphite_does_not() {
        let (w, h) = (360, 120);
        for (tool, name, pass) in [
            (TOOL_BALLPOINT, "ballpoint", true),
            (TOOL_FINELINER, "fineliner", true),
            (TOOL_FOUNTAIN, "fountain", true),
            (TOOL_MARKER, "marker", true),
            (TOOL_PENCIL, "pencil", false),
            (TOOL_MECH_PENCIL, "mech pencil", false),
            (TOOL_HIGHLIGHTER, "highlighter", false),
        ] {
            for (p, lean) in [(0.6f32, true), (0.6, false), (0.3, true), (1.0, false)] {
                let paper = canvas(w, h, true);
                let mut r = records(w as usize, h as usize, &paper.px);
                let mut c = paper.clone();
                stroke(&mut c, tool, 77, (30.0, 60.3), (330.0, 60.3), p, lean, None);
                touch_changes(&mut r, &paper.px, &c.px);
                match r.settle(whole(w, h), &c.px) {
                    Settled::Judged(v) => assert_eq!(v.taken, pass, "{name} at {p} lean {lean}: {v:?}"),
                    other => panic!("{name}: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn only_ink_changes_and_only_as_the_rule_says() {
        let (w, h) = (360, 140);
        let paper = canvas(w, h, true);
        let mut r = records(w as usize, h as usize, &paper.px);
        let mut c = paper.clone();
        stroke(&mut c, TOOL_BALLPOINT, 5, (20.0, 70.3), (340.0, 70.3), 0.6, true, None);
        touch_changes(&mut r, &paper.px, &c.px);
        assert!(matches!(r.settle(whole(w, h), &c.px), Settled::Judged(Verdict { taken: true, .. })));
        let (mut black, mut ink) = (0, 0);
        for p in 0..c.px.len() {
            let (b, v) = (paper.px[p], c.px[p]);
            for k in [Ink::Crisp, Ink::CrispExtrude, Ink::Binary] {
                match r.shown(p, k) {
                    None => assert!(v >= b, "{p}: ink not shown by the rule"),
                    Some(out) => {
                        assert!(v < b, "{p}: not ink");
                        assert!(out <= b, "{p}: lighter than its paper");
                        let want = match k {
                            Ink::Crisp => curve(b, v),
                            Ink::Binary => binary(b, v),
                            _ => out,
                        };
                        assert_eq!(out, want, "{p} {k:?}");
                        if k == Ink::CrispExtrude {
                            assert!(out == curve(b, v) || (out == 0 && darkness(b, v) >= EXTRUDE_FROM), "{p}: extruded too far");
                        }
                    }
                }
            }
            if v < b {
                ink += 1;
                if r.shown(p, Ink::Crisp) == Some(0) {
                    black += 1;
                }
            }
            // no ink: the paper and the rulings are the core's, untouched
            if v == b {
                assert_eq!(r.shown(p, Ink::CrispExtrude), None);
            }
        }
        assert!(black * 2 > ink, "{black} of {ink} ink pixels black");
        assert_eq!(r.shown(0, Ink::Off), None);
    }

    #[test]
    fn extrude_grows_one_pixel_into_the_strokes_own_edge_and_no_further() {
        // a hand-made line: a black core, a 0.4 dark rim pixel above, a 0.2 dark one below that
        let (w, h) = (5, 5);
        let paper = vec![255u8; w * h];
        let mut r = records(w, h, &paper);
        let mut c = paper.clone();
        for x in 0..w {
            c[w + x] = 255 - 102; // 0.4 dark
            c[2 * w + x] = 20; // black by the curve
            c[3 * w + x] = 204; // 0.2 dark
            c[4 * w + x] = 153; // 0.4 dark, but two pixels from the core
        }
        touch_changes(&mut r, &paper, &c);
        r.settle(whole(w as i32, h as i32), &c);
        // (a hand-made picture passes the gate: no holes, dark enough)
        for x in 0..w {
            assert_eq!(r.shown(w + x, Ink::Crisp), Some(curve(255, 153)));
            assert_eq!(r.shown(w + x, Ink::CrispExtrude), Some(0), "beside the black core, 0.4 dark: black");
            assert_eq!(r.shown(3 * w + x, Ink::CrispExtrude), Some(255), "beside it, but only 0.2 dark: paper by the curve");
            assert_eq!(r.shown(4 * w + x, Ink::CrispExtrude), Some(curve(255, 153)), "not beside a black one");
        }
    }

    #[test]
    fn erasing_and_anything_else_that_changes_ink_gives_the_core_its_gray_back() {
        let (w, h) = (360, 140);
        let paper = canvas(w, h, true);
        let paper_rc = Rc::new(paper.px.clone());
        let mut r = records(w as usize, h as usize, &paper.px);
        let mut c = paper.clone();
        stroke(&mut c, TOOL_BALLPOINT, 9, (20.0, 70.3), (340.0, 70.3), 0.6, true, None);
        touch_changes(&mut r, &paper.px, &c.px);
        r.settle(whole(w, h), &c.px);
        let inked = c.px.clone();
        // the precise eraser down through the word: live ink without the pen mode (no touches)
        let mut er = ToolParams::default();
        tool_params_default(TOOL_ERASER, &mut er);
        er.size_min_mm = 2.86;
        let mut e = stroke_new(TOOL_ERASER, &er, 11);
        stroke_mark_tip(&mut e);
        let mut bs = BrushState::default();
        let pts: Vec<PenSample> = (0..80)
            .map(|i| {
                let mut s = PenSample { x: 150.0 + i as f32 * 0.25, y: 20.0 + i as f32 * 1.3, pressure: 0.1, tilt_x: 0.0, tilt_y: 0.0, t_ms: 2 * i };
                sample_as_stored(&mut s);
                s
            })
            .collect();
        for s in &pts {
            stroke_append(&mut e, s, DPI);
        }
        stroke_brush_begin(&mut bs, &e, DPI, Some(paper_rc), 0, 0, c.stride);
        for s in &pts {
            brush_add(&mut bs, &mut c, s);
        }
        let erased: Vec<usize> = (0..c.px.len()).filter(|&p| c.px[p] != inked[p]).collect();
        assert!(erased.len() > 100, "the eraser took {} pixels", erased.len());
        assert_eq!(r.settle(whole(w, h), &c.px), Settled::NoNew);
        for &p in &erased {
            assert_eq!(r.shown(p, Ink::CrispExtrude), None, "{p}: erased ink shows the core's gray");
            if c.px[p] == paper.px[p] {
                assert_eq!(r.base_at(p), paper.px[p], "{p}: the paper again");
            }
        }
        // the rest of the word is still crisp
        assert!((0..c.px.len()).any(|p| r.shown(p, Ink::Crisp) == Some(0)));
    }

    #[test]
    fn a_second_stroke_across_crisp_ink_keeps_it_and_ink_across_pencil_is_crisp_where_it_crosses() {
        let (w, h) = (360, 200);
        let paper = canvas(w, h, true);
        let mut r = records(w as usize, h as usize, &paper.px);
        let mut c = paper.clone();
        // pencil first: left gray
        let before = c.px.clone();
        stroke(&mut c, TOOL_PENCIL, 21, (20.0, 100.3), (340.0, 100.3), 0.6, true, None);
        touch_changes(&mut r, &before, &c.px);
        assert!(matches!(r.settle(whole(w, h), &c.px), Settled::Judged(Verdict { taken: false, .. })));
        let pencil: Vec<usize> = (0..c.px.len()).filter(|&p| c.px[p] < paper.px[p]).collect();
        assert!(pencil.iter().all(|&p| r.shown(p, Ink::Crisp).is_none()), "pencil stays the core's gray");
        // a ballpoint down across it, then another across both
        let mut first = vec![None; c.px.len()];
        for (k, from, to) in [(0u32, (120.0f32, 20.0f32), (120.0f32, 180.0f32)), (1, (60.0, 40.0), (300.0, 170.0))] {
            let before = c.px.clone();
            stroke(&mut c, TOOL_BALLPOINT, 30 + k, from, to, 0.6, true, None);
            touch_changes(&mut r, &before, &c.px);
            assert!(matches!(r.settle(whole(w, h), &c.px), Settled::Judged(Verdict { taken: true, .. })));
            if k == 0 {
                for (p, was) in first.iter_mut().enumerate() {
                    *was = r.shown(p, Ink::Crisp);
                }
            }
        }
        for (p, was) in first.iter().enumerate() {
            if let (Some(a), Some(b)) = (*was, r.shown(p, Ink::Crisp)) {
                assert!(b >> 4 <= a >> 4, "{p}: lighter after the second stroke ({a} then {b})");
            }
            if was.is_some() {
                assert!(r.shown(p, Ink::Crisp).is_some(), "{p}: crisp ink stopped being shown by the rule");
            }
        }
        // where a ballpoint darkened pencil, it is crisp; the rest of the pencil is not
        let crossed = pencil.iter().filter(|&&p| r.flags_at(p) & TREAT != 0).count();
        let untouched = pencil.iter().filter(|&&p| r.flags_at(p) & TREAT == 0).count();
        assert!(crossed > 0 && untouched > crossed, "{crossed} pencil pixels crisp where crossed, {untouched} not");
    }

    #[test]
    fn a_new_picture_starts_the_records_afresh_and_a_lost_record_waits_for_a_whole_one() {
        let (w, h) = (360, 140);
        let paper = canvas(w, h, true);
        let mut r = records(w as usize, h as usize, &paper.px);
        let mut c = paper.clone();
        stroke(&mut c, TOOL_BALLPOINT, 40, (20.0, 70.3), (340.0, 70.3), 0.6, true, None);
        touch_changes(&mut r, &paper.px, &c.px);
        r.settle(whole(w, h), &c.px);
        let page_a = c.px.clone();
        // the same picture again (a wake's redraw, a repaint): kept
        assert_eq!(r.settle(whole(w, h), &page_a), Settled::NoNew);
        assert!((0..page_a.len()).any(|p| r.shown(p, Ink::Crisp) == Some(0)));
        // another page, with a stroke of its own where the first one was: afresh, nothing crisp
        let mut page_b = paper.clone();
        stroke(&mut page_b, TOOL_BALLPOINT, 41, (20.0, 74.3), (340.0, 74.3), 0.6, true, None);
        assert!(matches!(r.settle(whole(w, h), &page_b.px), Settled::Afresh { .. }));
        assert!((0..page_b.px.len()).all(|p| r.shown(p, Ink::CrispExtrude).is_none()));
        // turned back to the first page: its strokes come back as the core's grays
        assert_eq!(r.settle(whole(w, h), &page_a), Settled::NoNew, "no ink to the records: nothing to judge");
        assert!((0..page_a.len()).all(|p| r.shown(p, Ink::Crisp).is_none()));
        // lost (a large fast frame): no touch is taken, a part of the screen changes nothing, and
        // the next whole picture starts the records again
        r.lose();
        assert!(!r.takes_touches());
        assert_eq!(r.settle(Rect { x: 10, y: 10, w: 50, h: 50 }, &page_a), Settled::Lost);
        assert_eq!(r.settle(whole(w, h), &page_a), Settled::Started);
        assert!(r.takes_touches());
    }
}
