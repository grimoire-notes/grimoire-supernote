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
//! last frame after the lift; that frame merged into a gray update, near the stroke's earlier
//! frames; a shape snapped under the pen in a large fast frame) and that a gray update then finds
//! darker than their base. A gray update takes all the touches not yet taken, those outside its
//! area too, so that a stroke is judged whole. An erase stroke is live ink without the pen mode,
//! so what it lightens is never ink: like anything else that changes a pixel that is ink (an
//! undo, a page drawn whole), it stops being ink, and the core's own gray shows there from then
//! on.
//!
//! The gate keeps pencil gray: one verdict per gray update, over all of its new ink (one stroke,
//! or a few of one tool: the core settles at a pause, and a tap on the toolbar settles first). It
//! is taken when its 10th-percentile gray is at most GATE_P10 and at most GATE_HOLES_PERCENT of
//! its half-dark pixels are tooth holes. Darkness alone cannot tell graphite from a pen: a straight
//! ballpoint line at 0.6 bottoms out at 38, which is exactly graphite's floor. Graphite's paper
//! tooth can: pencil 7 to 25 % holes, mechanical pencil 1.8 to 13 %, charcoal 1.4 to 3.7 %, while
//! ballpoint, fineliner, fountain pen, marker and calligraphy have 0 to 0.6 % at every pressure
//! from 0.2 to 1.0, upright or leaning. The highlighter's ink is 110 at its darkest: never taken.
//! A small mark settled on its own (fewer than GATE_MIN_HALF_DARK half-dark pixels: an i's dot, a
//! full stop) has too few pixels for the tooth count, and is taken only when the last stroke
//! judged on enough was taken too (none yet: left gray).
//!
//! Crisp ink a taken stroke darkens again (a second ballpoint across the first) stays crisp, over
//! the same base. Ink the gate left (pencil, a highlight) that a taken stroke darkens is shown by
//! the rule from then on, judged against its own gray, what was under the new ink: the new ink's
//! faint rim across pencil is the pencil's gray, never the paper's.
//! Crisp ink that an update the gate left darkens (a highlight or pencil shading across a crisp
//! word) stays black where the Ink in force showed it black, and shows the core's gray (the
//! highlight over it) elsewhere: never darker than it was and the core's gray, so no bolder word
//! and no dark outline.
//!
//! The records are the core's picture's, not the panel's (that is screen.rs, Shadow): base, the
//! core's gray at the last gray update (`last`), and the flags. They are lost (`lose`) when the
//! picture moves under them (a large fast frame off the pen, a turn, an inversion) and start
//! afresh at the next whole gray picture; a whole gray picture that changed more than half of the
//! ink under the records is a new picture (a page turned, a zoom settled, a page opened) and
//! starts them afresh too. So ink is crisp only when it was written live since then: a page opened or turned back to
//! shows its strokes as the core's grays, and so does a page made on the Kindle. Making that exact
//! would need the core (it knows the tool and the paper of every stroke it draws): a proposal for
//! the owner, not done here.
//!
//! Solid (0.32): the notes app's way, both halves. Its pen daemon writes every pixel its pen's
//! bitmap covers at all as black and never draws the stroke again; the owner, after the 0.31 Lab:
//! the notes app "feels "wet" because there's a smooth transition from off to on in the liquid
//! pixels", where the port shows dots first and then a second, gray picture of the stroke. The
//! display lab's live ink Solid (screen.rs) sends each pixel the pen's frame darkens by SOLID_FROM
//! or more against what the panel shows as black, and nothing else (`solid_black`); the Ink
//! "binary, no second pass" shows the gate's ink at the same threshold (`solid`), so the settle
//! finds a pen stroke Solid drew already as it would show it, and sends nothing for it (screen.rs
//! sends only the pixels that differ from what the panel shows). Binary's own threshold (half
//! dark) would send every rim pixel from a 16th to half dark back to paper at the settle: the
//! stroke thinner after the pen lifts, a second change on its edge.

use crate::lab::Ink;
use grimoire::prelude::*;

