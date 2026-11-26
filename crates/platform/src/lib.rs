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
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};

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
    OUT_FD.store(c.output_fd, Relaxed);
    // SAFETY: getpid has no preconditions.
    BEAT_PID.store(unsafe { libc::getpid() }, Relaxed);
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

/// The heartbeat: the word "beat" to the shell at most this often (ms), from the main loop's every
/// round (input_poll), so the shell's watchdog can tell a hung core from a busy one. The Kindle's
/// launcher does the same with the file the core's main loop writes every 2 s (mainloop.rs,
/// heartbeat), which the core builds for the Kindle only.
const BEAT_EVERY_MS: u32 = 2000;
/// Long work beats from the work pump too, for up to this long after the main loop last went round
/// (the Kindle's pump_beat, mainloop.rs): a page that takes long to draw is not a hang, while a loop
/// that never comes back to the poll still is.
const BEAT_PUMP_MS: u32 = 120_000;

// When the main loop last polled and when the last beat went out (now_ms, 0 for never; both kept
// odd so a time is never 0), where the words go, and the one process that beats. Statics, not the
// State: the pump beats while a platform call holds the State's borrow.
static LOOP_MS: AtomicU32 = AtomicU32::new(0);
static BEAT_MS: AtomicU32 = AtomicU32::new(0);
static OUT_FD: AtomicI32 = AtomicI32::new(-1);
static BEAT_PID: AtomicI32 = AtomicI32::new(0);

/// A beat, if one is due: from the pump only while the main loop went round lately. Never from a
/// forked child (a child's descriptor of that number is a file of its own, if any): the core's pump
/// runs only in the process that set it (util.rs, work_pump), and the pid is checked here as well.
fn beat(from_pump: bool) {
    beat_at(now_ms(), from_pump);
}

fn beat_at(now: u32, from_pump: bool) {
    let last = BEAT_MS.load(Relaxed);
    if last != 0 && now.wrapping_sub(last) <= BEAT_EVERY_MS {
        return;
    }
    if from_pump {
        let looped = LOOP_MS.load(Relaxed);
        if looped == 0 || now.wrapping_sub(looped) >= BEAT_PUMP_MS {
            return;
        }
    }
    // SAFETY: getpid has no preconditions.
    if unsafe { libc::getpid() } != BEAT_PID.load(Relaxed) {
        return;
    }
    BEAT_MS.store(now | 1, Relaxed);
    say(OUT_FD.load(Relaxed), "beat");
}

/// The work pump (util.rs): the core calls it in the middle of long work, so the shell's pipe is
/// read even while a page is drawn. A borrow already held (the pump reached from inside a platform
/// call) means that call is reading anyway. The heartbeat goes on either way: that work is moving.
fn pump() {
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.pens.read();
        }
    });
    beat(true);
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
        // Only the main loop polls (mainloop.rs): this is its round, for the heartbeat.
        LOOP_MS.store(now_ms() | 1, Relaxed);
        beat(false);
        let (got, flash, fd) = with(|s| {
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
    // The system owns the panel and input while the app is paused (its own sleep picture, another
    // app) and gives them back at the resume: there is nothing to hand over or take back, so both
    // ways succeed. (Sleep screen "the Supernote's own screensaver" then draws nothing at the sleep
    // and goes on at the wake, where a refusal made the core leave at every pause.)
    fn sys_kindle_ui(&self, _run: bool) -> bool {
        true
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What came out of the pipe's read end since the last look.
    fn drain(fd: i32) -> String {
        let mut buf = [0u8; 256];
        // SAFETY: a read into a buffer we own, on a non-blocking pipe this test made.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        String::from_utf8_lossy(&buf[..n.max(0) as usize]).into_owned()
    }

    #[test]
    fn the_beat_goes_out_every_two_seconds_and_from_the_pump_only_after_a_recent_round() {
        let mut fds = [0; 2];
        // SAFETY: pipe fills the two descriptors; fcntl sets the read end non-blocking.
        unsafe {
            assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
            libc::fcntl(fds[0], libc::F_SETFL, libc::fcntl(fds[0], libc::F_GETFL) | libc::O_NONBLOCK);
        }
        OUT_FD.store(fds[1], Relaxed);
        // SAFETY: getpid has no preconditions.
        let pid = unsafe { libc::getpid() };
        BEAT_PID.store(pid, Relaxed);
        LOOP_MS.store(0, Relaxed);
        BEAT_MS.store(0, Relaxed);
        let t = 1_000_001u32;
        // Before the main loop has gone round, the pump does not beat; the loop's first round does.
        beat_at(t, true);
        assert_eq!(drain(fds[0]), "");
        LOOP_MS.store(t, Relaxed);
        beat_at(t, false);
        assert_eq!(drain(fds[0]), "@beat\n");
        // At most one every 2 s, from either side.
        beat_at(t + 500, false);
        beat_at(t + 2000, true);
        assert_eq!(drain(fds[0]), "");
        beat_at(t + 2001, true);
        assert_eq!(drain(fds[0]), "@beat\n");
        // Long work keeps beating for up to 120 s after the loop's last round, then stops; the loop's
        // own round still beats.
        beat_at(t + 119_999, true);
        assert_eq!(drain(fds[0]), "@beat\n");
        beat_at(t + 125_000, true);
        assert_eq!(drain(fds[0]), "");
        beat_at(t + 125_000, false);
        assert_eq!(drain(fds[0]), "@beat\n");
        // Another process (a forked child) never beats, whatever is due.
        BEAT_PID.store(pid.wrapping_add(1), Relaxed);
        beat_at(t + 200_000, false);
        assert_eq!(drain(fds[0]), "");
        // The clock's wrap is no gap.
        BEAT_PID.store(pid, Relaxed);
        BEAT_MS.store(u32::MAX - 999, Relaxed);
        beat_at(500, false);
        assert_eq!(drain(fds[0]), "");
        beat_at(1100, false);
        assert_eq!(drain(fds[0]), "@beat\n");
        OUT_FD.store(-1, Relaxed);
        // SAFETY: closing the two descriptors this test opened.
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
    }

    #[test]
    fn handing_the_panel_to_the_system_and_back_always_succeeds() {
        // Sleep screen mode 2 (the system's own sleep picture) must not make the core leave (G04).
        assert!(TABLET.sys_kindle_ui(true));
        assert!(TABLET.sys_kindle_ui(false));
    }
}
