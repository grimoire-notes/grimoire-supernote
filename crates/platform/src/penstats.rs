//! The owner's own writing on this tablet, for the pressure curve: the pen's pressure as the wire
//! brings it and its lean as the core reckons it, and how long live ink stays before the core's
//! settle replaces it. The probe's test strokes are no measure of how he writes (they came out at a
//! quarter to a half of his pencil's pressure on the Kindle), so the log says it of his writing: one
//! line at a pause, once 20 more strokes have come. The pressure is said raw, as the wire brings it,
//! and at p10, p50 and p90 as the core is given it (pens.rs, pressure_fit), so the fit can be
//! checked against the Kindle's (all his tools: p50 about 0.55, p10 0.22, p90 0.75; pens.rs says
//! where from).
//!
//! Every value is kept up to SAMPLES_MAX; past that an even share of all of them (`Kept`), so the
//! line speaks of the whole run. Percentiles are by nearest rank: each is a value that came.
//!
//! The pen's eraser end is left out, and only counted: the curve is for the writing tip (the plan's
//! critique, 4: the eraser end is not to be remapped), and erasing has pressure habits of its own
//! that would pull the medians off his writing.

use crate::wire;
use grimoire::prelude::*;
use grimoire::util::{clampf, fmla};
use std::f32::consts::PI;

/// The pen quiet this long is a pause (ms): the keep-awake's own (screen.rs, WARM_AFTER_MS).
pub(crate) const STATS_PAUSE_MS: u32 = crate::screen::WARM_AFTER_MS;
/// At a pause, a line when this many strokes came since the last one.
pub(crate) const STATS_STROKES: u32 = 20;
/// Values kept at most: pressure and lean (2 x 400 KB), and settles.
const SAMPLES_MAX: usize = 100_000;
const SETTLES_MAX: usize = 10_000;
/// A refresh this long after the pen lifted is not taken for its settle (ms): the core's comes
/// within SETTLE_NEAR_MS (1.5 s) of the last ink.
const SETTLE_WITHIN_MS: u32 = 10_000;

/// `then` to `now` in ms over the clock's wrap, never less than 0 (a time read a moment before
/// `now` was may be a millisecond ahead of it).
fn ago(now: u32, then: u32) -> u32 {
    (now.wrapping_sub(then) as i32).max(0) as u32
}

/// The pen's lean from upright in degrees, from its x and y leans, as the core's brush reckons it
/// (brush.rs, brush_tilt): the tilt the pencil's opacity and width follow.
pub(crate) fn tilt_deg(tilt_x: f32, tilt_y: f32) -> f32 {
    let sane = |v: f32| if v.is_nan() { 0.0 } else { clampf(v, -89.0, 89.0) };
    let a = (sane(tilt_x) * PI / 180.0).tan();
    let b = (sane(tilt_y) * PI / 180.0).tan();
    fmla(a, a, b * b).sqrt().atan() * 180.0 / PI
}

/// The `p`th percentile (1 to 100) of sorted values by nearest rank: the value at rank
/// ceil(p/100 x n). None for no values.
pub(crate) fn percentile(sorted: &[f32], p: u32) -> Option<f32> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    let rank = (p.clamp(1, 100) as usize * n).div_ceil(100).max(1);
    Some(sorted[rank - 1])
}

/// Values kept for their percentiles: all of them up to `max`; then every other one of those, and
/// from then on every `every`th that comes, the share halving each time it fills up again. What is
/// kept is always every `every`th of all that came, in order, so the share is even over the run.
pub(crate) struct Kept {
    v: Vec<f32>,
    max: usize,
    every: u64,
    seen: u64,
    top: f32,
}

