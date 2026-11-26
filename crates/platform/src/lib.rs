//! The tablet's platform for Grimoire's core: an implementation of `grimoire::platform::Platform`
//! (the core's external-platform build), in two halves. screen.rs shows the core's screen through
//! the e-ink driver, or through the shell where the driver is not ours to use. pens.rs turns the
//! shell's input records (wire.rs) into the core's events.
//!
//! Between the two, flash.rs times the firmware's flash: the display half wants one after a Full,
//! a Clean, a large Ui and a repaint (screen.rs, note 5), and the word goes to the shell from the
//! main loop once the burst is over and the pen is out of the way, and once more when live ink met
//! it all the same. The shell calls the firmware at once on the word. penstats.rs writes the owner's
//! pen pressure, lean and settle times into the log at his pauses.
//!
//! The program that links this (crates/grimoire-tablet) calls `configure`, registers `TABLET` with
//! the core and runs the core's main loop. All state is the main thread's, as the core's own is.

pub mod wire;

mod flash;
mod pens;
mod penstats;
mod screen;

use grimoire::platform::Platform;
use grimoire::prelude::*;
use grimoire::util::qlog_str;
use std::cell::RefCell;
use std::io::Write;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering::Relaxed};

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
    /// when the firmware's flash is asked for (flash.rs)
    flashes: flash::Flashes,
    output_fd: i32,
    /// when the shell was last told the panel changed (now_ms), 0 for never
    told_changed: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        screen: screen::Screen::default(),
        pens: pens::Pens::default(),
        flashes: flash::Flashes::default(),
        output_fd: -1,
        told_changed: 0,
    });
}

/// The shell is told that the panel changed at most this often (ms). It brings its own layer up
/// to date some time after the last such word (wire.rs has no say here: these are the few words
/// that go the other way).
const CHANGED_EVERY_MS: u32 = 150;

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// What the shell's records said of the panel since the display half last looked, passed on to it
/// and to the flashes: the screen went away or is back (screen.rs, note 8), the system may have
/// drawn anywhere.
fn panel_news(s: &mut State) {
    if std::mem::take(&mut s.pens.paused) {
        s.screen.slept();
        s.flashes.slept();
    }
    if std::mem::take(&mut s.pens.resumed) {
        s.screen.woke();
        s.flashes.woke();
    }
    if std::mem::take(&mut s.pens.system_drew) {
        s.screen.stale_all();
        s.flashes.stale_all();
    }
}

/// The flash's round (flash.rs): the word to the shell when it is due, and what the flashes and the
/// pen's summary want in the log. Never while the panel is someone else's: a sleep forgets the flash.
fn flash_round(s: &mut State) {
    let now = now_ms();
    if !s.pens.away && s.screen.driver() {
        let pen = s.pens.pen_now(now);
        let waking = s.screen.waking();
        if s.flashes.poll(now, &pen, waking) {
            say(s.output_fd, "flash");
        }
    }
    for line in s.flashes.notes.drain(..) {
        qlog_str(&line);
    }
    if let Some(line) = s.pens.stats.line_due(now) {
        qlog_str(&line);
    }
}

/// How long the loop may wait for input before `flash_round` is owed a look (ms): a flash held for
/// the pen goes out on time, and the pen's summary at its pause, also when nothing comes.
fn flash_wake_in(s: &mut State) -> Option<u32> {
    let now = now_ms();
    let flash = if !s.pens.away && s.screen.driver() {
        let pen = s.pens.pen_now(now);
        let waking = s.screen.waking();
        s.flashes.wake_in(now, &pen, waking)
    } else {
        None
    };
    match (flash, s.pens.stats.wake_in(now)) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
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
    MAIN_PID.store(unsafe { libc::getpid() }, Relaxed);
}

/// The process that called `configure`: the only one that says words to the shell.
static MAIN_PID: AtomicI32 = AtomicI32::new(0);

/// A word to the shell: one line on the output descriptor, "@" first so nothing else that might
/// reach that stream is taken for one.
///
/// Only from the process that configured: the shell's pipe is a number above 2 (grimoire-tablet,
/// move_pipes), which the background children close (bgjob.rs, child_setup), so in a child that
/// number may be a file of its own. And only while the shell still reads (`reader_gone`): the core
/// dies of SIGPIPE on a write to a pipe nobody reads (mainloop.rs puts it back to the default), and
/// a shell that is gone has closed the input pipe too, so the core is about to read that end, save
/// and leave.
fn say(fd: i32, line: &str) {
    // (a lost word only loses a hint to the shell)
    let _ = write_word(fd, line);
}

/// `say`'s write, and whether the word went out whole.
fn write_word(fd: i32, line: &str) -> bool {
    // SAFETY: getpid has no preconditions.
    if fd < 0 || unsafe { libc::getpid() } != MAIN_PID.load(Relaxed) || reader_gone(fd) {
        return false;
    }
    let text = format!("@{line}\n");
    // SAFETY: write reads the bytes we own.
    let n = unsafe { libc::write(fd, text.as_ptr() as *const libc::c_void, text.len()) };
    n == text.len() as isize
}

