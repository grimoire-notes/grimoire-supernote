//! The input half: the shell's records (wire.rs) into the core's events.
//!
//! The shell forwards what the system gives it, every pen sample with its own time. Here each
//! becomes an InEvent in screen pixels, as the core's other platforms make them from their own
//! devices. The pen is complete (contact, hover, pressure, tilt, eraser end, two buttons). Touch
//! goes through the core's own recognizer (touchgest.rs), as on its other devices: each touch
//! record is a frame of the contacts down, and the recognizer answers with the one-finger stream,
//! the two-finger sessions (pinch, pan) and the gestures (two fingers down opens the Graph).

use crate::flash::PenNow;
use crate::penstats::PenStats;
use crate::wire::{self, Record};
use grimoire::hidkeys::{hidkeys_event, hidkeys_mods, hidkeys_name, hidkeys_pointer_mods, hidkeys_set_mods_held, HidKeys, HidKind, HidPress};
use grimoire::prelude::*;
use std::collections::VecDeque;

/// How many turns have the side strip's state written down at them (`Pens::at_turn`), as many as
/// screen.rs writes the whole pictures of.
const TURNS_TOLD: u32 = 8;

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
    /// the shell said the screen went away, or came back, since the display half last looked
    pub paused: bool,
    pub resumed: bool,
    pub battery: Battery,
    /// the side strip's keys so far (none of them is anything here: `take`), when the last came
    /// (now_ms, 0 for never), and how many turns had the strip's state written down (`at_turn`)
    pub strip_keys: u32,
    strip_at: u32,
    turns_told: u32,
    pub sample_hook: Option<fn(&mut InEvent)>,
    pub batch_hook: Option<fn()>,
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
            turn: None,
            hids: Vec::new(),
            keys_on: false,
            system_drew: false,
            pen_at: 0,
            touch_at: 0,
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
            touched: false,
            away: false,
            exposed: false,
            covered: false,
            paused: false,
            resumed: false,
            battery: Battery { percent: -1, charging: false },
            strip_keys: 0,
            strip_at: 0,
            turns_told: 0,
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
            e.key_mods |= self.pointer_mods(e.type_);
            self.queue.push_back(e);
        }
    }

    // ---- keyboards and controllers --------------------------------------------------------------

    /// The modifier keys held on the keyboards, for a pen or touch event (a modifier alone is no
    /// event: Shift held while New page is tapped opens its count pad).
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
    /// (a repeat, a modifier alone).
    fn key(&mut self, device: i32, type_: i32, code: i32, value: i32) {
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
        PenNow {
            touching: self.tpen.touching,
            near: self.tpen.prox && !self.tpen.touching,
            finger: self.fingers,
            quiet_ms: ago(self.pen_at),
            touch_ms: ago(self.tip_at),
        }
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
        if touching || p.action == wire::PEN_UP {
            self.tip_at = self.pen_at;
        }
        // (for the display half's notes on a stroke's first updates: screen.rs, `stroke_began`)
        if near && (!self.tpen.prox || before == 0 || self.pen_at.wrapping_sub(before) >= 1000) {
            self.near_since = self.pen_at;
        }
        if touching && !self.tpen.touching {
            self.stroke_start = Some(self.pen_at.wrapping_sub(self.near_since));
            // (the work pump reads during long work too: each down keeps its own time, the
            // newest 64 at most)
            if self.downs.len() >= 64 {
                self.downs.remove(0);
            }
            self.downs.push(self.pen_at);
        }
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
        let (lx, ly) = self.to_logical(p.x, p.y);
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
        e.pressure = if matches!(type_, InType::PenDown | InType::PenMove) { p.pressure.clamp(0.0, 1.0) } else { 0.0 };
        // A lean turns like a step on the screen does (the core's calib_tilt).
        (e.tilt_x, e.tilt_y) = match self.rot & 3 {
            1 => (-p.tilt_y, p.tilt_x),
            2 => (-p.tilt_x, -p.tilt_y),
            3 => (p.tilt_y, -p.tilt_x),
            _ => (p.tilt_x, p.tilt_y),
        };
        e.eraser = p.tool == wire::TOOL_ERASER;
        e.side_button = self.side;
        e.side_button2 = self.side2;
        e.key_mods |= self.pointer_mods(type_);
        // (the wire's pressure, before any clamp; the lean as the core gets it)
        self.stats.pen(p.action, e.eraser, p.pressure, e.tilt_x, e.tilt_y, self.pen_at);
        if let Some(hook) = self.sample_hook {
            hook(&mut e);
        }
        self.queue.push_back(e);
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
            }
            Record::Life(wire::LIFE_COVERED) => {
                if !self.away {
                    self.covered = true;
                    self.system_drew = true;
                }
            }
            Record::Battery { percent, charging } => self.battery = Battery { percent, charging },
            Record::Turn(quarters) => {
                // The core turns its screen when its settings say to follow the device.
                self.turn = Some(quarters as i32);
                let mut e = self.event(InType::Orientation, 0.0, 0.0, 0);
                e.value = quarters as i32;
                self.queue.push_back(e);
            }
            Record::Key { down, from, repeat, scan, device, .. } => {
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
                // shell), nothing here marks the slide up, and the record is kept through it.
                if from == wire::FROM_STRIP {
                    self.strip_key();
                } else if repeat == 0 && scan > 0 {
                    self.key(device, 1, scan, down as i32);
                }
            }
            Record::Hid { device, came, controller, vendor, product, name } => self.hid(device, came, controller, vendor, product, &name),
            Record::Hat { device, axis, value } => self.key(device, 3, 16 + (axis & 1) as i32, value as i32),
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
        self.tpen = TgPen::default();
        self.fingers = false;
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
        // Shift is held, never an event; the key under it carries it, and so does a pen that lands.
        send(w, &[
            key(4, 42, true),
            key(4, 30, true),
            Record::Key { down: true, from: wire::FROM_KEYBOARD, repeat: 1, code: 0, scan: 30, t_ns: 0, device: 4 },
            key(4, 30, false),
            Record::Pen(Pen { action: wire::PEN_DOWN, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 5.0, y: 5.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 }),
            key(4, 42, false),
        ]);
        let ev = drain(&mut p);
        assert_eq!(ev.iter().map(|e| e.type_).collect::<Vec<_>>(), vec![InType::Key, InType::KeyUp, InType::PenDown]);
        assert_eq!((ev[0].value, ev[0].key_mods, ev[0].gamepad), (30, KEYMOD_SHIFT as u32, false));
        assert_eq!(ev[0].hid_vendor, 0x05ac);
        assert_eq!(ev[2].key_mods, KEYMOD_SHIFT as u32);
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
        assert_eq!(p.hid_list(&mut list), 1);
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
            Some("pen: 20 strokes, 100 samples, pressure p10 0.100 p25 0.250 p50 0.500 p75 0.750 p90 0.900 max 1.000 (raw), tilt p10 4.5 p50 24.5 p90 44.5 deg; settle p50 190 ms after the pen lifted; 4 strokes of the eraser end left out")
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