impl Kept {
    pub(crate) fn new(max: usize) -> Kept {
        Kept { v: Vec::new(), max: max.max(2), every: 1, seen: 0, top: f32::NEG_INFINITY }
    }
    pub(crate) fn push(&mut self, x: f32) {
        if !x.is_finite() {
            return;
        }
        if self.seen.is_multiple_of(self.every) {
            self.v.push(x);
            if self.v.len() >= self.max {
                let mut i = 0;
                self.v.retain(|_| {
                    i += 1;
                    i % 2 == 1
                });
                self.every *= 2;
            }
        }
        self.seen += 1;
        self.top = self.top.max(x);
    }
    fn sorted(&self) -> Vec<f32> {
        let mut v = self.v.clone();
        v.sort_by(f32::total_cmp);
        v
    }
}

pub(crate) struct PenStats {
    /// the wire's pressure and the lean in degrees, of every pen-down and pen-move record of the tip
    pressure: Kept,
    tilt: Kept,
    /// from a lift to the core's settle of that stroke (ms)
    settle: Kept,
    /// the tip's strokes, and the eraser end's (left out)
    strokes: u32,
    erased: u32,
    /// strokes when the last line went out
    told: u32,
    /// when the pen's last record came (now_ms), None for never
    last_at: Option<u32>,
    /// when the tip lifted (now_ms), while that stroke's settle has not come
    pub(crate) lifted_at: Option<u32>,
    /// where the stroke's live ink went (the core's logical screen)
    ink: Rect,
}

impl Default for PenStats {
    fn default() -> Self {
        PenStats {
            pressure: Kept::new(SAMPLES_MAX),
            tilt: Kept::new(SAMPLES_MAX),
            settle: Kept::new(SETTLES_MAX),
            strokes: 0,
            erased: 0,
            told: 0,
            last_at: None,
            lifted_at: None,
            ink: RECT_EMPTY,
        }
    }
}

impl PenStats {
    /// A pen record: its action, whether from the eraser end, the wire's pressure and the leans the
    /// core is given.
    pub(crate) fn pen(&mut self, action: u8, eraser: bool, pressure: f32, tilt_x: f32, tilt_y: f32, now: u32) {
        self.last_at = Some(now);
        match action {
            wire::PEN_DOWN => {
                if eraser {
                    self.erased += 1;
                } else {
                    self.strokes += 1;
                }
                // (a stroke before whose settle the pen came back has no settle of its own: the
                // core never settles under a stroke)
                self.lifted_at = None;
                self.ink = RECT_EMPTY;
            }
            // (an erasing has no settle here: the line is the tip's)
            wire::PEN_UP if !eraser => self.lifted_at = Some(now),
            _ => {}
        }
        if !eraser && matches!(action, wire::PEN_DOWN | wire::PEN_MOVE) {
            self.pressure.push(pressure);
            self.tilt.push(tilt_deg(tilt_x, tilt_y));
        }
    }

    /// Live ink went to the panel over r.
    pub(crate) fn inked(&mut self, r: Rect) {
        self.ink = rect_union(self.ink, r);
    }

    /// A refresh that is not live ink (`whole`: of the whole screen, whatever r says): the first
    /// over the last stroke's ink after its lift is that stroke's settle.
    pub(crate) fn presented(&mut self, r: Rect, whole: bool, now: u32) {
        let Some(at) = self.lifted_at else { return };
        if rect_is_empty(self.ink) || !(whole || rect_overlaps(r, self.ink)) {
            return;
        }
        self.lifted_at = None;
        let ms = ago(now, at);
        if ms <= SETTLE_WITHIN_MS {
            self.settle.push(ms as f32);
        }
    }

    /// The line, at a pause with STATS_STROKES new strokes; once for them.
    pub(crate) fn line_due(&mut self, now: u32) -> Option<String> {
        let paused = self.last_at.is_some_and(|at| ago(now, at) >= STATS_PAUSE_MS);
        if !paused || self.strokes.wrapping_sub(self.told) < STATS_STROKES {
            return None;
        }
        self.told = self.strokes;
        Some(self.line())
    }

