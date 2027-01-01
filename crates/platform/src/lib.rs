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
//! redrawn.rs has the picture drawn again after Android drew the shell's window by itself, and after
//! the system's window over the app is gone.
//!
//! The core's settle after writing with Ink edges at Solid asks what of its rect the panel shows
//! at another level than its screen holds (display_settle_area): screen.rs answers from its record
//! of what it told the panel, in strips with the pens read between them (`settle_with`).
//!
//! lab.rs holds the display lab's settings (the shell's "Grimoire Lab" screen): how live ink goes
//! and its flags, whether a clean is a region update of the driver's or the firmware's flash
//! (`clean_due`), and a tone on the grays. How the pens' strokes are drawn (Smooth or Solid) is the
//! core's own Ink edges setting since 0.33. The shell names them at the start (GRIMOIRE_LAB) and at
//! every resume (wire.rs, LAB).
//!
//! Settings > Updates checks the port's releases (RELEASE_FEED, through the core's fetcher, which is
//! crates/fetch here), and its Open is the word "open" to the shell, which starts the system's browser
//! on one of the port's own release pages (RELEASE_PAGES, `sys_open_link`), where the shell said that
//! there is one (Config::links at the start, the LINKS record at every resume since).
//!
//! The program that links this (crates/grimoire-tablet) calls `configure`, registers `TABLET` with
//! the core and runs the core's main loop. All state is the main thread's, as the core's own is.

pub mod lab;
pub mod wire;

mod flash;
mod hand;
mod pens;
mod penstats;
mod redrawn;
mod screen;
mod trace;

/// The tip's raw pressure as the core is given it (pens.rs): also what an imported stroke's pressure goes
/// through (crates/noteimport), so a stroke written with the tablet's own notes app comes in as Grimoire's own.
pub use pens::pressure_fit;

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
    /// The display lab's numbers as the shell keeps them (GRIMOIRE_LAB, lab.rs), if it named any.
    pub lab: Option<String>,
    /// The system has an app that opens https links, a browser (GRIMOIRE_LINKS=1): Settings > Updates'
    /// Open hands it the release's page (`sys_open_link`). Without one the core shows the page's address
    /// and its QR code instead.
    pub links: bool,
}

struct State {
    screen: screen::Screen,
    pens: pens::Pens,
    /// when the firmware's flash is asked for (flash.rs)
    flashes: flash::Flashes,
    /// the picture owed after the system's window went, or Android drew the shell's by itself (redrawn.rs)
    redrawn: redrawn::Redrawn,
    output_fd: i32,
    /// region cleans in a row the driver's queue would not take (`clean_due`)
    clean_busy: u8,
    /// the system opens https links (Config::links)
    links: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        screen: screen::Screen::default(),
        pens: pens::Pens::default(),
        flashes: flash::Flashes::default(),
        redrawn: redrawn::Redrawn::default(),
        output_fd: -1,
        clean_busy: 0,
        links: false,
    });
}

/// A region clean the driver's queue would not take is due again at the gate's next opening this
/// many times in a row at most (`clean_due`); then its area waits for the next clean the core asks for.
const CLEAN_BUSY_AGAIN: u8 = 3;

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// What the shell's records said of the panel since the display half last looked, passed on to it
/// and to the flashes: the screen went away or is back (screen.rs, note 8), the system may have
/// drawn anywhere (a resume), something of the system's is over the app (`covered`).
///
/// The last holds until the shell says it is gone: the system's window may draw again at any
/// moment while it is there, so at every look the display half forgets what it knew of the panel
/// (a whole gray picture sent meanwhile included) and the flashes let a repair go. Only what the
/// system did draw counts: the side strip's keys, which a resting hand sends too, are nothing here
/// (pens.rs, `take`). A cover newly read is written down with what was going on (flash.rs,
/// `system_came`), and when the window is gone, a flash held under it starts its burst again
/// (flash.rs, `exposed`), before this piece's flash round could send it while the system takes its
/// window away, ahead of the exposure's repaint, which waits a moment for a frame of Android's from
/// here on (redrawn.rs, the notes, 5; `redrawn_round`, `exposure_round`).
fn panel_news(s: &mut State) {
    // The display lab's numbers come before the resume they go with (wire.rs, LAB): in force for
    // the core's redraw at the wake.
    if let Some(numbers) = s.pens.lab.take() {
        let (lab, notes) = lab::Lab::from_numbers(numbers);
        for line in notes {
            qlog_str(&line);
        }
        s.screen.set_lab(lab);
    }
    // (before a pause or a resume read with it lets the flash waiting go: the line says what was)
    if std::mem::take(&mut s.pens.cover_news) {
        let now = now_ms();
        let pen = s.pens.pen_now(now);
        s.flashes.system_came(now, &pen, s.pens.lifts.last(), s.pens.strip_at);
    }
    if std::mem::take(&mut s.pens.paused) {
        s.screen.slept();
        s.flashes.slept();
        s.redrawn.forget();
    }
    if std::mem::take(&mut s.pens.resumed) {
        s.screen.woke();
        s.flashes.woke();
        s.redrawn.forget();
    }
    if std::mem::take(&mut s.pens.system_drew) || s.pens.covered {
        s.screen.stale_all();
        s.flashes.stale_all();
    }
    // (both after a resume read with them: the core's own two redraws are the repaint after a wake,
    // and a third whole picture between them would meet one of them on its way: screen.rs, notes 6
    // and 8; Android's frames of the wake are that wake's, `redrawn_round`. The exposure first: the
    // shell tells of a frame only while nothing of the system's is over the app.)
    if std::mem::take(&mut s.pens.exposed_news) && !s.pens.away {
        let now = now_ms();
        s.flashes.exposed(now);
        if s.screen.driver() && !s.screen.waking() {
            // (what the core drew under the system's window is known to be on the panel no more than
            // what it drew before)
            s.screen.stale_all();
            s.redrawn.exposed(now);
        }
    }
    if std::mem::take(&mut s.pens.redrawn) && s.screen.driver() {
        s.screen.redrawn();
        s.redrawn.said(now_ms());
    }
}

/// The panel is the app's to flash: not away, and nothing of the system's over it. (The shell
/// would not ask the firmware then anyway; held here, a flash wanted waits for the exposure, starts
/// its burst again there (`panel_news`), and goes with the clean the exposure's repaint wants.)
fn panel_ours(p: &pens::Pens) -> bool {
    !p.away && !p.covered
}

/// The flash's round (flash.rs): the word to the shell when it is due, and what the flashes and the
/// pen's summary want in the log. Never while the panel is someone else's (`panel_ours`): a sleep
/// forgets the flash, and one held under the system's window waits for the exposure.
fn flash_round(s: &mut State) {
    flash_round_at(s, now_ms());
}

/// `flash_round` at `now` (the tests walk the gate's holds by it).
fn flash_round_at(s: &mut State, now: u32) {
    // (a picture owed after Android's own drawing goes first, and wants the flash itself)
    if panel_ours(&s.pens) && s.screen.driver() && !s.redrawn.owes() {
        let pen = s.pens.pen_now(now);
        let waking = s.screen.waking();
        if s.flashes.poll(now, &pen, waking) {
            clean_due(s, now);
        }
    }
    for line in s.flashes.notes.drain(..).chain(s.redrawn.notes.drain(..)) {
        qlog_str(&line);
    }
    if let Some(line) = s.pens.stats.line_due(now) {
        qlog_str(&line);
    }
}

/// A clean is due: the flashes' gate let it through (the burst is over, the pen is out of the way).
/// The display lab's cleaning (lab.rs) says how: the firmware's flash is the word to the shell; a
/// region clean is one region update of the area the gray updates refreshed (screen.rs,
/// `region_clean`), sent here and now, under the same gate; both is the region update and then
/// the word. A region clean the driver refuses, or one that cannot be made here, is the flash
/// instead, so the ghosts still go. One its queue would not take is due again at the gate's next
/// opening (CLEAN_BUSY_AGAIN in a row at most), unless the flash went out anyway. When no flash
/// went out, the gate is told (flash.rs, `not_a_flash`): no window, no repair, and the log says
/// "a region clean said" where it would say "a flash said".
///
/// Staging a region clean takes its time (the whole panel 84 to 112 ms on the Manta, 2026-12-07),
/// so it is staged in strips (screen.rs, CLEAN_STRIP_ROWS), and the shell's records are read after
/// each and once more when it is staged, just before the driver's call (`staged_news`): the pen's
/// samples reach the core's hooks as they come (Live view's pen viewers waited out the whole
/// staging through 2.3.1+wave.1), and the system's window coming over the app, the panel going or
/// coming back, the display lab's tone or cleaning changing, or a finger at the right edge or the
/// top edge stops it there (flash.rs, the notes, 4). Nothing goes out then, the word to the shell
/// neither, and the flash waits again as it was (flash.rs, `stopped`).
fn clean_due(s: &mut State, now: u32) {
    let lab = s.screen.lab();
    let mut flash = lab.says_flash();
    // (`now` is the flash round's: what the staging takes is counted on from it)
    let began = std::time::Instant::now();
    let since = |now: u32| now.wrapping_add(began.elapsed().as_millis() as u32);
    let State { screen, pens, flashes, .. } = s;
    let mut stopped_for = String::new();
    let cleaned = screen.region_clean_with(&mut || {
        let why = staged_news(pens, flashes, lab, since(now));
        if let Some(why) = why.as_ref() {
            stopped_for.clone_from(why);
        }
        why
    });
    match cleaned {
        screen::Cleaned::Stopped => {
            s.flashes.stopped(since(now), &stopped_for);
            return;
        }
        // (none asked for, or none can be made: the flash, as ever)
        screen::Cleaned::Nothing => flash = true,
        screen::Cleaned::Sent(_) => {
            s.clean_busy = 0;
            s.flashes.went_out(since(now), "a region clean");
        }
        screen::Cleaned::Busy => {
            if !flash && s.clean_busy < CLEAN_BUSY_AGAIN {
                s.clean_busy += 1;
                s.flashes.want(now);
            } else {
                s.clean_busy = 0;
            }
        }
        screen::Cleaned::Refused => {
            if !flash {
                qlog_str("display lab: the region clean did not go out: the firmware's flash instead");
                flash = true;
            }
        }
    }
    if flash {
        say(s.output_fd, "flash");
        s.screen.flashed();
        s.flashes.went_out(since(now), "the flash's word");
    } else {
        s.flashes.not_a_flash();
    }
}

/// A strip of a region clean is staged, and the clean goes to the driver at `now` once the last is
/// (`clean_due`): the shell's records read (no wait), and why it must not go, if it must not. The
/// read is the one the work pump makes (`pump`), through the hold of the State the clean runs in
/// (input_poll's): what came is queued for the core, each pen sample handed to its sample hook, and
/// the batch hook runs at the read's end (pens.rs, `read`), which wakes Live view's pen viewers.
///
/// Any news of the panel stops it: the system's window came over the app, or the panel went away
/// or came back (the gate opened with none of that: panel_news had just passed it all on, and the
/// round runs only while the panel is the app's). So do the display lab's numbers, when they change
/// the tone or the cleaning of `in_force`, the lab the clean is staged by (they come before a
/// resume, which stops it anyway). So does a finger at the right edge or the top edge, down or
/// lifted, that holds it under the gate's rules (flash.rs, `finger_since_said`): the start of a
/// slide or a swipe the system may take for its side menu or its status bar. A finger anywhere else
/// does not (a palm landing before the tip, a tap on the page: the system starts nothing there, and
/// a stop costs the panel's record), nor does the pen: its samples are read and handed on, and the
/// clean goes on.
///
/// The news is only looked at here, not passed on: the loop's next `panel_news` does that after the
/// stop, in its own order (a sleep forgets the flash the stop puts back: flash.rs, `stopped`,
/// `slept`). So nothing of the screen moves under the rows staged so far, which is what the settle's
/// stamp checks between its strips (`settle_with`).
fn staged_news(pens: &mut pens::Pens, flashes: &flash::Flashes, in_force: lab::Lab, now: u32) -> Option<String> {
    pens.read();
    if pens.away || pens.covered || pens.system_drew || pens.paused || pens.resumed {
        return Some("the system's window came over the app, or the panel went away or came back".to_string());
    }
    if pens.redrawn {
        return Some("Android drew the app's window by itself".to_string());
    }
    if pens.lab.is_some_and(|numbers| {
        let lab = lab::Lab::from_numbers(numbers).0;
        (lab.tone, lab.clean) != (in_force.tone, in_force.clean)
    }) {
        return Some("the display lab's tone or cleaning changed".to_string());
    }
    flashes.finger_since_said(now, &pens.at_edges(now))
}

/// One piece of `input_poll`'s wait: what came, and whether the core's descriptor woke it.
///
/// What the piece read of the panel goes to the display half and the flashes before anything else
/// is done with it. A pause and the resume read in one go leave the pen not away, and before
/// `woke` a flash held since before the sleep would go out at the resume, ahead of the core's two
/// wake pictures (screen.rs, notes 6 and 8); the system's window coming over the app, read with
/// the pen's lift, would let a repair out before `stale_all` forgets it.
fn poll_piece(s: &mut State, ev: &mut InEvent, piece: i32) -> (i32, bool) {
    let got = s.pens.poll(ev, piece);
    let watched = s.pens.watched;
    panel_news(s);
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
    (got, watched)
}

/// Whether `input_poll`'s wait is over after a piece of `piece` ms with `left` ms of it to go
/// (negative: for ever). An event ends it, and so does the core's descriptor (input.rs: the poll
/// returns 0 early then). Records that are no event (a palm's frames, the battery, the side strip)
/// do not: the keep-awake's wait went on through them before the flash cut it into pieces too, and
/// each 0 is another round of the core's loop. A piece that was the whole wait ends it.
fn piece_ends_wait(got: i32, piece: i32, left: i32, watched: bool) -> bool {
    got != 0 || watched || piece == left || left == 0
}

/// How long the loop may wait for input before `flash_round` is owed a look (ms): a flash held for
/// the pen goes out on time, and the pen's summary at its pause, also when nothing comes.
fn flash_wake_in(s: &mut State) -> Option<u32> {
    let now = now_ms();
    let flash = if panel_ours(&s.pens) && s.screen.driver() {
        let pen = s.pens.pen_now(now);
        let waking = s.screen.waking();
        // (the flash waits for the picture owed: `flash_round_at`)
        if s.redrawn.owes() {
            s.redrawn.due_in(now, &pen, waking, true).map(|ms| ms.max(1))
        } else {
            s.flashes.wake_in(now, &pen, waking)
        }
    } else {
        None
    };
    // (never 0: a wait of 0 never counts down what is left of the poll's, and the loop would go
    // round for ever without reaching turn_clean_round; 0.42 did, and the shell ended the program
    // for a missing heartbeat)
    let turn = s.screen.turn_clean_wait(now).map(|w| w.max(1));
    [flash, s.pens.stats.wake_in(now), turn].into_iter().flatten().min()
}