/// A pixel is ink.
pub(crate) const INK: u8 = 1;
/// Its stroke passed the gate: it is shown by the rule.
pub(crate) const TREAT: u8 = 2;
/// The pen's live ink changed the core's gray there since the last gray update.
pub(crate) const TOUCHED: u8 = 4;
/// (within `settle`) new ink, and ink that is not ink any more once the update is taken
const NEW: u8 = 8;
const GONE: u8 = 16;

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
/// Solid's black point, in 255ths of relative darkness: a pixel at least SOLID_FROM/255 darker
/// than what is under it (live ink: what the panel shows; the settle: its base) is black, the
/// others are left. The notes app's daemon writes a pen pixel at level G >> 4 of its pen's bitmap,
/// premultiplied, so black ink at any coverage is level 0 (the firmware's display library, read on
/// the Mac). Here coverage is baked into the core's gray, and read back as relative darkness
/// (base - v) / base, which over black ink is the coverage times the ink's opacity. 16 is one of
/// the panel's levels (v >> 4): over white, every gray of 239 or darker (level 14 or darker), which
/// is every pixel of the stroke that a gray settle shows as anything but paper. The ballpoint's
/// column at 0.6 (254 106 42 38 54 186) is then 5 px of black, its soft rim included, with 254 the
/// paper as level 15 shows it; the fineliner's (240 27 9 131) 3 px: the widths crisp + extrude
/// gave them (5 and 3), one of the two the owner found closest to the notes app.
pub const SOLID_FROM: u32 = 16;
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
/// The gate's least: new ink with fewer half-dark pixels than this is too small for the tooth to
/// tell graphite by (an i's dot or a full stop settled on its own, after the pause). Measured with
/// the core's brush (7200 graphite strokes of 0.5 to 90 px at 0.3 to 1.0, upright and leaning,
/// 2026-11-26): the tooth alone took up to 13 % of the pencil's, the mechanical pencil's and the
/// charcoal's strokes of 3 to 6 px, and some with 150 to 199 half-dark pixels (the mechanical
/// pencil at 60 px: 3 of the 60 in that range), none with 200 or more. A ballpoint or fountain
/// pen stroke reaches 200 at 45 to 60 px, a fineliner's at about 80, a marker's at about 10.
pub const GATE_MIN_HALF_DARK: u32 = 200;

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
    /// fewer than GATE_MIN_HALF_DARK half-dark pixels: taken only after a stroke that was, and
    /// what the last stroke judged on enough came to (None: none yet)
    pub small: bool,
    pub last: Option<bool>,
    pub taken: bool,
}

impl Verdict {
    /// Why the gate left it gray, or None when it took it.
    pub fn left_why(&self) -> Option<&'static str> {
        if self.taken {
            None
        } else if self.p10 > GATE_P10 {
            Some("light ink: its darkest tenth is lighter than 96")
        } else if self.holes * 100 > self.half_dark * GATE_HOLES_PERCENT {
            Some("graphite's tooth: more than 1 % of its dark pixels are holes")
        } else if self.last.is_none() {
            Some("a small mark, too few pixels to tell graphite by, and no stroke judged on enough yet")
        } else {
            Some("a small mark, too few pixels to tell graphite by, and the last stroke judged on enough was left gray")
        }
    }
    /// The verdict in a few words, for the log.
    pub fn said(&self) -> String {
        match self.left_why() {
            None if self.small => "crisp (a small mark, as the last stroke judged on enough)".to_string(),
            None => "crisp".to_string(),
            Some(why) => format!("left gray ({why})"),
        }
    }
}

/// What a gray update's pixels came to (`settle`, `take`): the ink in its area and how much of it
/// changed otherwise than by live ink; the new ink and its grays' histogram; ink darkened again
/// and ink gone, with their new grays.
struct Taking {
    inks: u32,
    changed: u32,
    hist: [u32; 256],
    news: Vec<u32>,
    darker: Vec<(u32, u8)>,
    gone: Vec<(u32, u8)>,
}