/// Whether the read end of the pipe `fd` writes to is closed, asked without waiting: Linux reports
/// POLLERR on such a write end, macOS POLLHUP. A full pipe reports neither, and a word to it waits
/// for the shell as before.
fn reader_gone(fd: i32) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLOUT, revents: 0 };
    // SAFETY: poll reads and fills the one pollfd we own, with no wait.
    let n = unsafe { libc::poll(&mut p, 1, 0) };
    n == 1 && p.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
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

// When the main loop last polled and when the last beat went out (a time of now_ms, or NEVER), and
// where the words go. Statics, not the State: the pump beats while a platform call holds the
// State's borrow.
static LOOP_MS: AtomicU64 = AtomicU64::new(NEVER);
static BEAT_MS: AtomicU64 = AtomicU64::new(NEVER);
static OUT_FD: AtomicI32 = AtomicI32::new(-1);

/// No time of now_ms (a u32), so every time of the clock, 0 too, is one.
const NEVER: u64 = u64::MAX;

/// Milliseconds from `then` (a time of now_ms, or NEVER) to `now`, over the clock's wrap; None for
/// never.
fn since(then: u64, now: u32) -> Option<u32> {
    (then != NEVER).then(|| now.wrapping_sub(then as u32))
}

/// A beat, if one is due: from the pump only while the main loop went round lately. Never from a
/// forked child: the core's pump runs only in the process that set it (util.rs, work_pump), and
/// `say` speaks only for the process that configured.
fn beat(from_pump: bool) {
    beat_at(now_ms(), from_pump);
}

