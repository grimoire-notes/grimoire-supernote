//! The tablet's platform for Grimoire's core: an implementation of `grimoire::platform::Platform`
//! (the core's external-platform build), in two halves. screen.rs shows the core's screen through
//! the e-ink driver, or through the shell where the driver is not ours to use. pens.rs turns the
//! shell's input records (wire.rs) into the core's events.
//!
//! The program that links this (crates/grimoire-tablet) calls `configure`, registers `TABLET` with
//! the core and runs the core's main loop. All state is the main thread's, as the core's own is.

pub mod wire;

mod pens;
mod screen;

use grimoire::platform::Platform;
use grimoire::prelude::*;
use std::cell::RefCell;
use std::io::Write;

/// What the shell tells the program at its start.
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// The app's rectangle of the panel, in the driver's pixels.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub dpi: f32,
    /// The firmware's build name: the e-ink core picks its plane by it.
    pub firmware: String,
    /// A file both processes map for the screen (the shell's layer paints from it), if any.
    pub screen_file: Option<String>,
    /// Where the shell's records come from, and where the few words to the shell go.
    pub input_fd: i32,
    pub output_fd: i32,
}

struct State {
    screen: screen::Screen,
    pens: pens::Pens,
    output_fd: i32,
    /// when the shell was last told the panel changed (now_ms), 0 for never
    told_changed: u32,
}

thread_local! {
    static STATE: RefCell<State> =
        RefCell::new(State { screen: screen::Screen::default(), pens: pens::Pens::default(), output_fd: -1, told_changed: 0 });
}

/// The shell is told that the panel changed at most this often (ms). It brings its own layer up
/// to date some time after the last such word (wire.rs has no say here: these are the few words
/// that go the other way).
const CHANGED_EVERY_MS: u32 = 150;

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// What the shell's records said of the panel since the display half last looked, passed on to it:
/// the screen went away or is back (screen.rs, note 8), the system may have drawn anywhere.
fn panel_news(s: &mut State) {
    if std::mem::take(&mut s.pens.paused) {
        s.screen.slept();
    }
    if std::mem::take(&mut s.pens.resumed) {
        s.screen.woke();
    }
    if std::mem::take(&mut s.pens.system_drew) {
        s.screen.stale_all();
    }
}

/// Before the core starts: where the panel, the shell's records and the shared screen are.
pub fn configure(c: Config) {
    with(|s| {
        s.screen.x = c.x;
        s.screen.y = c.y;
        s.screen.w = c.w;
        s.screen.h = c.h;
        s.screen.dpi = if c.dpi > 0.0 { c.dpi } else { 300.0 };
        s.screen.firmware = c.firmware;
        s.screen.screen_file = c.screen_file;
        s.pens.fd = c.input_fd;
        s.pens.dpi = if c.dpi > 0.0 { c.dpi } else { 300.0 };
        s.pens.w = c.w.max(1) as f32;
        s.pens.h = c.h.max(1) as f32;
        s.output_fd = c.output_fd;
    });
}

/// A word to the shell: one line on the output descriptor, "@" first so nothing else that might
/// reach that stream is taken for one.
fn say(fd: i32, line: &str) {
    if fd < 0 {
        return;
    }
    let text = format!("@{line}\n");
    // SAFETY: write reads the bytes we own; a failed or short write only loses a hint to the shell.
    unsafe { libc::write(fd, text.as_ptr() as *const libc::c_void, text.len()) };
}

/// The work pump (util.rs): the core calls it in the middle of long work, so the shell's pipe is
/// read even while a page is drawn. A borrow already held (the pump reached from inside a platform
/// call) means that call is reading anyway.
fn pump() {
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.pens.read();
        }
    });
}

/// The tablet. A unit type: its state is the main thread's (`configure`).
pub struct Tablet;

pub static TABLET: Tablet = Tablet;