/// At the end of `input_poll`'s wait. The picture after the system's window waits for the frame
/// Android draws as that goes (redrawn.rs, the notes, 5). But the pen or a finger is on the glass and
/// no such frame has come: that landing is what ended the cover (the shell says so just before the
/// touch itself, ScreenView's `uncover`), and none will. So the picture goes now, before the core has
/// read the landing, and the stroke's ink comes onto a panel whose picture is known.
fn exposure_round(s: &mut State) {
    exposure_round_at(s, now_ms());
}

/// `exposure_round` at `now` (the tests walk it).
fn exposure_round_at(s: &mut State, now: u32) {
    if !s.redrawn.exposed_alone() || !panel_ours(&s.pens) || s.screen.waking() {
        return;
    }
    let pen = s.pens.pen_now(now);
    if pen.touching || pen.finger {
        picture_again(s, now, &pen);
    }
}

/// The picture owed after the system's window went, or after Android drew the shell's window by
/// itself (redrawn.rs): the whole picture again when it is due. Through the driver, as ever: Android
/// hears nothing of it, so it cannot make a frame of its own. True when the poll must hand back to the
/// core at once (as `turn_clean_round`).
fn redrawn_round(s: &mut State) -> bool {
    redrawn_round_at(s, now_ms())
}

/// `redrawn_round` at `now` (the tests walk it).
fn redrawn_round_at(s: &mut State, now: u32) -> bool {
    if !s.redrawn.owes() {
        return false;
    }
    if let Some(at) = s.screen.known_since() {
        s.redrawn.shown_since(at);
    }
    let pen = s.pens.pen_now(now);
    let waking = s.screen.waking();
    if s.redrawn.due_in(now, &pen, waking, panel_ours(&s.pens)) != Some(0) {
        return false;
    }
    picture_again(s, now, &pen);
    true
}

/// The whole picture again, and a flash for what the system's own drawing left under it (one held
/// under the system's window started its burst again when the exposure was read, panel_news, and this
/// one's word joins it).
fn picture_again(s: &mut State, now: u32, pen: &flash::PenNow) {
    let began = std::time::Instant::now();
    let out = s.screen.repaint();
    s.redrawn.went_out(now, pen, out);
    if out {
        // (the flash's burst counts from when the driver has the picture, which takes its time to make)
        s.flashes.want(now.wrapping_add(began.elapsed().as_millis() as u32));
        // (that flash cleans the turn too)
        s.screen.turn_clean_take();
    }
}

/// After a turn the panel shows the system's redraw of the shell's layer, in the system's tones
/// (screen.rs, turn_clean_at): when its clean is due, the core's cleaning is wanted, as after any
/// whole picture, and goes when the pen lets it (flash_round). The owner's tests of 0.40 and 0.41:
/// without it, the status bar's boxes redrawn later (hidden in side mode) stood out from the
/// system's tones, and a plain repaint over them left a faint shadow.
/// True when it wanted the clean just now (the poll then hands back to the core, so flash_round
/// runs at once, whatever is left of its wait).
fn turn_clean_round(s: &mut State) -> bool {
    let now = now_ms();
    if s.screen.turn_clean_wait(now) != Some(0) {
        return false;
    }
    s.screen.turn_clean_take();
    s.flashes.want(now);
    qlog_str("display: the turn's clean wanted, after the system's redraw");
    true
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
        s.links = c.links;
        // The display lab's settings from the start (written down once here, and at every change).
        let lab = match c.lab.as_deref() {
            None => lab::Lab::default(),
            Some(text) => match lab::parse_numbers(text) {
                Some(numbers) => {
                    let (lab, notes) = lab::Lab::from_numbers(numbers);
                    for line in notes {
                        qlog_str(&line);
                    }
                    lab
                }
                None => {
                    qlog_str(&format!("display lab: GRIMOIRE_LAB {text:?} is not nine numbers (or an older shell's eight or seven): the defaults"));
                    lab::Lab::default()
                }
            },
        };
        s.screen.set_lab(lab);
    });
    OUT_FD.store(c.output_fd, Relaxed);
    // SAFETY: getpid has no preconditions.
    MAIN_PID.store(unsafe { libc::getpid() }, Relaxed);
}

/// Where the port's releases are announced, for Settings > Updates (the core's release feed,
/// update.rs): the repository's releases on GitHub, newest first, as its API lists them. The core asks
/// it with its fetcher, `curl`, which is crates/fetch here (https only, a generic User-Agent), when the
/// page opens, at most once a day unless the owner taps Check or Retry. Twenty releases cover the
/// betas between two releases; the unauthenticated API takes 60 requests an hour from one address.
pub const RELEASE_FEED: &str = "https://api.github.com/repos/grimoire-notes/grimoire-supernote/releases?per_page=20";

/// What the pages of the port's releases start with: the only pages Settings > Updates shows or opens
/// (`ReleaseFeed::pages`; the shell's Links.kt lists the same, and a test holds the two together). The
/// core keeps the feed's last answer in the data folder, which USB and other apps can write, and passes
/// over any release elsewhere. GitHub's API names the repository's current place only (the releases'
/// pages read through its old ganten1998 address are under grimoire-notes), so the old place is not
/// listed. Before the repository moves again, a release lists the new place here beside this one
/// (README, Renaming or moving the repository).
pub const RELEASE_PAGES: &[&str] = &["https://github.com/grimoire-notes/grimoire-supernote/releases/"];

/// The word that asks the shell to open `url` in the system's browser ("open https://..."), or None
/// for an address the shell must not be handed: anything but a page of the port's releases (under one
/// of RELEASE_PAGES, a plain path after it: the core's update_page_in; at most its 200 bytes, so one
/// line with no space).
fn link_word(url: &str) -> Option<String> {
    RELEASE_PAGES.iter().any(|start| grimoire::update::update_page_in(start, url)).then(|| format!("open {url}"))
}