fn beat_at(now: u32, from_pump: bool) {
    if since(BEAT_MS.load(Relaxed), now).is_some_and(|ms| ms <= BEAT_EVERY_MS) {
        return;
    }
    if from_pump && !since(LOOP_MS.load(Relaxed), now).is_some_and(|ms| ms < BEAT_PUMP_MS) {
        return;
    }
    BEAT_MS.store(now as u64, Relaxed);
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
            let now = now_ms();
            if !away {
                if mode == RefreshMode::Fast {
                    // (live ink, as the flash's window counts it; never the keep-awake, which is
                    // not presented: screen.rs, note 7)
                    if s.screen.driver() {
                        s.flashes.writing(now, false);
                    }
                    s.pens.stats.inked(r);
                } else {
                    s.pens.stats.presented(r, mode == RefreshMode::Full, now);
                }
            }
            // The flash is wanted now and said from the loop, when the pen lets it (flash.rs).
            let word = match word {
                screen::Word::Flash => {
                    s.flashes.want(now);
                    screen::Word::None
                }
                w => w,
            };
            for line in s.flashes.notes.drain(..) {
                qlog_str(&line);
            }
            // Through the driver the shell sees nothing of this: say that the picture moved on, so
            // its own layer can follow (a system redraw shows that layer, whatever it holds).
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
            // (wanted above: flash_round says it)
            screen::Word::Flash => {}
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
        // Only the main loop polls (mainloop.rs): this is its round, for the heartbeat.
        let now = now_ms();
        LOOP_MS.store(now as u64, Relaxed);
        beat_at(now, false);
        with(|s| {
            // What the work pump read during long work goes to the display half first: a large
            // fast frame still owed is not asked for again from planes the system has drawn on.
            panel_news(s);
            if !s.pens.away {
                s.screen.settle_owed();
            }
            // While the pen has said anything lately the driver is kept awake, so the wait is cut
            // into pieces of the keep-awake's length (a wait for ever too: it ends at an event).
            // A flash held for the pen cuts it too, at when it may go (`flash_wake_in`).
            let mut left = timeout_ms;
            let got = loop {
                let warm = s.pens.warm_wanted() && !s.pens.away && s.screen.driver();
                let mut piece = if !warm {
                    left
                } else if left < 0 {
                    screen::WARM_EVERY_MS as i32
                } else {
                    left.min(screen::WARM_EVERY_MS as i32)
                };
                if let Some(ms) = flash_wake_in(s) {
                    let ms = ms.min(i32::MAX as u32) as i32;
                    piece = if piece < 0 { ms } else { piece.min(ms) };
                }
                let asked = std::time::Instant::now();
                let got = s.pens.poll(ev, piece);
                // (back before its time with nothing: the core's watched descriptor, or records that
                // are no event; input.rs: the poll returns 0 early then)
                let early = got == 0 && piece > 0 && (asked.elapsed().as_millis() as i64) + 1 < piece as i64;
                if let Some(near_ms) = s.pens.take_stroke_start() {
                    s.screen.stroke_began(near_ms);
                }
                for at in s.pens.take_downs() {
                    s.flashes.writing(at, true);
                }
                // (never while the panel is someone else's: the whole picture is drawn again after)
                if !s.pens.away {
                    if s.pens.warm_wanted() {
                        s.screen.keep_warm();
                    } else {
                        s.screen.warm_rest();
                    }
                }
                flash_round(s);
                // (a piece that was the whole wait ends it, whatever came)
                if got != 0 || piece == left || left == 0 || early {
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
            if s.pens.exposed {
                // Something of the system's was over the app and is gone: the picture again, and a
                // flash for what the system's own drawing left under it. Not after a wake, until
                // the core's own two redraws have gone out: they are that repaint, and a third
                // whole picture between them would meet one of them on its way (screen.rs, notes
                // 6 and 8).
                s.pens.exposed = false;
                if !s.pens.away && !s.screen.waking() && s.screen.repaint() {
                    s.flashes.want(now_ms());
                }
            }
            flash_round(s);
            got
        })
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

    /// The tests that set the statics (where words go, the configured process, the times) take turns.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A pipe whose read end does not wait: (read end, write end).
    fn pipe() -> (i32, i32) {
        let mut fds = [0; 2];
        // SAFETY: pipe fills the two descriptors; fcntl sets the read end non-blocking.
        unsafe {
            assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
            libc::fcntl(fds[0], libc::F_SETFL, libc::fcntl(fds[0], libc::F_GETFL) | libc::O_NONBLOCK);
        }
        (fds[0], fds[1])
    }

    /// What came out of the pipe's read end since the last look.
    fn drain(fd: i32) -> String {
        let mut buf = [0u8; 256];
        // SAFETY: a read into a buffer we own, on a non-blocking pipe this test made.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        String::from_utf8_lossy(&buf[..n.max(0) as usize]).into_owned()
    }

    fn close(fd: i32) {
        // SAFETY: closing a descriptor this test opened.
        unsafe { libc::close(fd) };
    }

    #[test]
    fn the_beat_goes_out_every_two_seconds_and_from_the_pump_only_after_a_recent_round() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (r, w) = pipe();
        OUT_FD.store(w, Relaxed);
        // SAFETY: getpid has no preconditions.
        MAIN_PID.store(unsafe { libc::getpid() }, Relaxed);
        LOOP_MS.store(NEVER, Relaxed);
        BEAT_MS.store(NEVER, Relaxed);
        // An even time: a time is kept as it is, so the same millisecond is no gap.
        let t = 1_000_000u32;
        // Before the main loop has gone round, the pump does not beat; the loop's first round does,
        // once, however often the loop and the pump come by in that millisecond.
        beat_at(t, true);
        assert_eq!(drain(r), "");
        LOOP_MS.store(t as u64, Relaxed);
        beat_at(t, false);
        beat_at(t, false);
        beat_at(t, true);
        assert_eq!(drain(r), "@beat\n");
        // At most one every 2 s, from either side.
        beat_at(t + 500, false);
        beat_at(t + 2000, true);
        assert_eq!(drain(r), "");
        beat_at(t + 2001, true);
        assert_eq!(drain(r), "@beat\n");
        // The pump in the same millisecond as the loop's round beats when one is due.
        let round = t + 4002;
        LOOP_MS.store(round as u64, Relaxed);
        beat_at(round, true);
        assert_eq!(drain(r), "@beat\n");
        // Long work keeps beating for up to 120 s after the loop's last round, then stops; the loop's
        // own round still beats.
        beat_at(round + 119_999, true);
        assert_eq!(drain(r), "@beat\n");
        beat_at(round + 125_000, true);
        assert_eq!(drain(r), "");
        beat_at(round + 125_000, false);
        assert_eq!(drain(r), "@beat\n");
        // 0 is a time like any other, not "never".
        BEAT_MS.store(0, Relaxed);
        beat_at(0, false);
        beat_at(2000, false);
        assert_eq!(drain(r), "");
        beat_at(2001, false);
        assert_eq!(drain(r), "@beat\n");
        // The clock's wrap is no gap.
        BEAT_MS.store((u32::MAX - 999) as u64, Relaxed);
        beat_at(500, false);
        assert_eq!(drain(r), "");
        beat_at(1100, false);
        assert_eq!(drain(r), "@beat\n");
        OUT_FD.store(-1, Relaxed);
        close(r);
        close(w);
    }

    #[test]
    fn words_go_out_only_from_the_configured_process_and_only_while_the_shell_reads() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (r, w) = pipe();
        // SAFETY: getpid has no preconditions.
        let pid = unsafe { libc::getpid() };
        MAIN_PID.store(pid, Relaxed);
        assert!(write_word(w, "ready 1404 1872"));
        assert_eq!(drain(r), "@ready 1404 1872\n");
        // Another process (a forked child, where that number is a file of its own) says nothing.
        MAIN_PID.store(pid.wrapping_add(1), Relaxed);
        assert!(!write_word(w, "damage 0 0 8 8"));
        assert_eq!(drain(r), "");
        MAIN_PID.store(pid, Relaxed);
        // Once the shell has closed its end, no word is written at all: no SIGPIPE in the middle of
        // a save, before the core reads the end of its input.
        assert!(!reader_gone(w));
        close(r);
        assert!(reader_gone(w));
        assert!(!write_word(w, "beat"));
        close(w);
    }

    #[test]
    fn handing_the_panel_to_the_system_and_back_always_succeeds() {
        // Sleep screen mode 2 (the system's own sleep picture) must not make the core leave (G04).
        assert!(TABLET.sys_kindle_ui(true));
        assert!(TABLET.sys_kindle_ui(false));
    }
}
