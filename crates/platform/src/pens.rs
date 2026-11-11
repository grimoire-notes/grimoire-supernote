//! The input half: the shell's records (wire.rs) into the core's events.
//!
//! The shell forwards what the system gives it, every pen sample with its own time. Here each
//! becomes an InEvent in screen pixels, as the core's other platforms make them from their own
//! devices. The pen is complete (contact, hover, pressure, tilt, eraser end, two buttons). Touch
//! goes through the core's own recognizer (touchgest.rs), as on its other devices: each touch
//! record is a frame of the contacts down, and the recognizer answers with the one-finger stream,
//! the two-finger sessions (pinch, pan) and the gestures (two fingers down opens the Graph).

use crate::wire::{self, Record};
use grimoire::prelude::*;
use std::collections::VecDeque;

pub(crate) struct Pens {
    /// where the records come from (the shell's pipe), or -1
    pub fd: i32,
    /// the core's extra descriptor: a poll returns early when it is readable
    pub watch_fd: i32,
    pub w: f32,
    pub h: f32,
    buf: Vec<u8>,
    queue: VecDeque<InEvent>,
    ended: bool,
    side: bool,
    side2: bool,
    pub dpi: f32,
    /// the core's touch recognizer, and the pen as it wants to know it
    tg: TouchGest,
    tpen: TgPen,
    /// a touch record came in this read: the recognizer's clock needs no tick
    touched: bool,
    /// the shell said the screen is not the app's now (asleep, or another app in front)
    pub away: bool,
    /// the shell said the system drew over the app and is gone: the panel is owed a clean repaint
    pub exposed: bool,
    pub battery: Battery,
    pub sample_hook: Option<fn(&mut InEvent)>,
    pub batch_hook: Option<fn()>,
}