/// Whether the system has a browser: what the shell said at the last resume (LINKS), else at the start.
fn links_now(s: &State) -> bool {
    s.pens.links.unwrap_or(s.links)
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

/// The core's display_settle_area (its settle after writing with Ink edges at Solid): the part of r
/// the panel shows at another level than the screen holds, by the record of what it was told
/// (screen.rs, the settle), or r whole. The record is scanned in strips of SETTLE_STRIP_ROWS rows,
/// each under a hold of the State of its own, and `pump` (the core's work_pump, which calls `pump`
/// above: the shell's pipe is read) runs between them and once before an empty answer, never inside
/// one (display.rs, settle_area_strips): a scan of most of the screen after a long burst does not
/// starve the pens. What the pump read of the panel is passed on first at every hold (`panel_news`):
/// a cover, a pause or the Lab's tone read in the middle of the scan forgets the record, the stamp
/// moves, and the answer is r whole. A quiet answer goes into the pen's summary as the settle's
/// present would have (penstats.rs: the settle time).
fn settle_with(screen: &Canvas, r: Rect, pump: impl FnMut()) -> Rect {
    let begun = with(|s| {
        panel_news(s);
        let begun = if s.pens.away { Err(SettleWhole::NoFrame) } else { s.screen.settle_begin(screen, r) };
        begun.map_err(|why| s.screen.settle_whole(why)).ok()
    });
    let Some(scan) = begun else { return r };
    let mut out_of_range = false;
    let found = settle_area_strips(
        scan.c,
        |y0, y1| {
            with(|s| {
                panel_news(s);
                if s.screen.settle_stamp() != scan.stamp {
                    return None;
                }
                let found = s.screen.settle_strip(screen, &scan, y0, y1);
                out_of_range = found.is_none();
                found
            })
        },
        pump,
    );
    with(|s| {
        panel_news(s);
        let d = s.screen.settle_end(screen, &scan, found, r, out_of_range);
        if rect_is_empty(d) {
            s.pens.stats.presented(r, false, now_ms());
        }
        d
    })
}

/// The tablet. A unit type: its state is the main thread's (`configure`).
pub struct Tablet;

pub static TABLET: Tablet = Tablet;

impl Platform for Tablet {
    fn display_open(&self, w: &mut i32, h: &mut i32, dpi: &mut f32) -> i32 {
        let (status, fd, layer) = with(|s| {
            let status = s.screen.open(w, h, dpi);
            // (the pen's lean comes in the frame the driver scans the panel in: pens.rs, base)
            s.pens.base = s.screen.scan_turn();
            (status, s.output_fd, s.screen.layer_turn())
        });
        if status == 0 {
            // The core's screen, and how the shared screen sits under the shell's window: the
            // window is it turned this many quarters (screen.rs, `place`).
            say(fd, &format!("ready {} {} {}", *w, *h, layer));
        }
        status
    }
    fn display_present(&self, screen: &Canvas, r: Rect, mode: RefreshMode) {
        let (word, fd, relayer) = with(|s| {
            let away = s.pens.away;
            panel_news(s);
            let word = s.screen.present(screen, r, mode, away);
            // (a turn's first whole picture went out: the shell redraws its own layer from it)
            let relayer = std::mem::take(&mut s.screen.relayer_now);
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
            // (through the driver the shell hears nothing of this: it sees by the shared screen's
            // counter that the picture moved on, when Android draws its layer: screen.rs, `Shared`)
            (word, s.output_fd, relayer)
        });
        if relayer {
            say(fd, "relayer");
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
        // (at a real turn, what the side strip and the system's window were doing goes into the
        // log beside it: pens.rs, at_turn)
        (*w, *h) = with(|s| {
            let was = s.screen.rotation();
            let size = s.screen.set_rotation(quarter_turns);
            if s.screen.rotation() != was {
                s.pens.at_turn(s.screen.rotation());
            }
            size
        });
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
    // A refresh nobody asked for (a part of the screen filling in by itself): the half-panel flash
    // is left out for it (screen.rs, present).
    fn display_unasked(&self, on: bool) {
        with(|s| s.screen.unasked = on)
    }
    fn display_fast_busy(&self) -> bool {
        with(|s| !s.pens.away && s.screen.fast_busy())
    }
    // The settle after writing with Ink edges at Solid asks what of r differs from what the panel
    // shows: answered from the record of what it was told (`settle_with`).
    fn display_settle_area(&self, screen: &Canvas, r: Rect) -> Rect {
        settle_with(screen, r, work_pump)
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
                // (a turn's clean that is due is wanted now, and the core is handed back to with
                // nothing read, so the flash round below sends it: the wait would not end for it)
                if turn_clean_round(s) || redrawn_round(s) {
                    break 0;
                }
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
                let (got, watched) = poll_piece(s, ev, piece);
                if piece_ends_wait(got, piece, left, watched) {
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
            exposure_round(s);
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
        with(|s| s.pens.set_rotation(quarter_turns));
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
    fn input_touch_trace(&self, path: Option<&str>) {
        with(|s| s.pens.trace_to(path));
    }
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
    // The system reads the battery and runs Wi-Fi and Bluetooth here, and an app may not read the
    // kernel's power supply class: the status bar shows what the shell last said of them (wire.rs,
    // BATTERY and RADIOS), from memory, never waiting.
    fn sys_status(&self) -> SystemStatus {
        with(|s| SystemStatus {
            battery: (0..=100).contains(&s.pens.battery.percent).then_some(s.pens.battery),
            wifi: s.pens.wifi,
            bluetooth: s.pens.bluetooth,
        })
    }
    fn sys_wall_clock(&self) -> i64 {
        wall_time()
    }
    // The system joins networks, pairs keyboards and controllers and installs apps here, KOReader is
    // not this app's host, and the pen and the fingers arrive as screen pixels: Settings has no
    // row or button for any of the five (and for sleep, below). Updates is there all the same, for
    // the release feed (sys_release_feed).
    fn sys_services(&self) -> Services {
        // The system owns sleep: it turns the screen off on its own clock and shows its own picture
        // while away, and Grimoire cannot ask it to sleep, so Grimoire's sleep screen and its timer
        // have nothing to act on (the core then offers only keeping the screen on). Link to Napture is not
        // offered here in 2.4: Android would need a multicast lock and the shell's part, which are not built.
        Services { wifi: false, pairing: false, updates: false, koreader: false, calibration: false, sleep: false, link: false }
    }
    // What the core's texts say in place of "Kindle".
    fn sys_device_name(&self) -> &'static str {
        "Supernote"
    }
    // The APK is sideloaded from the repository's releases, and the system has no updater for it:
    // Settings > Updates checks the releases and says when a newer one is out (RELEASE_FEED).
    fn sys_release_feed(&self) -> Option<grimoire::update::ReleaseFeed> {
        Some(grimoire::update::ReleaseFeed { url: RELEASE_FEED, pages: RELEASE_PAGES })
    }
    // The shell says whether the system has a browser at the start (GRIMOIRE_LINKS) and again before
    // every resume (LINKS): a browser can only go while the app is away. An open that failed says no
    // too, so the next Open falls to the address and its QR code.
    fn sys_opens_links(&self) -> bool {
        with(|s| links_now(s))
    }
    // The word to the shell, which starts the browser with the address (an ACTION_VIEW intent): true
    // once the word went out whole, for a page of the port's releases alone.
    fn sys_open_link(&self, url: &str) -> bool {
        let Some(word) = link_word(url) else {
            qlog_str("links: not a page of the port's releases: not handed to the shell");
            return false;
        };
        let (links, fd) = with(|s| (links_now(s), s.output_fd));
        links && write_word(fd, &word)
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
    fn a_link_goes_to_the_shell_as_one_word_and_only_a_page_of_the_ports_releases() {
        assert_eq!(link_word("https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v2.4.0").as_deref(), Some("open https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v2.4.0"));
        for bad in ["", "https://", "http://example.com/", "file:///sdcard/a.apk", "intent://x#Intent;end", "https://a b/", "https://a/\nflash", "https://a/\u{e9}",
            // (an https page anywhere else: what a planted cache in the shared storage would name)
            "https://elsewhere.example/grimoire.apk", "https://github.com/someone/grimoire-supernote/releases/tag/v9",
            "https://github.com/grimoire-notes/grimoire-supernote/releases/", "http://github.com/grimoire-notes/grimoire-supernote/releases/tag/v9",
            "https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v9 x", "https://github.com.evil.example/grimoire-notes/grimoire-supernote/releases/tag/v9",
            // (a path a browser would read as a page above the releases)
            "https://github.com/grimoire-notes/grimoire-supernote/releases/../../evil/app",
            "https://github.com/grimoire-notes/grimoire-supernote/releases/%2e%2e/%2e%2e/evil/app"] {
            assert_eq!(link_word(bad), None, "{bad:?}");
        }
        assert!(link_word(&format!("{}{}", RELEASE_PAGES[0], "x".repeat(200))).is_none());
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (r, w) = pipe();
        // SAFETY: getpid has no preconditions.
        MAIN_PID.store(unsafe { libc::getpid() }, Relaxed);
        let page = "https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v2.4.0";
        // Without a browser the platform says so, and opens nothing.
        with(|s| (s.links, s.output_fd) = (false, w));
        assert!(!TABLET.sys_opens_links());
        assert!(!TABLET.sys_open_link(page));
        assert_eq!(drain(r), "");
        with(|s| s.links = true);
        assert!(TABLET.sys_opens_links());
        assert!(TABLET.sys_open_link(page));
        assert_eq!(drain(r), format!("@open {page}\n"));
        assert!(!TABLET.sys_open_link("http://example.com/"));
        assert!(!TABLET.sys_open_link("https://elsewhere.example/grimoire.apk"));
        assert_eq!(drain(r), "");
        // The shell's word at a resume, or after an open that failed, outweighs the start's: no browser
        // now, and Open falls to the address and its code.
        with(|s| s.pens.links = Some(false));
        assert!(!TABLET.sys_opens_links());
        assert!(!TABLET.sys_open_link(page));
        assert_eq!(drain(r), "");
        with(|s| (s.links, s.pens.links) = (false, Some(true)));
        assert!(TABLET.sys_opens_links());
        with(|s| (s.links, s.pens.links, s.output_fd) = (false, None, -1));
        close(r);
        close(w);
    }

    /// The shell opens only what the platform hands it, by the same list (Links.kt, PAGES): each start of
    /// RELEASE_PAGES is in it, and it has no other.
    #[test]
    fn the_shell_lists_the_same_release_pages() {
        let shell = include_str!("../../../app/src/main/kotlin/io/github/ganten1998/grimoire/shell/Links.kt");
        let list = shell.split_once("val PAGES = listOf(").and_then(|(_, rest)| rest.split_once(')')).map(|(l, _)| l).expect("Links.PAGES");
        let starts: Vec<&str> = list.split(',').map(|s| s.trim().trim_matches('"')).filter(|s| !s.is_empty()).collect();
        assert_eq!(starts, RELEASE_PAGES, "Links.kt's PAGES and RELEASE_PAGES must name the same places");
    }

    #[test]
    fn the_release_feed_is_the_repositorys_releases_over_https() {
        let feed = TABLET.sys_release_feed().expect("a feed");
        assert_eq!((feed.url, feed.pages), (RELEASE_FEED, RELEASE_PAGES));
        assert!(feed.url.starts_with("https://api.github.com/repos/grimoire-notes/grimoire-supernote/releases"));
        assert!(feed.url.bytes().all(|b| b.is_ascii_graphic()), "the core's fetcher takes no space");
        // Settings shows Updates for it, though the system keeps installing apps.
        assert!(!TABLET.sys_services().updates);
        // The core reads an answer in the API's shape (a trimmed one): the newest beta and release.
        let answer = br#"[{"tag_name":"v2.4.0-beta.1","draft":false,"prerelease":true,"html_url":"https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v2.4.0-beta.1","body":"The first beta of 2.4.","assets":[{"name":"grimoire-supernote-2.4.0-beta.1.apk"}]},{"tag_name":"v2.3.0","draft":false,"prerelease":false,"html_url":"https://github.com/grimoire-notes/grimoire-supernote/releases/tag/v2.3.0","body":"**Grimoire for Supernote** 2.3.0."}]"#;
        let got = grimoire::update::update_feed_read(answer, feed).expect("a list of releases");
        assert_eq!(got.newest(true).map(|r| r.version.as_str()), Some("2.4.0-beta.1"));
        let stable = got.newest(false).cloned().unwrap_or_default();
        assert_eq!((stable.version.as_str(), stable.notes.as_str()), ("2.3.0", "Grimoire for Supernote 2.3.0."));
        assert!(link_word(&stable.page).is_some(), "the page goes to the shell as it is");
    }

    /// The shell's records into the write end of a pipe.
    fn send(fd: i32, records: &[wire::Record]) {
        let mut bytes = Vec::new();
        for r in records {
            wire::encode(r, &mut bytes);
        }
        // SAFETY: write reads the bytes we own.
        assert_eq!(unsafe { libc::write(fd, bytes.as_ptr() as *const libc::c_void, bytes.len()) }, bytes.len() as isize);
    }

    #[test]
    fn the_wait_ends_at_an_event_the_cores_descriptor_or_its_end_and_not_at_records_that_are_no_event() {
        assert!(piece_ends_wait(1, 150, 1000, false), "an event");
        assert!(piece_ends_wait(0, 150, 1000, true), "the core's descriptor");
        assert!(!piece_ends_wait(0, 150, 1000, false), "a palm's frames, the battery");
        assert!(!piece_ends_wait(0, 150, -1, false), "a wait for ever");
        assert!(!piece_ends_wait(0, 7, 30, false), "a piece the flash cut");
        assert!(piece_ends_wait(0, 30, 30, false), "the whole wait");
        assert!(piece_ends_wait(0, -1, -1, false), "the whole wait, for ever");
        assert!(piece_ends_wait(0, 0, 0, false), "no wait");
    }

    #[test]
    fn a_piece_of_the_wait_passes_the_panels_news_on_before_the_flashs_round() {
        let (r, w) = pipe();
        let mut pens = pens::Pens::default();
        (pens.fd, pens.w, pens.h) = (r, 100.0, 100.0);
        let mut s = State {
            screen: screen::Screen::default(),
            pens,
            flashes: flash::Flashes::default(),
            output_fd: -1,
            redrawn: redrawn::Redrawn::default(),
            clean_busy: 0,
            links: false,
        };
        assert_eq!(s.pens.open(), 0);
        let mut ev = InEvent::default();
        let nothing = |s: &State| s.flashes.wake_in(now_ms(), &flash::PenNow::default(), false).is_none();
        // A flash held since before a sleep, and the pause and the resume read in one go: the pen
        // is not away after them, and the flashes have forgotten it within the same piece, before
        // its round could say it ahead of the wake's pictures.
        s.flashes.want(now_ms());
        assert!(!nothing(&s));
        send(w, &[wire::Record::Life(wire::LIFE_PAUSE), wire::Record::Life(wire::LIFE_RESUME)]);
        assert_eq!(poll_piece(&mut s, &mut ev, 0), (1, false));
        assert_eq!(ev.type_, InType::Sleep);
        assert!(!s.pens.away && !s.pens.paused && !s.pens.resumed && !s.pens.system_drew);
        assert!(nothing(&s), "forgotten in the piece that read the wake");
        assert_eq!(poll_piece(&mut s, &mut ev, 0), (1, false));
        assert_eq!(ev.type_, InType::Wake);
        // A repair owed, and the system's window coming over the app read with the pen's lift:
        // let go in that piece too.
        let t = now_ms();
        s.flashes.want(t);
        assert!(s.flashes.poll(t.wrapping_add(flash::FLASH_AFTER_MS), &flash::PenNow::default(), false));
        s.flashes.writing(t.wrapping_add(flash::FLASH_AFTER_MS + 10), false);
        // (the window's end with the pen on the glass: the repair is owed, and held)
        let writing = flash::PenNow { touching: true, ..flash::PenNow::default() };
        assert!(!s.flashes.poll(t.wrapping_add(flash::FLASH_AFTER_MS + flash::FLASH_SURE_MS + 1), &writing, false));
        assert!(!nothing(&s), "a repair is owed");
        let lift = wire::Record::Pen(wire::Pen { action: wire::PEN_UP, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 10.0, y: 10.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 });
        send(w, &[lift, wire::Record::Life(wire::LIFE_COVERED)]);
        let (got, _) = poll_piece(&mut s, &mut ev, 0);
        assert_eq!((got, ev.type_), (1, InType::PenUp));
        assert!(!s.pens.system_drew && s.pens.covered);
        assert!(nothing(&s), "let go in the piece that read the cover");
        close(r);
        close(w);
    }

    /// A State over a pipe of the shell's records, with the panel's picture known and a repair
    /// owed: (the State, the pipe's write end, its read end).
    fn known_and_owing() -> (State, i32, i32) {
        let (r, w) = pipe();
        let mut pens = pens::Pens::default();
        (pens.fd, pens.w, pens.h) = (r, 100.0, 100.0);
        let mut s = State { screen: screen::Screen::default(), pens, flashes: flash::Flashes::default(), output_fd: -1, clean_busy: 0, redrawn: redrawn::Redrawn::default(), links: false };
        assert_eq!(s.pens.open(), 0);
        let t = now_ms();
        s.flashes.want(t);
        assert!(s.flashes.poll(t.wrapping_add(flash::FLASH_AFTER_MS), &flash::PenNow::default(), false));
        s.flashes.writing(t.wrapping_add(flash::FLASH_AFTER_MS + 10), false);
        let writing = flash::PenNow { touching: true, ..flash::PenNow::default() };
        assert!(!s.flashes.poll(t.wrapping_add(flash::FLASH_AFTER_MS + flash::FLASH_SURE_MS + 1), &writing, false));
        s.screen.picture_learned();
        (s, w, r)
    }

    /// Whether a repair (or any flash) is still owed.
    fn owing(s: &State) -> bool {
        s.flashes.wake_in(now_ms(), &flash::PenNow::default(), false).is_some()
    }

    /// The side strip's keys as a hand resting on it while writing sends them (the system's log,
    /// 2026-11-25): 310 held with its repeats, 309 down and up again and again, 301 and 300 held.
    fn resting_hand() -> Vec<wire::Record> {
        let key = |down, repeat, code, scan| wire::Record::Key { down, from: wire::FROM_STRIP, repeat, code, scan, t_ns: 1, device: 5 };
        let mut keys = vec![key(true, 0, 310, 249)];
        for i in 1..=4 {
            keys.push(key(true, i, 310, 249));
        }
        for _ in 0..40 {
            keys.push(key(true, 0, 309, 199));
            keys.push(key(false, 0, 309, 199));
        }
        keys.extend([key(true, 0, 301, 191), key(true, 0, 300, 190), key(true, 1, 300, 190), key(false, 0, 300, 190), key(false, 0, 301, 191), key(false, 0, 310, 249)]);
        keys
    }

    #[test]
    fn a_resting_hand_on_the_side_strip_keeps_the_panels_picture_and_the_repair_owed() {
        let (mut s, w, r) = known_and_owing();
        let mut ev = InEvent::default();
        assert!(s.screen.picture_known() && owing(&s));
        // the keys alone, and with the pen's samples between them, as a hand writes: nothing of
        // the panel or the flashes is forgotten, at any look (the loop's pieces, the presents')
        send(w, &resting_hand());
        assert_eq!(poll_piece(&mut s, &mut ev, 0), (0, false), "no event");
        let hover = wire::Record::Pen(wire::Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 10.0, y: 10.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        let mut mixed = resting_hand();
        mixed.insert(7, hover);
        send(w, &mixed);
        assert_eq!(poll_piece(&mut s, &mut ev, 0).0, 1);
        assert_eq!(ev.type_, InType::PenHover);
        panel_news(&mut s);
        assert!(!s.pens.system_drew && !s.pens.covered);
        assert!(s.screen.picture_known(), "the record still holds: live ink goes by the rule");
        assert!(owing(&s), "the repair is still owed");
        assert_eq!(s.pens.strip_keys, 2 * resting_hand().len() as u32);
        assert!(panel_ours(&s.pens));
        close(r);
        close(w);
    }

    #[test]
    fn the_systems_window_over_the_app_forgets_the_picture_and_the_repair_until_it_is_gone() {
        for gone in [wire::LIFE_EXPOSED, wire::LIFE_PAUSE, wire::LIFE_RESUME] {
            let (mut s, w, r) = known_and_owing();
            let mut ev = InEvent::default();
            // the window loses the focus (the side menu, the toolbar): both forgotten at once
            send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
            assert_eq!(poll_piece(&mut s, &mut ev, 0), (0, false));
            assert!(s.pens.covered && !s.screen.picture_known() && !owing(&s), "{gone}");
            // while it is there, a whole gray picture is no record (the system may draw again at
            // any moment): forgotten at the next look; and no flash goes out, a new one waits
            s.screen.picture_learned();
            s.flashes.want(now_ms());
            panel_news(&mut s);
            assert!(!s.screen.picture_known(), "{gone}: still under the system's window");
            assert!(!panel_ours(&s.pens) && owing(&s), "{gone}: the core's flash waits, not let go");
            // a resting hand meanwhile changes nothing either way
            send(w, &resting_hand());
            poll_piece(&mut s, &mut ev, 0);
            assert!(s.pens.covered, "{gone}");
            // gone (the focus back, the exposure; or the panel went away, or came back): the
            // record is the next whole picture's again
            send(w, &[wire::Record::Life(gone)]);
            poll_piece(&mut s, &mut ev, 0);
            assert!(!s.pens.covered, "{gone}");
            if gone == wire::LIFE_PAUSE {
                // (away the cover is no news: the wake draws everything again)
                send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
                poll_piece(&mut s, &mut ev, 0);
                assert!(!s.pens.covered && !s.pens.system_drew);
                send(w, &[wire::Record::Life(wire::LIFE_RESUME)]);
                poll_piece(&mut s, &mut ev, 0);
                poll_piece(&mut s, &mut ev, 0);
            }
            s.screen.picture_learned();
            panel_news(&mut s);
            assert!(s.screen.picture_known(), "{gone}: known again");
            assert!(panel_ours(&s.pens), "{gone}");
            close(r);
            close(w);
        }
    }

    #[test]
    fn a_turns_clean_coming_due_never_holds_the_poll() {
        // 0.42's poll went round for ever once a turn's clean was due (a wait of 0 never counted
        // down), and the shell ended the program for a missing heartbeat: the poll must come back,
        // with the clean wanted and its time taken. (Its own thread, for a State of its own, and a
        // limit on the wait, so a regression fails here instead of hanging the tests.)
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (r, w) = pipe();
            with(|s| {
                (s.pens.fd, s.pens.w, s.pens.h) = (r, 100.0, 100.0);
                s.screen.turn_clean_due_now();
            });
            let mut ev = InEvent::default();
            let at = std::time::Instant::now();
            let got = TABLET.input_poll(&mut ev, 3000);
            let taken = with(|s| s.screen.turn_clean_wait(now_ms()).is_none());
            let _ = tx.send((got, at.elapsed().as_millis(), taken));
            close(r);
            close(w);
        });
        let (got, ms, taken) = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the poll came back");
        assert_eq!(got, 0, "nothing was read");
        assert!(taken, "the turn's clean was wanted and its time taken");
        assert!(ms < 1000, "back at once, not at the end of the wait: {ms} ms");
    }

    #[test]
    fn handing_the_panel_to_the_system_and_back_always_succeeds() {
        // Sleep screen mode 2 (the system's own sleep picture) must not make the core leave (G04).
        assert!(TABLET.sys_kindle_ui(true));
        assert!(TABLET.sys_kindle_ui(false));
    }

    // ---- the display lab ----

    #[test]
    fn a_clean_due_is_the_flash_a_region_update_or_both_as_the_lab_says() {
        use screen::tests::{fail_next, plain, refuse_times, share, through_one_plane, took, took_flags};
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (r, w) = pipe();
        // SAFETY: getpid has no preconditions.
        MAIN_PID.store(unsafe { libc::getpid() }, Relaxed);
        let (mut screen, _gray, _fast, planes) = through_one_plane(64, 48, 0, 0);
        let path = share(&mut screen, "clean-due");
        let mut s = State { screen, pens: pens::Pens::default(), flashes: flash::Flashes::default(), output_fd: w, clean_busy: 0, redrawn: redrawn::Redrawn::default(), links: false };
        let whole = Rect { x: 0, y: 0, w: 64, h: 48 };
        s.screen.present(&plain(64, 48, 200), whole, RefreshMode::Ui, false);
        let now = now_ms();
        let due = |s: &State| s.flashes.wake_in(now, &flash::PenNow::default(), false).is_some();
        // the default: a region clean in mode 3 flags 0, no word
        assert_eq!(s.screen.lab().clean, lab::Lab::default().clean);
        let frames = took(planes).len();
        clean_due(&mut s, now);
        assert_eq!((drain(r), took(planes).len()), (String::new(), frames + 1));
        assert_eq!((took(planes).last().unwrap().4, *took_flags(planes).last().unwrap()), (3, 0));
        // the firmware's flash: the word to the shell, no region update
        s.screen.set_lab(lab::Lab { clean: lab::Clean::Flash, ..lab::Lab::default() });
        let frames = took(planes).len();
        clean_due(&mut s, now);
        assert_eq!((drain(r), took(planes).len()), ("@flash\n".to_string(), frames));
        // a region clean in another mode: the region update in its mode and flags, no word
        s.screen.set_lab(lab::Lab { clean: lab::Clean::Region { mode: 4, flags: 0 }, ..lab::Lab::default() });
        clean_due(&mut s, now);
        assert_eq!((drain(r), took(planes).len()), (String::new(), frames + 1));
        assert_eq!((took(planes).last().unwrap().4, *took_flags(planes).last().unwrap()), (4, 0));
        // the gate heard it was no flash: said through it, the log has a region clean, and the
        // writing that follows owes no repair (no window)
        s.flashes = flash::Flashes::default();
        s.flashes.want(now);
        let away = flash::PenNow { quiet_ms: Some(60_000), touch_ms: Some(60_000), ..flash::PenNow::default() };
        let at = now.wrapping_add(flash::FLASH_AFTER_MS);
        assert!(s.flashes.poll(at, &away, false));
        clean_due(&mut s, at);
        assert_eq!(drain(r), "");
        assert!(s.flashes.notes.iter().any(|l| l.starts_with("display: a region clean said, no flash at ")), "{:?}", s.flashes.notes);
        s.flashes.writing(at.wrapping_add(50), true);
        assert!(!s.flashes.poll(at.wrapping_add(flash::FLASH_SURE_MS + 10), &away, false));
        assert!(s.flashes.wake_in(at.wrapping_add(flash::FLASH_SURE_MS + 10), &away, false).is_none(), "nothing owed");
        // with both, the flash's window stays: the same writing owes a repair
        s.screen.set_lab(lab::Lab { clean: lab::Clean::Both { mode: 4, flags: 0 }, ..lab::Lab::default() });
        s.flashes = flash::Flashes::default();
        s.flashes.want(now);
        assert!(s.flashes.poll(at, &away, false));
        clean_due(&mut s, at);
        assert_eq!(drain(r), "@flash\n");
        assert!(s.flashes.notes.iter().any(|l| l.starts_with("display: a flash said at ")), "{:?}", s.flashes.notes);
        s.flashes.writing(at.wrapping_add(50), true);
        assert!(s.flashes.poll(at.wrapping_add(flash::FLASH_SURE_MS + 10), &away, false), "the repair");
        s.flashes = flash::Flashes::default();
        // both: the region update, then the word
        let frames = took(planes).len();
        s.screen.set_lab(lab::Lab { clean: lab::Clean::Both { mode: 3, flags: 1 }, ..lab::Lab::default() });
        clean_due(&mut s, now);
        assert_eq!((drain(r), took(planes).len()), ("@flash\n".to_string(), frames + 1));
        assert_eq!((took(planes).last().unwrap().4, *took_flags(planes).last().unwrap()), (3, 1));
        // a region clean the driver refuses: the flash instead
        s.screen.set_lab(lab::Lab { clean: lab::Clean::Region { mode: 4, flags: 0 }, ..lab::Lab::default() });
        fail_next(planes);
        clean_due(&mut s, now);
        assert_eq!(drain(r), "@flash\n");
        // one the queue would not take: due again at the gate's next opening, CLEAN_BUSY_AGAIN times
        // in a row, then it waits for the next clean the core asks for
        for k in 1..=CLEAN_BUSY_AGAIN {
            s.flashes = flash::Flashes::default();
            refuse_times(planes, 26);
            clean_due(&mut s, now);
            assert_eq!((drain(r), s.clean_busy, due(&s)), (String::new(), k, true), "busy #{k}");
        }
        s.flashes = flash::Flashes::default();
        refuse_times(planes, 26);
        clean_due(&mut s, now);
        assert_eq!((drain(r), s.clean_busy, due(&s)), (String::new(), 0, false));
        // and one taken ends the row
        s.clean_busy = 2;
        clean_due(&mut s, now);
        assert_eq!(s.clean_busy, 0);
        // with both, a full queue is not asked again: the flash went out anyway
        s.screen.set_lab(lab::Lab { clean: lab::Clean::Both { mode: 4, flags: 0 }, ..lab::Lab::default() });
        s.flashes = flash::Flashes::default();
        refuse_times(planes, 26);
        clean_due(&mut s, now);
        assert_eq!((drain(r), due(&s)), ("@flash\n".to_string(), false));
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    // ---- not under the system's drawing (flash.rs, the notes, 4; port issue #10) ----

    /// A State drawing through the stand-in driver (one plane, 64 x 48, with its shared screen named
    /// `name`), a whole picture out and the display lab's defaults (a region clean in mode 3, flags
    /// 0), and pens over a pipe as on the Manta (1920 x 2560 at 300 dpi: the right-edge band is the
    /// pens' own). (The State, the pipe's write end, its read end, the gray session's stand-in, the
    /// planes', the shared screen's path.)
    #[allow(clippy::type_complexity)]
    fn through_the_driver(name: &str) -> (State, i32, i32, *mut screen::tests::StandIn, *mut screen::tests::StandIn, std::path::PathBuf) {
        through_the_driver_of(name, 64, 48)
    }

    /// `through_the_driver` with a screen of w x h.
    #[allow(clippy::type_complexity)]
    fn through_the_driver_of(name: &str, sw: i32, sh: i32) -> (State, i32, i32, *mut screen::tests::StandIn, *mut screen::tests::StandIn, std::path::PathBuf) {
        use screen::tests::{plain, share, through_one_plane};
        let (r, w) = pipe();
        let (mut screen, gray, _fast, planes) = through_one_plane(sw, sh, 0, 0);
        let path = share(&mut screen, name);
        screen.set_lab(lab::Lab::default());
        screen.present(&plain(sw, sh, 200), Rect { x: 0, y: 0, w: sw, h: sh }, RefreshMode::Ui, false);
        let mut pens = pens::Pens::default();
        (pens.fd, pens.w, pens.h, pens.dpi) = (r, 1920.0, 2560.0, 300.0);
        let mut s = State { screen, pens, flashes: flash::Flashes::default(), output_fd: -1, clean_busy: 0, redrawn: redrawn::Redrawn::default(), links: false };
        assert_eq!(s.pens.open(), 0);
        assert!(s.screen.picture_known());
        (s, w, r, gray, planes, path)
    }

    /// Everything the shell sent so far read, a round of the loop for each event, as input_poll's
    /// pieces do it.
    fn read_all(s: &mut State, ev: &mut InEvent) {
        while poll_piece(s, ev, 0).0 != 0 {}
    }

    // ---- the picture again after Android drew the shell's window by itself (redrawn.rs) ----

    const REDRAWN: wire::Record = wire::Record::Life(wire::LIFE_REDRAWN);

    /// The whole pictures the gray session's stand-in took since the first `before` updates.
    fn pictures(gray: *mut screen::tests::StandIn, before: usize) -> usize {
        let took = screen::tests::took(gray);
        assert!(took[before..].iter().all(|&(x, y, w, h, _)| (x, y, w, h) == (0, 0, 64, 48)), "{:?}", &took[before..]);
        took.len() - before
    }

    #[test]
    fn androids_own_frames_for_a_keyboard_are_one_picture_and_one_clean_and_no_word_to_the_shell() {
        use screen::tests::took;
        let (mut s, w, r, gray, planes, path) = through_the_driver("redrawn");
        let (wr, ww) = pipe();
        s.output_fd = ww;
        let mut ev = InEvent::default();
        let (grays, cleans) = (took(gray).len(), took(planes).len());
        // a flash was wanted just before: it goes after the picture, not between the two
        let t = now_ms();
        s.flashes.want(t.wrapping_sub(200));
        send(w, &[REDRAWN]);
        read_all(&mut s, &mut ev);
        assert!(!s.screen.picture_known(), "the panel holds Android's frame");
        assert!(s.redrawn.owes());
        assert!(flash_wake_in(&mut s).is_some_and(|ms| (1..=redrawn::REDRAWN_AFTER_MS).contains(&ms)), "the poll's wait ends for it");
        flash_round_at(&mut s, t.wrapping_add(110));
        // the second change's frame, 110 ms on
        s.redrawn.said(t.wrapping_add(110));
        for at in [120, 200, 300, 355] {
            assert!(!redrawn_round_at(&mut s, t.wrapping_add(at)), "{at}");
            flash_round_at(&mut s, t.wrapping_add(at));
        }
        assert_eq!((pictures(gray, grays), took(planes).len()), (0, cleans), "nothing between the two frames, the flash neither");
        assert!(redrawn_round_at(&mut s, t.wrapping_add(370)));
        assert_eq!(pictures(gray, grays), 1, "the whole picture, though the session sent the same before: forced");
        assert!(s.screen.picture_known());
        flash_round_at(&mut s, t.wrapping_add(500));
        assert_eq!(took(planes).len(), cleans, "the flash's burst counts from the picture");
        flash_round_at(&mut s, t.wrapping_add(700));
        assert_eq!(took(planes).len(), cleans + 1, "one clean after it");
        for at in [800, 2000, 9000] {
            assert!(!redrawn_round_at(&mut s, t.wrapping_add(at)));
            flash_round_at(&mut s, t.wrapping_add(at));
        }
        assert_eq!((pictures(gray, grays), took(planes).len()), (1, cleans + 1), "once");
        assert_eq!(drain(wr), "", "nothing the shell could draw a frame for");
        drop(s);
        let _ = std::fs::remove_file(&path);
        for fd in [r, w, wr, ww] {
            close(fd);
        }
    }

    #[test]
    fn the_picture_after_androids_frame_waits_for_the_pen_and_the_finger() {
        use screen::tests::took;
        let pen = |action| wire::Record::Pen(wire::Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 900.0, pressure: 0.4, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 });
        for (what, down, up, hold) in [
            ("the pen writes", pen(wire::PEN_DOWN), vec![pen(wire::PEN_UP), pen(wire::PEN_LEAVE)], flash::PEN_AWAY_MS),
            ("a finger is down", finger_at(wire::TOUCH_DOWN, 900.0, 900.0), vec![finger_at(wire::TOUCH_UP, 900.0, 900.0)], flash::FINGER_AWAY_MS),
        ] {
            let (mut s, w, r, gray, _planes, path) = through_the_driver("redrawn-held");
            let mut ev = InEvent::default();
            let grays = took(gray).len();
            let t = now_ms();
            send(w, &[down, REDRAWN]);
            read_all(&mut s, &mut ev);
            for at in [300, 1000, 4000] {
                assert!(!redrawn_round_at(&mut s, t.wrapping_add(at)), "{what} at {at}");
            }
            // (a pen lifted and still near holds it too: the first record alone, up to the cap)
            for record in up {
                assert!(!redrawn_round_at(&mut s, now_ms().wrapping_add(hold + 50)), "{what}");
                send(w, &[record]);
                read_all(&mut s, &mut ev);
            }
            let lifted = now_ms();
            assert!(!redrawn_round_at(&mut s, lifted.wrapping_add(hold - 50)), "{what}: just lifted");
            // (the wait is long over by then: only the hold after the lift is left)
            assert!(redrawn_round_at(&mut s, lifted.wrapping_add(hold.max(redrawn::REDRAWN_AFTER_MS) + 50)), "{what}");
            assert_eq!(pictures(gray, grays), 1, "{what}");
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn no_second_picture_where_a_sleep_a_wake_or_an_exposure_brings_it() {
        use screen::tests::took;
        let past = |s: &State| s.pens.pen_now(now_ms()).finger_ms.is_none();
        // a sleep forgets it, and a word read while away is none
        let (mut s, w, r, gray, _planes, path) = through_the_driver("redrawn-away");
        let mut ev = InEvent::default();
        let grays = took(gray).len();
        assert!(past(&s));
        send(w, &[REDRAWN]);
        read_all(&mut s, &mut ev);
        assert!(s.redrawn.owes());
        send(w, &[wire::Record::Life(wire::LIFE_PAUSE), REDRAWN]);
        read_all(&mut s, &mut ev);
        assert!(!s.redrawn.owes() && !s.pens.redrawn);
        // Android's frames of the wake: held while the wake's pictures come, and the second of
        // those is the one owed
        send(w, &[wire::Record::Life(wire::LIFE_RESUME), REDRAWN]);
        read_all(&mut s, &mut ev);
        assert!(s.redrawn.owes() && s.screen.waking());
        assert!(!redrawn_round_at(&mut s, now_ms().wrapping_add(1000)));
        let whole = Rect { x: 0, y: 0, w: 64, h: 48 };
        s.screen.present(&screen::tests::plain(64, 48, 200), whole, RefreshMode::Ui, false);
        std::thread::sleep(std::time::Duration::from_millis(redrawn::REDRAWN_AFTER_MS as u64 + 30));
        s.screen.present(&screen::tests::plain(64, 48, 200), whole, RefreshMode::Ui, false);
        assert!(!s.screen.waking());
        assert!(!redrawn_round_at(&mut s, now_ms().wrapping_add(1000)));
        assert!(!s.redrawn.owes());
        assert_eq!(pictures(gray, grays), 2, "the wake's two");
        // under the system's window nothing goes out, and the exposure's repaint is the one owed
        send(w, &[REDRAWN, wire::Record::Life(wire::LIFE_COVERED)]);
        read_all(&mut s, &mut ev);
        assert!(!redrawn_round_at(&mut s, now_ms().wrapping_add(1000)));
        send(w, &[wire::Record::Life(wire::LIFE_EXPOSED)]);
        read_all(&mut s, &mut ev);
        assert!(!redrawn_round(&mut s), "it waits for Android's frame");
        assert!(redrawn_round_at(&mut s, now_ms().wrapping_add(redrawn::REDRAWN_AFTER_MS)));
        assert!(!redrawn_round_at(&mut s, now_ms().wrapping_add(9000)) && !s.redrawn.owes());
        assert_eq!(pictures(gray, grays), 3, "one for both");
        // one that comes over the app while the picture waits: it waits for that one's end
        for gone in [wire::LIFE_EXPOSED, wire::LIFE_PAUSE] {
            send(w, &[wire::Record::Life(wire::LIFE_COVERED), wire::Record::Life(wire::LIFE_EXPOSED), wire::Record::Life(wire::LIFE_COVERED)]);
            read_all(&mut s, &mut ev);
            assert!(!redrawn_round_at(&mut s, now_ms().wrapping_add(1000)));
            send(w, &[wire::Record::Life(gone)]);
            read_all(&mut s, &mut ev);
            assert_eq!(redrawn_round_at(&mut s, now_ms().wrapping_add(1000)), gone == wire::LIFE_EXPOSED);
        }
        // and the focus that comes back with a wake: the wake's own two are its picture
        send(w, &[wire::Record::Life(wire::LIFE_RESUME), wire::Record::Life(wire::LIFE_EXPOSED)]);
        read_all(&mut s, &mut ev);
        assert!(s.screen.waking() && !s.redrawn.owes());
        assert_eq!(pictures(gray, grays), 4);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    /// A pen's record, always at the same place.
    fn pen_at(action: u8) -> wire::Record {
        wire::Record::Pen(wire::Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 900.0, pressure: 0.4, tilt_x: 0.0, tilt_y: 0.0, t_ns: 1 })
    }

    #[test]
    fn the_systems_window_gone_and_androids_frame_after_it_are_one_picture_and_one_clean() {
        // as the tablet's toolbar and its side menu close (docs/PROBES.md): the focus back, and one
        // frame of Android's within a tenth of a second
        use screen::tests::took;
        let (mut s, w, r, gray, planes, path) = through_the_driver("closed");
        let mut ev = InEvent::default();
        send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
        read_all(&mut s, &mut ev);
        let (grays, cleans) = (took(gray).len(), took(planes).len());
        send(w, &[wire::Record::Life(wire::LIFE_EXPOSED)]);
        read_all(&mut s, &mut ev);
        exposure_round(&mut s);
        let t = now_ms();
        assert!(!s.screen.picture_known());
        send(w, &[REDRAWN]);
        read_all(&mut s, &mut ev);
        // (a round of the loop every 5 ms)
        let mut went = Vec::new();
        for at in (0..3000).step_by(5) {
            let before = (pictures(gray, grays), took(planes).len());
            redrawn_round_at(&mut s, t.wrapping_add(at));
            flash_round_at(&mut s, t.wrapping_add(at));
            let after = (pictures(gray, grays), took(planes).len());
            if after.0 > before.0 {
                went.push(("picture", at));
            }
            if after.1 > before.1 {
                went.push(("clean", at));
            }
        }
        assert_eq!(pictures(gray, grays), 1, "one picture for both: {went:?}");
        assert_eq!(took(planes).len(), cleans + 1, "and one clean: {went:?}");
        assert!(matches!(went[..], [("picture", 200..=400), ("clean", 500..=800)]), "{went:?}");
        assert!(s.screen.picture_known());
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn whoever_closes_the_toolbar_and_writes_on_has_the_panels_picture_known() {
        use screen::tests::took;
        // `lands`: when the tip lands after the exposure (ms), None for a pen that only hovers there
        // until the picture went out; a hand rests on the glass or not
        for (lands, hand) in [(None, false), (None, true), (Some(100), false), (Some(100), true)] {
            let what = format!("lands {lands:?}, hand {hand}");
            let (mut s, w, r, gray, _planes, path) = through_the_driver("writes-on");
            let mut ev = InEvent::default();
            let until = |s: &mut State, ev: &mut InEvent, t: u32| loop {
                read_all(s, ev);
                exposure_round(s);
                redrawn_round(s);
                let left = t.wrapping_sub(now_ms()) as i32;
                if left <= 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(left.min(5) as u64));
            };
            send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
            read_all(&mut s, &mut ev);
            let grays = took(gray).len();
            // the focus is back, the pen hovers, and Android's frame comes 20 ms on
            send(w, &[wire::Record::Life(wire::LIFE_EXPOSED), pen_at(wire::PEN_HOVER)]);
            read_all(&mut s, &mut ev);
            let t = now_ms();
            until(&mut s, &mut ev, t.wrapping_add(20));
            send(w, &[REDRAWN]);
            if hand {
                send(w, &[finger_at(wire::TOUCH_DOWN, 900.0, 900.0)]);
            }
            if let Some(ms) = lands {
                until(&mut s, &mut ev, t.wrapping_add(ms));
                send(w, &[pen_at(wire::PEN_DOWN)]);
                until(&mut s, &mut ev, t.wrapping_add(450));
                assert_eq!(pictures(gray, grays), 0, "{what}: no gray picture into a stroke");
                send(w, &[pen_at(wire::PEN_UP), pen_at(wire::PEN_HOVER)]);
                until(&mut s, &mut ev, t.wrapping_add(470));
            } else {
                for ms in [100, 200, 300] {
                    until(&mut s, &mut ev, t.wrapping_add(ms));
                    send(w, &[pen_at(wire::PEN_HOVER)]);
                }
                until(&mut s, &mut ev, t.wrapping_add(320));
            }
            assert_eq!(pictures(gray, grays), 1, "{what}: the picture is out though the pen is near");
            assert!(s.screen.picture_known(), "{what}");
            // and every stroke from here on goes by the rule, with no other picture
            for _ in 0..3 {
                send(w, &[pen_at(wire::PEN_DOWN)]);
                read_all(&mut s, &mut ev);
                exposure_round(&mut s);
                assert!(!redrawn_round(&mut s) && s.screen.picture_known(), "{what}");
                send(w, &[pen_at(wire::PEN_UP), pen_at(wire::PEN_HOVER)]);
                read_all(&mut s, &mut ev);
            }
            assert_eq!(pictures(gray, grays), 1, "{what}");
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn the_pen_or_the_finger_that_ends_a_cover_has_the_picture_before_the_core_reads_it() {
        // two fingers from the top whose toolbar never took the focus: the next landing is the word
        // that it is gone, and Android draws nothing (docs/PROBES.md)
        for (what, landing, type_) in [("the pen", pen_at(wire::PEN_DOWN), InType::PenDown), ("a finger", finger_at(wire::TOUCH_DOWN, 900.0, 900.0), InType::TouchDown)] {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (mut s, w, r, gray, _planes, path) = through_the_driver("landing");
                let mut ev = InEvent::default();
                send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
                read_all(&mut s, &mut ev);
                let grays = screen::tests::took(gray).len();
                with(|state| *state = s);
                // (two writes, as the shell makes them)
                send(w, &[wire::Record::Life(wire::LIFE_EXPOSED)]);
                send(w, &[landing]);
                let mut got = 0;
                for _ in 0..5 {
                    got = TABLET.input_poll(&mut ev, 3000);
                    if got != 0 {
                        break;
                    }
                }
                let known = with(|state| state.screen.picture_known());
                let _ = tx.send((got, ev.type_, pictures(gray, grays), known));
                let _ = std::fs::remove_file(&path);
                with(|state| state.pens.fd = -1);
                close(r);
                close(w);
            });
            let (got, read, sent, known) = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("the poll came back");
            assert_eq!((got, read, sent, known), (1, type_, 1, true), "{what}");
        }
    }

    #[test]
    fn a_word_in_the_middle_of_a_clean_stops_it_and_a_shell_that_draws_itself_owes_nothing() {
        let (mut s, w, r, _gray, _planes, path) = through_the_driver("redrawn-clean");
        let mut ev = InEvent::default();
        send(w, &[REDRAWN]);
        let lab = s.screen.lab();
        assert_eq!(staged_news(&mut s.pens, &s.flashes, lab, now_ms()).as_deref(), Some("Android drew the app's window by itself"));
        read_all(&mut s, &mut ev);
        assert!(s.redrawn.owes() && !s.pens.redrawn);
        // without the driver every frame is the shell's own
        (s.screen, s.redrawn) = (screen::Screen::default(), redrawn::Redrawn::default());
        send(w, &[REDRAWN]);
        read_all(&mut s, &mut ev);
        assert!(!s.redrawn.owes() && !s.pens.redrawn);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn a_picture_owed_ends_the_polls_wait_and_never_holds_it() {
        // (as a_turns_clean_coming_due_never_holds_the_poll: its own thread, for a State of its own)
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (s, w, r, gray, _planes, path) = through_the_driver("redrawn-poll");
            let grays = screen::tests::took(gray).len();
            with(|state| *state = s);
            send(w, &[REDRAWN]);
            let mut ev = InEvent::default();
            let at = std::time::Instant::now();
            let mut got = 0;
            // (the core's rounds: the first may end with the record itself, read and no event)
            while got == 0 && screen::tests::took(gray).len() == grays && at.elapsed().as_millis() < 5000 {
                got = TABLET.input_poll(&mut ev, 3000);
            }
            let ms = at.elapsed().as_millis();
            let sent = pictures(gray, grays);
            // and the next poll waits its whole wait again, but for the clean that follows
            let at = std::time::Instant::now();
            TABLET.input_poll(&mut ev, 50);
            let _ = tx.send((got, ms, sent, at.elapsed().as_millis()));
            let _ = std::fs::remove_file(&path);
            with(|state| state.pens.fd = -1);
            close(r);
            close(w);
        });
        let (got, ms, sent, next) = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("the poll came back");
        assert_eq!((got, sent), (0, 1));
        assert!((redrawn::REDRAWN_AFTER_MS as u128..2000).contains(&ms), "when it was due, not at the end of the wait: {ms} ms");
        assert!(next >= 40, "no spinning after it: {next} ms");
    }

    /// One finger's touch record at (x, y).
    fn finger_at(action: u8, x: f32, y: f32) -> wire::Record {
        wire::Record::Touch(wire::Touch { action, index: 0, t_ns: 1, fingers: vec![wire::Finger { id: 0, x, y, major: 60.0, pressure: 0.5 }] })
    }

    #[test]
    fn issue_10_the_slide_of_12_23_21_holds_the_clean_past_the_cover_and_it_goes_after_the_exposures_repaint() {
        use screen::tests::{took, took_flags};
        let (mut s, w, r, gray, planes, path) = through_the_driver("issue-10");
        let mut ev = InEvent::default();
        let cleans = took(planes).len();
        let strip = |down| wire::Record::Key { down, from: wire::FROM_STRIP, repeat: 0, code: 310, scan: 249, t_ns: 1, device: 5 };
        // In ms from the system's decision D (12:23:21.203), as its log and Grimoire's have it, on
        // this clock; between the records the loop goes round every 2 ms.
        let until = |s: &mut State, ev: &mut InEvent, t: u32| loop {
            read_all(s, ev);
            let left = t.wrapping_sub(now_ms()) as i32;
            if left <= 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(left.min(2) as u64));
        };
        // D-226: the slide's first contact on the panel, at the right edge.
        send(w, &[finger_at(wire::TOUCH_DOWN, 1912.0, 674.0)]);
        read_all(&mut s, &mut ev);
        let d = now_ms().wrapping_add(226);
        let at = |ms: i32| d.wrapping_add_signed(ms);
        // A flash wanted at D-438 (its burst over at D-138, with the finger down).
        s.flashes.want(at(-438));
        // D-153: the side strip's key 310 (nothing here).
        until(&mut s, &mut ev, at(-153));
        send(w, &[strip(true)]);
        // D-108: the first contact lifts. Through 2.3.0-beta.2+nomad.1 the gate let the clean go
        // in the piece that read this lift.
        until(&mut s, &mut ev, at(-108));
        send(w, &[finger_at(wire::TOUCH_UP, 1912.0, 674.0)]);
        read_all(&mut s, &mut ev);
        assert_eq!(took(planes).len(), cleans, "the first lift lets nothing go");
        // D-84 to D-31: the second contact, at the right edge too.
        until(&mut s, &mut ev, at(-84));
        send(w, &[finger_at(wire::TOUCH_DOWN, 1884.0, 999.0)]);
        until(&mut s, &mut ev, at(-31));
        send(w, &[finger_at(wire::TOUCH_UP, 1884.0, 999.0)]);
        // D+5: the shell's cover, a millisecond after the launcher's broadcast (13 ms after that
        // day's clean left the driver), read 10 ms on.
        until(&mut s, &mut ev, at(5));
        send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
        until(&mut s, &mut ev, at(15));
        assert!(s.pens.covered);
        assert_eq!(took(planes).len(), cleans, "no clean before the system's window was over the app");
        // D+41: the strip's key up; the loop goes on under the window. (D+121, the focus going,
        // sends nothing more: the shell has told the core already, and no finger is down.)
        until(&mut s, &mut ev, at(41));
        send(w, &[strip(false)]);
        until(&mut s, &mut ev, at(60));
        assert_eq!(took(planes).len(), cleans);
        // D+1200: the menu closes and the focus is back, the exposure. (That day's was still open
        // when the log ended a minute on, and its other side menus stayed 5 s and more. By D+1200 the
        // hold after the last lift at the right edge, D-31, has long run out, so only the burst
        // started again at the exposure keeps the clean from going in the piece that reads it:
        // before, it went there, while the system took its window away.) Then the repaint, once
        // it has waited for a frame of Android's, then one clean, after a burst of its own.
        until(&mut s, &mut ev, at(1200));
        assert_eq!(took(planes).len(), cleans, "nothing under the window");
        assert_eq!(s.pens.pen_now(now_ms()).edge_ms.map(|ms| ms >= flash::EDGE_AWAY_MS), Some(true), "the hold after the lift has run out");
        send(w, &[wire::Record::Life(wire::LIFE_EXPOSED)]);
        read_all(&mut s, &mut ev);
        let exposed = now_ms();
        assert_eq!(took(planes).len(), cleans, "nothing in the piece that reads the exposure");
        let grays = took(gray).len();
        assert!(redrawn_round_at(&mut s, exposed.wrapping_add(redrawn::REDRAWN_AFTER_MS)));
        assert_eq!(took(gray).len(), grays + 1, "the repaint");
        assert_eq!(*took(gray).last().unwrap(), (0, 0, 64, 48, took(gray).last().unwrap().4), "the whole picture");
        flash_round_at(&mut s, exposed.wrapping_add(500));
        assert_eq!(took(planes).len(), cleans);
        flash_round_at(&mut s, exposed.wrapping_add(1000));
        assert_eq!(&took(planes)[cleans..], &[(0, 0, 64, 48, 3)], "one clean of the whole panel, in mode 3");
        assert_eq!(*took_flags(planes).last().unwrap(), 0);
        flash_round_at(&mut s, exposed.wrapping_add(1200));
        assert_eq!(took(planes).len(), cleans + 1, "one");
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn a_fingers_lift_holds_a_due_clean_and_a_touch_at_the_right_edge_longer_and_the_strips_keys_not_at_all() {
        use screen::tests::took;
        let (mut s, w, r, _gray, planes, path) = through_the_driver("lift-holds");
        let mut ev = InEvent::default();
        let cleans = took(planes).len();
        // the side strip's keys, a hand resting on it: a clean due goes in the piece that reads them
        s.flashes.want(now_ms().wrapping_sub(400));
        send(w, &resting_hand());
        read_all(&mut s, &mut ev);
        assert_eq!(took(planes).len(), cleans + 1);
        // a tap mid-screen: not in the piece that reads its lift (it went there before), and
        // FINGER_AWAY_MS after it
        s.flashes.want(now_ms().wrapping_sub(400));
        send(w, &[finger_at(wire::TOUCH_DOWN, 960.0, 1300.0), finger_at(wire::TOUCH_UP, 960.0, 1300.0)]);
        read_all(&mut s, &mut ev);
        // (from when the lift was read)
        let (lifted, edge) = s.pens.lifts.last().unwrap();
        assert!(!edge);
        assert_eq!(took(planes).len(), cleans + 1, "held at the lift");
        flash_round_at(&mut s, lifted.wrapping_add(200));
        assert_eq!(took(planes).len(), cleans + 1);
        flash_round_at(&mut s, lifted.wrapping_add(400));
        assert_eq!(took(planes).len(), cleans + 2);
        // a tap at the right edge: EDGE_AWAY_MS after it
        s.flashes.want(now_ms().wrapping_sub(400));
        send(w, &[finger_at(wire::TOUCH_DOWN, 1900.0, 1300.0), finger_at(wire::TOUCH_UP, 1900.0, 1300.0)]);
        read_all(&mut s, &mut ev);
        let (lifted, edge) = s.pens.lifts.last().unwrap();
        assert!(edge);
        assert_eq!(took(planes).len(), cleans + 2, "held at the lift");
        flash_round_at(&mut s, lifted.wrapping_add(400));
        assert_eq!(took(planes).len(), cleans + 2, "held longer at the right edge");
        flash_round_at(&mut s, lifted.wrapping_add(600));
        assert_eq!(took(planes).len(), cleans + 3);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn a_clean_held_under_the_systems_window_goes_after_the_exposures_repaint_not_as_the_exposure_is_read() {
        use screen::tests::took;
        let (mut s, w, r, gray, planes, path) = through_the_driver("exposure");
        let mut ev = InEvent::default();
        let cleans = took(planes).len();
        // the system's window comes over the app with a clean due: it waits under it
        s.flashes.want(now_ms().wrapping_sub(400));
        send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
        read_all(&mut s, &mut ev);
        flash_round_at(&mut s, now_ms().wrapping_add(6000));
        assert_eq!(took(planes).len(), cleans);
        // gone: nothing in the piece that reads it
        send(w, &[wire::Record::Life(wire::LIFE_EXPOSED)]);
        read_all(&mut s, &mut ev);
        let exposed = now_ms();
        assert_eq!(took(planes).len(), cleans, "nothing as the exposure is read");
        // the repaint, then one clean FLASH_AFTER_MS on
        let grays = took(gray).len();
        flash_round_at(&mut s, exposed.wrapping_add(redrawn::REDRAWN_AFTER_MS));
        assert!(redrawn_round_at(&mut s, exposed.wrapping_add(redrawn::REDRAWN_AFTER_MS)));
        assert_eq!(took(gray).len(), grays + 1);
        flash_round_at(&mut s, exposed.wrapping_add(500));
        assert_eq!(took(planes).len(), cleans);
        flash_round_at(&mut s, exposed.wrapping_add(1000));
        assert_eq!(took(planes).len(), cleans + 1);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn news_or_a_finger_at_an_edge_read_while_the_clean_is_staged_stops_it_before_the_driver() {
        use screen::tests::took;
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let hover = wire::Record::Pen(wire::Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 10.0, y: 10.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        let news = "the system's window came over the app, or the panel went away or came back";
        let at_edge = "a finger at the right edge or the top edge";
        let tap = |x: f32, y: f32| vec![finger_at(wire::TOUCH_DOWN, x, y), finger_at(wire::TOUCH_UP, x, y)];
        let cases: [(&str, Vec<wire::Record>, Option<&str>); 11] = [
            ("the cover", vec![wire::Record::Life(wire::LIFE_COVERED)], Some(news)),
            // (the shell sends a pause alone, and the system draws its sleep picture 11 to 65 ms
            // after it: port issue #10's review)
            ("a sleep alone", vec![wire::Record::Life(wire::LIFE_PAUSE)], Some(news)),
            ("a sleep and the wake", vec![wire::Record::Life(wire::LIFE_PAUSE), wire::Record::Life(wire::LIFE_RESUME)], Some(news)),
            // where the system's side menu and status bar start
            ("a finger down at the right edge", vec![finger_at(wire::TOUCH_DOWN, 1900.0, 1300.0)], Some(at_edge)),
            ("a tap at the right edge", tap(1900.0, 1300.0), Some("finger lifted at the right edge ")),
            ("a finger down at the top edge", vec![finger_at(wire::TOUCH_DOWN, 900.0, 11.0)], Some(at_edge)),
            ("a tap at the top edge", tap(900.0, 11.0), Some("finger lifted at the top edge ")),
            // anywhere else: the clean goes, and the panel's record with it (a palm landing before
            // the tip, a tap on the page: port issue #10's review)
            ("a finger down mid-panel", vec![finger_at(wire::TOUCH_DOWN, 900.0, 1300.0)], None),
            ("a tap mid-panel", tap(900.0, 1300.0), None),
            ("the pen near", vec![hover], None),
            ("nothing", vec![], None),
        ];
        for (what, records, stopped) in cases {
            let (mut s, w, r, _gray, planes, path) = through_the_driver("staged");
            let cleans = took(planes).len();
            // the gate opens; the shell's records come while the clean is staged
            let now = now_ms();
            s.flashes.want(now.wrapping_sub(400));
            let pen = s.pens.pen_now(now);
            assert!(s.flashes.poll(now, &pen, false), "{what}");
            if !records.is_empty() {
                send(w, &records);
            }
            clean_due(&mut s, now_ms());
            match stopped {
                Some(why) => {
                    assert_eq!(took(planes).len(), cleans, "{what}: no driver call");
                    // (a tap's lift: how many ms ago depends on when the staging read it)
                    let line = if why.ends_with(' ') {
                        format!("display: a region clean stopped before the driver ({why}")
                    } else {
                        format!("display: a region clean stopped before the driver ({why}) at {now} ms")
                    };
                    assert!(s.flashes.notes.iter().any(|l| l.starts_with(&line)), "{what}: {:?}", s.flashes.notes);
                    assert!(!s.screen.picture_known(), "{what}: the plane has the staged grays");
                    assert!(s.flashes.wake_in(now, &flash::PenNow::default(), false).is_some(), "{what}: still owed");
                }
                None => {
                    assert_eq!(took(planes).len(), cleans + 1, "{what}: sent");
                    assert!(s.flashes.notes.iter().any(|l| l.starts_with("display: a region clean said, no flash")), "{what}: {:?}", s.flashes.notes);
                    assert!(s.screen.picture_known(), "{what}: the record holds: live ink goes by the rule");
                }
            }
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
        // a stopped clean goes again when the gate next opens, staged afresh: after the hold that
        // follows the lift at the right edge
        let (mut s, w, r, _gray, planes, path) = through_the_driver("staged-again");
        let mut ev = InEvent::default();
        let cleans = took(planes).len();
        let now = now_ms();
        s.flashes.want(now.wrapping_sub(400));
        let pen = s.pens.pen_now(now);
        assert!(s.flashes.poll(now, &pen, false));
        send(w, &[finger_at(wire::TOUCH_DOWN, 1900.0, 1300.0)]);
        clean_due(&mut s, now_ms());
        assert_eq!(took(planes).len(), cleans);
        send(w, &[finger_at(wire::TOUCH_UP, 1900.0, 1300.0)]);
        read_all(&mut s, &mut ev);
        let (lifted, edge) = s.pens.lifts.last().unwrap();
        assert!(edge);
        flash_round_at(&mut s, lifted.wrapping_add(400));
        assert_eq!(took(planes).len(), cleans);
        flash_round_at(&mut s, lifted.wrapping_add(600));
        assert_eq!(took(planes).len(), cleans + 1);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
        // with the lab's region clean and the flash, a stop sends neither: no word to the shell
        let (mut s, w, r, _gray, planes, path) = through_the_driver("staged-both");
        let (wr, ww) = pipe();
        // SAFETY: getpid has no preconditions.
        MAIN_PID.store(unsafe { libc::getpid() }, Relaxed);
        s.output_fd = ww;
        s.screen.set_lab(lab::Lab { clean: lab::Clean::Both { mode: 3, flags: 0 }, ..lab::Lab::default() });
        let cleans = took(planes).len();
        let now = now_ms();
        s.flashes.want(now.wrapping_sub(400));
        let pen = s.pens.pen_now(now);
        assert!(s.flashes.poll(now, &pen, false));
        send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
        clean_due(&mut s, now_ms());
        assert_eq!((took(planes).len(), drain(wr)), (cleans, String::new()));
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
        close(wr);
        close(ww);
    }

    // ---- the clean's strips (screen.rs, region_clean_with; `staged_news`) ----

    /// What the pens' hooks saw while a clean was staged in strips: at each read (the batch hook),
    /// the watched byte of the stand-ins' buffer (`at`) and the driver's calls so far; the read each
    /// pen sample came in (the sample hook, from 1); and a record the batch hook sends to the shell's
    /// pipe at its read of that number, as though it came while the next strip was staged.
    struct Rig {
        gray: *mut screen::tests::StandIn,
        planes: *mut screen::tests::StandIn,
        at: usize,
        reads: Vec<(u8, usize)>,
        samples: Vec<usize>,
        send: Option<(usize, i32, wire::Record)>,
    }

    thread_local! {
        static RIG: RefCell<Option<Rig>> = const { RefCell::new(None) };
    }

    fn rig_batch() {
        RIG.with(|r| {
            let mut r = r.borrow_mut();
            let Some(rig) = r.as_mut() else { return };
            rig.reads.push((screen::tests::buf_at(rig.gray, rig.at), screen::tests::took(rig.planes).len()));
            let n = rig.reads.len();
            if let Some((_, fd, record)) = rig.send.take_if(|(at, ..)| *at == n) {
                send(fd, &[record]);
            }
        });
    }

    fn rig_sample(_e: &mut InEvent) {
        RIG.with(|r| {
            if let Some(rig) = r.borrow_mut().as_mut() {
                rig.samples.push(rig.reads.len() + 1);
            }
        });
    }

    /// A State through the driver with a screen of 64 x 300 (five strips, the last of 44 rows)
    /// whose shared screen holds another gray (100) than the panel was told (200), the pens' hooks
    /// on the rig, and the byte watched the first of the last strip's (the State, the pipe's write
    /// end, its read end, the planes' stand-in, the shared screen's path, the byte's value before
    /// the staging and after).
    #[allow(clippy::type_complexity)]
    fn rigged(name: &str, send: Option<(usize, wire::Record)>) -> (State, i32, i32, *mut screen::tests::StandIn, std::path::PathBuf, u8, u8) {
        let (mut s, w, r, gray, planes, path) = through_the_driver_of(name, 64, 300);
        screen::tests::shared_write(&mut s.screen).fill(255 - 100);
        let at = (4 * screen::CLEAN_STRIP_ROWS * 1920 + 10) as usize;
        let before = screen::tests::buf_at(gray, at);
        assert_eq!((before, (300 + screen::CLEAN_STRIP_ROWS - 1) / screen::CLEAN_STRIP_ROWS), (200 >> 4, 5));
        s.pens.batch_hook = Some(rig_batch);
        s.pens.sample_hook = Some(rig_sample);
        RIG.set(Some(Rig { gray, planes, at, reads: Vec::new(), samples: Vec::new(), send: send.map(|(at, record)| (at, w, record)) }));
        (s, w, r, planes, path, before, 100 >> 4)
    }

    #[test]
    fn the_pens_are_read_after_each_strip_of_a_clean_and_their_samples_handed_on_before_the_drivers_call() {
        use screen::tests::took;
        let hover = wire::Record::Pen(wire::Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 1500.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        // the pen comes near as the third strip is staged: its sample is handed on, and the clean
        // goes on (the pen stops nothing: `staged_news`)
        let (mut s, w, r, planes, path, before, staged) = rigged("strips", Some((2, hover)));
        let cleans = took(planes).len();
        let now = now_ms();
        s.flashes.want(now.wrapping_sub(400));
        let pen = s.pens.pen_now(now);
        assert!(s.flashes.poll(now, &pen, false));
        clean_due(&mut s, now);
        let rig = RIG.take().unwrap();
        // one read after each of the five strips, each before the driver's call; the last strip
        // staged only before the fifth
        let unstaged = (before, cleans);
        assert_eq!(rig.reads, vec![unstaged, unstaged, unstaged, unstaged, (staged, cleans)]);
        // the sample sent at the second read was handed to the hook at the third, two strips and
        // the driver's call before the clean was over
        assert_eq!(rig.samples, vec![3]);
        assert_eq!(took(planes).len(), cleans + 1, "{:?}", s.flashes.notes);
        assert!(s.screen.picture_known(), "the record holds");
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn news_read_between_the_cleans_strips_stops_it_there_with_the_rest_unstaged() {
        use screen::tests::{buf_at, took};
        let news = "the system's window came over the app, or the panel went away or came back";
        let labs = "the display lab's tone or cleaning changed";
        let lab_of = |lab: lab::Lab| wire::Record::Lab(lab.numbers());
        let hover = wire::Record::Pen(wire::Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 1500.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        let cases: [(&str, wire::Record, Option<&str>); 8] = [
            ("the cover", wire::Record::Life(wire::LIFE_COVERED), Some(news)),
            ("a sleep", wire::Record::Life(wire::LIFE_PAUSE), Some(news)),
            ("the lab's tone", lab_of(lab::Lab { tone: lab::Tone::Darker(1), ..lab::Lab::default() }), Some(labs)),
            ("the lab's cleaning", lab_of(lab::Lab { clean: lab::Clean::Region { mode: 4, flags: 0 }, ..lab::Lab::default() }), Some(labs)),
            ("a finger down at the right edge", finger_at(wire::TOUCH_DOWN, 1900.0, 1300.0), Some("a finger at the right edge or the top edge")),
            // (the pen stops nothing, and how live ink goes is none of the clean's)
            ("the pen near", hover, None),
            ("the lab's live ink", lab_of(lab::Lab { live: lab::Live::Split, ..lab::Lab::default() }), None),
            ("a finger down mid-panel", finger_at(wire::TOUCH_DOWN, 900.0, 1300.0), None),
        ];
        for (what, record, stopped) in cases {
            let (mut s, w, r, planes, path, before, staged) = rigged("strips-news", Some((2, record)));
            let at = RIG.with(|r| r.borrow().as_ref().unwrap().at);
            let gray = RIG.with(|r| r.borrow().as_ref().unwrap().gray);
            let cleans = took(planes).len();
            let now = now_ms();
            s.flashes.want(now.wrapping_sub(400));
            let pen = s.pens.pen_now(now);
            assert!(s.flashes.poll(now, &pen, false), "{what}");
            clean_due(&mut s, now);
            let rig = RIG.take().unwrap();
            let unstaged = (before, cleans);
            match stopped {
                Some(why) => {
                    // read at the third look, after the third strip: the last two never staged
                    assert_eq!(rig.reads, vec![unstaged; 3], "{what}");
                    assert_eq!((took(planes).len(), buf_at(gray, at)), (cleans, before), "{what}: no driver call");
                    let line = format!("display: a region clean stopped before the driver ({why}) at {now} ms");
                    assert!(s.flashes.notes.iter().any(|l| l.starts_with(&line)), "{what}: {:?}", s.flashes.notes);
                    assert!(!s.screen.picture_known(), "{what}: the plane has the grays staged so far");
                    assert!(s.flashes.wake_in(now, &flash::PenNow::default(), false).is_some(), "{what}: still owed");
                }
                None => {
                    assert_eq!(rig.reads, vec![unstaged, unstaged, unstaged, unstaged, (staged, cleans)], "{what}");
                    assert_eq!(took(planes).len(), cleans + 1, "{what}: sent ({:?})", s.flashes.notes);
                    assert!(s.screen.picture_known(), "{what}: the record holds");
                }
            }
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn a_clean_the_cap_let_go_under_a_resting_hand_goes_when_the_tip_lands_in_its_staging() {
        // Port issue #10's review: the second look took the pen as it was then, so a tip landing in
        // the staging counted the gate's wait again from 0, and the finger's hold the cap had let go
        // stopped the clean (its record lost just as the writing began).
        use screen::tests::took;
        let tip = |action| wire::Record::Pen(wire::Pen { action, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 1500.0, pressure: 0.3, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        let cases: [(&str, (f32, f32), Vec<wire::Record>); 3] = [
            // a hand resting in the right-edge band, still down as the tip lands
            ("a hand at the right edge", (1900.0, 1300.0), vec![tip(wire::PEN_HOVER), tip(wire::PEN_DOWN)]),
            // one resting mid-panel, still down; and one the system takes away as the pen comes
            ("a hand mid-panel", (900.0, 1300.0), vec![tip(wire::PEN_HOVER), tip(wire::PEN_DOWN)]),
            ("a hand mid-panel the system cancels", (900.0, 1300.0), vec![tip(wire::PEN_HOVER), wire::Record::Touch(wire::Touch { action: wire::TOUCH_CANCEL, index: 0, t_ns: 1, fingers: vec![] }), tip(wire::PEN_DOWN)]),
        ];
        for (what, (x, y), staged) in cases {
            let (mut s, w, r, _gray, planes, path) = through_the_driver("capped");
            let mut ev = InEvent::default();
            // the hand down (read before the flash was wanted: the loop's round would poll it), and
            // resting there EDGE_DOWN_MS on (one at an edge down for less may be a slide's first
            // contact, and holds past the cap: flash.rs, the notes, 4)
            send(w, &[finger_at(wire::TOUCH_DOWN, x, y)]);
            read_all(&mut s, &mut ev);
            let cleans = took(planes).len();
            // wanted 5.4 s ago, never touched by the tip: the cap lets it go under the hand
            let now = now_ms().wrapping_add(flash::EDGE_DOWN_MS);
            s.flashes.want(now.wrapping_sub(flash::HOVER_CAP_MS + 400));
            let pen = s.pens.pen_now(now);
            assert!(pen.finger, "{what}");
            assert!(s.flashes.poll(now, &pen, false), "{what}: the cap");
            // the tip lands while it is staged
            send(w, &staged);
            clean_due(&mut s, now);
            assert_eq!(took(planes).len(), cleans + 1, "{what}: sent ({:?})", s.flashes.notes);
            assert!(s.screen.picture_known(), "{what}: the record holds");
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn a_slide_begun_just_before_the_cap_holds_the_clean_past_it() {
        // Port issue #10's review: the gate asked the cap before the holds after a touch's end, so
        // a clean held to the cap went out in the middle of a slide whose first contact landed
        // just before it. The pen held over the glass after writing; the slide's first contact at
        // the right edge, 150 ms before the cap, and its lift.
        use screen::tests::took;
        let (mut s, w, r, _gray, planes, path) = through_the_driver("before-cap");
        let mut ev = InEvent::default();
        let cleans = took(planes).len();
        let hover = wire::Record::Pen(wire::Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 1500.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        send(w, &[hover]);
        read_all(&mut s, &mut ev);
        let at_cap = now_ms().wrapping_add(150);
        s.flashes.want(at_cap.wrapping_sub(flash::HOVER_CAP_MS));
        send(w, &[finger_at(wire::TOUCH_DOWN, 1912.0, 673.0), finger_at(wire::TOUCH_UP, 1912.0, 673.0)]);
        read_all(&mut s, &mut ev);
        let (lifted, edge) = s.pens.lifts.last().unwrap();
        assert!(edge);
        assert_eq!(took(planes).len(), cleans, "held by the pen near and the touch");
        // the cap: the pen near holds no more, the hold after the lift at the right edge does
        flash_round_at(&mut s, at_cap);
        assert_eq!(took(planes).len(), cleans, "not at the cap");
        flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS - 1));
        assert_eq!(took(planes).len(), cleans);
        // and it goes when that hold has run out
        flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS));
        assert_eq!(took(planes).len(), cleans + 1);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn a_finger_at_an_edge_since_the_word_stops_a_clean_the_cap_let_go() {
        // Port issue #10's review: past the cap the second look asked nothing of a finger, so a
        // slide begun in the staging of a clean the cap let go met it. A touch at an edge down for
        // less than EDGE_DOWN_MS, or just ended, holds it there as at the gate.
        use screen::tests::took;
        let hover = wire::Record::Pen(wire::Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 1500.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        let cases: [(&str, Vec<wire::Record>, &str); 3] = [
            ("a slide's first contact at the right edge", vec![finger_at(wire::TOUCH_DOWN, 1912.0, 673.0)], "a finger at the right edge or the top edge"),
            ("a flick from the top edge", vec![finger_at(wire::TOUCH_DOWN, 1329.0, 11.0), finger_at(wire::TOUCH_UP, 1329.0, 40.0)], "finger lifted at the top edge "),
            ("a tap at the right edge", vec![finger_at(wire::TOUCH_DOWN, 1900.0, 900.0), finger_at(wire::TOUCH_UP, 1900.0, 900.0)], "finger lifted at the right edge "),
        ];
        for (what, staged, why) in cases {
            let (mut s, w, r, _gray, planes, path) = through_the_driver("capped-fresh");
            let mut ev = InEvent::default();
            // the pen held over the glass, never touching: the cap lets the flash go
            send(w, std::slice::from_ref(&hover));
            read_all(&mut s, &mut ev);
            let cleans = took(planes).len();
            let now = now_ms();
            s.flashes.want(now.wrapping_sub(flash::HOVER_CAP_MS + 400));
            let pen = s.pens.pen_now(now);
            assert!(pen.near, "{what}");
            assert!(s.flashes.poll(now, &pen, false), "{what}: the cap");
            // the touch comes while it is staged (a moment after the word, as the staging takes)
            send(w, &staged);
            std::thread::sleep(std::time::Duration::from_millis(3));
            clean_due(&mut s, now_ms());
            assert_eq!(took(planes).len(), cleans, "{what}: no driver call");
            let line = format!("display: a region clean stopped before the driver ({why}");
            assert!(s.flashes.notes.iter().any(|l| l.starts_with(&line)), "{what}: {:?}", s.flashes.notes);
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn past_the_cap_a_flick_from_the_top_edge_that_stopped_a_clean_holds_it_while_a_finger_is_down_elsewhere() {
        // Port issue #10's second verification: a flick from the top edge ended in the staging of a
        // clean the cap let go, and a finger landed mid-page after it. The second look stopped the
        // clean for the flick's end, but the gate held only for the last lift (none while a finger
        // is down) and a finger down holds nothing past the cap: the next round said it again at
        // once, and its second look stopped it again, each stop a staging and the panel's record.
        use screen::tests::took;
        let (mut s, w, r, planes, path, _ev) = hovering("top-then-mid");
        let cleans = took(planes).len();
        let now = now_ms();
        s.flashes.want(now.wrapping_sub(flash::HOVER_CAP_MS + 400));
        let pen = s.pens.pen_now(now);
        assert!(s.flashes.poll(now, &pen, false), "the cap");
        send(w, &[finger_at(wire::TOUCH_DOWN, 1329.0, 11.0), finger_at(wire::TOUCH_UP, 1329.0, 40.0), finger_at(wire::TOUCH_DOWN, 900.0, 1200.0)]);
        std::thread::sleep(std::time::Duration::from_millis(3));
        clean_due(&mut s, now_ms());
        assert_eq!(took(planes).len(), cleans, "stopped");
        assert!(s.flashes.notes.iter().any(|l| l.starts_with("display: a region clean stopped before the driver (finger lifted at the top edge ")), "{:?}", s.flashes.notes);
        // the flick's end holds it at the gate while the finger mid-page is down
        let now = now_ms();
        let edges = s.pens.at_edges(now);
        assert!(!edges.down && s.pens.pen_now(now).finger, "{edges:?}");
        let flicked = now.wrapping_sub(edges.top_ms.unwrap());
        for ms in [10, 150, flash::FINGER_AWAY_MS - 1] {
            let pen = s.pens.pen_now(flicked.wrapping_add(ms));
            assert!(!s.flashes.poll(flicked.wrapping_add(ms), &pen, false), "{ms} ms after the flick ({:?})", s.flashes.notes);
        }
        // and FINGER_AWAY_MS after it the clean goes, once, the finger still down
        flash_round_at(&mut s, flicked.wrapping_add(flash::FINGER_AWAY_MS));
        assert_eq!(took(planes).len(), cleans + 1, "{:?}", s.flashes.notes);
        assert!(s.pens.pen_now(now_ms()).finger);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    /// `through_the_driver` with the pen held over the glass (near, never touching), as while
    /// reading: rule 2 holds a flash HOVER_CAP_MS, and the cap lets it go.
    #[allow(clippy::type_complexity)]
    fn hovering(name: &str) -> (State, i32, i32, *mut screen::tests::StandIn, std::path::PathBuf, InEvent) {
        let (mut s, w, r, _gray, planes, path) = through_the_driver(name);
        let mut ev = InEvent::default();
        let hover = wire::Record::Pen(wire::Pen { action: wire::PEN_HOVER, tool: wire::TOOL_TIP, buttons: 0, flags: 0, x: 900.0, y: 1500.0, pressure: 0.0, tilt_x: 0.0, tilt_y: 0.0, t_ns: 2 });
        send(w, &[hover]);
        read_all(&mut s, &mut ev);
        assert!(s.pens.pen_now(now_ms()).near);
        (s, w, r, planes, path, ev)
    }

    /// When the touch going on at an edge came down (now_ms: when its first record was read).
    fn edge_touch_began(s: &State) -> u32 {
        let now = now_ms();
        let edges = s.pens.at_edges(now);
        assert!(edges.down, "{edges:?}");
        now.wrapping_sub(edges.began_ms.unwrap())
    }

    #[test]
    fn a_slide_begun_in_the_staging_of_a_clean_the_cap_let_go_holds_it_to_its_own_end() {
        // Port issue #10's verification: past the cap, the second look stopped a clean for a slide's
        // first contact, and the next round said it again at once (the gate held only for a touch's
        // end past the cap), and its second look took the contact for one from before the word: the
        // clean went to the driver in the middle of the slide. The gate lets it go 400 ms past the
        // cap, or 900 ms past it, as when an earlier touch's hold kept it till then (the stop then
        // counts the bound past the cap from itself: from the cap, 100 ms of it would be left), or
        // at the bound, TOUCH_PAST_CAP_MS past the cap, or 1500 ms past it, as when a word came late
        // in the last hold and its burst ran on (the second verification: the second look took the
        // bound from the cap, so with a staging longer than the stand-in's few ms one let go in the
        // last staging's length before the bound, or later, was not stopped).
        use screen::tests::took;
        for past in [400, 900, flash::TOUCH_PAST_CAP_MS, 1500] {
            let (mut s, w, r, planes, path, mut ev) = hovering("staged-slide");
            let cleans = took(planes).len();
            let now = now_ms();
            s.flashes.want(now.wrapping_sub(flash::HOVER_CAP_MS + past));
            let pen = s.pens.pen_now(now);
            assert!(s.flashes.poll(now, &pen, false), "{past}: the cap");
            // the slide's first contact lands at the right edge while the clean is staged (a moment
            // after the word, as the staging takes): stopped
            std::thread::sleep(std::time::Duration::from_millis(3));
            send(w, &[finger_at(wire::TOUCH_DOWN, 1912.0, 673.0)]);
            clean_due(&mut s, now_ms());
            assert_eq!(took(planes).len(), cleans, "{past}: stopped");
            assert!(s.flashes.notes.iter().any(|l| l.starts_with("display: a region clean stopped before the driver (a finger at the right edge or the top edge)")), "{past}: {:?}", s.flashes.notes);
            // the rounds while it is down: nothing goes
            let landed = edge_touch_began(&s);
            for ms in [1, 100, 200, 300] {
                flash_round_at(&mut s, landed.wrapping_add(ms));
                assert_eq!(took(planes).len(), cleans, "{past}: the contact down {ms} ms ({:?})", s.flashes.notes);
            }
            // it lifts: EDGE_AWAY_MS on, the clean goes, once
            send(w, &[finger_at(wire::TOUCH_UP, 1912.0, 1100.0)]);
            read_all(&mut s, &mut ev);
            let (lifted, edge) = s.pens.lifts.last().unwrap();
            assert!(edge);
            flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS - 1));
            assert_eq!(took(planes).len(), cleans, "{past}");
            flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS));
            assert_eq!(took(planes).len(), cleans + 1, "{past}: {:?}", s.flashes.notes);
            flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS + 100));
            assert_eq!(took(planes).len(), cleans + 1, "{past}: once");
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn a_slide_starting_just_before_the_cap_holds_the_clean_through_its_contacts() {
        // Port issue #10's verification: the cap ended a finger's hold, and a touch's end had not
        // come, so a slide's first contact still down at the cap held nothing: the clean was said
        // there, and its second look let it go into the slide. 12:23:21's two contacts (118 and 53
        // ms, 24 ms apart), the first landing 40 ms before the cap.
        use screen::tests::took;
        let (mut s, w, r, planes, path, mut ev) = hovering("before-cap-down");
        let cleans = took(planes).len();
        send(w, &[finger_at(wire::TOUCH_DOWN, 1912.0, 674.0)]);
        read_all(&mut s, &mut ev);
        let landed = edge_touch_began(&s);
        let at_cap = landed.wrapping_add(40);
        s.flashes.want(at_cap.wrapping_sub(flash::HOVER_CAP_MS));
        for ms in [40, 41, 117] {
            flash_round_at(&mut s, landed.wrapping_add(ms));
            assert_eq!(took(planes).len(), cleans, "the first contact down {ms} ms ({:?})", s.flashes.notes);
        }
        send(w, &[finger_at(wire::TOUCH_UP, 1912.0, 700.0)]);
        read_all(&mut s, &mut ev);
        let (lifted, _) = s.pens.lifts.last().unwrap();
        flash_round_at(&mut s, lifted.wrapping_add(23));
        assert_eq!(took(planes).len(), cleans, "between the contacts");
        send(w, &[finger_at(wire::TOUCH_DOWN, 1884.0, 999.0)]);
        read_all(&mut s, &mut ev);
        let landed = edge_touch_began(&s);
        flash_round_at(&mut s, landed.wrapping_add(52));
        assert_eq!(took(planes).len(), cleans, "the second contact down");
        send(w, &[finger_at(wire::TOUCH_UP, 1884.0, 1050.0)]);
        read_all(&mut s, &mut ev);
        let (lifted, edge) = s.pens.lifts.last().unwrap();
        assert!(edge);
        flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS - 1));
        assert_eq!(took(planes).len(), cleans);
        flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS));
        assert_eq!(took(planes).len(), cleans + 1, "{:?}", s.flashes.notes);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn a_slide_whose_contact_is_down_across_the_cap_holds_the_clean_to_its_lift_and_past_it() {
        // Port issue #10's verification: a slow slide's one contact at the right edge, from 100 ms
        // before the cap to 300 ms after it (its staging's second look too saw it down, begun before
        // the word, and let the clean go).
        use screen::tests::took;
        let (mut s, w, r, planes, path, mut ev) = hovering("across-cap");
        let cleans = took(planes).len();
        send(w, &[finger_at(wire::TOUCH_DOWN, 1900.0, 800.0)]);
        read_all(&mut s, &mut ev);
        let landed = edge_touch_began(&s);
        s.flashes.want(landed.wrapping_add(100).wrapping_sub(flash::HOVER_CAP_MS));
        for ms in [99, 100, 101, 250, 399] {
            flash_round_at(&mut s, landed.wrapping_add(ms));
            assert_eq!(took(planes).len(), cleans, "the contact down {ms} ms ({:?})", s.flashes.notes);
        }
        send(w, &[finger_at(wire::TOUCH_UP, 1900.0, 1300.0)]);
        read_all(&mut s, &mut ev);
        let (lifted, edge) = s.pens.lifts.last().unwrap();
        assert!(edge);
        flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS - 1));
        assert_eq!(took(planes).len(), cleans);
        flash_round_at(&mut s, lifted.wrapping_add(flash::EDGE_AWAY_MS));
        assert_eq!(took(planes).len(), cleans + 1, "{:?}", s.flashes.notes);
        drop(s);
        let _ = std::fs::remove_file(&path);
        close(r);
        close(w);
    }

    #[test]
    fn a_hand_come_to_rest_at_the_right_edge_holds_a_clean_past_the_cap_edge_down_ms_at_most() {
        // A touch at the right edge down for less than EDGE_DOWN_MS may be a slide's first contact,
        // and holds a clean past the cap (flash.rs, the notes, 4); one down longer is a hand resting
        // there, and the clean goes with it still down: the bound. The hand lands 50 ms before the
        // cap, or while the clean the cap let go is staged, and stays.
        use screen::tests::took;
        for staged in [false, true] {
            let (mut s, w, r, planes, path, mut ev) = hovering("resting-edge");
            let cleans = took(planes).len();
            if staged {
                let now = now_ms();
                s.flashes.want(now.wrapping_sub(flash::HOVER_CAP_MS + 400));
                let pen = s.pens.pen_now(now);
                assert!(s.flashes.poll(now, &pen, false), "the cap");
                std::thread::sleep(std::time::Duration::from_millis(3));
                send(w, &[finger_at(wire::TOUCH_DOWN, 1900.0, 1300.0)]);
                clean_due(&mut s, now_ms());
                assert_eq!(took(planes).len(), cleans, "stopped");
            } else {
                send(w, &[finger_at(wire::TOUCH_DOWN, 1900.0, 1300.0)]);
                read_all(&mut s, &mut ev);
                let landed = edge_touch_began(&s);
                s.flashes.want(landed.wrapping_add(50).wrapping_sub(flash::HOVER_CAP_MS));
                flash_round_at(&mut s, landed.wrapping_add(50));
                assert_eq!(took(planes).len(), cleans, "at the cap");
            }
            let landed = edge_touch_began(&s);
            for ms in [100, flash::EDGE_DOWN_MS - 1] {
                flash_round_at(&mut s, landed.wrapping_add(ms));
                assert_eq!(took(planes).len(), cleans, "staged {staged}: the hand down {ms} ms ({:?})", s.flashes.notes);
            }
            flash_round_at(&mut s, landed.wrapping_add(flash::EDGE_DOWN_MS));
            assert_eq!(took(planes).len(), cleans + 1, "staged {staged}: {:?}", s.flashes.notes);
            assert!(s.pens.at_edges(now_ms()).down, "the hand still down");
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn the_cover_line_names_the_clean_that_went_out_just_before_it() {
        use screen::tests::took;
        // Port issue #10's review: the device check reads this line first after a darkening, and
        // nothing pinned that clean_due tells the flashes what went out. A region clean (the display
        // lab's default) and the firmware's flash's word, each followed by the system's window.
        for (lab, what) in [(lab::Lab::default(), "a region clean"), (lab::Lab { clean: lab::Clean::Flash, ..lab::Lab::default() }, "the flash's word")] {
            let (mut s, w, r, _gray, planes, path) = through_the_driver("went-out");
            s.screen.set_lab(lab);
            let cleans = took(planes).len();
            let now = now_ms();
            s.flashes.want(now.wrapping_sub(400));
            let pen = s.pens.pen_now(now);
            assert!(s.flashes.poll(now, &pen, false), "{what}");
            clean_due(&mut s, now);
            assert_eq!(took(planes).len(), cleans + usize::from(what == "a region clean"), "{what}");
            send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
            s.pens.read();
            panel_news(&mut s);
            let line = s.flashes.notes.iter().find(|l| l.starts_with("display: the system's window came over the app: ")).unwrap_or_else(|| panic!("{what}: {:?}", s.flashes.notes));
            let before = line.strip_prefix("display: the system's window came over the app: the last clean went out ").unwrap_or_else(|| panic!("{what}: {line}"));
            let (ms, rest) = before.split_once(" ms before (").unwrap_or_else(|| panic!("{what}: {line}"));
            assert!(ms.parse::<u32>().is_ok_and(|ms| ms < 1000), "{what}: {line}");
            assert!(rest.starts_with(&format!("{what}); nothing waits; ")), "{what}: {line}");
            drop(s);
            let _ = std::fs::remove_file(&path);
            close(r);
            close(w);
        }
    }

    #[test]
    fn the_labs_numbers_sent_before_a_resume_are_in_force_when_the_resume_is_read() {
        let (r, w) = pipe();
        let mut pens = pens::Pens::default();
        (pens.fd, pens.w, pens.h) = (r, 100.0, 100.0);
        let mut s = State { screen: screen::Screen::default(), pens, flashes: flash::Flashes::default(), output_fd: -1, clean_busy: 0, redrawn: redrawn::Redrawn::default(), links: false };
        assert_eq!(s.pens.open(), 0);
        let mut ev = InEvent::default();
        assert_eq!(s.screen.lab(), lab::Lab::default());
        send(w, &[wire::Record::Life(wire::LIFE_PAUSE)]);
        poll_piece(&mut s, &mut ev, 0);
        // back from the Lab: its numbers, then the resume, read in one go
        let chosen = lab::Lab { live: lab::Live::Split, clean: lab::Clean::Both { mode: 4, flags: 0 }, tone: lab::Tone::Darker(0), live_flags: 5 };
        send(w, &[wire::Record::Lab(chosen.numbers()), wire::Record::Life(wire::LIFE_RESUME)]);
        assert_eq!(poll_piece(&mut s, &mut ev, 0).0, 1);
        assert_eq!(ev.type_, InType::Wake);
        assert_eq!(s.screen.lab(), chosen);
        assert!(s.pens.lab.is_none(), "taken");
        // a shell of another build naming live ink in gray, a mode that changes the driver's state
        // and the retired Ink (binary): the defaults for those, the Ink never read
        send(w, &[wire::Record::Lab([lab::LIVE_FAST_GRAY_GONE, 17, 1, lab::CLEAN_REGION, 17, 0, 2, 3, 9])]);
        poll_piece(&mut s, &mut ev, 0);
        assert_eq!(s.screen.lab(), lab::Lab { tone: lab::Tone::Darker(1), ..lab::Lab::default() });
        // the dots, in the notes app's flags 5
        let dots = lab::Lab { live: lab::Live::FastBinary, live_flags: 5, ..lab::Lab::default() };
        send(w, &[wire::Record::Lab(dots.numbers())]);
        poll_piece(&mut s, &mut ev, 0);
        assert_eq!(s.screen.lab(), dots);
        // Restore: the defaults
        send(w, &[wire::Record::Lab(lab::Lab::default().numbers())]);
        poll_piece(&mut s, &mut ev, 0);
        assert_eq!(s.screen.lab(), lab::Lab::default());
        close(r);
        close(w);
    }

    #[test]
    fn the_start_takes_the_labs_numbers_from_the_environment() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let config = |lab: Option<&str>| Config { w: 10, h: 10, input_fd: -1, output_fd: -1, lab: lab.map(str::to_string), ..Config::default() };
        configure(config(Some("2,0,0,2,4,0,3,1,5")));
        assert_eq!(with(|s| s.screen.lab()), lab::Lab { live: lab::Live::Split, clean: lab::Clean::Both { mode: 4, flags: 0 }, tone: lab::Tone::Darker(2), live_flags: 5 });
        // a 0.32 shell's notes app's way (Solid, binary with no second pass): the rule, the Ink never read
        configure(config(Some("3,0,0,1,3,0,0,4,1")));
        assert_eq!(with(|s| s.screen.lab()), lab::Lab::default());
        configure(config(Some("0,0,0,1,3,0,0,0,1")));
        assert_eq!(with(|s| s.screen.lab()), lab::Lab { live: lab::Live::FastBinary, ..lab::Lab::default() }, "the dots");
        // a 0.31 shell's eight: live ink flags 1
        configure(config(Some("2,0,0,2,4,0,3,1")));
        assert_eq!(with(|s| s.screen.lab()), lab::Lab { live: lab::Live::Split, clean: lab::Clean::Both { mode: 4, flags: 0 }, tone: lab::Tone::Darker(2), live_flags: 1 });
        // a 0.30 shell's seven: its live ink in gray the default
        configure(config(Some("1,12,0,0,3,0,3")));
        assert_eq!(with(|s| s.screen.lab()), lab::Lab { clean: lab::Clean::Flash, tone: lab::Tone::Darker(2), ..lab::Lab::default() });
        for given in [None, Some("garbage"), Some("1,0,0,1,18,0,0,0"), Some("3,0,0,1,3,0,0,0,1,0"), Some("3,0,0,1,3,0,0,0,7")] {
            configure(config(given));
            assert_eq!(with(|s| s.screen.lab()), lab::Lab::default(), "{given:?}");
        }
        OUT_FD.store(-1, Relaxed);
    }

    // ---- the settle (the core's display_settle_area: settle_with, screen.rs) ----

    /// The thread's State as a settle finds it: a screen on one plane, 64 x 240 at (0, 0), with its
    /// shared screen (named `name`) and a page of one gray drawn whole (the record holds), and pens
    /// reading a pipe. (The page, the pipe's write end, its read end, the shared screen's path.)
    fn settling(name: &str) -> (Canvas, i32, i32, std::path::PathBuf) {
        use screen::tests::{plain, share, through_one_plane};
        let (r, w) = pipe();
        let (mut screen, ..) = through_one_plane(64, 240, 0, 0);
        let path = share(&mut screen, name);
        let page = plain(64, 240, 230);
        screen.present(&page, Rect { x: 0, y: 0, w: 64, h: 240 }, RefreshMode::Ui, false);
        assert!(screen.picture_known());
        let mut pens = pens::Pens::default();
        (pens.fd, pens.w, pens.h) = (r, 100.0, 100.0);
        assert_eq!(pens.open(), 0);
        with(|s| {
            s.screen = screen;
            s.pens = pens;
        });
        (page, w, r, path)
    }

    /// The thread's State as it was before `settling`.
    fn settled(w: i32, r: i32, path: std::path::PathBuf) {
        with(|s| {
            s.screen = screen::Screen::default();
            s.pens = pens::Pens::default();
        });
        close(r);
        close(w);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_settle_pumps_between_its_strips_outside_its_holds() {
        let (mut page, w, r, path) = settling("settle-pumps");
        let rect = Rect { x: 0, y: 20, w: 64, h: 200 };
        let free = |pumps: &mut u32| {
            *pumps += 1;
            STATE.with(|s| assert!(s.try_borrow_mut().is_ok(), "the pump ran inside a hold of the State"));
        };
        // nothing differs: after each of the three full strips, and once more before the empty answer
        let mut pumps = 0;
        assert_eq!(settle_with(&page, rect, || free(&mut pumps)), RECT_EMPTY);
        assert_eq!(pumps, 4);
        // a pixel in the last strip differs: the three, and no wait follows
        page.px[(210 * page.stride + 30) as usize] = 0;
        let mut pumps = 0;
        assert_eq!(settle_with(&page, rect, || free(&mut pumps)), Rect { x: 27, y: 207, w: 7, h: 7 });
        assert_eq!(pumps, 3);
        assert_eq!(with(|s| (s.screen.settles().quiet, s.screen.settles().part)), (1, 1));
        settled(w, r, path);
    }

    #[test]
    fn news_read_in_the_middle_of_a_settle_answers_it_whole() {
        // (the work pump beats: the statics' turn)
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (page, w, r, path) = settling("settle-news");
        let rect = Rect { x: 0, y: 20, w: 64, h: 200 };
        let whole_of = |why: SettleWhole| with(|s| s.screen.settles().whole[why as usize]);
        // gone, and the whole picture again: quiet
        let exposed = |rect: Rect| {
            send(w, &[wire::Record::Life(wire::LIFE_EXPOSED)]);
            pump();
            with(|s| {
                panel_news(s);
                s.screen.present(&page, Rect { x: 0, y: 0, w: 64, h: 240 }, RefreshMode::Ui, false);
            });
            assert_eq!(settle_with(&page, rect, pump), RECT_EMPTY);
        };
        // The pump sends the system's window over the app at its call number `at`, and counts.
        let covered_at = |rect: Rect, at: u32| {
            let mut pumps = 0;
            let d = settle_with(&page, rect, || {
                pumps += 1;
                if pumps == at {
                    send(w, &[wire::Record::Life(wire::LIFE_COVERED)]);
                }
                pump();
            });
            (d, pumps)
        };
        // read by the pump after the first strip: the next strip's hold forgets the record, the
        // stamp moves, the walk ends there, and the answer is the rect whole
        assert_eq!(covered_at(rect, 1), (rect, 1));
        assert_eq!(whole_of(SettleWhole::Changed), 1);
        assert!(with(|s| s.pens.covered && !s.screen.picture_known()));
        // while it is there, no frame is known
        assert_eq!((settle_with(&page, rect, pump), whole_of(SettleWhole::NoFrame)), (rect, 1));
        exposed(rect);
        // read by the last pump, which no strip's hold follows: after the last of three full
        // strips, or before the empty answer after three and eight rows. The last hold forgets the
        // record and the end finds the stamp moved: the rect whole, not a quiet answer.
        for (h, last, changed) in [(192, 3, 2), (200, 4, 3)] {
            let rect = Rect { x: 0, y: 20, w: 64, h };
            assert_eq!(covered_at(rect, last), (rect, last), "{h} rows");
            assert_eq!(whole_of(SettleWhole::Changed), changed, "{h} rows");
            assert!(with(|s| s.pens.covered && !s.screen.picture_known()), "{h} rows");
            exposed(rect);
        }
        settled(w, r, path);
    }
}
