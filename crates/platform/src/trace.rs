//! The owner's touch trace, as the core's own devices write it (core: input_evdev.rs,
//! `input_touch_trace`; docs/KINDLE.md). An empty `touch-trace` file in Grimoire's data folder
//! (`Document/Grimoire` here) makes the core ask at its start for `touch-trace.txt` beside it
//! (app.rs). While Grimoire has the screen, every touch frame (each contact's place in logical
//! pixels, its size and its tool), the pen's coming and going (never where) and each gesture's
//! outcome are appended in the core's own trace lines (touchgest.rs, `touchgest_trace_*`), which its
//! parser reads back. Bounded as there: written TRACE_FLUSH bytes at a time and at each touch's end,
//! TRACE_MAX bytes in all, then one "E <k_ms> cap" line. Here it is how a palm's size is told from a
//! fingertip's (port issue #2).

use grimoire::prelude::*;
use std::io::Write as _;

/// What waits is written once it is this long (bytes), and at each touch's end.
const TRACE_FLUSH: usize = 4096;
/// The buffer's room: a frame line is at most about 300 bytes (ten contacts), so it never grows.
const TRACE_ROOM: usize = 8192;
/// The trace's size in all (bytes), as the core's.
const TRACE_MAX: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub(crate) struct Trace {
    file: Option<std::fs::File>,
    buf: String,
    written: u64,
}

/// The screen as the trace's header says it: the core's rotation, its logical width and height, dpi.
pub(crate) type Screen = (i32, i32, i32, f32);

impl Trace {
    /// Appends to the trace at `path` from now on, its header first; None closes it. What waited
    /// for an earlier file goes there first.
    pub(crate) fn open(&mut self, path: Option<&str>, k_ms: u32, screen: Screen) {
        self.flush(k_ms);
        self.file = None;
        let Some(path) = path else { return };
        let file = match std::fs::OpenOptions::new().create(true).append(true).open(path) {
            Ok(file) => file,
            Err(e) => {
                qlog_str(&format!("input: touch trace {path}: {e}"));
                return;
            }
        };
        let written = file.metadata().map_or(0, |m| m.len());
        if written >= TRACE_MAX {
            qlog_str(&format!("input: touch trace {path} is full (4 MB): not written"));
            return;
        }
        qlog_str(&format!("input: touch trace to {path} ({written} bytes so far)"));
        self.file = Some(file);
        self.buf = String::with_capacity(TRACE_ROOM);
        self.written = written;
        self.header(screen);
        self.flush(k_ms);
    }

    pub(crate) fn on(&self) -> bool {
        self.file.is_some()
    }

    /// The header: at each open, and when the screen turns (the frames' places are logical).
    pub(crate) fn header(&mut self, (rotation, w, h, dpi): Screen) {
        if self.on() {
            touchgest_trace_header(rotation, w, h, dpi, &mut self.buf);
        }
    }

    pub(crate) fn frame(&mut self, f: &TgFrame, k_ms: u32) {
        if self.on() {
            touchgest_trace_frame(f, true, &mut self.buf);
            self.flush_if_full(k_ms);
        }
    }

    /// The pen's coming and going: "prox", "down", "up" or "leave"; `judge`, the word of a chord's
    /// judge that ran on this sample ("far" or "near", touchgest_trace_judge), after it.
    pub(crate) fn pen(&mut self, k_ms: u32, what: &str, judge: Option<&str>) {
        if self.on() {
            // (static words, as the core's devices write them)
            let w = match (what, judge) {
                ("prox", Some("far")) => "prox far",
                ("prox", Some("near")) => "prox near",
                ("down", Some("far")) => "down far",
                ("down", Some("near")) => "down near",
                _ => what,
            };
            touchgest_trace_pen(k_ms, w, true, &mut self.buf);
            self.flush_if_full(k_ms);
        }
    }

    pub(crate) fn outcome(&mut self, k_ms: u32, o: TgOutcome) {
        if self.on() {
            touchgest_trace_outcome(k_ms, o, true, &mut self.buf);
        }
    }

    /// A chord's end, from the recognizer's note: "E <k_ms> chord-end <reason>".
    pub(crate) fn note(&mut self, k_ms: u32, o: &TgOut) {
        if self.on() {
            touchgest_trace_note(k_ms, o, true, &mut self.buf);
        }
    }

    /// The system's cancel of every contact: "C <k_ms> system", which a replay hands to the
    /// recognizer as the system's (touchgest_cancel_system).
    pub(crate) fn cancel(&mut self, k_ms: u32) {
        if self.on() {
            touchgest_trace_cancel(k_ms, true, &mut self.buf);
            self.flush_if_full(k_ms);
        }
    }