impl Default for Pens {
    fn default() -> Self {
        Pens {
            fd: -1,
            watch_fd: -1,
            w: 1.0,
            h: 1.0,
            buf: Vec::new(),
            queue: VecDeque::new(),
            ended: false,
            side: false,
            side2: false,
            dpi: 300.0,
            tg: TouchGest::default(),
            tpen: TgPen::default(),
            touched: false,
            away: false,
            exposed: false,
            battery: Battery { percent: -1, charging: false },
            sample_hook: None,
            batch_hook: None,
        }
    }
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
        touchgest_set_view(&mut self.tg, v);
    }

    /// The recognizer's events, in its order, read now.
    fn push_out(&mut self, out: &TgOut) {
        let now = now_ms();
        for e in &out.ev[..out.n] {
            let mut e = *e;
            e.t_ms = now;
            self.queue.push_back(e);
        }
    }

    fn event(&self, type_: InType, x: f32, y: f32, t_ns: i64) -> InEvent {
        let (k_ms, k_us) = kernel_times(t_ns);
        InEvent { type_, x, y, nx: x / self.w, ny: y / self.h, t_ms: now_ms(), k_ms, k_us, ..InEvent::default() }
    }

    fn pen(&mut self, p: wire::Pen) {
        let k_ms = kernel_times(p.t_ns).0;
        let near = p.action != wire::PEN_LEAVE;
        let touching = matches!(p.action, wire::PEN_DOWN | wire::PEN_MOVE);
        if ((near && !self.tpen.prox) || (touching && !self.tpen.touching)) && touchgest_busy(&self.tg) {
            // The pen arrived (or touched) while a finger, likely the palm, was down: that touch ends
            // with the off-screen cancel, a pinch with its end, before the pen's own event. The pen
            // always wins.
            let mut out = TgOut::default();
            touchgest_cancel(&mut self.tg, k_ms, &mut out);
            self.push_out(&out);
        }
        self.tpen.prox = near;
        self.tpen.touching = touching;
        if touching {
            self.tpen.last = (p.x, p.y);
        }
        match p.action {
            wire::PEN_HOVER => self.tpen.hover = Some((p.x, p.y, k_ms)),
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
        e.pressure = if matches!(type_, InType::PenDown | InType::PenMove) { p.pressure.clamp(0.0, 1.0) } else { 0.0 };
        e.tilt_x = p.tilt_x;
        e.tilt_y = p.tilt_y;
        e.eraser = p.tool == wire::TOOL_ERASER;
        e.side_button = self.side;
        e.side_button2 = self.side2;
        if let Some(hook) = self.sample_hook {
            hook(&mut e);
        }
        self.queue.push_back(e);
    }

    fn contact(&self, f: &wire::Finger) -> TgContact {
        TgContact {
            id: f.id,
            slot: f.id,
            x: f.x,
            y: f.y,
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
        let mut out = TgOut::default();
        if t.action == wire::TOUCH_CANCEL {
            // The system took the contacts away (its own palm rejection as the pen comes near):
            // whatever was going on ends without a lift in its place, and nothing is down.
            touchgest_cancel(&mut self.tg, k_ms, &mut out);
            self.push_out(&out);
            touchgest_frame(&mut self.tg, &TgFrame { k_ms, ..TgFrame::default() }, &TgPen::default(), &mut out);
            self.push_out(&out);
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
        touchgest_frame(&mut self.tg, &frame, &self.tpen, &mut out);
        self.push_out(&out);
    }

    fn take(&mut self, record: Record) {
        match record {
            Record::Pen(p) => self.pen(p),
            Record::Touch(t) => self.touch(t),
            Record::Life(wire::LIFE_PAUSE) => {
                self.away = true;
                self.queue.push_back(self.event(InType::Sleep, 0.0, 0.0, 0));
            }
            Record::Life(wire::LIFE_RESUME) => {
                self.away = false;
                self.queue.push_back(self.event(InType::Wake, 0.0, 0.0, 0));
            }
            Record::Life(wire::LIFE_QUIT) => self.queue.push_back(self.event(InType::Quit, 0.0, 0.0, 0)),
            Record::Life(wire::LIFE_EXPOSED) => self.exposed = true,
            Record::Battery { percent, charging } => self.battery = Battery { percent, charging },
            // (keys: the side strip's and a keyboard's, once their codes are mapped)
            Record::Key { .. } | Record::Life(_) | Record::Other(_) => {}
        }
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
        // finger's wait for its partner) is decided by the recognizer's tick.
        if !self.touched && touchgest_busy(&self.tg) {
            let mut out = TgOut::default();
            touchgest_tick(&mut self.tg, now_ms(), &mut out);
            self.push_out(&out);
        }
        self.touched = false;
        if let Some(batch) = self.batch_hook {
            batch();
        }
    }

    pub(crate) fn poll(&mut self, ev: &mut InEvent, timeout_ms: i32) -> i32 {
        if self.queue.is_empty() && !self.ended {
            let mut fds = [
                libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.watch_fd, events: libc::POLLIN, revents: 0 },
            ];
            let n = if self.watch_fd >= 0 { 2 } else { 1 };
            // SAFETY: poll reads and writes the n entries of the array we own.
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), n as libc::nfds_t, timeout_ms) };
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
        self.tpen = TgPen::default();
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
        // pressure only while the tip is down; positions and the normalized ones
        assert_eq!((ev[0].pressure, ev[1].pressure, ev[4].pressure), (0.0, 0.25, 0.0));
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
    fn one_finger_taps_and_a_second_finger_takes_the_touch_away() {
        let (r, w) = pipe();
        let mut p = Pens { fd: r, w: 1920.0, h: 2560.0, ..Pens::default() };
        assert_eq!(p.open(), 0);
        let f = |id, x: f32| Finger { id, x, y: 500.0, major: 60.0, pressure: 0.5 };
        let touch = |action, fingers: Vec<Finger>| Record::Touch(Touch { action, index: 0, t_ns: 5_000_000, fingers });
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