impl Platform for Tablet {
    fn display_open(&self, w: &mut i32, h: &mut i32, dpi: &mut f32) -> i32 {
        let (status, fd) = with(|s| (s.screen.open(w, h, dpi), s.output_fd));
        if status == 0 {
            say(fd, &format!("ready {} {}", *w, *h));
        }
        status
    }
    fn display_present(&self, screen: &Canvas, r: Rect, mode: RefreshMode) {
        let (word, fd, changed) = with(|s| {
            let away = s.pens.away;
            panel_news(s);
            let word = s.screen.present(screen, r, mode, away);
            // Through the driver the shell sees nothing of this: say that the picture moved on, so
            // its own layer can follow (a system redraw shows that layer, whatever it holds).
            let now = now_ms();
            let changed = s.screen.driver() && !away && (s.told_changed == 0 || now.wrapping_sub(s.told_changed) >= CHANGED_EVERY_MS);
            if changed {
                s.told_changed = now | 1;
            }
            (word, s.output_fd, changed)
        });
        if changed {
            say(fd, "changed");
        }
        match word {
            screen::Word::None => {}
            screen::Word::Damage(d) => say(fd, &format!("damage {} {} {} {}", d.x, d.y, d.w, d.h)),
            screen::Word::Refresh => say(fd, "refresh"),
            screen::Word::Flash => say(fd, "flash"),
        }
    }
    fn display_set_orientation(&self, quarter_turns: i32, w: &mut i32, h: &mut i32) {
        // The panel and the shell's window stay upright; the core's screen is turned onto them.
        (*w, *h) = with(|s| s.screen.set_rotation(quarter_turns));
    }
    fn display_set_invert(&self, on: bool) {
        with(|s| s.screen.set_invert(on));
    }
    fn display_pen_mode(&self, on: bool) {
        with(|s| s.screen.set_pen_mode(on));
    }
    fn display_live_ink(&self, _on: bool) {}
    // The panel cannot be read back (the driver's planes are scratch the system writes too), so
    // nothing here can tell what another process drew. The shell repaints the core's screen
    // whenever the system redraws, which is the same guard from the other side.
    fn display_band_overwritten(&self, _screen: &Canvas, _band: Rect, _skip: Rect) -> bool {
        false
    }
    fn display_find_overwrite(&self, _screen: &Canvas, _skip: Rect, where_: &mut Rect) -> bool {
        *where_ = RECT_EMPTY;
        false
    }
    fn display_skip_overlay(&self, _r: Rect) {}
    fn display_skip_status(&self, _r: Rect) {}
    fn display_pen_mode_on(&self) -> bool {
        with(|s| s.screen.pen_mode())
    }
    fn display_broken(&self) -> bool {
        with(|s| s.screen.broken())
    }
    fn display_wait(&self) {}
    // A large fast frame may still be on its way to the panel (screen.rs, fast_busy): the core's
    // whole-screen previews wait for it. (display_last_fast_waiting stays the trait's false: its
    // one use, the fast stroke trail's pace, is as it was checked on the tablet.)
    fn display_fast_busy(&self) -> bool {
        with(|s| !s.pens.away && s.screen.fast_busy())
    }
    fn display_close(&self) {
        with(|s| s.screen.close());
    }