impl Default for Taking {
    fn default() -> Taking {
        Taking { inks: 0, changed: 0, hist: [0; 256], news: Vec::new(), darker: Vec::new(), gone: Vec::new() }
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
    /// the verdict of the last update judged on GATE_MIN_HALF_DARK half-dark pixels or more
    last_verdict: Option<bool>,
    /// the panel rect the touches not yet settled lie in (as the pen's updates went: `touched_in`)
    touch_box: Rect,
}

impl Records {
    pub fn on(&self) -> bool {
        !self.flags.is_empty()
    }
    /// Kept from now on, over a panel of w x h whose core grays are `v` as far as anyone knows: lost
    /// until the next whole gray picture, which is the first the records can trust.
    pub fn start(&mut self, w: usize, h: usize, v: &[u8]) {
        let n = w * h;
        *self = Records { w, h, base: v[..n].to_vec(), last: v[..n].to_vec(), flags: vec![0; n], lost: true, last_verdict: None, touch_box: RECT_EMPTY };
    }
    pub fn stop(&mut self) {
        *self = Records::default();
    }
    /// The core's picture moved under the records (a large fast frame off the pen, a turn, an
    /// inversion). True when that lost them (they were kept and trusted until now).
    pub fn lose(&mut self) -> bool {
        let lost = self.on() && !self.lost;
        if self.on() {
            self.lost = true;
            self.touch_box = RECT_EMPTY;
        }
        lost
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
    /// The pen's touches went into panel rect r (an update's rect, as a whole).
    pub fn touched_in(&mut self, r: Rect) {
        self.touch_box = rect_union(self.touch_box, r);
    }
    /// The panel rect the touches not yet settled lie in (empty: none).
    pub fn touch_box(&self) -> Rect {
        self.touch_box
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
    /// whole panel's, row after row: screen.rs's record of what was staged), the lab's Ink being
    /// `ink`. The records take it: new ink, judged by the gate; ink darkened again, by the same
    /// verdict; ink that changed otherwise is not ink any more.
    ///
    /// Ink darkened again is judged against what was under the new ink, so that nothing is shown
    /// lighter than that. Ink the gate left (pencil, a highlight) that a taken stroke darkens is
    /// shown by the rule from then on, over the gray it had (not the paper: the new ink's faint rim
    /// across pencil is the pencil's gray, not a white halo). Crisp ink that an update the gate left
    /// darkens (a highlight or pencil shading across a crisp word) shows black where `ink` showed
    /// it black before, and the core's gray (the highlight over it) elsewhere: the combined
    /// darkness would otherwise make its rim black, a bolder word with a dark outline.
    #[allow(clippy::needless_range_loop)]
    pub fn settle(&mut self, area: Rect, v: &[u8], ink: Ink) -> Settled {
        if !self.on() || area.w <= 0 || area.h <= 0 {
            return Settled::Nothing;
        }
        let (w, h) = (self.w, self.h);
        let whole = area.x == 0 && area.y == 0 && area.w as usize == w && area.h as usize == h;
        if self.lost {
            if !whole {
                return Settled::Lost;
            }
            self.afresh(v);
            return Settled::Started;
        }
        let mut t = Taking::default();
        for row in area.y as usize..(area.y + area.h) as usize {
            let at = row * w + area.x as usize;
            for p in at..at + area.w as usize {
                self.take(p, v[p], &mut t, true);
            }
        }
        let (inks, changed) = (t.inks, t.changed);
        if whole && inks > 0 && changed * 2 > inks {
            self.afresh(v);
            return Settled::Afresh { changed, ink: inks };
        }
        // The touches outside the area (a gray update over part of a stroke: its last frame merged
        // into a Ui, a Ui elsewhere while the pen writes): judged with it, one verdict for all of
        // the stroke, and shown by it at their own gray update (the record holds the core's grays
        // the pen's updates went with there).
        let rest = rect_intersect(self.touch_box, Rect { x: 0, y: 0, w: w as i32, h: h as i32 });
        if !rect_contains_rect(area, rest) {
            for row in rest.y as usize..(rest.y + rest.h) as usize {
                let at = row * w + rest.x as usize;
                for p in at..at + rest.w as usize {
                    if self.flags[p] & TOUCHED != 0 {
                        self.take(p, v[p], &mut t, false);
                    }
                }
            }
        }
        self.touch_box = RECT_EMPTY;
        let Taking { hist, news, darker, gone, .. } = t;
        let verdict = if news.is_empty() { None } else { Some(self.judge(&news, &hist, v)) };
        // (no new ink, only ink darkened again: too little to judge, as a small mark)
        let taken = verdict.map_or(self.last_verdict == Some(true), |v| v.taken);
        if let Some(v) = verdict.filter(|v| !v.small) {
            self.last_verdict = Some(v.taken);
        }
        // crisp ink an update the gate left darkens, not black before: the core's gray from now on
        let gray_again: Vec<u32> = if taken {
            Vec::new()
        } else {
            darker.iter().map(|&(p, _)| p).filter(|&p| self.flags[p as usize] & TREAT != 0 && self.shown(p as usize, ink) != Some(0)).collect()
        };
        for &(p, x) in &gone {
            let p = p as usize;
            self.flags[p] &= !(INK | TREAT | GONE);
            self.base[p] = x;
            self.last[p] = x;
        }
        for &(p, x) in &darker {
            let p = p as usize;
            if taken && self.flags[p] & TREAT == 0 {
                // ink the gate left, under a taken stroke: judged against its own gray
                self.base[p] = self.last[p];
                self.flags[p] |= TREAT;
            }
            self.last[p] = x;
        }
        for &p in &gray_again {
            self.base[p as usize] = self.last[p as usize];
        }
        let treat = if taken { TREAT } else { 0 };
        for &p in &news {
            let f = &mut self.flags[p as usize];
            *f = (*f & !NEW) | INK | treat;
        }
        match verdict {
            Some(v) => Settled::Judged(v),
            None => Settled::NoNew,
        }
    }

    /// One pixel p of a gray update into `t`, its core gray x now (`settle`): new ink, ink darkened
    /// again or gone (written once the verdict is in), or not ink and its gray now its base.
    /// `counted`: in the update's area (the share of ink that changed tells a new picture).
    #[inline]
    fn take(&mut self, p: usize, x: u8, t: &mut Taking, counted: bool) {
        let mut f = self.flags[p];
        let touched = f & TOUCHED != 0;
        f &= !TOUCHED;
        if f & INK != 0 {
            t.inks += counted as u32;
            if x == self.last[p] {
                // unchanged: still ink
            } else if touched && x < self.last[p] {
                // live ink across it: still ink
                t.darker.push((p as u32, x));
            } else {
                // lighter (an erase, an undo) or changed by anything but live ink (a page drawn
                // whole): the core's gray from now on
                f |= GONE;
                t.gone.push((p as u32, x));
                t.changed += counted as u32;
            }
        } else if touched && x < self.base[p] {
            f |= NEW;
            t.hist[x as usize] += 1;
            t.news.push(p as u32);
            self.last[p] = x;
        } else {
            self.base[p] = x;
            self.last[p] = x;
        }
        self.flags[p] = f;
    }

    /// The gate over the new ink `news` (flagged NEW, its grays' histogram `hist`): its
    /// 10th-percentile gray and its tooth holes, and the verdict.
    fn judge(&self, news: &[u32], hist: &[u32; 256], v: &[u8]) -> Verdict {
        let (w, h) = (self.w, self.h);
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
        let (flags, base) = (&self.flags, &self.base);
        let a_of = |q: usize| -> f32 {
            if flags[q] & (NEW | INK) != 0 && flags[q] & GONE == 0 && v[q] < base[q] {
                (base[q] - v[q]) as f32 / base[q] as f32
            } else {
                0.0
            }
        };
        for &p in news {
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
        let gate = p10 <= GATE_P10 && (half_dark == 0 || holes * 100 <= half_dark * GATE_HOLES_PERCENT);
        let small = half_dark < GATE_MIN_HALF_DARK;
        let last = self.last_verdict;
        let taken = gate && (!small || last == Some(true));
        Verdict { new: news.len() as u32, p10, holes, half_dark, small, last, taken }
    }

    /// Nothing is ink, and the base of every pixel is its gray now.
    fn afresh(&mut self, v: &[u8]) {
        let n = self.w * self.h;
        self.base.copy_from_slice(&v[..n]);
        self.last.copy_from_slice(&v[..n]);
        self.flags.fill(0);
        self.lost = false;
        self.touch_box = RECT_EMPTY;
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
            Ink::BinaryNoSecond => Some(solid(base, v)),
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

/// Whether gray v is at least SOLID_FROM/255 darker, relatively, than `under` (in whole numbers:
/// 255 (under - v) >= SOLID_FROM under): live ink Solid's black (screen.rs), and `solid`'s.
#[inline]
pub fn solid_black(under: u8, v: u8) -> bool {
    v < under && (under - v) as u32 * 255 >= SOLID_FROM * under as u32
}

/// The Ink "binary, no second pass" on an ink pixel: black where live ink Solid made it black
/// (`solid_black` against its base), else its base.
#[inline]
pub fn solid(base: u8, v: u8) -> u8 {
    if v >= base {
        v
    } else if solid_black(base, v) {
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

    #[test]
    fn solid_is_black_from_a_16th_dark_the_ballpoints_rim_included() {
        // over white: 239 and darker black (level 14 or darker), 240 and lighter the paper
        for v in 0..=239u8 {
            assert!(solid_black(255, v), "{v}");
            assert_eq!(solid(255, v), 0, "{v}");
        }
        for v in 240..=255u8 {
            assert!(!solid_black(255, v), "{v}");
            assert_eq!(solid(255, v), 255, "{v}");
        }
        // every gray a settle shows as anything but paper is black, every other is paper
        for v in 0..=255u8 {
            assert_eq!(solid(255, v) == 0, v >> 4 < 15, "{v}");
        }
        // the ballpoint's column at 0.6: 5 px black, its rim with them; the fineliner's: 3 px
        assert_eq!([254u8, 106, 42, 38, 54, 186].map(|v| solid(255, v)), [255, 0, 0, 0, 0, 0]);
        assert_eq!([240u8, 27, 9, 131].map(|v| solid(255, v)), [255, 0, 0, 0]);
        // Binary's own threshold sends the faint side of that rim back to paper (186: level 11)
        assert_eq!([106u8, 42, 38, 54, 186].map(|v| binary(255, v)), [0, 0, 0, 0, 255]);
        // over a gray ruling, relative to it; never lighter than the base; not ink: its own gray
        assert_eq!([68u8, 64, 63, 0].map(|v| solid(68, v)), [68, 68, 0, 0]);
        assert_eq!(solid(68, 90), 90);
        assert!(!solid_black(0, 0), "black is never darker");
        for base in [255u8, 200, 68, 34, 1] {
            for v in 0..=255u8 {
                assert!(solid(base, v) <= base.max(v));
                assert_eq!(solid_black(base, v), solid(base, v) == 0 && v < base, "{base}/{v}");
            }
        }
    }

    /// A panel of w x h of one gray, its records started and trusted.
    fn records(w: usize, h: usize, v: &[u8]) -> Records {
        let mut r = Records::default();
        r.start(w, h, v);
        assert!(!r.takes_touches(), "lost until the first whole picture");
        assert_eq!(r.settle(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, v, Ink::Crisp), Settled::Started);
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
                match r.settle(whole(w, h), &c.px, Ink::Crisp) {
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
        assert!(matches!(r.settle(whole(w, h), &c.px, Ink::Crisp), Settled::Judged(Verdict { taken: true, .. })));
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
        // (long enough for the gate to judge: 208 half-dark pixels inside the panel's edge)
        let (w, h) = (210, 5);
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
        assert!(matches!(r.settle(whole(w as i32, h as i32), &c, Ink::Crisp), Settled::Judged(Verdict { taken: true, small: false, .. })));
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
        r.settle(whole(w, h), &c.px, Ink::Crisp);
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
        assert_eq!(r.settle(whole(w, h), &c.px, Ink::Crisp), Settled::NoNew);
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
        assert!(matches!(r.settle(whole(w, h), &c.px, Ink::Crisp), Settled::Judged(Verdict { taken: false, .. })));
        let pencil: Vec<usize> = (0..c.px.len()).filter(|&p| c.px[p] < paper.px[p]).collect();
        assert!(pencil.iter().all(|&p| r.shown(p, Ink::Crisp).is_none()), "pencil stays the core's gray");
        // a ballpoint down across it, then another across both
        let mut first = vec![None; c.px.len()];
        for (k, from, to) in [(0u32, (120.0f32, 20.0f32), (120.0f32, 180.0f32)), (1, (60.0, 40.0), (300.0, 170.0))] {
            let before = c.px.clone();
            stroke(&mut c, TOOL_BALLPOINT, 30 + k, from, to, 0.6, true, None);
            touch_changes(&mut r, &before, &c.px);
            assert!(matches!(r.settle(whole(w, h), &c.px, Ink::Crisp), Settled::Judged(Verdict { taken: true, .. })));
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
        r.settle(whole(w, h), &c.px, Ink::Crisp);
        let page_a = c.px.clone();
        // the same picture again (a wake's redraw, a repaint): kept
        assert_eq!(r.settle(whole(w, h), &page_a, Ink::Crisp), Settled::NoNew);
        assert!((0..page_a.len()).any(|p| r.shown(p, Ink::Crisp) == Some(0)));
        // another page, with a stroke of its own where the first one was: afresh, nothing crisp
        let mut page_b = paper.clone();
        stroke(&mut page_b, TOOL_BALLPOINT, 41, (20.0, 74.3), (340.0, 74.3), 0.6, true, None);
        assert!(matches!(r.settle(whole(w, h), &page_b.px, Ink::Crisp), Settled::Afresh { .. }));
        assert!((0..page_b.px.len()).all(|p| r.shown(p, Ink::CrispExtrude).is_none()));
        // turned back to the first page: its strokes come back as the core's grays
        assert_eq!(r.settle(whole(w, h), &page_a, Ink::Crisp), Settled::NoNew, "no ink to the records: nothing to judge");
        assert!((0..page_a.len()).all(|p| r.shown(p, Ink::Crisp).is_none()));
        // lost (a large fast frame): no touch is taken, a part of the screen changes nothing, and
        // the next whole picture starts the records again
        assert!(r.lose(), "lost now: the log is told");
        assert!(!r.lose(), "lost already: nothing more to tell");
        assert!(!r.takes_touches());
        assert_eq!(r.settle(Rect { x: 10, y: 10, w: 50, h: 50 }, &page_a, Ink::Crisp), Settled::Lost);
        assert_eq!(r.settle(whole(w, h), &page_a, Ink::Crisp), Settled::Started);
        assert!(r.takes_touches());
    }

    /// The core's picture `c` with a stroke drawn into it, its changes touched and settled.
    #[allow(clippy::too_many_arguments)]
    fn settled_stroke(r: &mut Records, c: &mut Canvas, tool: ToolKind, seed: u32, from: (f32, f32), to: (f32, f32), p: f32, ink: Ink) -> Settled {
        let before = c.px.clone();
        stroke(c, tool, seed, from, to, p, tool != TOOL_HIGHLIGHTER, None);
        touch_changes(r, &before, &c.px);
        let (w, h) = (c.w, c.h);
        r.settle(whole(w, h), &c.px, ink)
    }

    fn taken(s: Settled) -> bool {
        match s {
            Settled::Judged(v) => v.taken,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ink_across_pencil_or_a_highlight_is_judged_against_them_and_never_shown_lighter() {
        let (w, h) = (360, 240);
        for ink in [Ink::Crisp, Ink::CrispExtrude, Ink::Binary] {
            let paper = canvas(w, h, false);
            let mut r = records(w as usize, h as usize, &paper.px);
            let mut c = paper.clone();
            // pencil shading (eight strokes side by side) and a highlight below it: both left gray
            let before = c.px.clone();
            for k in 0..8 {
                stroke(&mut c, TOOL_PENCIL, 50 + k, (20.0, 60.3 + k as f32 * 4.0), (340.0, 60.3 + k as f32 * 4.0), 0.6, true, None);
            }
            touch_changes(&mut r, &before, &c.px);
            assert!(!taken(r.settle(whole(w, h), &c.px, ink)));
            assert!(!taken(settled_stroke(&mut r, &mut c, TOOL_HIGHLIGHTER, 60, (20.0, 160.3), (340.0, 160.3), 0.6, ink)));
            let under = c.px.clone();
            // a ballpoint down across both, and the same stroke over bare paper
            assert!(taken(settled_stroke(&mut r, &mut c, TOOL_BALLPOINT, 70, (180.0, 10.0), (185.0, 230.0), 0.6, ink)));
            let mut alone = paper.clone();
            stroke(&mut alone, TOOL_BALLPOINT, 70, (180.0, 10.0), (185.0, 230.0), 0.6, true, None);
            for (what, y0, y1) in [("pencil", 40, 110), ("highlight", 130, 200)] {
                let (mut crossed, mut black, mut black_alone) = (0, 0, 0);
                for y in y0..y1 {
                    for x in 0..w {
                        let p = (y * w + x) as usize;
                        if under[p] >= paper.px[p] {
                            continue;
                        }
                        if c.px[p] < under[p] {
                            // the ballpoint darkened the pencil or the highlight here: never shown
                            // lighter than that (b72f80f showed the paper there: a white halo)
                            crossed += 1;
                            let shown = r.shown(p, ink).expect("crossed: shown by the rule");
                            assert!(shown <= under[p], "{ink:?} {what} at {x},{y}: shown {shown}, lighter than the {} under it", under[p]);
                        }
                        black += (r.shown(p, ink) == Some(0)) as i32;
                        let alone_black = match ink {
                            Ink::Binary => binary(paper.px[p], alone.px[p]) == 0,
                            _ => curve(paper.px[p], alone.px[p]) == 0,
                        };
                        black_alone += alone_black as i32;
                    }
                }
                assert!(crossed > 150, "{ink:?} {what}: {crossed}");
                // the stroke's black there is its body, as over bare paper (extrude: and its ring)
                match ink {
                    Ink::CrispExtrude => assert!(black >= black_alone && black * 10 <= black_alone * 14, "{ink:?} {what}: {black} black, {black_alone} alone"),
                    _ => assert!(black <= black_alone && black * 10 >= black_alone * 9, "{ink:?} {what}: {black} black, {black_alone} alone"),
                }
            }
        }
    }

    #[test]
    fn a_highlight_or_pencil_shading_across_crisp_ink_leaves_it_no_bolder() {
        let (w, h) = (360, 240);
        for ink in [Ink::Crisp, Ink::CrispExtrude, Ink::Binary] {
            for layer in [TOOL_HIGHLIGHTER, TOOL_PENCIL] {
                let paper = canvas(w, h, false);
                let mut r = records(w as usize, h as usize, &paper.px);
                let mut c = paper.clone();
                assert!(taken(settled_stroke(&mut r, &mut c, TOOL_BALLPOINT, 80, (20.0, 120.3), (340.0, 120.3), 0.6, ink)));
                let core_before = c.px.clone();
                let shown_before: Vec<u8> = (0..c.px.len()).map(|p| r.shown(p, ink).unwrap_or(core_before[p])).collect();
                // the layer down across the word: left gray by the gate
                let before = c.px.clone();
                let ks = if layer == TOOL_PENCIL { 0..6 } else { 0..1 };
                for k in ks {
                    let x = 150.0 + k as f32 * 4.0;
                    stroke(&mut c, layer, 90 + k, (x, 60.0), (x + 2.0, 180.0), 0.6, layer == TOOL_PENCIL, None);
                }
                touch_changes(&mut r, &before, &c.px);
                assert!(!taken(r.settle(whole(w, h), &c.px, ink)), "{ink:?}: the layer left gray");
                let shown: Vec<u8> = (0..c.px.len()).map(|p| r.shown(p, ink).unwrap_or(c.px[p])).collect();
                let blacks = |v: &[u8]| v.iter().filter(|&&g| g == 0).count();
                assert_eq!(blacks(&shown), blacks(&shown_before), "{ink:?}: the word's black, before and after the layer");
                let mut lighter = 0;
                for p in 0..c.px.len() {
                    // never darker than both what it showed and the core's gray now: no bolder
                    // word, no dark outline (b72f80f made the rim under a highlight black)
                    assert!(shown[p] >= shown_before[p].min(c.px[p]), "{ink:?} at {p}: {} then {}, the core {}", shown_before[p], shown[p], c.px[p]);
                    lighter += (shown[p] > shown_before[p] && c.px[p] < core_before[p]) as i32;
                }
                // (a rim pixel crisp showed darker than the layer over it shows the layer's gray: a few)
                assert!(lighter <= 10, "{ink:?}: {lighter} pixels lighter than before");
            }
        }
    }

    #[test]
    fn a_small_mark_follows_the_last_stroke_judged_on_enough_pixels() {
        let (w, h) = (360, 160);
        // (each where no ink was: 20 to a row above the lines, 16 px apart)
        let small = |r: &mut Records, c: &mut Canvas, tool: ToolKind, seed: u32, p: f32| -> Verdict {
            let (x, y) = (20.0 + (seed % 20) as f32 * 16.0, 20.3 + (seed / 20 % 2) as f32 * 24.0);
            match settled_stroke(r, c, tool, seed, (x, y), (x + 6.0, y + 1.2), p, Ink::Crisp) {
                Settled::Judged(v) => {
                    assert!(v.small, "{v:?}");
                    v
                }
                other => panic!("{other:?}"),
            }
        };
        let paper = canvas(w, h, true);
        let mut r = records(w as usize, h as usize, &paper.px);
        let mut c = paper.clone();
        // a dot before any stroke was judged: too small to tell, left gray
        let v = small(&mut r, &mut c, TOOL_BALLPOINT, 1, 0.6);
        assert!(!v.taken && v.last.is_none() && v.left_why().unwrap().contains("no stroke judged"), "{v:?}");
        // after a ballpoint line, its dots and full stops are crisp (not a light dab of highlighter)
        assert!(taken(settled_stroke(&mut r, &mut c, TOOL_BALLPOINT, 2, (20.0, 80.3), (340.0, 80.3), 0.6, Ink::Crisp)));
        for seed in 10..30 {
            let v = small(&mut r, &mut c, TOOL_BALLPOINT, seed, 0.6);
            assert!(v.taken && v.said().starts_with("crisp (a small mark"), "{v:?}");
        }
        assert!(!small(&mut r, &mut c, TOOL_HIGHLIGHTER, 40, 0.6).taken);
        // after a pencil line, no small pencil mark is taken (the tooth alone took some, b72f80f)
        let mut c = paper.clone();
        let mut r = records(w as usize, h as usize, &paper.px);
        assert!(taken(settled_stroke(&mut r, &mut c, TOOL_BALLPOINT, 3, (20.0, 80.3), (340.0, 80.3), 0.6, Ink::Crisp)));
        assert!(!taken(settled_stroke(&mut r, &mut c, TOOL_PENCIL, 4, (20.0, 120.3), (340.0, 120.3), 0.6, Ink::Crisp)));
        let mut gate_alone = 0;
        for tool in [TOOL_PENCIL, TOOL_MECH_PENCIL, TOOL_CHARCOAL] {
            for seed in 100..160 {
                let mut c = c.clone();
                let mut r2 = Records::default();
                r2.start(w as usize, h as usize, &c.px);
                assert_eq!(r2.settle(whole(w, h), &c.px, Ink::Crisp), Settled::Started);
                r2.last_verdict = r.last_verdict;
                let v = small(&mut r2, &mut c, tool, seed, [0.3, 0.6, 1.0][seed as usize % 3]);
                assert!(!v.taken, "{v:?}");
                gate_alone += (v.p10 <= GATE_P10 && v.holes * 100 <= v.half_dark * GATE_HOLES_PERCENT) as i32;
            }
        }
        assert!(gate_alone > 0, "the tooth alone would have taken some of them");
        // the gate's least: no graphite stroke judged on that many was taken (measured, GATE_MIN_HALF_DARK)
        assert_eq!(GATE_MIN_HALF_DARK, 200);
    }
}