    /// How soon `line_due` would say its line with no more input (ms, at least 1), when it is owed.
    pub(crate) fn wake_in(&self, now: u32) -> Option<u32> {
        if self.strokes.wrapping_sub(self.told) < STATS_STROKES {
            return None;
        }
        let at = self.last_at?;
        Some(STATS_PAUSE_MS.saturating_sub(ago(now, at)).max(1))
    }

    fn line(&self) -> String {
        let (p, t, s) = (self.pressure.sorted(), self.tilt.sorted(), self.settle.sorted());
        let at = |v: &[f32], q: u32, places: usize| percentile(v, q).map_or("-".to_string(), |x| format!("{x:.places$}"));
        let share = if self.pressure.every > 1 { format!(" (1 in {} kept)", self.pressure.every) } else { String::new() };
        let top = if self.pressure.seen > 0 { format!("{:.3}", self.pressure.top) } else { "-".to_string() };
        let erased = match self.erased {
            0 => String::new(),
            1 => "; 1 stroke of the eraser end left out".to_string(),
            n => format!("; {n} strokes of the eraser end left out"),
        };
        // (the curve rises everywhere, so a raw percentile's image is that percentile of what the
        // core is given)
        let fitted = |q: u32| percentile(&p, q).map_or("-".to_string(), |x| format!("{:.3}", crate::pens::pressure_fit(x)));
        format!(
            "pen: {} strokes, {} samples{share}, pressure p10 {} p25 {} p50 {} p75 {} p90 {} max {top} (raw), p10 {} p50 {} p90 {} (fitted to the Kindle's), tilt p10 {} p50 {} p90 {} deg; settle p50 {} ms after the pen lifted{erased}",
            self.strokes,
            self.pressure.seen,
            at(&p, 10, 3),
            at(&p, 25, 3),
            at(&p, 50, 3),
            at(&p, 75, 3),
            at(&p, 90, 3),
            fitted(10),
            fitted(50),
            fitted(90),
            at(&t, 10, 1),
            at(&t, 50, 1),
            at(&t, 90, 1),
            at(&s, 50, 0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_by_nearest_rank() {
        let ten: Vec<f32> = (1..=10).map(|i| i as f32).collect();
        assert_eq!(percentile(&ten, 10), Some(1.0));
        assert_eq!(percentile(&ten, 25), Some(3.0), "rank ceil(2.5)");
        assert_eq!(percentile(&ten, 50), Some(5.0));
        assert_eq!(percentile(&ten, 75), Some(8.0), "rank ceil(7.5)");
        assert_eq!(percentile(&ten, 90), Some(9.0));
        assert_eq!(percentile(&ten, 100), Some(10.0));
        assert_eq!(percentile(&ten, 1), Some(1.0));
        assert_eq!(percentile(&ten, 0), Some(1.0), "0 is taken as 1");
        assert_eq!(percentile(&[], 50), None);
        assert_eq!(percentile(&[0.25], 10), Some(0.25));
        assert_eq!(percentile(&[0.25], 90), Some(0.25));
        // an even count: the lower middle
        assert_eq!(percentile(&[1.0, 2.0, 3.0, 4.0], 50), Some(2.0));
        assert_eq!(percentile(&[1.0, 2.0, 3.0, 4.0], 51), Some(3.0));
        // a hundred values: the pth is the pth
        let hundred: Vec<f32> = (1..=100).map(|i| i as f32).collect();
        for q in [10, 25, 50, 75, 90] {
            assert_eq!(percentile(&hundred, q), Some(q as f32));
        }
        // 7 values: ranks 1, 2, 4, 6, 7
        let seven = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0];
        let got: Vec<f32> = [10, 25, 50, 75, 90].iter().map(|&q| percentile(&seven, q).unwrap()).collect();
        assert_eq!(got, vec![10.0, 20.0, 40.0, 60.0, 70.0]);
    }

    #[test]
    fn the_lean_is_the_cores() {
        assert!((tilt_deg(0.0, 0.0)).abs() < 1e-6);
        assert!((tilt_deg(30.0, 0.0) - 30.0).abs() < 1e-3);
        assert!((tilt_deg(0.0, -40.0) - 40.0).abs() < 1e-3);
        // both leans: atan(sqrt(tan²x + tan²y)), more than either
        let both = tilt_deg(30.0, 30.0);
        assert!((both - (2.0f32 / 3.0).sqrt().atan().to_degrees()).abs() < 1e-3, "{both}");
        // the core's bounds: past 89 degrees is 89, NaN is upright
        assert!((tilt_deg(120.0, 0.0) - 89.0).abs() < 1e-2);
        assert!((tilt_deg(f32::NAN, 0.0)).abs() < 1e-6);
    }

    #[test]
    fn past_the_cap_an_even_share_is_kept_and_the_top_is_exact() {
        let mut k = Kept::new(8);
        for i in 0..8 {
            k.push(i as f32);
        }
        // full at 8: every other is kept, and from now on every second
        assert_eq!((k.v.clone(), k.every, k.seen), (vec![0.0, 2.0, 4.0, 6.0], 2, 8));
        for i in 8..16 {
            k.push(i as f32);
        }
        assert_eq!((k.v.clone(), k.every, k.seen), (vec![0.0, 4.0, 8.0, 12.0], 4, 16));
        k.push(16.0);
        k.push(17.0);
        assert_eq!(k.v, vec![0.0, 4.0, 8.0, 12.0, 16.0]);
        assert_eq!((k.top, k.seen), (17.0, 18));
        // what is not a number is not counted
        k.push(f32::NAN);
        assert_eq!(k.seen, 18);
    }

    #[test]
    fn a_settle_is_the_first_refresh_over_the_strokes_ink_after_its_lift() {
        let mut s = PenStats::default();
        let ink = Rect { x: 100, y: 100, w: 40, h: 20 };
        s.pen(wire::PEN_DOWN, false, 0.3, 0.0, 0.0, 1000);
        s.inked(ink);
        s.pen(wire::PEN_UP, false, 0.0, 0.0, 0.0, 1200);
        // elsewhere (the toolbar's undo, a clock): not the settle
        s.presented(Rect { x: 0, y: 0, w: 50, h: 50 }, false, 1210);
        // over the ink: the settle, once
        s.presented(Rect { x: 90, y: 90, w: 30, h: 30 }, false, 1363);
        s.presented(ink, false, 1500);
        assert_eq!(s.settle.v, vec![163.0]);
        // the pen back before the settle: none for that stroke
        s.pen(wire::PEN_DOWN, false, 0.3, 0.0, 0.0, 2000);
        s.inked(ink);
        s.pen(wire::PEN_UP, false, 0.0, 0.0, 0.0, 2100);
        s.pen(wire::PEN_DOWN, false, 0.3, 0.0, 0.0, 2300);
        s.inked(Rect { x: 500, y: 500, w: 10, h: 10 });
        s.presented(ink, false, 2350);
        assert_eq!(s.settle.v, vec![163.0]);
        // a whole-screen refresh is over any ink; one far too late is no settle
        s.pen(wire::PEN_UP, false, 0.0, 0.0, 0.0, 2400);
        s.presented(Rect { x: 0, y: 0, w: 1, h: 1 }, true, 2590);
        assert_eq!(s.settle.v, vec![163.0, 190.0]);
        s.pen(wire::PEN_DOWN, false, 0.3, 0.0, 0.0, 3000);
        s.inked(ink);
        s.pen(wire::PEN_UP, false, 0.0, 0.0, 0.0, 3100);
        s.presented(ink, false, 3100 + SETTLE_WITHIN_MS + 1);
        assert_eq!(s.settle.v, vec![163.0, 190.0]);
        assert_eq!(s.lifted_at, None);
        // only pen-downs and moves are samples
        assert_eq!((s.pressure.seen, s.strokes), (4, 4));
    }

    #[test]
    fn the_eraser_end_is_only_counted() {
        let mut s = PenStats::default();
        let ink = Rect { x: 100, y: 100, w: 40, h: 20 };
        s.pen(wire::PEN_DOWN, false, 0.5, 10.0, 0.0, 1000);
        s.pen(wire::PEN_MOVE, false, 0.6, 10.0, 0.0, 1010);
        s.inked(ink);
        s.pen(wire::PEN_UP, false, 0.0, 0.0, 0.0, 1100);
        s.presented(ink, false, 1290);
        // the eraser end: harder, upright, with a refresh over where it went after its lift
        s.pen(wire::PEN_DOWN, true, 0.9, 0.0, 0.0, 2000);
        s.pen(wire::PEN_MOVE, true, 0.95, 0.0, 0.0, 2010);
        s.inked(ink);
        s.pen(wire::PEN_UP, true, 0.0, 0.0, 0.0, 2100);
        assert_eq!(s.lifted_at, None, "no settle is looked for");
        s.presented(ink, false, 2400);
        assert_eq!((s.strokes, s.erased, s.pressure.seen, s.tilt.seen), (1, 1, 2, 2));
        assert_eq!(s.settle.v, vec![190.0]);
        assert!(
            s.line().ends_with("pressure p10 0.500 p25 0.500 p50 0.500 p75 0.600 p90 0.600 max 0.600 (raw), p10 0.959 p50 0.959 p90 0.983 (fitted to the Kindle's), tilt p10 10.0 p50 10.0 p90 10.0 deg; settle p50 190 ms after the pen lifted; 1 stroke of the eraser end left out"),
            "{}",
            s.line()
        );
        // the eraser end's strokes do not make a line due
        for i in 0..STATS_STROKES {
            s.pen(wire::PEN_DOWN, true, 0.9, 0.0, 0.0, 3000 + i * 10);
            s.pen(wire::PEN_UP, true, 0.0, 0.0, 0.0, 3005 + i * 10);
        }
        assert_eq!(s.wake_in(60_000), None);
        assert_eq!(s.line_due(60_000), None);
    }

    #[test]
    fn the_line_comes_at_a_pause_once_twenty_strokes_came() {
        let mut s = PenStats::default();
        assert_eq!(s.line_due(100_000), None);
        for i in 0..19 {
            s.pen(wire::PEN_DOWN, false, 0.5, 0.0, 0.0, 1000 + i * 100);
            s.pen(wire::PEN_UP, false, 0.0, 0.0, 0.0, 1050 + i * 100);
        }
        assert_eq!(s.line_due(60_000), None, "19 strokes");
        assert_eq!(s.wake_in(60_000), None);
        s.pen(wire::PEN_DOWN, false, 0.5, 0.0, 0.0, 5000);
        s.pen(wire::PEN_UP, false, 0.0, 0.0, 0.0, 5050);
        assert_eq!(s.wake_in(6050), Some(STATS_PAUSE_MS - 1000));
        assert_eq!(s.line_due(5050 + STATS_PAUSE_MS - 1), None, "no pause yet");
        assert_eq!(s.line_due(5049), None, "a record a moment ahead of the clock is no pause");
        let line = s.line_due(5050 + STATS_PAUSE_MS).expect("the pause");
        assert_eq!(
            line,
            "pen: 20 strokes, 20 samples, pressure p10 0.500 p25 0.500 p50 0.500 p75 0.500 p90 0.500 max 0.500 (raw), p10 0.959 p50 0.959 p90 0.959 (fitted to the Kindle's), tilt p10 0.0 p50 0.0 p90 0.0 deg; settle p50 - ms after the pen lifted"
        );
        assert_eq!(s.line_due(5050 + 2 * STATS_PAUSE_MS), None, "once");
        assert_eq!(s.wake_in(5050 + 2 * STATS_PAUSE_MS), None);
        // no samples at all yet: dashes
        let empty = PenStats::default();
        assert!(empty.line().contains("pressure p10 - p25 - p50 - p75 - p90 - max - (raw), p10 - p50 - p90 - (fitted to the Kindle's)"), "{}", empty.line());
    }
}