    fn input_open(&self, _screen_w: i32, _screen_h: i32, _dpi: f32, _pen: Option<&InputCalib>, _touch: Option<&InputCalib>) -> i32 {
        let status = with(|s| s.pens.open());
        if status == 0 {
            work_pump_set(Some(pump));
        }
        status
    }
    // The system hands over screen pixels: there is nothing to calibrate.
    fn input_set_calib(&self, _pen: Option<&InputCalib>, _touch: Option<&InputCalib>) {}
    fn input_default_calib(&self, _pen: Option<&mut InputCalib>, _touch: Option<&mut InputCalib>) {}
    fn input_caps(&self) -> InputCaps {
        // How the tablet is held comes from the shell's sensor, once it has said anything.
        let turn = with(|s| s.pens.turn);
        InputCaps {
            pen_button2: true,
            has_pen: true,
            has_pressure: true,
            has_tilt: true,
            has_touch: true,
            has_power: false,
            has_orientation: turn.is_some(),
            orientation: turn.unwrap_or(0),
            pen_name: FixedStr::from_str("pen"),
            touch_name: FixedStr::from_str("touch"),
            touch_slots: 10,
        }
    }
    fn input_poll(&self, ev: &mut InEvent, timeout_ms: i32) -> i32 {
        let (got, flash, fd) = with(|s| {
            // What the work pump read during long work goes to the display half first: a large
            // fast frame still owed is not asked for again from planes the system has drawn on.
            panel_news(s);
            if !s.pens.away {
                s.screen.settle_owed();
            }
            // While the pen has said anything lately the driver is kept awake, so the wait is cut
            // into pieces of the keep-awake's length (a wait for ever too: it ends at an event).
            let mut left = timeout_ms;
            let got = loop {
                let warm = s.pens.warm_wanted() && !s.pens.away && s.screen.driver();
                let piece = if !warm {
                    left
                } else if left < 0 {
                    screen::WARM_EVERY_MS as i32
                } else {
                    left.min(screen::WARM_EVERY_MS as i32)
                };
                let got = s.pens.poll(ev, piece);
                if let Some(near_ms) = s.pens.take_stroke_start() {
                    s.screen.stroke_began(near_ms);
                }
                // (never while the panel is someone else's: the whole picture is drawn again after)
                if !s.pens.away {
                    if s.pens.warm_wanted() {
                        s.screen.keep_warm();
                    } else {
                        s.screen.warm_rest();
                    }
                }
                if got != 0 || !warm || left == 0 {
                    break got;
                }
                if left > 0 {
                    left -= piece;
                    if left <= 0 {
                        break got;
                    }
                }
            };
            panel_news(s);
            let mut flash = false;
            if s.pens.exposed {
                // Something of the system's was over the app and is gone: the picture again, and a
                // flash for what the system's own drawing left under it. Not after a wake, until
                // the core's own two redraws have gone out: they are that repaint, and a third
                // whole picture between them would meet one of them on its way (screen.rs, notes
                // 6 and 8).
                s.pens.exposed = false;
                if !s.pens.away && !s.screen.waking() {
                    flash = s.screen.repaint();
                }
            }
            (got, flash, s.output_fd)
        });
        if flash {
            say(fd, "flash");
        }
        got
    }
    fn input_watch_fd(&self, fd: i32) {
        with(|s| s.pens.watch_fd = fd);
    }
    fn input_shortcuts_enable(&self, enabled: bool) {
        with(|s| s.pens.set_keys_on(enabled));
    }
    fn input_hids(&self, out: &mut [InputHid]) -> i32 {
        with(|s| s.pens.hid_list(out))
    }
    fn input_set_orientation(&self, quarter_turns: i32) {
        with(|s| s.pens.rot = quarter_turns & 3);
    }
    fn input_logical_to_panel(&self, lx: f32, ly: f32, px: &mut f32, py: &mut f32) {
        (*px, *py) = with(|s| s.pens.to_panel(lx, ly));
    }
    // The shell hands over every event while the app is in front: there is nothing to take or give
    // back. Taking it "back" after a wake still drops what was half read before the sleep.
    fn input_set_grab(&self, grab: bool) -> bool {
        if grab {
            with(|s| s.pens.reset());
        }
        true
    }
    fn input_hover_hook(&self, _f: Option<fn(f32, f32)>) {}
    fn input_sample_hook(&self, sample: Option<fn(&mut InEvent)>, batch: Option<fn()>) {
        with(|s| {
            s.pens.sample_hook = sample;
            s.pens.batch_hook = batch;
        });
    }
    fn input_touch_context(&self, v: TgView) {
        with(|s| s.pens.set_view(v));
    }
    fn input_touch_trace(&self, _path: Option<&str>) {}
    fn input_raw_pen(&self, _out: &mut LiveRawMap) -> bool {
        false
    }
    fn input_forget_signal_pipe(&self) {}
    fn input_close(&self) {
        work_pump_set(None);
        with(|s| s.pens.close());
    }

    // No front light on this hardware.
    fn light_available(&self) -> bool {
        false
    }
    fn light_refresh(&self) {}
    fn light_get(&self, intensity: &mut i32, warmth: &mut i32) {
        *intensity = -1;
        *warmth = -1;
    }
    fn light_set_intensity(&self, _level: i32) {}
    fn light_set_warmth(&self, _level: i32) {}
    fn light_warmth(&self) -> i32 {
        -1
    }
    // Sleep is the system's: it sleeps and wakes by itself, and the shell says when (wire.rs, LIFE).
    fn sys_request_sleep(&self) {}
    fn sys_powerd_state(&self, _out: &mut String, _cap: usize) -> i32 {
        -1
    }
    fn sys_kindle_ui(&self, _run: bool) -> bool {
        false
    }
    // "Sleep after: never": the system sleeps by its own clock, and the shell can ask it not to
    // while the app is in front. (Sending the tablet to sleep is not an app's to do: sys_request_sleep.)
    fn sys_prevent_sleep(&self, prevent: bool) {
        say(with(|s| s.output_fd), if prevent { "awake 1" } else { "awake 0" });
    }
    fn sys_activity(&self) {}
    fn sys_battery(&self) -> Battery {
        with(|s| s.pens.battery)
    }
    fn sys_battery_reap(&self) {}
    fn sys_wall_clock(&self) -> i64 {
        wall_time()
    }
    // The system joins networks, pairs keyboards and controllers and installs apps here, KOReader is
    // not this app's host, and the pen and the fingers arrive as screen pixels: Settings has no
    // row or button for any of the five.
    fn sys_services(&self) -> Services {
        Services { wifi: false, pairing: false, updates: false, koreader: false, calibration: false }
    }
    // What the core's texts say in place of "Kindle".
    fn sys_device_name(&self) -> &'static str {
        "Supernote"
    }
}

/// Flushes what the process wrote to its standard error (the core's log lines), before it leaves.
pub fn flush_log() {
    let _ = std::io::stderr().flush();
}