    fn flush_if_full(&mut self, k_ms: u32) {
        if self.buf.len() >= TRACE_FLUSH {
            self.flush(k_ms);
        }
    }

    /// What waits goes to the file (at a touch's end, at TRACE_FLUSH, at a close). At TRACE_MAX the
    /// trace ends with one "E <k_ms> cap" line. What a full or failing storage refuses is dropped.
    pub(crate) fn flush(&mut self, k_ms: u32) {
        let Some(file) = self.file.as_mut() else {
            self.buf.clear();
            return;
        };
        let capped = self.written + self.buf.len() as u64 >= TRACE_MAX;
        if capped {
            use std::fmt::Write as _;
            let _ = writeln!(self.buf, "E {k_ms} cap");
        }
        if file.write_all(self.buf.as_bytes()).is_ok() {
            self.written += self.buf.len() as u64;
        }
        self.buf.clear();
        if capped {
            self.file = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("grimoire-trace-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("touch-trace.txt").to_string_lossy().into_owned()
    }

    #[test]
    fn the_trace_is_the_cores_own_lines_and_ends_at_its_cap() {
        let path = temp("cap");
        let mut t = Trace::default();
        t.open(Some(&path), 5, (1, 2560, 1920, 300.0));
        let mut f = TgFrame { k_ms: 7, ..TgFrame::default() };
        f.c[0] = TgContact { id: 3, slot: 3, x: 10.4, y: 20.6, major: 41, tool: 0, ..TgContact::default() };
        f.n = 1;
        t.frame(&f, 7);
        t.pen(8, "prox", None);
        t.outcome(9, TgOutcome::Rejected(TgReject::Hand));
        t.flush(9);
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4, "{text}");
        assert!(matches!(touchgest_trace_parse_line(lines[0]), Ok(TgTraceLine::Header { rotation: 1, width: 2560, height: 1920, dpi: 300 })));
        match touchgest_trace_parse_line(lines[1]) {
            Ok(TgTraceLine::Frame(g)) => assert_eq!((g.k_ms, g.n, g.c[0].major, g.c[0].x as i32), (7, 1, 41, 10)),
            other => panic!("not a frame: {other:?}"),
        }
        assert!(matches!(touchgest_trace_parse_line(lines[2]), Ok(TgTraceLine::Pen { k_ms: 8, what: TgTracePen::Prox, judge: None })));
        assert_eq!(lines[3], "E 9 rejected hand");

        // a trace already at the cap is not written; one that reaches it ends with its line
        let full = temp("full");
        std::fs::write(&full, vec![b'#'; TRACE_MAX as usize]).unwrap();
        let mut t = Trace::default();
        t.open(Some(&full), 1, (0, 1920, 2560, 300.0));
        assert!(!t.on());
        let near = temp("near");
        std::fs::write(&near, vec![b'#'; TRACE_MAX as usize - 10]).unwrap();
        let mut t = Trace::default();
        t.open(Some(&near), 1, (0, 1920, 2560, 300.0));
        assert!(!t.on(), "its header reached the cap");
        assert!(std::fs::read_to_string(&near).unwrap().ends_with("E 1 cap\n"));
    }

    #[test]
    fn the_systems_cancel_a_judges_word_and_a_chords_end_are_the_cores_lines() {
        let path = temp("chord");
        let mut t = Trace::default();
        t.open(Some(&path), 1, (0, 1920, 2560, 300.0));
        t.outcome(2, TgOutcome::Chord(CHORD_PAGE));
        t.pen(3, "prox", Some("far"));
        t.cancel(4);
        t.pen(5, "down", None);
        t.pen(6, "up", Some("far")); // (a word only a prox or a down carries)
        t.note(6, &TgOut { note: TgNote::Ended { reason: CHORD_END_STROKE, strokes: 1 }, ..TgOut::default() });
        t.note(7, &TgOut { note: TgNote::Kept, ..TgOut::default() }); // (no line: only an end has one)
        t.pen(8, "down", Some("near"));
        t.flush(9);
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(lines, ["E 2 chord page", "P 3 prox far", "C 4 system", "P 5 down", "P 6 up", "E 6 chord-end stroke", "P 8 down near"], "{text}");
        let parsed: Vec<TgTraceLine> = lines.iter().map(|l| touchgest_trace_parse_line(l).unwrap()).collect();
        assert!(matches!(parsed[1], TgTraceLine::Pen { k_ms: 3, what: TgTracePen::Prox, judge: Some(true) }));
        assert!(matches!(parsed[2], TgTraceLine::Cancel { k_ms: 4 }));
        assert!(matches!(parsed[6], TgTraceLine::Pen { k_ms: 8, what: TgTracePen::Down, judge: Some(false) }));
    }
}
