//! The display half: the core's 8-bit gray screen onto the panel.
//!
//! With the driver (the fast path): two sessions over the app's rectangle of the panel, one for
//! gray region updates and one for the fast black and white ones. The core's refresh modes map as
//!
//! | the core asks | the panel gets |
//! |---|---|
//! | Fast (live ink) | a fast binary update: the rect in black and white dots (an ordered dither) |
//! | Ui | a gray update of the rect; a flash after it when it is half the panel or more, unless nobody asked for it (note 5) |
//! | Clean | a gray update of the rect, then a flash (note 5) |
//! | Full | a gray update of the whole screen, then a flash (note 5) |
//!
//! The display lab (lab.rs, the shell's "Grimoire Lab" screen) switches these at run time: live
//! ink as dots (the default), by the core's rule left of the middle (split), or solid (the notes
//! app's way: each pixel the pen darkens black, nothing else sent), and the flags of its requests
//! (1, or the notes app's 5); a region update of the refreshed area in a mode of the owner's
//! (`region_clean`, the default since 0.31), the firmware's flash, or both; a tone curve on the
//! grays a gray update stages (`Lut`); and the pen's strokes crisp when they settle (`crisp_area`,
//! crisp.rs: ink pixels only, pencil kept gray), or binary with no second pass (the settle sends
//! only what differs from the panel, `differs`). Modes that change the driver's state, and the
//! ones the driver refused in probe 0.9 (0, 22, 23), are never sent (`lab_update`).
//!
//! An update is sent whatever its own session sent before, wherever the other session or the
//! system may have drawn since (notes 2 and 6). What the panel taught (the owner's tablet,
//! 2026-11-11 to 13, by the probe app's tests and his own eyes):
//!
//! 1. **The two update kinds overwrite each other.** A gray update removes what the fast one drew
//!    and the reverse, also when asked back to back. Nothing the fast kind draws needs the fast
//!    kind to erase it.
//! 2. **A session's memory of what it sent is not what the panel shows.** The vendored core skips
//!    an update whose pixels equal what that session last sent. Two sessions draw the same pixels
//!    here, and neither knows of the other: a toolbar drawn in gray and dragged away in fast was
//!    never drawn by the fast session, which saw nothing to change, skipped, and left it on the
//!    glass for good ("permanent etches"; before that, "lots of bleed from previous elements"). So
//!    every update is forced, and the skip never applies.
//! 3. **The firmware's full-frame flash is not for the app's picture.** It redraws through the
//!    system's own path, which renders grays differently (a mid gray came out dark, a ramp's lower
//!    five steps black). Mixed with driver updates it left the screen in patches of two tones
//!    ("oddly segmented", marks in the shape of sheets). Everything goes through the driver.
//! 4. **No passing states.** The driver reads an update's pixels when it gets to the update, not
//!    when it is asked for: a black blink followed at once by the picture came out in bands.
//! 5. **The gray update never flashes.** It moves the pixels that changed and no others, so what
//!    was there before stays as a pale ghost (the owner's photos of build 0.10: the toolbar's
//!    outline along a drag and in the Library, a lighter box beside it on every page). The core's
//!    Full and Clean are the refreshes that are meant to wipe that, so after their gray update a
//!    flash is wanted (`Word::Flash`): the firmware's, which the shell asks for at once on the
//!    platform's word. flash.rs times that word: a moment after the last of a burst, never while
//!    the pen writes, is near or has just gone (live ink sent during the flash comes out half
//!    drawn), and once more at the next pause when live ink met it all the same.
//! 6. **Not the same gray update twice in a row.** The first turn to landscape sends the whole
//!    screen as a Full and again as a Ui 20 ms later (the core's simulator shows both; a later turn
//!    sends the Full alone). Forced through, the second met the first still on its way, and small
//!    strokes came out wrong until the next whole redraw. So the gray session's own skip is let
//!    work where nothing else has drawn since it last sent (`gray_stale` is where something has).
//! 7. **The driver dozes, and only a real change keeps it awake.** After about a quarter of a
//!    second without an update, one of a stroke's first updates waits 41 to 65 ms: the driver is
//!    busy for about that long after the update that wakes it. An update of unchanged pixels does
//!    not keep it awake. Build 0.21 flipped two pixels in every other run of the keep-awake and
//!    wrote down every stroke's first updates (the owner's writing, 2026-11-14): with the two
//!    pixels as they were, 12 of 20 strokes after a pause waited 30 to 65 ms; with the two pixels
//!    flipped and put back by turns, none of 17 did, at pauses of two seconds and with the pen
//!    lifted well away between strokes. So `keep_warm` flips the last two pixels of the panel's
//!    last row every 150 ms, and puts them back when it ends, while the pen or a finger has said
//!    anything in the last three seconds (a hand that lifts between two words takes the pen out
//!    of the digitizer's reach, and a palm often lands before the tip does). A pen that arrives
//!    after a longer pause still meets the wake: the flip goes out at its first record, and the
//!    tip that lands within the driver's 50 to 65 ms waits for the rest of them. Strokes whose
//!    start waited are written down (`stroke_began`), with a count of all of them at each pause.
//! 8. **The tablet's sleep is not the core's.** Told of a sleep, the core draws the picture its
//!    own devices sleep on (the open page over the whole screen, without the toolbar), and at the
//!    wake it draws its screen again at once and a second time 1.5 s later, for what the system
//!    drew on its way out. Here the system shows a sleep screen of its own, and at the wake it
//!    shows the shell's layer, which is painted from the shared screen. Through build 0.17 the
//!    core's sleep picture was staged there, so it was what the wake showed, and what `repaint`
//!    sent through the driver when the focus came back before the core had drawn; the editor's
//!    redraw then followed a whole update still on its way (note 6), and the core's second
//!    redraw, the one meant to settle all this, was skipped as the same gray update twice. The
//!    owner, 2026-11-13: "the sleep screen leaves the toolbar mostly undrawn when screen is woken
//!    (also the sleep screen stays in the background lightly)". So nothing the core presents
//!    while the panel is away is staged or sent: the shared screen keeps the picture from before
//!    the sleep, which is the one the core draws again. And after a wake the core's two whole
//!    pictures are both forced, with one flash, after the second (`Waking`); `repaint` waits
//!    until they are out.
//!
//! Turned: the core draws a logical screen (the panel's size, or its sides swapped when the tablet
//! is held sideways) and names rects on it. The panel, the driver's sessions, the shared screen
//! and the shell's window stay upright: `stage` turns the pixels as it copies them, and everything
//! past it is in the panel's own pixels.
//!
//! A fast update of an eighth of the panel or more (a pinch's or a pan's whole-screen frame) is not
//! the pen's and does not go through the vendored core's session: its three passes over the pixels
//! (a check, a copy, a copy for its own record) took 80 to 110 ms a frame on the owner's tablet.
//! `fast_row` makes the plane's bytes in the one pass the frame needs anyway, and the request goes
//! out through the same driver call, in the fast kind's mode and flags. Such a frame keeps the panel
//! busy for a while, and the driver says nothing when it is done: for LARGE_FRAME_MS from when the
//! core began making one the driver took (frame start to frame start, as the core paces its own
//! previews), and while one it refused is still owed (OWED_BUSY_MS at most), `fast_busy` says so
//! to the core, whose next whole-screen preview (a pinch's, a pen-button zoom's) then waits instead
//! of queueing behind it. One the driver's queue refused is asked for again at the next round of
//! the loop (`settle_owed`): its bytes are still in the plane. A gray update over fast damage still
//! owed replaces it (note 1), so that damage is not owed any more: before, it stayed owed, and the
//! next stroke's first update grew to the whole screen in dots. A gray update that only meets a
//! large frame still owed would be painted over by the frame's older bytes if the plane were asked
//! for again: that frame goes out the gray way instead, from the shared screen, as it does once
//! the system may have drawn, or the driver refused it for OWED_BUSY_MS.
//!
//! The pen's own updates (smaller than that) go by the core's rule for live ink (`ink_rows`, its
//! fbpack): only the pixels whose gray changed are dithered, toward what the panel shows, so gray
//! paper and earlier ink inside the rect stay as they are, and ink over a gray ruling goes black
//! or keeps the gray, never white. The fast session cannot send that: it refuses any pixel that is
//! not black or white. But on this firmware the fast kind and the gray kind draw on the same plane,
//! so the gray bytes of the unchanged pixels are already there, as the last gray update left them:
//! only the changed pixels are written, and the request goes out as a large frame's does. That
//! needs a record of what the panel was last told (`Shadow`); until it holds for the whole panel
//! (after a whole gray picture), a pen update is dithered whole, as before. Where the rule is used
//! is the display lab's live ink (`by_rule_until`): nowhere for the default dots (every pen update
//! dithered whole, as on port main), the left half of the logical screen for the split (the test
//! builds 0.26 to 0.28, to be judged beside the right half's old way; the owner saw no difference,
//! 2026-11-26). Live ink in gray (mode 12, the 0.30 Lab) is gone: the driver refused it with ENOMEM
//! at every pen update. A pen update the driver's queue refused goes out with the next one
//! (`owed_pen`): never the gray way and never alone, for that would put a gray update into a
//! stroke still being drawn.
//!
//! Crisp ink (the display lab's Ink, crisp.rs): while it is on, the pen's updates write down which
//! panel pixels live ink changed (`ink_rows`, with the pen mode on or in the frame just after it;
//! `touch_changed` for the pen's frame in another kind of update: a stroke's last frame merged
//! into a Ui pending at the lift, within TAIL_REACH of its earlier frames, and a large fast frame
//! while the pen is down, a shape snapped under it), and every gray update (the settle, any Ui, a
//! repaint, a region clean, one owed) hands its area to the records, which find the new ink there
//! (and take the touches outside it with it), judge it (pencil stays gray), and give the gray each
//! ink pixel the gate took is shown at (`crisp_area`). A large fast frame off the pen (a pinch's,
//! a pan's), a turn or an inversion loses the records until the next whole gray picture, which the
//! log says (`crisp_lose`). That gray goes into the gray session's
//! pixels or the plane, toned, and into the record of the panel (`Shadow::image`); the record of
//! the core's grays (`Shadow::sent`) and the shared screen keep the core's own, so a repaint or a
//! region clean shows the ink crisp again from them, and the shell's own layer (what a system
//! redraw shows for a moment) shows the core's grays.
//!
//! The notes app's way (0.32; crisp.rs has the why and the threshold). Live ink Solid: while the
//! core's pen mode is on (and in its tail), `ink_rows` writes only the pixels the frame darkened
//! by crisp.rs's SOLID_FROM or more against what the record says the panel shows, and those in
//! black; every other pixel of the rect is left as it is, neither dotted nor whitened, until the
//! settle. Updates without the pen mode (an erase stroke, the lasso) go by the core's rule then,
//! and while the record does not hold, every pen update is dithered whole, as before. The Ink
//! "binary, no second pass": a settle after the pen's ink (a Ui of part of the panel with pen
//! touches to judge, while the record holds) is staged as ever, then only the box of the pixels
//! whose panel level differs from what the record said before is sent (with any pen update still
//! owed inside it), or nothing: a pen stroke Solid drew is not drawn again; pencil, which the
//! gate leaves gray, goes from its live black to the core's grays there. The record then holds
//! exactly as after a whole send (outside the box the panel showed the same levels already); a
//! whole picture, a Clean, a Full, a repaint and a region clean send everything, as ever.
//!
//! Without the driver (an unknown layout, a firmware that refuses): the shell draws. Either way
//! each present copies its rect into the screen both processes share (except while the panel is
//! away: note 8), because the shell repaints from it when the system redraws around something of
//! its own (its toolbar), and the platform repaints from it when that is gone.

use crate::crisp::{self, Records, Settled};
use crate::lab::{self, Ink, Lab, Live, Lut};
use fasteink_sys::{Mode, Planes, Presented, Session};
use grimoire::prelude::*;
use grimoire::util::qlog_str;

/// The 8x8 ordered dither's thresholds: the core's own table for live ink on a 1-bit refresh
/// (fbpack.rs), so a stroke being drawn looks here as it does on the core's other devices.
static BAYER8: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26,
    12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22,
    3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25,
    15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21,
];

/// A gray as black or white for the fast mode, which takes nothing else: dots whose density keeps
/// the gray's darkness, so a light pencil line is as dark while it is drawn as after the gray
/// update that follows the stroke. (A plain cut at mid-gray made light ink vanish until then.)
#[inline]
fn live_dot(v: u8, x: i32, y: i32) -> u8 {
    let threshold = BAYER8[(((y & 7) << 3) | (x & 7)) as usize] as i32 * 4 + 2;
    if v as i32 > threshold {
        255
    } else {
        0
    }
}

/// Live ink Solid on a pixel its frame made lighter (a shape's hold preview, which draws the region
/// again without the freehand stroke and with the snapped shape, and the pen moving on from it,
/// which puts the freehand back and takes the shape away): whether it goes to paper now. The core's
/// rule toward a lighter gray (fbpack.rs, `dither_toward`): paper, or not yet, as often as keeps
/// the average; never a black dot, as the rule's other half would put on a pixel that shows lighter
/// than its new gray. `v` and `shown` are the core's grays (255 paper, before inversion), (x, y)
/// logical, for the dither's place.
#[inline]
fn solid_lighter(v: u8, shown: u8, x: i32, y: i32) -> bool {
    if v <= shown {
        return false;
    }
    if v == 255 {
        return true;
    }
    let threshold = BAYER8[(((y & 7) << 3) | (x & 7)) as usize] as i32 * 4 + 2;
    (v - shown) as i32 * 255 > threshold * (255 - shown as i32)
}

/// What the panel was last told, kept for live ink by the core's rule: its own devices keep the
/// same two records (display_fbink.rs, `g_shown` and `g_previous`), and its fbpack moves only the
/// pixels whose gray changed, and only toward what the panel shows. Re-dithering a pen update's
/// whole rect turned the gray paper and the earlier ink inside it into dots (a halo around every
/// stroke on ruled paper) and put white holes where ink crossed a gray ruling. Two bytes a panel
/// pixel, as there (9.8 MB here).
#[derive(Default)]
struct Shadow {
    /// at each panel pixel, the value the panel was last told, gray or dot, inverted as it shows it
    /// (the sessions' RGBA value, 255 white): fbpack's `shown`
    image: Vec<u8>,
    /// the core's own gray last staged there, before inversion: fbpack's `previous`
    sent: Vec<u8>,
    /// both are true for the whole panel: from a whole gray picture that went out, until the panel
    /// may show something else (the system drew, a turn, inversion, a large fast frame, a refusal).
    /// Until then a pen update is dithered whole, as before the rule.
    known: bool,
    /// what took that away last, how many pen updates were dithered whole for want of it since
    /// (where the rule would have been used), and how many times the log heard of that
    lost_to: &'static str,
    whole_since: u32,
    told: u32,
}

impl Shadow {
    /// The panel may show something other than the record now (`why`, for the log).
    fn forget(&mut self, why: &'static str) {
        if self.known {
            self.known = false;
            self.lost_to = why;
        }
    }
    /// A whole gray picture went out: the record holds for the whole panel. Written down when pen
    /// updates were dithered whole for want of it (the first few times), since a judgment of the
    /// rule by eye needs to know when it was not used: the system's side menu is enough. (Through
    /// ink1 any touch of the side strip was, a resting hand's too: "lost to the system's drawing",
    /// with thousands of pen updates dithered whole, dozens of times a run.)
    fn learn(&mut self) {
        if !self.known && self.whole_since > 0 && self.told < SHADOW_TOLD {
            self.told += 1;
            qlog_str(&format!(
                "display: the panel's picture is known again (lost to {}); {} pen updates were dithered whole meanwhile",
                if self.lost_to.is_empty() { "the start" } else { self.lost_to },
                self.whole_since
            ));
        }
        self.whole_since = 0;
        self.known = true;
    }
}

/// How many times `Shadow::learn` writes down what was dithered whole before it.
const SHADOW_TOLD: u32 = 20;

/// How many turns have their first whole gray pictures written down, and how many of those
/// pictures each (`present`): the first turn to landscape sends the whole screen as a Full and
/// again as a Ui (note 6), and whether the second went out forced is what one turn in the log
/// should tell.
const TURNS_TOLD: u32 = 8;
const TURN_WHOLES: u8 = 3;

/// What `ink_rows` leaves in its output for a pixel it did not move: a fast frame's pixels are only
/// ever 0 and 255.
const KEPT: u8 = 1;

/// How many of the pen's updates by the core's rule are written down with what they took, to hold
/// against the fast session's way they replace.
const PEN_TIMED: u32 = 20;

/// Where the core's own devices put logical (lx, ly) on a pw x ph panel turned `rot` quarters
/// (display_fbink.rs, to_fb).
fn to_fb(rot: i32, pw: i32, ph: i32, lx: i32, ly: i32) -> (i32, i32) {
    match rot & 3 {
        1 => (ly, ph - 1 - lx),
        2 => (pw - 1 - lx, ph - 1 - ly),
        3 => (pw - 1 - ly, lx),
        _ => (lx, ly),
    }
}

/// The screen both processes map: one byte a pixel, row after row, as ink (255 black, 0 white),
/// which is what the shell's layer draws with.
pub(crate) struct Shared {
    at: *mut u8,
    len: usize,
}

impl Shared {
    pub(crate) fn open(path: &str, len: usize) -> Result<Shared, String> {
        let c = std::ffi::CString::new(path).map_err(|_| "the screen file's name holds a NUL".to_string())?;
        // SAFETY: open reads the NUL-terminated path; ftruncate and mmap act on the descriptor it
        // returned, checked first; the mapping is shared and outlives the descriptor.
        unsafe {
            let fd = libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC, 0o600);
            if fd < 0 {
                return Err(format!("open {path}: {}", std::io::Error::last_os_error()));
            }
            if libc::ftruncate(fd, len as libc::off_t) != 0 {
                let e = std::io::Error::last_os_error();
                libc::close(fd);
                return Err(format!("size {path}: {e}"));
            }
            let at = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
            let e = std::io::Error::last_os_error();
            libc::close(fd);
            if at == libc::MAP_FAILED {
                return Err(format!("map {path}: {e}"));
            }
            Ok(Shared { at: at as *mut u8, len })
        }
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: at points at len mapped bytes for as long as self lives, and only this thread
        // writes them (the shell reads; a torn read there shows for one frame at most).
        unsafe { std::slice::from_raw_parts_mut(self.at, self.len) }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the mapping made in open, unmapped once.
        unsafe { libc::munmap(self.at as *mut libc::c_void, self.len) };
    }
}

#[derive(Default)]
pub(crate) struct Screen {
    /// the app's rectangle of the panel, in the driver's pixels
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub dpi: f32,
    pub firmware: String,
    pub screen_file: Option<String>,
    /// the core's logical screen is the panel turned this many quarters clockwise
    rot: i32,
    open: bool,
    gray: Option<Session>,
    /// the driver's planes, for the large fast frames this half writes itself
    planes: Option<Planes>,
    fast: Option<Session>,
    /// the rect being presented, as the driver's sessions take it (RGBA, the screen's size)
    rgba: Vec<u8>,
    /// what the panel was last told, for the pen's updates (`ink_rows`); kept where the pen's
    /// plane is the gray session's, empty elsewhere
    shadow: Shadow,
    shared: Option<Shared>,
    invert: bool,
    pen_mode: bool,
    /// fast binary damage the driver's queue did not take yet
    owed_fast: Rect,
    /// that damage is a large fast frame, already in the plane: `settle_owed` asks for it again
    owed_direct: bool,
    /// that damage is the pen's: it goes out with the next fast update, never alone and never the
    /// gray way, and never counts in `fast_busy` (each of those would put a gray update or a wait
    /// into a stroke still being drawn). By the core's rule its bytes are in the plane already.
    owed_pen: bool,
    /// when the driver's queue first refused that frame (now_ms): `fast_busy` counts it for
    /// OWED_BUSY_MS at most, and then it goes the gray way
    owed_direct_at: u32,
    /// gray damage the driver's queue did not take, however long this side waited
    owed_gray: Rect,
    /// when the large fast frame the driver last took began (now_ms, `large_began`), 0 for never:
    /// `fast_busy`
    large_at: u32,
    /// when `fast_busy` last told the core that the panel was free (now_ms), 0 for not since the
    /// last large frame: the core asks just before it makes a paced frame
    free_told_at: u32,
    /// how many times a large fast frame found the driver's queue full, and how many of those went
    /// the gray way after OWED_BUSY_MS of it
    direct_busy: u32,
    direct_gray: u32,
    /// the next present is a refresh nobody asked for (the core's display_unasked: a part of the
    /// screen that fills in by itself), so no flash of this side's own follows it for its size.
    /// Every present takes it.
    pub unasked: bool,
    presents: u32,
    failed: u32,
    /// where the gray session's record of what it sent cannot be trusted: the fast session or the
    /// system has drawn there since (the panel's pixels). A gray update is forced where it meets this.
    gray_stale: Rect,
    /// when the driver last took an update of any kind (now_ms), 0 for never
    last_update: u32,
    /// what that update was (KIND_*), and since when the driver has had one at least every DOZE_MS
    last_kind: u8,
    awake_since: u32,
    slow_logged: u32,
    direct_logged: u32,
    pen_timed: u32,
    warm_refused: bool,
    /// the keep-awake's two pixels' own dots, while they stand flipped on the panel (the notes, 7)
    warm_flipped: Option<[u8; 2]>,
    /// the stroke whose first updates are being taken down; how many strokes there were, how many
    /// of them waited at their start, and how many of those are in the log
    stroke: Option<StrokeNote>,
    strokes: u32,
    strokes_slow: u32,
    strokes_logged: u32,
    strokes_told: u32,
    /// after one of the first TURNS_TOLD turns: how many of its whole gray pictures are still to
    /// be written down, when the turn was (now_ms), and how many turns were
    turn_wholes: u8,
    turned_at: u32,
    turns_told: u32,
    /// after a wake: the core's whole pictures still to be forced, and when the wake was (now_ms)
    waking: Waking,
    woke_at: u32,
    wake_logged: u32,
    /// the display lab's settings (lab.rs), its tone as a table, and whether the log has them
    lab: Lab,
    lut: Lut,
    lab_told: bool,
    /// what the gray updates refreshed since the last clean (the panel's pixels): a region clean's
    /// area (`region_clean`)
    clean_area: Rect,
    /// region cleans asked for so far
    cleans: u32,
    /// the display lab's Ink (crisp.rs): the records, empty while it is off or cannot be had here;
    /// how many of their gray updates, fresh starts and losses the log has, and whether it heard
    /// that the records cannot be kept here
    crisp: Records,
    crisp_told: u32,
    crisp_afresh_told: u32,
    crisp_lost_told: u32,
    crisp_none_told: bool,
    /// the display lab's Ink "binary, no second pass": its settles so far, how many of them sent
    /// nothing, and how many the log has
    no_second: u32,
    no_second_none: u32,
    no_second_told: u32,
    /// the core's pen mode was on until just now: the next present is still the stroke's (the core
    /// flushes a stroke's last frame after the lift that turns the pen mode off)
    pen_tail: bool,
}

/// Where `crisp_area` stages the ink's grays: the gray session's pixels, or the plane (a region clean).
#[derive(Clone, Copy, PartialEq)]
enum Onto {
    Rgba,
    Plane,
}

/// How many of the crisp records' gray updates with new ink, of their starts and fresh starts, and
/// of their losses, the log has.
const CRISP_TOLD: u32 = 40;
const CRISP_AFRESH_TOLD: u32 = 20;
const CRISP_LOST_TOLD: u32 = 20;
/// How many settles of the display lab's Ink "binary, no second pass" the log has.
const NO_SECOND_TOLD: u32 = 40;
/// How far (panel pixels) a stroke's last frame may reach past the rect of its earlier ones, when
/// it goes out in a gray update (`present`): 64 is 5.4 mm, a frame's worth of pen at well over
/// handwriting's speed. Changes farther away in that update (the toolbar's) are not the pen's.
const TAIL_REACH: i32 = 64;

/// What became of a region clean (`region_clean`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cleaned {
    /// the lab's cleaning sends none, or the panel is not drawn through the driver
    Nothing,
    /// the driver took it, over this area
    Sent(Rect),
    /// the driver's queue stayed full: the area is kept for the next clean, and the record of the
    /// panel is not trusted (the plane holds the staged grays, the panel what it showed before)
    Busy,
    /// the driver refused it, or it cannot be had here
    Refused,
}

/// A region update of the panel's planes in a mode and flags the display lab may have picked:
/// never one of the modes that change the driver's state or that the driver refused (0, 22, 23),
/// nor flags the firmware never sends, whoever asks (lab.rs, `sendable`).
#[allow(clippy::too_many_arguments)]
fn lab_update(planes: &mut Planes, left: i32, top: i32, right: i32, bottom: i32, index: i32, mode: u8, flags: u8) -> Result<bool, String> {
    if let Err(why) = lab::sendable(mode, flags) {
        return Err(format!("never sent ({why})"));
    }
    planes.update(left, top, right, bottom, index, mode, flags)
}

/// After a wake (the module's notes, 8): how many of the core's whole pictures are still to be
/// forced through. It draws its screen again at once, and a second time 1.5 s later (later still
/// while a stroke is being drawn), when the system has finished drawing on its way out.
#[derive(Default)]
struct Waking(u8);

impl Waking {
    fn begin(&mut self) {
        self.0 = 2;
    }
    fn end(&mut self) {
        self.0 = 0;
    }
    fn on(&self) -> bool {
        self.0 > 0
    }
    /// One of those whole pictures went out: true when it was the last, the one the flash follows.
    fn sent(&mut self) -> bool {
        self.0 = self.0.saturating_sub(1);
        self.0 == 0
    }
}

/// A wake whose second whole picture never came is over after this long (ms): `repaint` is not
/// held back for ever by a core that redraws once.
const WAKE_SETTLES_MS: u32 = 10_000;

/// The driver is taken to doze after this long without an update (ms; the notes, 7).
const DOZE_MS: u32 = 250;
/// The keep-awake goes on this long after the pen's last record (ms).
pub(crate) const WARM_AFTER_MS: u32 = 3000;

/// What an update was, for the notes on a stroke's first updates.
const KIND_INK: u8 = 1;
const KIND_WARM: u8 = 2;
const KIND_GRAY: u8 = 4;
const KIND_LARGE: u8 = 5;
const KIND_CLEAN: u8 = 6;

/// How many of a stroke's first fast updates are taken down; from what wait on (ms) a stroke's
/// start counts as one that waited; and how many of those go into the log.
const STROKE_FIRST: usize = 4;
const STROKE_WAITED_MS: u32 = 10;
const STROKES_LOGGED: u32 = 60;

/// One stroke's first fast updates and what the driver had before them (the notes, 7).
#[derive(Clone, Debug, PartialEq)]
struct StrokeNote {
    number: u32,
    /// how long the pen had been near when its tip came down (ms)
    near_ms: u32,
    /// the update before the tip came down: how long before (ms, None for never) and its kind
    gap_ms: Option<u32>,
    before: u8,
    /// for how long the driver had had an update at least every DOZE_MS (ms; 0 when it dozed)
    awake_ms: u32,
    n: usize,
    waited: [u32; STROKE_FIRST],
    apart: [u32; STROKE_FIRST],
}

impl StrokeNote {
    /// One more of its fast updates: what the driver's call took and how long after the update
    /// before it. True when the note is full.
    fn add(&mut self, waited: u32, apart: u32) -> bool {
        if self.n < STROKE_FIRST {
            self.waited[self.n] = waited;
            self.apart[self.n] = apart;
            self.n += 1;
        }
        self.n >= STROKE_FIRST
    }
    fn line(&self) -> String {
        let before = match self.before {
            KIND_INK => "ink",
            KIND_WARM => "keep-awake",
            KIND_GRAY => "gray",
            KIND_LARGE => "large fast frame",
            KIND_CLEAN => "region clean",
            _ => "none",
        };
        let gap = self.gap_ms.map_or("never".to_string(), |g| format!("{g} ms earlier"));
        let list = |v: &[u32]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ");
        format!(
            "display: stroke {}: near {} ms; before: {before}, {gap}, awake {} ms; waited {} ms; apart {} ms",
            self.number,
            self.near_ms,
            self.awake_ms,
            list(&self.waited[..self.n]),
            list(&self.apart[..self.n])
        )
    }
}

/// While the pen is near, the driver gets an update at least this often (ms).
pub(crate) const WARM_EVERY_MS: u32 = 150;

/// What the display half wants said to the shell after a present.
pub(crate) enum Word {
    None,
    /// Without the driver: the shell draws this rect from the shared screen.
    Damage(Rect),
    /// The whole panel should be refreshed.
    Refresh,
    /// Through the driver: a gray update went out that should also wipe what earlier pictures
    /// left on the panel (the module's notes, 5). Wanted, not said: flash.rs says it when the pen
    /// lets it.
    Flash,
}

/// Where a panel row's first pixel (x, row) is on the logical screen, as an index into its pixels,
/// and the step to the next panel pixel's: the inverse of `Screen::to_panel`. Across a panel row
/// the logical screen is walked along a row, backwards along one, or down or up a column.
fn walk(rot: i32, pw: i32, ph: i32, stride: isize, x: i32, row: i32) -> (isize, isize) {
    let (lx, ly, step) = match rot & 3 {
        1 => (ph - 1 - row, x, stride),
        2 => (pw - 1 - x, ph - 1 - row, -1),
        3 => (row, pw - 1 - x, -stride),
        _ => (x, row, 1),
    };
    (ly as isize * stride + lx as isize, step)
}

/// One panel row of a large fast frame, in one pass: `plane.len()` pixels of the logical screen
/// (`px`, walked from `from` by `step`) as the fast kind's two values, 0 and 15, the dots that
/// `live_dot` makes of a gray at panel place (x, y) onward; and as ink into the shared screen's
/// row, when there is one.
fn fast_row(px: &[u8], mut from: isize, step: isize, invert: bool, x: i32, y: i32, plane: &mut [u8], mut shared: Option<&mut [u8]>) {
    for (i, out) in plane.iter_mut().enumerate() {
        let v = px[from as usize];
        from += step;
        let v = if invert { 255 - v } else { v };
        *out = live_dot(v, x + i as i32, y) >> 4;
        if let Some(s) = shared.as_deref_mut() {
            s[i] = 255 - v;
        }
    }
}

/// From this share of the panel on, a fast update is written by `fast_row` (the module's notes).
const DIRECT_FROM: i64 = 8;
/// The fast kind's driver mode and flags, which a large fast frame is asked for in.
const DIRECT_MODE: u8 = 9;
const DIRECT_FLAGS: u8 = 1;
/// How long a large fast frame the driver took keeps the panel busy (ms; `fast_busy`), counted
/// from when the core began making it: frame start to frame start, as the core paces its previews
/// itself (its PINCH_STEP_MS). The driver says nothing when an update is done, so this is a guess:
/// the 180 ms the previews were paced at in the build checked on the tablet (core 6001f239, where
/// one came every 180 ms, or every time it took to make and write one when that was longer), to
/// be set from a measurement of the fast mode's whole-panel time.
const LARGE_FRAME_MS: u32 = 180;
/// The core's last "free" from `fast_busy` is taken for the start of the large frame that follows
/// it when it is no older than this (ms); else the frame's present is its start. (No preview takes
/// that long to make: an older answer was to some other question.)
const FRAME_MADE_WITHIN_MS: u32 = 1000;
/// A large fast frame the driver's queue keeps refusing is counted busy for this long at most
/// (ms); then it goes the gray way, and the core's paced gestures go on. (The core's own devices
/// bound their wait too: the fast waveform's end, or a 300 ms guess when no word of it comes.)
const OWED_BUSY_MS: u32 = 2 * LARGE_FRAME_MS;

/// Whether a flash follows a gray update that went out (the module's notes, 5): after a Full and
/// a Clean always; after any other that changed half the panel or more (`half`), unless nobody
/// asked for it (`unasked`: previews filling in, a widget's timed redraw), which the core's own
/// devices show without a flash, and whose traces its next cleaning Full takes, as there. Never
/// after a fast update (`fast`). The wake's flash is decided apart (`settled`).
fn flash_follows(fast: bool, half: bool, mode: RefreshMode, unasked: bool) -> bool {
    !fast && (matches!(mode, RefreshMode::Full | RefreshMode::Clean) || (half && !unasked))
}

impl Screen {
    pub(crate) fn open(&mut self, w: &mut i32, h: &mut i32, dpi: &mut f32) -> i32 {
        if self.w <= 0 || self.h <= 0 {
            qlog_str("display: no panel rectangle was configured");
            return -1;
        }
        let n = self.w as usize * self.h as usize;
        self.rgba = vec![255u8; n * 4];
        self.shared = None;
        if let Some(path) = self.screen_file.clone() {
            match Shared::open(&path, n) {
                Ok(mut s) => {
                    s.bytes().fill(0);
                    self.shared = Some(s);
                }
                Err(e) => qlog_str(&format!("display: the shared screen is not there ({e})")),
            }
        }
        self.gray = None;
        self.fast = None;
        match Session::open(Mode::Gray, &self.firmware, self.x, self.y, &self.rgba, self.w, self.h) {
            Ok(s) => self.gray = Some(s),
            Err(e) => qlog_str(&format!("display: no gray session ({e})")),
        }
        if self.gray.is_some() {
            match Session::open(Mode::FastBinary, &self.firmware, self.x, self.y, &self.rgba, self.w, self.h) {
                Ok(s) => self.fast = Some(s),
                // (gray alone still shows everything, live ink included, only slower)
                Err(e) => qlog_str(&format!("display: no fast session ({e}); live ink goes the gray way")),
            }
        }
        self.planes = None;
        if self.fast.is_some() {
            match Planes::open(&self.firmware) {
                // (the rectangle was already checked against this same buffer by the sessions)
                Ok(p) if self.x + self.w <= p.width && self.y + self.h <= p.height => self.planes = Some(p),
                Ok(_) => {}
                Err(e) => qlog_str(&format!("display: large fast frames go the slower way ({e})")),
            }
        }
        // The record the pen's updates by the core's rule need, where the pen's plane is the gray
        // session's (the module's notes); without it they go through the fast session, whole.
        self.shadow = Shadow::default();
        if self.planes.as_ref().is_some_and(|p| p.binary_plane == 0) {
            self.shadow.image = vec![255u8; n];
            self.shadow.sent = vec![255u8; n];
        }
        if self.gray.is_none() && self.shared.is_none() {
            qlog_str("display: neither the driver nor the shared screen: nothing to draw on");
            return -1;
        }
        qlog_str(&format!(
            "display: {}x{} at ({},{}) of the panel, {}",
            self.w,
            self.h,
            self.x,
            self.y,
            match (self.gray.is_some(), self.fast.is_some()) {
                (true, true) => "through the driver (gray and fast)",
                (true, false) => "through the driver (gray only)",
                _ => "through the shell (no driver)",
            }
        ));
        self.open = true;
        self.rot = 0;
        // (the display lab's Ink keeps its records beside the panel's, from the first whole picture)
        self.crisp.stop();
        self.crisp_ready();
        self.owed_fast = RECT_EMPTY;
        self.owed_direct = false;
        self.owed_pen = false;
        self.owed_gray = RECT_EMPTY;
        self.large_at = 0;
        self.free_told_at = 0;
        // (the sessions were seeded with white; the panel shows whatever was there)
        self.gray_stale = Rect { x: 0, y: 0, w: self.w, h: self.h };
        *w = self.w;
        *h = self.h;
        *dpi = self.dpi;
        0
    }

    pub(crate) fn close(&mut self) {
        self.strokes_told();
        self.gray = None;
        self.fast = None;
        self.planes = None;
        self.shared = None;
        self.open = false;
    }

    /// The logical screen's size: the panel's, sides swapped when held sideways.
    fn logical(&self) -> (i32, i32) {
        if self.rot & 1 != 0 {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        }
    }

    /// The tablet is held `quarter_turns` clockwise from upright; answers the logical size.
    pub(crate) fn set_rotation(&mut self, quarter_turns: i32) -> (i32, i32) {
        let rot = quarter_turns & 3;
        // (as the core's own devices do at every turn: the next pen updates are dithered whole
        // until its whole picture in the new turn went out)
        self.shadow.forget("a turn");
        if rot != self.rot {
            self.rot = rot;
            // (the core's picture lands elsewhere on the panel now: the crisp records start again
            // at its next whole picture)
            self.crisp_lose("a turn");
            let (w, h) = self.logical();
            qlog_str(&format!("display: turned {rot} quarters, the logical screen is {w}x{h}"));
            if self.turns_told < TURNS_TOLD {
                self.turns_told += 1;
                self.turn_wholes = TURN_WHOLES;
                self.turned_at = now_ms();
            }
        }
        self.logical()
    }

    /// The quarters the core's logical screen is turned by (lib.rs, to tell a turn from a call
    /// that changes nothing).
    pub(crate) fn rotation(&self) -> i32 {
        self.rot
    }

    /// One of a turn's first whole gray pictures (`present`), into the log: which kind, how long
    /// after the turn, forced or left to the gray session's own skip, and what became of it. In
    /// 0.12 the first turn to landscape's Ui went out forced 20 ms after its Full, and small strokes
    /// came out wrong until a second turn (note 6); the owner saw the like on ink1's first turn,
    /// and its log could not tell whether the Ui went out forced.
    fn turn_told(&mut self, kind: &str, forced: bool, outcome: &str) {
        self.turn_wholes = self.turn_wholes.saturating_sub(1);
        let n = TURN_WHOLES - self.turn_wholes;
        qlog_str(&format!(
            "display: the turn's whole picture #{n} ({kind}, {} ms after the turn), {}: {outcome}",
            now_ms().wrapping_sub(self.turned_at),
            if forced { "forced (something drew there since the gray session last sent)" } else { "not forced (the gray session's own skip may work)" }
        ));
    }

    /// A rect of the logical screen as the panel's (the core's own mapping of a pixel, to_fb: 1 is
    /// (ly, H-1-lx), 2 is (W-1-lx, H-1-ly), 3 is (W-1-ly, lx), W and H the panel's).
    fn to_panel(&self, r: Rect) -> Rect {
        match self.rot & 3 {
            1 => Rect { x: r.y, y: self.h - (r.x + r.w), w: r.h, h: r.w },
            2 => Rect { x: self.w - (r.x + r.w), y: self.h - (r.y + r.h), w: r.w, h: r.h },
            3 => Rect { x: self.w - (r.y + r.h), y: r.x, w: r.h, h: r.w },
            _ => r,
        }
    }

    pub(crate) fn set_invert(&mut self, on: bool) {
        // (the record's grays are the core's before inversion: as on its own devices, they are
        // not trusted across a change of it)
        if on != self.invert {
            self.shadow.forget("inversion");
            self.crisp_lose("inversion");
        }
        self.invert = on;
    }
    /// The system may have drawn anywhere (the app was away, something of the system's is over
    /// it: lib.rs, panel_news): the next gray updates are forced, whatever the gray session
    /// remembers sending. Not for the side strip's keys, which a resting hand sends too.
    pub(crate) fn stale_all(&mut self) {
        self.gray_stale = Rect { x: 0, y: 0, w: self.w, h: self.h };
        // Nor is what the panel shows known any more: the pen's updates are dithered whole until
        // the next whole gray picture. (A pen update still owed stays owed: it goes with the next
        // one, dithered whole then, from the core's screen.)
        self.shadow.forget("something of the system's over the app");
        // The system writes the driver's planes too: a large fast frame still owed is no longer
        // what its plane holds.
        self.owed_direct_to_gray();
    }
    /// The large fast frame still owed is not asked for again from the plane: it goes out the gray
    /// way, from the shared screen, which holds the newest picture (fast frames' included). (Without
    /// that screen an owed gray is let go, as any is.)
    fn owed_direct_to_gray(&mut self) {
        if std::mem::take(&mut self.owed_direct) {
            self.owed_gray = rect_union(self.owed_gray, std::mem::replace(&mut self.owed_fast, RECT_EMPTY));
        }
    }

    /// Whether the record of the panel holds for the whole of it (the platform's tests).
    #[cfg(test)]
    pub(crate) fn picture_known(&self) -> bool {
        self.shadow.known
    }
    /// The record as a whole gray picture leaves it (the platform's tests).
    #[cfg(test)]
    pub(crate) fn picture_learned(&mut self) {
        self.shadow.learn();
    }

    /// The panel is the app's again after a sleep (or another app in front): the module's notes, 8.
    pub(crate) fn woke(&mut self) {
        // The core draws its whole picture again now: fast damage owed from before goes neither
        // from the plane (the system's meanwhile) nor the gray way, to meet that picture on its way
        // (notes 6 and 8). (A pause and the resume read in one go never call `slept`.)
        self.owed_fast = RECT_EMPTY;
        self.owed_direct = false;
        self.owed_pen = false;
        self.shadow.forget("a wake");
        if self.open && self.gray.is_some() {
            self.waking.begin();
            self.woke_at = now_ms();
        }
    }
    /// The panel is not the app's any more.
    pub(crate) fn slept(&mut self) {
        self.waking.end();
        self.strokes_told();
        // (the whole picture is drawn again at the wake, the keep-awake's two pixels with it, and
        // whatever fast damage is owed: the planes are the system's meanwhile)
        self.warm_flipped = None;
        self.owed_fast = RECT_EMPTY;
        self.owed_direct = false;
        self.owed_pen = false;
        self.shadow.forget("a sleep");
    }
    /// True from a wake until the core's two whole pictures are out (or the wake is long past).
    pub(crate) fn waking(&mut self) -> bool {
        if self.waking.on() && now_ms().wrapping_sub(self.woke_at) >= WAKE_SETTLES_MS {
            self.waking.end();
        }
        self.waking.on()
    }
    /// How long ago the driver last took an update (ms). (`last_update` may be a millisecond ahead.)
    fn since_update(&self) -> u32 {
        (now_ms().wrapping_sub(self.last_update) as i32).max(0) as u32
    }
    /// The driver took an update of this kind just now.
    fn took_update(&mut self, kind: u8) {
        let now = now_ms() | 1;
        if self.last_update == 0 || self.since_update() >= DOZE_MS {
            self.awake_since = now;
        }
        self.last_update = now;
        self.last_kind = kind;
    }
    /// The driver took a large fast frame just now, which began at `began` (now_ms, never ahead of
    /// the clock: `fast_busy` subtracts). A "free" told before it is used up.
    fn took_large(&mut self, began: u32) {
        self.took_update(KIND_LARGE);
        self.large_at = began.max(1);
        self.free_told_at = 0;
    }
    /// When the large fast frame whose present began at `present_at` (now_ms) began: the core's
    /// last "free" from `fast_busy`, when there was one since the frame before and not long ago,
    /// since the core asks just before it makes a paced frame (a preview, a drag's show); else the
    /// present. Its making (the compose) and its writing are then inside LARGE_FRAME_MS, as they
    /// were inside the core's own pace in the build checked on the tablet.
    fn large_began(&self, present_at: u32) -> u32 {
        let told = self.free_told_at;
        if told != 0 && present_at.wrapping_sub(told) <= FRAME_MADE_WITHIN_MS {
            told
        } else {
            present_at
        }
    }
    /// The core's display_fast_busy: a large fast frame may still be on its way to the panel (the
    /// module's notes), so a whole-screen preview waits rather than queue behind it. True while
    /// one the driver's queue refused is owed (for OWED_BUSY_MS at most), and for LARGE_FRAME_MS
    /// from when the last one the driver took began. The pen's small updates and the keep-awake
    /// never count: the keyboard's repeat and the lasso's and widgets' strips keep the pace they
    /// were checked at on the tablet. A "free" is written down: the core asks just before it makes
    /// a paced frame, so that is when the next one begins (`large_began`).
    pub(crate) fn fast_busy(&mut self) -> bool {
        if !self.driver() {
            return false;
        }
        // (the pen's owed update is never a large frame's, which is what keeps it out of this)
        debug_assert!(!(self.owed_pen && self.owed_direct), "the pen's owed update counted as a large frame's");
        let now = now_ms();
        let owed = self.owed_direct && now.wrapping_sub(self.owed_direct_at) < OWED_BUSY_MS;
        let recent = self.large_at != 0 && now.wrapping_sub(self.large_at) < LARGE_FRAME_MS;
        if owed || recent {
            return true;
        }
        self.free_told_at = now.max(1);
        false
    }
    /// A gray update over r went out, or is owed and goes out from the shared screen (the newest
    /// picture): it replaced what fast damage the driver's queue had not taken inside r (the
    /// module's notes, 1), which is not owed any more. (Left owed, a large frame's whole screen
    /// grew the next stroke's first update into a whole screen of dots.) A large frame owed that
    /// r only meets is not asked for again from the plane, whose bytes where they meet are older
    /// than r's and would cover them for as long as the gray session takes r for sent: it goes
    /// the gray way, whole. (The pen's damage that r only meets stays owed, and goes with the next
    /// fast update: `owed_pen`.)
    fn gray_covers(&mut self, r: Rect) {
        if rect_contains_rect(r, self.owed_fast) {
            self.owed_fast = RECT_EMPTY;
            self.owed_direct = false;
            self.owed_pen = false;
        } else if rect_overlaps(r, self.owed_fast) {
            self.owed_direct_to_gray();
        }
    }
    /// A large fast frame found the driver's queue full (`again`: asked for once more by
    /// `settle_owed`): counted, and written down now and then.
    fn direct_refused(&mut self, r: Rect, again: bool) {
        self.direct_busy += 1;
        let n = self.direct_busy;
        if n <= 5 || n.is_multiple_of(100) {
            qlog_str(&format!(
                "display: the driver's queue was full{} for a large fast frame of {}x{}, #{n}; it is asked for again at the next round",
                if again { " again" } else { "" },
                r.w,
                r.h
            ));
        }
    }
    /// A pen's fast update of r went to the driver, whose call took `took` ms, `idle` ms after the
    /// update before it. The driver answers a small fast update in well under a millisecond.
    /// Written down when one waits (the doze of the module's notes, 7, or a rect so large that
    /// copying it is the wait), to see what is left of that; and into the stroke's note.
    fn fast_waited(&mut self, r: Rect, took: u32, idle: u32) {
        if took >= 20 && self.slow_logged < 60 {
            self.slow_logged += 1;
            qlog_str(&format!("display: a fast update of {}x{} waited {took} ms, {idle} ms after the update before it", r.w, r.h));
        }
        if self.stroke.as_mut().is_some_and(|note| note.add(took, idle)) {
            self.stroke_done();
        }
    }
    /// The pen's tip came down after being near for `near_ms`: the first fast updates that follow
    /// are taken down with what the driver had before them (the notes, 7).
    pub(crate) fn stroke_began(&mut self, near_ms: u32) {
        self.stroke_done();
        if self.fast.is_none() {
            return;
        }
        self.strokes += 1;
        let gap_ms = if self.last_update == 0 { None } else { Some(self.since_update()) };
        let awake_ms = match gap_ms {
            // (`awake_since` may be a millisecond ahead, as `last_update` may)
            Some(gap) if gap < DOZE_MS => (now_ms().wrapping_sub(self.awake_since) as i32).max(0) as u32,
            _ => 0,
        };
        self.stroke = Some(StrokeNote {
            number: self.strokes,
            near_ms,
            gap_ms,
            before: self.last_kind,
            awake_ms,
            n: 0,
            waited: [0; STROKE_FIRST],
            apart: [0; STROKE_FIRST],
        });
    }
    /// The note on a stroke's first updates is closed: into the log when one of them waited (the
    /// first STROKES_LOGGED such strokes).
    fn stroke_done(&mut self) {
        if let Some(note) = self.stroke.take() {
            if note.waited[..note.n].iter().any(|w| *w >= STROKE_WAITED_MS) {
                self.strokes_slow += 1;
                if self.strokes_logged < STROKES_LOGGED {
                    self.strokes_logged += 1;
                    qlog_str(&note.line());
                }
            }
        }
    }
    /// How the strokes' starts went since this was last said (at a pause and at the end).
    pub(crate) fn strokes_told(&mut self) {
        self.stroke_done();
        if self.strokes > self.strokes_told {
            self.strokes_told = self.strokes;
            qlog_str(&format!(
                "display: {} strokes so far, {} of them waited {STROKE_WAITED_MS} ms or more at their start",
                self.strokes, self.strokes_slow
            ));
        }
    }
    /// One of the two whole pictures after a wake went out: the flash follows the second.
    fn settled(&mut self) -> Word {
        let last = self.waking.sent();
        if self.wake_logged < 8 {
            self.wake_logged += 1;
            qlog_str(&format!(
                "display: awake again: the whole picture forced, {} ms after the wake ({})",
                now_ms().wrapping_sub(self.woke_at),
                if last { "the second: a flash follows" } else { "the first: the flash waits for the second" }
            ));
        }
        if last {
            Word::Flash
        } else {
            Word::None
        }
    }

    /// Two pixels of the panel's last row through the fast session, flipped and put back by turns,
    /// so that the driver stays awake: only an update that changes something does that (the
    /// module's notes, 7). Only when the driver has had nothing for WARM_EVERY_MS.
    pub(crate) fn keep_warm(&mut self) {
        if !self.open || self.warm_refused || self.w < 2 || self.h < 1 {
            return;
        }
        if self.last_update != 0 && self.since_update() < WARM_EVERY_MS {
            return;
        }
        let flip = self.warm_flipped.is_none();
        self.warm_send(flip);
    }
    /// The keep-awake is over for now: its two pixels are put back if they stand flipped.
    pub(crate) fn warm_rest(&mut self) {
        if self.open && !self.warm_refused && self.warm_flipped.is_some() {
            self.warm_send(false);
        }
    }
    fn warm_send(&mut self, flip: bool) {
        if self.fast.is_none() {
            return;
        }
        let stood = self.warm_flipped;
        if !flip && stood.is_none() {
            return;
        }
        self.warm_dots(flip);
        let (x, y) = (self.w - 2, self.h - 1);
        self.gray_stale = rect_union(self.gray_stale, Rect { x, y, w: 2, h: 1 });
        let sent = self.fast.as_mut().unwrap().present(&self.rgba, x, y, x + 2, y + 1, true);
        match sent {
            Ok(Presented::Sent) | Ok(Presented::Unchanged) => {
                self.took_update(KIND_WARM);
                return;
            }
            Ok(Presented::Busy) => {}
            Err(e) => {
                self.warm_refused = true;
                qlog_str(&format!("display: the keep-awake update was refused ({e}); none will be sent"));
            }
        }
        // Nothing went out: the panel has what it had.
        if flip {
            self.warm_dots(false);
            // (the session wrote the flip into the plane before the driver said no, and the pen's
            // updates by the core's rule write only the pixels whose gray changed: left there, the
            // next one over the corner would send the flip the record says is not there)
            self.warm_plane_back();
        } else {
            self.warm_flipped = stood;
        }
    }
    /// The keep-awake's two pixels in the session's picture: flipped, or as they are (put back,
    /// when they stood flipped).
    fn warm_dots(&mut self, flip: bool) {
        let (x, y) = (self.w - 2, self.h - 1);
        let mut own = [0u8; 2];
        for i in 0..2 {
            let p = (y * self.w + x + i) as usize;
            let at = p * 4;
            // (the fast kind takes black and white only: a gray there goes as the dot it would be.
            // Where the record is kept it says what the panel was told there: the pen's updates by
            // the core's rule are no longer staged in the sessions' pixels.)
            own[i as usize] = match self.warm_flipped {
                Some(dots) => dots[i as usize],
                None => live_dot(self.shadow.image.get(p).copied().unwrap_or(self.rgba[at]), x + i, y),
            };
            let shown = if flip { 255 - own[i as usize] } else { own[i as usize] };
            self.rgba[at..at + 3].fill(shown);
            self.rgba[at + 3] = 255;
            if let Some(told) = self.shadow.image.get_mut(p) {
                *told = shown;
            }
        }
        self.warm_flipped = if flip { Some(own) } else { None };
    }
    /// A picture is about to be drawn over r: where it meets the keep-awake's two pixels they are
    /// their own again first. True when they were put back.
    fn warm_covered(&mut self, r: Rect) -> bool {
        if self.warm_flipped.is_some() && !rect_is_empty(rect_intersect(r, Rect { x: self.w - 2, y: self.h - 1, w: 2, h: 1 })) {
            self.warm_dots(false);
            return true;
        }
        false
    }
    /// Where the pen's updates go by the core's rule: the keep-awake's two pixels into the plane as
    /// the record has them, both of them, so that the plane stays what the record says.
    fn warm_plane_back(&mut self) {
        if !self.ink_by_rule() {
            return;
        }
        let (pw, ph, x0, y0) = (self.w as usize, self.h as usize, self.x as usize, self.y as usize);
        let p = (ph - 1) * pw + pw - 2;
        let planes = self.planes.as_mut().unwrap();
        let (pstride, index) = (planes.stride, planes.binary_plane);
        let plane = planes.plane(index);
        let at = (ph - 1 + y0) * pstride + pw - 2 + x0;
        for i in 0..2 {
            plane[at + i] = self.shadow.image[p + i] >> 4;
        }
    }

    /// The core's pen mode: on while a stroke of ink is drawn (not an erase stroke, not the lasso).
    /// Its end leaves the next present to the stroke still (`pen_tail`): the core turns it off at
    /// the lift, and flushes the stroke's last frame after that.
    pub(crate) fn set_pen_mode(&mut self, on: bool) {
        if self.pen_mode && !on {
            self.pen_tail = true;
        }
        self.pen_mode = on;
    }

    /// The display lab's settings (lab.rs), in force from the next update: at the start, and at
    /// every resume, before the core's redraw of the whole picture. The log has them at the first
    /// and at every change. Nothing the panel shows is forgotten for it: the record keeps the
    /// core's grays whatever the tone and the ink, and holds for dots and grays alike. Ink turned on
    /// starts its records (from the next whole picture, which the resume brings); turned off, they
    /// go (`crisp_ready`).
    pub(crate) fn set_lab(&mut self, lab: Lab) {
        let changed = lab != self.lab;
        if lab.tone != self.lab.tone {
            self.lut = Lut::of(lab.tone);
        }
        if lab.live != self.lab.live {
            // (the next pen updates are timed in the log again, the new way's)
            self.pen_timed = 0;
        }
        self.lab = lab;
        if changed || !self.lab_told {
            self.lab_told = true;
            qlog_str(&lab.line());
        }
        self.crisp_ready();
    }
    pub(crate) fn lab(&self) -> Lab {
        self.lab
    }

    /// Where the pen's updates by the core's rule end, on the logical screen's x (`ink_rows`): the
    /// display lab's live ink. Split: the middle. The default dots: nowhere, so every pen update is
    /// dithered whole, as on port main. Solid: everywhere (the pen's updates with its pen mode on
    /// go solid there instead, `ink_rows`; an erase stroke's and the lasso's by the rule, so that
    /// nothing they leave unchanged is dithered again).
    fn by_rule_until(&self, lw: i32) -> i32 {
        match self.lab.live {
            Live::Split => lw / 2,
            Live::FastBinary => 0,
            Live::Solid => lw,
        }
    }

    /// The flags of the pen's live ink mode 9 requests (its pen mode on, or the stroke's last
    /// frame): the display lab's (1, or the notes app's 5), never another (lab.rs,
    /// `live_flags_allowed`). Every other fast update by the core's rule (an erase stroke, the
    /// lasso, the keyboard's strips) keeps DIRECT_FLAGS.
    fn live_flags(&self) -> u8 {
        if lab::live_flags_allowed(self.lab.live_flags) {
            self.lab.live_flags
        } else {
            DIRECT_FLAGS
        }
    }

    /// The display lab's Ink is in force: its records are kept (`crisp_ready`).
    fn crisp_on(&self) -> bool {
        self.lab.ink != Ink::Off && self.crisp.on()
    }

    /// The crisp records as the display lab's Ink wants them: kept while it is on and the record of
    /// the panel is (they read the core's grays from it, and the pen's updates by the core's rule
    /// are where live ink is written down), gone while it is off. Kept from the next whole gray
    /// picture (crisp.rs, `start`). Said in the log once when they cannot be had here.
    fn crisp_ready(&mut self) {
        if self.lab.ink == Ink::Off {
            self.crisp.stop();
            return;
        }
        if self.crisp.on() {
            return;
        }
        let (w, h) = (self.w.max(0) as usize, self.h.max(0) as usize);
        if w > 0 && self.shadow.sent.len() == w * h && self.planes.as_ref().is_some_and(|p| p.binary_plane == 0) {
            self.crisp.start(w, h, &self.shadow.sent);
            qlog_str("display lab: ink: the records of the core's ink are kept, from the next whole gray picture");
        } else if self.open && !self.crisp_none_told {
            self.crisp_none_told = true;
            qlog_str("display lab: ink needs the pen's plane and the panel's record, not here: the core's grays as ever");
        }
    }

    /// The display lab's Ink over panel rect `area` of a gray update just staged (the record's
    /// `sent` holds the core's grays there): the crisp records take the update (crisp.rs,
    /// `settle`), and every ink pixel of the area the gate took is staged as the rule shows it,
    /// toned like any gray, into the gray session's pixels or the plane (`onto`), and the record of
    /// the panel says it was told that. Nothing while Ink is off. Answers how many pixels were
    /// staged so, and how long the records and the staging took (microseconds).
    fn crisp_area(&mut self, area: Rect, onto: Onto) -> (u32, u128) {
        if !self.crisp_on() || rect_is_empty(area) {
            return (0, 0);
        }
        let began = std::time::Instant::now();
        let settled = self.crisp.settle(area, &self.shadow.sent, self.lab.ink);
        let (ink, w, invert, x0, y0) = (self.lab.ink, self.w as usize, self.invert, self.x as usize, self.y as usize);
        let (crisp, lut, image) = (&self.crisp, &self.lut, &mut self.shadow.image);
        let mut plane = match onto {
            Onto::Plane => self.planes.as_mut().map(|p| {
                let (stride, index) = (p.stride, p.binary_plane);
                (stride, p.plane(index))
            }),
            Onto::Rgba => None,
        };
        let mut staged = 0u32;
        for row in area.y as usize..(area.y + area.h) as usize {
            for col in area.x as usize..(area.x + area.w) as usize {
                let p = row * w + col;
                let Some(out) = crisp.shown(p, ink) else { continue };
                let told = if invert { 255 - out } else { out };
                image[p] = told;
                let toned = lut.get(told);
                match plane.as_mut() {
                    Some((stride, plane)) => plane[(row + y0) * *stride + col + x0] = toned >> 4,
                    None => self.rgba[p * 4..p * 4 + 3].fill(toned),
                }
                staged += 1;
            }
        }
        let us = began.elapsed().as_micros();
        self.crisp_note(area, settled, us);
        (staged, us)
    }

    /// What became of a gray update in the crisp records, into the log: the first CRISP_TOLD with
    /// new ink (judged: crisp, or left gray and why, and what the records and the staging took),
    /// and the first CRISP_AFRESH_TOLD starts and fresh starts.
    fn crisp_note(&mut self, area: Rect, settled: Settled, us: u128) {
        match settled {
            Settled::Judged(v) if self.crisp_told < CRISP_TOLD => {
                self.crisp_told += 1;
                qlog_str(&format!(
                    "display lab: ink #{}: a gray update of {}x{} at ({},{}) with {} new ink pixels, the darkest tenth at {} or darker, {} tooth holes of {} half dark: {}; the records took {} us",
                    self.crisp_told,
                    area.w,
                    area.h,
                    area.x,
                    area.y,
                    v.new,
                    v.p10,
                    v.holes,
                    v.half_dark,
                    v.said(),
                    us
                ));
            }
            Settled::Afresh { changed, ink } if self.crisp_afresh_told < CRISP_AFRESH_TOLD => {
                self.crisp_afresh_told += 1;
                qlog_str(&format!(
                    "display lab: ink: a whole picture changed {changed} of the {ink} ink pixels under the records (a page turned, a zoom, a page opened): they start afresh, nothing crisp until written again"
                ));
            }
            Settled::Started if self.crisp_afresh_told < CRISP_AFRESH_TOLD => {
                self.crisp_afresh_told += 1;
                qlog_str("display lab: ink: the records start with this whole picture");
            }
            _ => {}
        }
    }

    /// The record of what the panel was told (`Shadow::image`) over panel rect r, row after row.
    fn told_in(&self, r: Rect) -> Vec<u8> {
        let w = self.w as usize;
        let mut out = Vec::with_capacity(r.w.max(0) as usize * r.h.max(0) as usize);
        for row in r.y..r.y + r.h {
            let at = row as usize * w + r.x as usize;
            out.extend_from_slice(&self.shadow.image[at..at + r.w as usize]);
        }
        out
    }

    /// The box of the panel pixels of r whose record of what the panel was told differs now from
    /// `before` (`told_in` before the update was staged) in the panel's level (toned, its upper
    /// four bits: two grays of one level are the same on the glass), and how many there are: what
    /// a gray update of r must send for the panel to show what the record says, while the record
    /// holds. The pen's update still owed inside r goes too: its bytes are in the plane and the
    /// record already, but not on the panel.
    fn differs(&self, r: Rect, before: &[u8]) -> (Rect, u32) {
        let (w, lut) = (self.w as usize, &self.lut);
        let (mut x0, mut y0, mut x1, mut y1, mut n) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN, 0u32);
        for (k, row) in (r.y..r.y + r.h).enumerate() {
            let at = row as usize * w + r.x as usize;
            let now = &self.shadow.image[at..at + r.w as usize];
            let was = &before[k * r.w as usize..(k + 1) * r.w as usize];
            for (i, _) in now.iter().zip(was).enumerate().filter(|(_, (a, b))| lut.get(**a) >> 4 != lut.get(**b) >> 4) {
                let x = r.x + i as i32;
                (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(row), y1.max(row));
                n += 1;
            }
        }
        let differ = if n == 0 { RECT_EMPTY } else { Rect { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 } };
        (rect_union(differ, rect_intersect(self.owed_fast, r)), n)
    }

    /// A settle of the display lab's Ink "binary, no second pass" over panel rect r: the box it
    /// sends (empty: nothing) and how many pixels differed, into the log for the first
    /// NO_SECOND_TOLD, with how many sent nothing so far.
    fn no_second_note(&mut self, r: Rect, send: Rect, differ: u32) {
        self.no_second += 1;
        self.no_second_none += rect_is_empty(send) as u32;
        if self.no_second_told >= NO_SECOND_TOLD {
            return;
        }
        self.no_second_told += 1;
        let what = if rect_is_empty(send) {
            "the panel shows it already: nothing sent".to_string()
        } else {
            format!("{differ} pixels differ from what the panel shows: {}x{} at ({},{}) sent", send.w, send.h, send.x, send.y)
        };
        qlog_str(&format!(
            "display lab: no second pass #{}: the settle of {}x{} at ({},{}): {what}; {} of {} settles sent nothing",
            self.no_second, r.w, r.h, r.x, r.y, self.no_second_none, self.no_second
        ));
    }

    /// The core's picture moved under the crisp records (`why`: a turn, an inversion, a large fast
    /// frame off the pen): they are lost until the next whole gray picture. The first
    /// CRISP_LOST_TOLD losses go into the log (a loss of records already lost says nothing).
    fn crisp_lose(&mut self, why: &str) {
        if self.crisp.lose() && self.crisp_lost_told < CRISP_LOST_TOLD {
            self.crisp_lost_told += 1;
            qlog_str(&format!(
                "display lab: ink: the records are lost ({why}), #{}: nothing settles crisp until the next whole gray picture (a page turn, the core's Full)",
                self.crisp_lost_told
            ));
        }
    }

    /// The pen's frame in an update that is not the pen's own kind (`present`: a large fast frame
    /// while the pen is down, a stroke's last frame merged into a gray update): every panel pixel
    /// of r inside `within` whose core gray in `screen` differs from the record's is written down
    /// in the crisp records as touched, and the record of the core's grays takes the new one there
    /// (a large fast frame does not write it, and the records read the pen's grays from it).
    fn touch_changed(&mut self, screen: &Canvas, r: Rect, within: Rect) {
        let r = rect_intersect(r, within);
        if rect_is_empty(r) || self.shadow.sent.len() != self.w as usize * self.h as usize {
            return;
        }
        let (pw, ph, stride, rot, w) = (self.w, self.h, screen.stride as isize, self.rot, self.w as usize);
        let (sent, crisp) = (&mut self.shadow.sent, &mut self.crisp);
        for row in r.y..r.y + r.h {
            let (mut from, step) = walk(rot, pw, ph, stride, r.x, row);
            let at = row as usize * w + r.x as usize;
            for (i, was) in sent[at..at + r.w as usize].iter_mut().enumerate() {
                let core = screen.px[from as usize];
                if *was != core {
                    crisp.touch(at + i);
                    *was = core;
                }
                from += step;
            }
        }
        crisp.touched_in(r);
    }

    /// A firmware flash went out (lib.rs, `clean_due`): the whole panel was driven again, so a
    /// region clean's area starts afresh.
    pub(crate) fn flashed(&mut self) {
        self.clean_area = RECT_EMPTY;
    }
    /// A gray update over panel rect r went out (or is owed): part of the next region clean's area.
    fn refreshed(&mut self, r: Rect) {
        self.clean_area = rect_union(self.clean_area, r);
    }

    /// A clean is due (flash.rs said so: the burst is over and the pen is out of the way) and the
    /// display lab's cleaning is a region update (lab.rs). The area the gray updates refreshed since
    /// the last clean, or the whole panel when none did (a repair, a clean after a turn), is staged
    /// again from the shared screen, the newest picture, toned, into the plane the gray kind draws
    /// on, and asked for as one region update in the lab's mode and flags. No flash: whether the
    /// mode drives unchanged pixels (and so wipes ghosts inside the rect) is what the owner judges.
    /// A full queue gets the gray update's short wait. Each is written down.
    pub(crate) fn region_clean(&mut self) -> Cleaned {
        let Some((mode, flags)) = self.lab.clean_mode() else { return Cleaned::Nothing };
        if !self.driver() {
            return Cleaned::Nothing;
        }
        let whole = Rect { x: 0, y: 0, w: self.w, h: self.h };
        let area = if rect_is_empty(self.clean_area) { whole } else { rect_intersect(self.clean_area, whole) };
        self.cleans += 1;
        let n = self.cleans;
        let told = |what: String| qlog_str(&format!("display lab: region clean #{n} of {}x{} at ({},{}) in mode {mode} flags {flags}: {what}", area.w, area.h, area.x, area.y));
        // (the planes' plane for the fast kind is the gray kind's on this firmware: plane 0)
        if !self.planes.as_ref().is_some_and(|p| p.binary_plane == 0) {
            told("not sent, the gray kind's plane is not known here".to_string());
            return Cleaned::Refused;
        }
        let (pw, x0, y0, invert) = (self.w as usize, self.x as usize, self.y as usize, self.invert);
        let kept = self.shadow.image.len() == pw * self.h as usize;
        let mut staged = false;
        let planes = self.planes.as_mut().unwrap();
        let (pstride, index) = (planes.stride, planes.binary_plane);
        if let Some(shared) = self.shared.as_mut() {
            let ink = shared.bytes();
            let plane = planes.plane(index);
            for row in area.y as usize..(area.y + area.h) as usize {
                let at = row * pw + area.x as usize;
                let plane_at = (row + y0) * pstride + area.x as usize + x0;
                for i in 0..area.w as usize {
                    let v = 255 - ink[at + i];
                    plane[plane_at + i] = self.lut.get(v) >> 4;
                    // (the panel is told the gray; the core's own was that, before inversion)
                    if kept {
                        self.shadow.image[at + i] = v;
                        self.shadow.sent[at + i] = if invert { 255 - v } else { v };
                    }
                }
            }
            staged = true;
        }
        // (the display lab's Ink: the ink's grays as the rule shows them, again, from the records)
        let ink_us = if staged { self.crisp_area(area, Onto::Plane).1 } else { 0 };
        let ink_took = if self.crisp_on() && staged { format!(", the ink's grays {} ms", ink_us / 1000) } else { String::new() };
        let planes = self.planes.as_mut().unwrap();
        let began = std::time::Instant::now();
        let (l, t, r, b) = (area.x + self.x, area.y + self.y, area.x + area.w + self.x, area.y + area.h + self.y);
        let mut asked = lab_update(planes, l, t, r, b, index, mode, flags);
        let mut tries = 0;
        while matches!(asked, Ok(false)) && tries < 25 {
            sleep_ms(2);
            tries += 1;
            asked = lab_update(planes, l, t, r, b, index, mode, flags);
        }
        let ms = began.elapsed().as_millis();
        if staged && !rect_is_empty(rect_intersect(area, Rect { x: self.w - 2, y: self.h - 1, w: 2, h: 1 })) {
            // (the keep-awake's two pixels are the core's own gray now, as after a repaint)
            self.warm_flipped = None;
        }
        match asked {
            Ok(true) => {
                self.presents += 1;
                self.took_update(KIND_CLEAN);
                self.clean_area = RECT_EMPTY;
                // (it replaced what fast damage was owed inside it, as a gray update does)
                self.gray_covers(area);
                if staged && area == whole {
                    self.shadow.learn();
                }
                told(format!("sent{} (the driver's call took {ms} ms{ink_took})", if staged { ", from the shared screen" } else { ", the plane as it stood" }));
                Cleaned::Sent(area)
            }
            Ok(false) => {
                // (the plane holds the staged grays and the panel what it showed before: the pen's
                // updates by the core's rule would move pixels toward a picture the panel does not
                // show, so they are dithered whole until a whole gray picture, as after a refusal)
                self.shadow.forget("a region clean the driver's queue did not take");
                told(format!("the driver's queue stayed full for {ms} ms; the area waits for the next clean"));
                Cleaned::Busy
            }
            Err(e) => {
                self.shadow.forget("a refusal");
                told(format!("refused ({e})"));
                Cleaned::Refused
            }
        }
    }
    pub(crate) fn pen_mode(&self) -> bool {
        self.pen_mode
    }
    /// The panel is drawn through the driver (the shell's layer is then only what a system redraw shows).
    pub(crate) fn driver(&self) -> bool {
        self.open && self.gray.is_some()
    }
    /// True when the first refreshes all failed: nothing reaches the panel.
    pub(crate) fn broken(&self) -> bool {
        self.presents == 0 && self.failed >= 5
    }

    /// Copies the panel rect r out of `screen` (the logical screen, turned as it is copied) into
    /// the session's RGBA (as gray, or as black and white dots for the fast mode) and into the
    /// shared screen (always as gray). The record of what the panel is told follows (`Shadow`).
    fn stage(&mut self, screen: &Canvas, r: Rect, binary: bool) {
        let (w, invert) = (self.w as usize, self.invert);
        let (pw, ph, stride) = (self.w, self.h, screen.stride as isize);
        let rot = self.rot & 3;
        let mut shared = self.shared.as_mut().map(|s| s.bytes());
        let kept = self.shadow.image.len() == w * ph as usize;
        let Shadow { image, sent, .. } = &mut self.shadow;
        let lut = &self.lut;
        for row in r.y..r.y + r.h {
            let (mut from, step) = walk(rot, pw, ph, stride, r.x, row);
            let to = row as usize * w + r.x as usize;
            let dst = &mut self.rgba[to * 4..(to + r.w as usize) * 4];
            for i in 0..r.w as usize {
                let core = screen.px[from as usize];
                from += step;
                let v = if invert { 255 - core } else { core };
                let shown = if binary { live_dot(v, r.x + i as i32, row) } else { v };
                // (the display lab's tone, on a gray update's pixels only: the shared screen and
                // the record keep the core's)
                let staged = if binary { shown } else { lut.get(shown) };
                dst[i * 4] = staged;
                dst[i * 4 + 1] = staged;
                dst[i * 4 + 2] = staged;
                dst[i * 4 + 3] = 255;
                if let Some(s) = shared.as_deref_mut() {
                    s[to + i] = 255 - v;
                }
                if kept {
                    image[to + i] = shown;
                    sent[to + i] = core;
                }
            }
        }
    }

    /// The panel rect `p` as the logical screen's (the inverse of `to_panel`).
    fn to_logical(&self, p: Rect) -> Rect {
        match self.rot & 3 {
            1 => Rect { x: self.h - (p.y + p.h), y: p.x, w: p.h, h: p.w },
            2 => Rect { x: self.w - (p.x + p.w), y: self.h - (p.y + p.h), w: p.w, h: p.h },
            3 => Rect { x: p.y, y: self.w - (p.x + p.w), w: p.h, h: p.w },
            _ => p,
        }
    }

    /// The pen's own updates go by the core's rule (`ink_rows`): the pen's plane is the gray
    /// session's, which the rule needs, and the record is kept.
    fn ink_by_rule(&self) -> bool {
        self.planes.as_ref().is_some_and(|p| p.binary_plane == 0) && self.shadow.image.len() == self.w as usize * self.h as usize
    }

    /// The pen's update of panel rect r by the core's rule for live ink, written straight into the
    /// pen's plane (the module's notes): for each logical row, the core's own fbpack, as its
    /// devices call it (logical x and y for the dither's place, the record indexed by the panel's
    /// pixels, a row of output where their framebuffer is: the record is fbpack's shadow of that),
    /// dithers the pixels whose gray changed since the record's, toward what the record says the
    /// panel shows, and only those reach the plane. The bytes of the others are left as
    /// the last update put them, gray ones included, which the fast session would refuse. Left of
    /// the line the display lab's live ink draws (`by_rule_until`) the rule is used while the record
    /// holds; right of it, or while it does not, every pixel of the rect is dithered whole and
    /// written, as before the rule. The record and the shared screen follow either way. With
    /// `touch` (the display lab's Ink, while the core's pen mode is on), every panel pixel whose
    /// core gray this update changes is written down in the crisp records first. With `solid`
    /// (the display lab's live ink Solid, while the core's pen mode is on) the rule's pixels go
    /// solid instead: a pixel this update darkens, by crisp.rs's SOLID_FROM or more against what
    /// the record says the panel shows, is written black; a pixel this update makes lighter (a
    /// shape's hold preview, the pen moving on from it) goes toward paper by the core's rule, paper
    /// or not yet (`solid_lighter`); every other pixel is left as it is (no dot), its new gray only
    /// in the record of the core's grays and the shared screen. Answers how many pixels reached the plane, and how many of the rect's were by the rule (or
    /// solid).
    fn ink_rows(&mut self, screen: &Canvas, r: Rect, touch: bool, solid: bool) -> (u32, u32) {
        let lr = self.to_logical(r);
        let (lw, _) = self.logical();
        let by_rule_until = self.by_rule_until(lw);
        let (pw, ph, rot, invert, known) = (self.w, self.h, self.rot, self.invert, self.shadow.known);
        let (x0, y0) = (self.x as isize, self.y as isize);
        let stride = screen.stride as usize;
        let planes = self.planes.as_mut().unwrap();
        let (pstride, index) = (planes.stride as isize, planes.binary_plane);
        let plane = planes.plane(index);
        let mut shared = self.shared.as_mut().map(|s| s.bytes());
        if !known && lr.x < by_rule_until {
            self.shadow.whole_since += 1;
        }
        let Shadow { image, sent, .. } = &mut self.shadow;
        let crisp = &mut self.crisp;
        let mut out = vec![KEPT; lr.w.max(0) as usize];
        let (mut written, mut ruled) = (0u32, 0u32);
        for ly in lr.y..lr.y + lr.h {
            let row = &screen.px[ly as usize * stride..];
            let cut = by_rule_until.clamp(lr.x, lr.x + lr.w);
            for (from, to, rule) in [(lr.x, cut, known), (cut, lr.x + lr.w, false)] {
                if from >= to {
                    continue;
                }
                let n = (to - from) as usize;
                // Along a logical row the panel moves by a constant step (a pixel or a whole row,
                // either way), in the record (rows of pw) and in the plane (rows of pstride).
                let (fx0, fy0) = to_fb(rot, pw, ph, from, ly);
                let (fx1, fy1) = to_fb(rot, pw, ph, from + 1, ly);
                let (dx, dy) = ((fx1 - fx0) as isize, (fy1 - fy0) as isize);
                let at = fy0 as isize * pw as isize + fx0 as isize;
                let step = dy * pw as isize + dx;
                let plane_at = (fy0 as isize + y0) * pstride + fx0 as isize + x0;
                let plane_step = dy * pstride + dx;
                // (the output runs the record's way along a panel row, so that the core takes its
                // contiguous path there)
                let (out_at, out_step) = if step == -1 { (n - 1, -1isize) } else { (0, 1isize) };
                let out = &mut out[..n];
                out.fill(KEPT);
                if touch {
                    // (before fbpack, which writes the new grays into the record)
                    for i in 0..n {
                        let p = (at + i as isize * step) as usize;
                        if sent[p] != row[from as usize + i] {
                            crisp.touch(p);
                        }
                    }
                }
                if rule && solid {
                    // The notes app's way: black where the pen darkened the pixel enough against
                    // what the panel shows (inverted: white), nothing else (crisp.rs, Solid). A
                    // pixel the frame made lighter (a shape's hold preview, the pen moving on from
                    // it) goes toward paper by the core's rule, never darker (`solid_lighter`).
                    let (black, paper) = if invert { (255, 0) } else { (0, 255) };
                    for i in 0..n {
                        let p = (at + i as isize * step) as usize;
                        let v = row[from as usize + i];
                        let was = std::mem::replace(&mut sent[p], v);
                        let shown = if invert { 255 - image[p] } else { image[p] };
                        let o = (out_at as isize + i as isize * out_step) as usize;
                        if v < was && crisp::solid_black(shown, v) {
                            image[p] = black;
                            out[o] = black;
                        } else if v > was && solid_lighter(v, shown, from + i as i32, ly) {
                            image[p] = paper;
                            out[o] = paper;
                        }
                    }
                } else {
                    fbpack_row_cached(out, out_at, out_step, Some(&mut sent[..]), Some(&mut image[..]), at as usize, step, &row[from as usize..], n as i32, from, ly, 8, invert, true, rule);
                }
                for i in 0..n as isize {
                    let dot = out[(out_at as isize + i * out_step) as usize];
                    if dot != KEPT {
                        plane[(plane_at + i * plane_step) as usize] = dot >> 4;
                        written += 1;
                    }
                    if let Some(s) = shared.as_deref_mut() {
                        let v = row[from as usize + i as usize];
                        s[(at + i * step) as usize] = if invert { v } else { 255 - v };
                    }
                }
                if rule {
                    ruled += n as u32;
                }
            }
        }
        (written, ruled)
    }

    /// What the driver's queue refused, again: called at every round of the loop.
    pub(crate) fn settle_owed(&mut self) {
        if !self.open || self.gray.is_none() {
            return;
        }
        self.settle_owed_gray();
        self.settle_owed_direct();
    }

    /// The gray update the driver's queue refused, again, from the copy both processes share
    /// (the session's own pixels may have been staged over since).
    fn settle_owed_gray(&mut self) {
        let r = self.owed_gray;
        if rect_is_empty(r) {
            return;
        }
        let w = self.w as usize;
        let Some(shared) = self.shared.as_mut() else {
            self.owed_gray = RECT_EMPTY;
            return;
        };
        let ink = shared.bytes();
        let (kept, invert) = (self.shadow.image.len() == w * self.h as usize, self.invert);
        for row in r.y..r.y + r.h {
            let at = row as usize * w + r.x as usize;
            for i in 0..r.w as usize {
                let v = 255 - ink[at + i];
                let toned = self.lut.get(v);
                let px = &mut self.rgba[(at + i) * 4..(at + i) * 4 + 4];
                px[0] = toned;
                px[1] = toned;
                px[2] = toned;
                px[3] = 255;
                // (the panel is told the gray; the core's own was that, before inversion)
                if kept {
                    self.shadow.image[at + i] = v;
                    self.shadow.sent[at + i] = if invert { 255 - v } else { v };
                }
            }
        }
        // (the display lab's Ink: the ink's grays as the rule shows them)
        self.crisp_area(r, Onto::Rgba);
        if let Some(gray) = self.gray.as_mut() {
            let sent = gray.present(&self.rgba, r.x, r.y, r.x + r.w, r.y + r.h, true);
            if !matches!(sent, Ok(Presented::Busy)) {
                self.owed_gray = RECT_EMPTY;
                if sent.is_ok() {
                    // (the shared screen holds the newest picture, a fast frame's included)
                    self.gray_covers(r);
                    if r.w == self.w && r.h == self.h {
                        self.shadow.learn();
                    }
                } else {
                    self.shadow.forget("a refusal");
                }
            }
        }
    }

    /// The large fast frame the driver's queue refused, again: its bytes are still in the plane,
    /// where `present` wrote them, so only the request goes out (the module's notes).
    fn settle_owed_direct(&mut self) {
        let r = self.owed_fast;
        if !self.owed_direct || rect_is_empty(r) {
            self.owed_direct = false;
            return;
        }
        let (x, y) = (self.x, self.y);
        let asked = match self.planes.as_mut() {
            Some(planes) => {
                let index = planes.binary_plane;
                planes.update(r.x + x, r.y + y, r.x + r.w + x, r.y + r.h + y, index, DIRECT_MODE, DIRECT_FLAGS)
            }
            None => Err("the planes are closed".to_string()),
        };
        match asked {
            Ok(true) => {
                self.owed_fast = RECT_EMPTY;
                self.owed_direct = false;
                self.presents += 1;
                // (the panel begins it now, however long ago it was made)
                self.took_large(now_ms());
            }
            Ok(false) => {
                let owed_ms = now_ms().wrapping_sub(self.owed_direct_at);
                if owed_ms < OWED_BUSY_MS {
                    self.direct_refused(r, true);
                } else {
                    // Refused for longer than the core is told to wait (`fast_busy`): the gray way
                    // then, from the shared screen, which has the frame as grays.
                    self.direct_gray += 1;
                    let n = self.direct_gray;
                    if n <= 5 || n.is_multiple_of(100) {
                        qlog_str(&format!(
                            "display: the driver's queue refused a large fast frame of {}x{} for {owed_ms} ms; it goes the gray way, #{n}",
                            r.w, r.h
                        ));
                    }
                    self.owed_direct_to_gray();
                }
            }
            Err(e) => {
                // The gray way then, from the shared screen, which has the frame as grays.
                self.failed += 1;
                if self.failed <= 5 || self.failed.is_multiple_of(100) {
                    qlog_str(&format!("display: a large fast frame of {}x{} asked for again was refused ({e}), #{}", r.w, r.h, self.failed));
                }
                self.owed_direct_to_gray();
            }
        }
    }

    /// The whole picture again through the driver, from the copy both processes share: after
    /// something of the system's (its toolbar) was drawn over the app and is gone. The system put
    /// its own rendering of the shell's layer there, in its own tones, with what it left behind.
    /// Nothing without that copy. True when the picture went out (a flash should follow: the
    /// system's own drawing is one more thing the gray update leaves a ghost of).
    pub(crate) fn repaint(&mut self) -> bool {
        if !self.open || self.gray.is_none() || self.shared.is_none() {
            return false;
        }
        let n = self.w as usize * self.h as usize;
        let (kept, invert) = (self.shadow.image.len() == n, self.invert);
        if let Some(s) = self.shared.as_mut() {
            let ink = s.bytes();
            for i in 0..n {
                let v = 255 - ink[i];
                let toned = self.lut.get(v);
                self.rgba[i * 4] = toned;
                self.rgba[i * 4 + 1] = toned;
                self.rgba[i * 4 + 2] = toned;
                self.rgba[i * 4 + 3] = 255;
                if kept {
                    self.shadow.image[i] = v;
                    self.shadow.sent[i] = if invert { 255 - v } else { v };
                }
            }
        }
        self.warm_flipped = None;
        let whole = Rect { x: 0, y: 0, w: self.w, h: self.h };
        // (the display lab's Ink: the ink's grays as the rule shows them, again, from the records)
        self.crisp_area(whole, Onto::Rgba);
        self.refreshed(whole);
        match self.gray.as_mut().map(|gray| gray.present(&self.rgba, 0, 0, self.w, self.h, true)) {
            Some(Ok(Presented::Busy)) => {
                // (the queue was full: the whole screen is owed, and goes out at the next round,
                // over any fast damage owed)
                self.owed_gray = whole;
                self.gray_stale = RECT_EMPTY;
                self.gray_covers(whole);
                // (the plane holds the picture already, written before the driver said no, so the
                // record says what the plane holds; it is what goes out then, and the pen's updates
                // meanwhile are written over it: settle_owed_gray sends the shared screen, which
                // has them too)
                self.shadow.learn();
                true
            }
            Some(Ok(_)) => {
                self.took_update(KIND_GRAY);
                self.gray_stale = RECT_EMPTY;
                self.gray_covers(whole);
                // (the whole picture went out, as the record has it)
                self.shadow.learn();
                true
            }
            _ => {
                self.shadow.forget("a refusal");
                false
            }
        }
    }

    /// `away`: the panel is not the app's now (the system sleeps, or another app is in front).
    /// Nothing goes to the driver then, which would draw over whoever has the panel, and nothing
    /// into the shared screen, which keeps the picture from before: what the core draws while
    /// away is its sleep picture, and the system shows the shell's layer first at the wake (the
    /// module's notes, 8). The core draws everything again when it is back.
    pub(crate) fn present(&mut self, screen: &Canvas, r: Rect, mode: RefreshMode, away: bool) -> Word {
        // (said of this present only, whatever becomes of it)
        let unasked = std::mem::take(&mut self.unasked);
        // (the pen's live ink: while the core's pen mode is on, and in the present that follows its
        // end, which carries the stroke's last frame)
        let pen_live = self.pen_mode || std::mem::take(&mut self.pen_tail);
        // (and the pen is down: a large fast frame now is a shape snapped under it, not a pinch's)
        let pen_down = self.pen_mode;
        let (lw, lh) = self.logical();
        if !self.open || screen.w != lw || screen.h != lh || screen.px.len() < screen.stride as usize * screen.h as usize {
            return Word::None;
        }
        let whole = Rect { x: 0, y: 0, w: self.w, h: self.h };
        let logical = Rect { x: 0, y: 0, w: lw, h: lh };
        let r = rect_intersect(if mode == RefreshMode::Full { logical } else { r }, logical);
        if rect_is_empty(r) {
            return Word::None;
        }
        // From here on r is the panel's.
        let mut r = self.to_panel(r);
        if away {
            return Word::None;
        }
        if self.gray.is_none() {
            // The shell draws: it reads the shared screen.
            self.stage(screen, r, false);
            self.presents += 1;
            return if mode == RefreshMode::Full { Word::Refresh } else { Word::Damage(r) };
        }
        let fast = mode == RefreshMode::Fast && self.fast.is_some();
        if fast {
            // what the queue refused last time goes with this one
            r = rect_intersect(rect_union(r, self.owed_fast), whole);
        } else if self.lab.ink == Ink::CrispExtrude && self.crisp_on() {
            // (the display lab's Ink, extruded: a pixel's gray depends on its four neighbours', so
            // the ring just outside the rect goes too, the core's own picture there)
            r = rect_intersect(Rect { x: r.x - 1, y: r.y - 1, w: r.w + 2, h: r.h + 2 }, whole);
        }
        let (left, top, right, bottom) = (r.x, r.y, r.x + r.w, r.y + r.h);
        // After a wake the core's whole pictures go out whatever the gray session remembers (notes, 8).
        let settling = !fast && r.w == self.w && r.h == self.h && self.waking();
        if settling {
            self.gray_stale = whole;
        }
        let direct = fast && self.planes.is_some() && r.w as i64 * r.h as i64 * DIRECT_FROM >= self.w as i64 * self.h as i64;
        // The pen's own updates by the core's rule, where it can be had (the module's notes).
        let ink = fast && !direct && self.ink_by_rule();
        // The display lab's Ink "binary, no second pass": the settle after the pen's ink (a Ui of
        // part of the panel with the pen's touches still to be judged) sends only the pixels whose
        // value now differs from what the record says the panel shows, as one gray update of their
        // box, or nothing at all (`differs`). Only while the record holds for the whole panel, when
        // it is what the panel shows; a whole picture (a page turned, a wake's, a repaint), a Clean
        // and a Full go whole, as ever.
        let only_differs = !fast
            && mode == RefreshMode::Ui
            && r != whole
            && self.lab.ink == Ink::BinaryNoSecond
            && self.crisp_on()
            && self.crisp.takes_touches()
            && !rect_is_empty(self.crisp.touch_box())
            && self.shadow.known;
        // (what the panel shows there, before anything is staged over it: the keep-awake's two
        // pixels as they stand included)
        let told_before = if only_differs { Some(self.told_in(r)) } else { None };
        let put_back = self.warm_covered(r);
        if !direct && !ink {
            if !fast && pen_live && self.crisp_on() && self.crisp.takes_touches() {
                // (the display lab's Ink: the stroke's frame went with a gray update, the core's one
                // rect at its strongest mode: the last frame merged into a Ui that was pending at
                // the lift, the toolbar's undo button on a page's first stroke. Its changes near the
                // stroke's earlier frames are the pen's; the rest of the update is not.)
                let near = rect_inflate(self.crisp.touch_box(), TAIL_REACH);
                self.touch_changed(screen, r, near);
            }
            self.stage(screen, r, fast);
            if !fast {
                // (the display lab's Ink: the ink's grays as the rule shows them)
                self.crisp_area(r, Onto::Rgba);
            }
        }
        // What the gray session sends of r: all of it, or only the box of what differs.
        let send = match told_before {
            Some(before) => {
                let (send, differ) = self.differs(r, &before);
                self.no_second_note(r, send, differ);
                send
            }
            None => r,
        };
        let began = std::time::Instant::now();
        let present_at = now_ms();
        // (one of the first turns' whole gray pictures, written down below: forced or not is
        // decided by the same test the gray session's update uses)
        let turn_whole = !fast && r.w == self.w && r.h == self.h && self.turn_wholes > 0;
        let forced_whole = turn_whole && !rect_is_empty(rect_intersect(r, self.gray_stale));
        let result = if direct {
            // A large fast frame, written here in one pass (the module's notes). The gray session
            // no longer knows what is there, as after any fast update; nor does the record, until
            // the next whole gray picture (as on the core's own devices, which dither such frames
            // whole too).
            self.gray_stale = rect_union(self.gray_stale, r);
            if pen_down && self.crisp_on() && self.crisp.takes_touches() {
                // (the display lab's Ink: with the pen down it is the pen's, a shape snapped under
                // it, whose region was an eighth of the panel or more: its changes are the pen's,
                // judged with the stroke at its settle)
                let whole = Rect { x: 0, y: 0, w: self.w, h: self.h };
                self.touch_changed(screen, r, whole);
            } else {
                // (the core's picture moves under the crisp records: a pinch's, a pan's)
                self.crisp_lose("a large fast frame");
            }
            self.shadow.forget("a large fast frame");
            let (pw, ph, stride, invert, rot) = (self.w, self.h, screen.stride as isize, self.invert, self.rot);
            let (x0, y0, w) = (self.x as usize, self.y as usize, self.w as usize);
            let planes = self.planes.as_mut().unwrap();
            let (pstride, index) = (planes.stride, planes.binary_plane);
            let plane = planes.plane(index);
            let mut shared = self.shared.as_mut().map(|s| s.bytes());
            for row in top..bottom {
                let (from, step) = walk(rot, pw, ph, stride, left, row);
                let at = (row as usize + y0) * pstride + left as usize + x0;
                let to = row as usize * w + left as usize;
                fast_row(
                    &screen.px,
                    from,
                    step,
                    invert,
                    left,
                    row,
                    &mut plane[at..at + r.w as usize],
                    shared.as_deref_mut().map(|s| &mut s[to..to + r.w as usize]),
                );
            }
            let result = match planes.update(left + self.x, top + self.y, right + self.x, bottom + self.y, index, DIRECT_MODE, DIRECT_FLAGS) {
                Ok(true) => Ok(Presented::Sent),
                Ok(false) => Ok(Presented::Busy),
                Err(e) => Err(e),
            };
            // (the first few are written down with what they took, to hold against the 80 to 110 ms
            // the session's way took for the same frame)
            if self.direct_logged < 6 {
                self.direct_logged += 1;
                qlog_str(&format!("display: a fast frame of {}x{} written in one pass took {} ms", r.w, r.h, began.elapsed().as_millis()));
            }
            result
        } else if ink {
            // The pen's update by the core's rule: its changed pixels straight into the plane
            // (`ink_rows`), and the request in the fast kind's mode and flags, as a large frame's.
            // The gray session is then the one that no longer knows what is there.
            self.gray_stale = rect_union(self.gray_stale, r);
            let idle = if self.last_update == 0 { 0 } else { self.since_update() };
            let made = std::time::Instant::now();
            let touch = pen_live && self.crisp_on() && self.crisp.takes_touches();
            // (the display lab's live ink Solid: the pen's own updates, its pen mode on or the
            // stroke's last frame; an erase stroke or the lasso goes by the core's rule)
            let solid = pen_live && self.lab.live == Live::Solid;
            // (the display lab's flags are the pen's, as the notes app sends its pen's: an erase
            // stroke, the lasso and the keyboard's strips keep the fast kind's own)
            let flags = if pen_live { self.live_flags() } else { DIRECT_FLAGS };
            let (written, ruled) = self.ink_rows(screen, r, touch, solid);
            if touch {
                self.crisp.touched_in(r);
            }
            if put_back {
                // (the keep-awake's two pixels were put back in the record: into the plane as such,
                // whether or not the core's gray there changed)
                self.warm_plane_back();
            }
            let made_us = made.elapsed().as_micros();
            let (x, y) = (self.x, self.y);
            let planes = self.planes.as_mut().unwrap();
            let index = planes.binary_plane;
            let began = std::time::Instant::now();
            let result = match planes.update(left + x, top + y, right + x, bottom + y, index, DIRECT_MODE, flags) {
                Ok(true) => Ok(Presented::Sent),
                Ok(false) => Ok(Presented::Busy),
                Err(e) => Err(e),
            };
            let call_us = began.elapsed().as_micros();
            // (the first few are written down with what they took, to hold against the fast
            // session's way, whose check, copy and record of the whole rect this replaces)
            if self.pen_timed < PEN_TIMED {
                self.pen_timed += 1;
                qlog_str(&format!(
                    "display: pen update #{} of {}x{}: {written} pixels written, {ruled} of its {} {}; made in {made_us} us, the driver's call {call_us} us in flags {flags}{}",
                    self.pen_timed,
                    r.w,
                    r.h,
                    r.w * r.h,
                    if solid { "solid (only what the pen darkened, in black)" } else { "by the core's rule" },
                    match &result {
                        Ok(Presented::Busy) => " (the queue was full)",
                        Err(_) => " (refused)",
                        _ => "",
                    }
                ));
            }
            self.fast_waited(r, (call_us / 1000) as u32, idle);
            result
        } else if fast {
            // Forced, always: the fast session knows nothing of what the gray one has drawn there
            // since (the module's notes, 2), and its rects are the pen's, small. The gray session
            // is then the one that no longer knows what is there.
            self.gray_stale = rect_union(self.gray_stale, r);
            let idle = if self.last_update == 0 { 0 } else { self.since_update() };
            let began = std::time::Instant::now();
            let result = self.fast.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, true);
            let took = began.elapsed().as_millis() as u32;
            self.fast_waited(r, took, idle);
            result
        } else if rect_is_empty(send) {
            // (the display lab's Ink, binary with no second pass: the panel shows the settle's
            // picture already, the stroke as live ink Solid drew it, so nothing goes out)
            Ok(Presented::Unchanged)
        } else {
            let (left, top, right, bottom) = (send.x, send.y, send.x + send.w, send.y + send.h);
            // Forced where the fast session or the system has drawn since this session last sent;
            // elsewhere its own skip works, and the same picture is not sent twice (notes, 6).
            let force = !rect_is_empty(rect_intersect(send, self.gray_stale));
            let gray = self.gray.as_mut().unwrap();
            let mut result = gray.present(&self.rgba, left, top, right, bottom, force);
            // A gray update is never the pen's: a full queue is worth a short wait.
            let mut tries = 0;
            while matches!(result, Ok(Presented::Busy)) && tries < 25 {
                sleep_ms(2);
                tries += 1;
                result = gray.present(&self.rgba, left, top, right, bottom, force);
            }
            result
        };
        if turn_whole {
            let kind = if mode == RefreshMode::Full {
                "Full"
            } else if mode == RefreshMode::Clean {
                "Clean"
            } else if mode == RefreshMode::Fast {
                "Fast"
            } else {
                "Ui"
            };
            let outcome = match &result {
                Ok(Presented::Sent) => "sent",
                Ok(Presented::Unchanged) => "the panel had it already, so nothing went out",
                Ok(Presented::Busy) => "the driver's queue was full, so it is owed",
                Err(_) => "refused",
            };
            self.turn_told(kind, forced_whole, outcome);
        }
        // Every gray update that reached the driver is part of the next region clean's area (a Full
        // or a Clean the panel had already too: it still gets its clean).
        if !fast && result.is_ok() {
            self.refreshed(r);
        }
        // A whole gray picture that went out (or that the panel has already) is what the record
        // says, as staged: the pen's updates may go by the core's rule from here on.
        if !fast && r.w == self.w && r.h == self.h && matches!(result, Ok(Presented::Sent | Presented::Unchanged)) {
            self.shadow.learn();
        }
        match result {
            Ok(Presented::Unchanged) if !fast => {
                // The panel has this picture from this session already, so nothing went out. A Full
                // or a Clean still gets its flash: wiping what is left on the glass is what the
                // core asked them for, and the flash needs no new update.
                if settling {
                    return self.settled();
                }
                return if matches!(mode, RefreshMode::Full | RefreshMode::Clean) { Word::Flash } else { Word::None };
            }
            Ok(Presented::Sent) | Ok(Presented::Unchanged) => {
                self.presents += 1;
                if direct {
                    self.took_large(self.large_began(present_at));
                } else {
                    self.took_update(if fast { KIND_INK } else { KIND_GRAY });
                }
                if fast {
                    self.owed_fast = RECT_EMPTY;
                    self.owed_direct = false;
                    self.owed_pen = false;
                } else {
                    // (what went out is `send`: all of r, or the box of what differed, where the
                    // rest of r is on the panel already and the pen's damage owed in r went too)
                    self.gray_covers(send);
                    if rect_contains_rect(send, self.gray_stale) {
                        self.gray_stale = RECT_EMPTY;
                    }
                }
            }
            Ok(Presented::Busy) => {
                if fast {
                    // (a large frame is in the plane already: `settle_owed` asks for it again; how
                    // long it has been owed counts from the first refusal. The pen's goes with the
                    // next fast update, its bytes in the plane already by the core's rule, and the
                    // record says so: `owed_pen`.)
                    if direct && !self.owed_direct {
                        self.owed_direct_at = now_ms().max(1);
                    }
                    self.owed_fast = r;
                    self.owed_direct = direct;
                    self.owed_pen = !direct;
                    if direct {
                        self.direct_refused(r, false);
                    }
                } else {
                    // Never dropped: a region left out would stay wrong on the panel. It goes out
                    // again at the next round of the loop (`settle_owed`), forced, from the shared
                    // screen: over the fast damage owed there too, when there is that screen.
                    self.owed_gray = rect_union(self.owed_gray, send);
                    if rect_contains_rect(send, self.gray_stale) {
                        self.gray_stale = RECT_EMPTY;
                    }
                    if self.shared.is_some() {
                        self.gray_covers(send);
                    }
                }
            }
            Err(e) => {
                self.failed += 1;
                if self.failed <= 5 || self.failed % 100 == 0 {
                    qlog_str(&format!("display: update of {}x{} at ({},{}) refused ({e}), #{}", r.w, r.h, r.x, r.y, self.failed));
                }
                // (as on the core's own devices: after a refusal what the panel shows is not known)
                self.shadow.forget("a refusal");
                if fast {
                    // The fast mode takes only black and white, which staging made of the rect: a refusal
                    // is the driver's. Show it the gray way so the ink is not lost. (The record follows
                    // the staging. The crisp records do not take it: it is a piece of a stroke still
                    // being drawn, its ink judged whole at the settle.)
                    self.stage(screen, r, false);
                    if let Ok(Presented::Sent | Presented::Unchanged) = self.gray.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, true) {
                        self.gray_covers(r);
                        self.refreshed(r);
                    }
                }
                return Word::None;
            }
        }
        // (an update still owed goes out at the next round of the loop, before the shell acts on the word)
        if settling {
            return self.settled();
        }
        // A flash follows a Full and a Clean, and any other gray update that changed half the
        // panel or more: since the core's 2.1.0-beta.2 a page turn at the fitted view is a Ui of
        // the whole screen, which on its own devices leaves nothing behind and here leaves the
        // page before (the module's notes, 5). Not one nobody asked for (`flash_follows`). What
        // changed is what went out: all of r, or the box of what differed (Ink "binary, no second
        // pass"), which may be a few pixels of a settle of half the panel.
        let half = send.w as i64 * send.h as i64 * 2 >= self.w as i64 * self.h as i64;
        if flash_follows(fast, half, mode, unasked) {
            Word::Flash
        } else {
            Word::None
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::crisp;

    /// How many of an 8x8 block's 64 pixels come out black for a gray.
    fn black_of_64(v: u8) -> i32 {
        let mut n = 0;
        for y in 0..8 {
            for x in 0..8 {
                let d = live_dot(v, 40 + x, 16 + y);
                assert!(d == 0 || d == 255, "the fast mode takes black and white only");
                if d == 0 {
                    n += 1;
                }
            }
        }
        n
    }

    /// A screen with no driver and no shared file: enough for `stage`.
    fn bare(w: i32, h: i32, rot: i32) -> Screen {
        Screen { w, h, rot, rgba: vec![7u8; (w * h * 4) as usize], ..Screen::default() }
    }

    /// A logical screen whose every pixel says where it is.
    fn numbered(w: i32, h: i32) -> Canvas {
        let mut c = Canvas::default();
        assert_eq!(canvas_init(&mut c, w, h), 0);
        for y in 0..h {
            for x in 0..w {
                c.px[(y * c.stride + x) as usize] = ((x * 7 + y * 13) % 251) as u8;
            }
        }
        c
    }

    /// Where the core's own devices put logical (lx, ly) on a W x H panel (display_fbink.rs, to_fb).
    fn core_to_fb(rot: i32, pw: i32, ph: i32, lx: i32, ly: i32) -> (i32, i32) {
        match rot {
            1 => (ly, ph - 1 - lx),
            2 => (pw - 1 - lx, ph - 1 - ly),
            3 => (pw - 1 - ly, lx),
            _ => (lx, ly),
        }
    }

    #[test]
    fn a_turned_screen_lands_on_the_panel_as_the_core_maps_it() {
        let (pw, ph) = (12, 20);
        for rot in 0..4 {
            let mut s = bare(pw, ph, rot);
            let (lw, lh) = s.logical();
            assert_eq!((lw, lh), if rot & 1 != 0 { (ph, pw) } else { (pw, ph) });
            let c = numbered(lw, lh);
            // the whole screen
            let whole = s.to_panel(Rect { x: 0, y: 0, w: lw, h: lh });
            assert_eq!((whole.x, whole.y, whole.w, whole.h), (0, 0, pw, ph), "rot {rot}");
            s.stage(&c, whole, false);
            for ly in 0..lh {
                for lx in 0..lw {
                    let (px, py) = core_to_fb(rot, pw, ph, lx, ly);
                    assert_eq!(s.rgba[((py * pw + px) * 4) as usize], c.px[(ly * c.stride + lx) as usize], "rot {rot} at {lx},{ly}");
                }
            }
            // a rect alone: its pixels and no others
            let mut s = bare(pw, ph, rot);
            let r = Rect { x: 2, y: 3, w: 5, h: 4 };
            let pr = s.to_panel(r);
            s.stage(&c, pr, false);
            let mut inside = 0;
            for ly in 0..lh {
                for lx in 0..lw {
                    let (px, py) = core_to_fb(rot, pw, ph, lx, ly);
                    let got = &s.rgba[((py * pw + px) * 4) as usize..][..4];
                    if lx >= r.x && lx < r.x + r.w && ly >= r.y && ly < r.y + r.h {
                        assert_eq!(got, [c.px[(ly * c.stride + lx) as usize]; 3].iter().copied().chain([255]).collect::<Vec<u8>>().as_slice(), "rot {rot} at {lx},{ly}");
                        assert!(px >= pr.x && px < pr.x + pr.w && py >= pr.y && py < pr.y + pr.h, "rot {rot}: {lx},{ly} outside the panel rect");
                        inside += 1;
                    } else {
                        assert_eq!(got, [7, 7, 7, 7], "rot {rot}: {lx},{ly} was written");
                    }
                }
            }
            assert_eq!(inside, r.w * r.h);
        }
    }

    #[test]
    fn a_large_fast_frame_written_in_one_pass_is_what_the_session_would_have_sent() {
        let (pw, ph) = (16, 24);
        for rot in 0..4 {
            for invert in [false, true] {
                let mut s = bare(pw, ph, rot);
                s.invert = invert;
                let (lw, lh) = s.logical();
                let c = numbered(lw, lh);
                let r = s.to_panel(Rect { x: 3, y: 2, w: 9, h: 11 });
                // the session's way: staged as dots into RGBA, of which the core sends the upper four bits
                s.stage(&c, r, true);
                // the one pass, into a plane of its own with a longer row than the panel's
                let pstride = pw as usize + 5;
                let mut plane = vec![9u8; pstride * ph as usize];
                let mut ink = vec![9u8; (pw * ph) as usize];
                for row in r.y..r.y + r.h {
                    let (from, step) = walk(rot, pw, ph, c.stride as isize, r.x, row);
                    let at = row as usize * pstride + r.x as usize;
                    let to = (row * pw + r.x) as usize;
                    fast_row(&c.px, from, step, invert, r.x, row, &mut plane[at..at + r.w as usize], Some(&mut ink[to..to + r.w as usize]));
                }
                for y in 0..ph {
                    for x in 0..pw {
                        let inside = x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
                        let got = plane[y as usize * pstride + x as usize];
                        if inside {
                            let staged = s.rgba[((y * pw + x) * 4) as usize];
                            assert!(staged == 0 || staged == 255);
                            assert_eq!(got, staged >> 4, "rot {rot} invert {invert} at {x},{y}");
                        } else {
                            assert_eq!(got, 9, "rot {rot}: {x},{y} outside the rect was written");
                            assert_eq!(ink[(y * pw + x) as usize], 9);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn after_a_wake_two_whole_pictures_are_forced_and_the_flash_follows_the_second() {
        let mut w = Waking::default();
        assert!(!w.on());
        w.begin();
        assert!(w.on());
        assert!(!w.sent(), "the first: no flash yet");
        assert!(w.on());
        assert!(w.sent(), "the second: the flash");
        assert!(!w.on());
        // a sleep in between ends it, and the next wake starts over
        w.begin();
        assert!(!w.sent());
        w.end();
        assert!(!w.on());
        w.begin();
        assert!(!w.sent());
        assert!(w.sent());
    }

    #[test]
    fn nothing_presented_while_the_panel_is_away_reaches_the_shared_screen() {
        let (pw, ph) = (12, 20);
        let path = std::env::temp_dir().join(format!("grimoire-screen-away-{}", std::process::id()));
        let mut s = bare(pw, ph, 0);
        s.open = true;
        let mut shared = Shared::open(path.to_str().unwrap(), (pw * ph) as usize).unwrap();
        shared.bytes().fill(9);
        s.shared = Some(shared);
        let c = numbered(pw, ph);
        let whole = Rect { x: 0, y: 0, w: pw, h: ph };
        // away (the core's sleep picture): neither the shared screen nor the session's pixels
        assert!(matches!(s.present(&c, whole, RefreshMode::Full, true), Word::None));
        assert!(s.shared.as_mut().unwrap().bytes().iter().all(|&b| b == 9));
        assert!(s.rgba.iter().all(|&b| b == 7));
        // back: the same present is staged (no driver here, so the shell is asked to draw it)
        assert!(matches!(s.present(&c, whole, RefreshMode::Full, false), Word::Refresh));
        let ink = s.shared.as_mut().unwrap().bytes().to_vec();
        for y in 0..ph {
            for x in 0..pw {
                assert_eq!(ink[(y * pw + x) as usize], 255 - c.px[(y * c.stride + x) as usize]);
            }
        }
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_strokes_note_takes_its_first_updates_and_says_what_came_before() {
        let mut note = StrokeNote { number: 7, near_ms: 120, gap_ms: Some(30), before: KIND_WARM, awake_ms: 450, n: 0, waited: [0; STROKE_FIRST], apart: [0; STROKE_FIRST] };
        assert!(!note.add(0, 30));
        assert!(!note.add(41, 9));
        assert_eq!(note.line(), "display: stroke 7: near 120 ms; before: keep-awake, 30 ms earlier, awake 450 ms; waited 0 41 ms; apart 30 9 ms");
        assert!(!note.add(0, 2));
        assert!(note.add(1, 4), "full at the fourth");
        assert!(note.add(9, 9), "and takes no more");
        assert_eq!(note.line(), "display: stroke 7: near 120 ms; before: keep-awake, 30 ms earlier, awake 450 ms; waited 0 41 0 1 ms; apart 30 9 2 4 ms");
        let first = StrokeNote { number: 1, near_ms: 0, gap_ms: None, before: 0, awake_ms: 0, n: 1, waited: [3, 0, 0, 0], apart: [0; STROKE_FIRST] };
        assert_eq!(first.line(), "display: stroke 1: near 0 ms; before: none, never, awake 0 ms; waited 3 ms; apart 0 ms");
    }

    #[test]
    fn the_keep_awakes_two_pixels_flip_and_come_back_as_they_were() {
        let (w, h) = (12, 20);
        let mut s = bare(w, h, 0);
        let at = |i: i32| (((h - 1) * w + w - 2 + i) * 4) as usize;
        // a light gray and a dark one there: each goes as the dot it would be
        s.rgba[at(0)..at(0) + 3].fill(250);
        s.rgba[at(1)..at(1) + 3].fill(3);
        let own = [live_dot(250, w - 2, h - 1), live_dot(3, w - 1, h - 1)];
        assert_eq!(own, [255, 0]);
        s.warm_dots(false);
        assert_eq!((s.rgba[at(0)], s.rgba[at(1)], s.warm_flipped), (255, 0, None), "as they are");
        s.warm_dots(true);
        assert_eq!((s.rgba[at(0)], s.rgba[at(1)], s.warm_flipped), (0, 255, Some(own)), "flipped");
        s.warm_dots(false);
        assert_eq!((s.rgba[at(0)], s.rgba[at(1)], s.warm_flipped), (255, 0, None), "put back");
        // a picture drawn over them while they stand flipped: they are their own again first
        s.warm_dots(true);
        s.warm_covered(Rect { x: 0, y: 0, w: 4, h: 4 });
        assert!(s.warm_flipped.is_some(), "a rect elsewhere changes nothing");
        s.warm_covered(Rect { x: w - 1, y: h - 3, w: 1, h: 3 });
        assert_eq!((s.rgba[at(0)], s.rgba[at(1)], s.warm_flipped), (255, 0, None));
        // nothing is sent without a driver, and nothing changes
        s.keep_warm();
        s.warm_rest();
        s.stroke_began(10);
        s.strokes_told();
        assert_eq!((s.rgba[at(0)], s.rgba[at(1)], s.warm_flipped, s.stroke.is_none(), s.strokes), (255, 0, None, true, 0));
    }

    /// A driver kept in memory, with the tablet's layout: every update it takes is written down,
    /// the next `refuse` it is asked for find its queue full, and the `fail` after those are
    /// refused outright. Its pixels are its own, or another stand-in's (`pixels_of`): on the
    /// tablet the gray session, the fast session and the planes all draw on plane 0 of one buffer.
    /// The next update it takes keeps its caller `wait_ms` first, as a dozing driver does. Each
    /// update's flags are written down beside it (`flags`). What the panel shows (`panel`, kept by
    /// the stand-in whose pixels they are) is the buffer's rect of each update the driver took, as
    /// it stood then: a pixel no update covered since it was written is not on the panel.
    pub(crate) struct StandIn {
        buf: Vec<u8>,
        updates: Vec<(i32, i32, i32, i32, u8)>,
        flags: Vec<u8>,
        refuse: u32,
        fail: u32,
        pixels_of: *mut StandIn,
        wait_ms: u64,
        panel: Vec<u8>,
    }
    unsafe extern "C" fn si_query(_ctx: *mut std::ffi::c_void, info: *mut i32) -> std::ffi::c_int {
        // SAFETY: the core hands 32 ints.
        let info = unsafe { std::slice::from_raw_parts_mut(info, 32) };
        info[1] = 1920 | (2560 << 16);
        info[2] = 1920;
        info[3] = 4_915_200;
        0
    }
    unsafe extern "C" fn si_map(ctx: *mut std::ffi::c_void, length: usize) -> *mut u8 {
        // SAFETY: ctx is the StandIn the test leaked for this driver, and pixels_of, when set, one
        // leaked before it; every driver maps the same length, so the buffer is sized once.
        unsafe {
            let own = ctx as *mut StandIn;
            let owner = if (*own).pixels_of.is_null() { own } else { (*own).pixels_of };
            (*owner).buf.resize(length, 0);
            (*owner).buf.as_mut_ptr()
        }
    }
    unsafe extern "C" fn si_unmap(_ctx: *mut std::ffi::c_void, _pixels: *mut u8, _length: usize) {}
    unsafe extern "C" fn si_update(ctx: *mut std::ffi::c_void, u: *const fasteink_sys::fe_update) -> std::ffi::c_int {
        // SAFETY: as in si_map; u is the core's own update for the length of the call.
        let (s, u) = unsafe { (&mut *(ctx as *mut StandIn), &*u) };
        if s.refuse > 0 {
            s.refuse -= 1;
            return -libc::EAGAIN;
        }
        if s.fail > 0 {
            s.fail -= 1;
            return -libc::EIO;
        }
        if s.wait_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(std::mem::take(&mut s.wait_ms)));
        }
        s.updates.push((u.left, u.top, u.right, u.bottom, u.mode));
        s.flags.push(u.flags);
        // (the panel takes the update's rect of the buffer it draws from)
        let owner = if s.pixels_of.is_null() { s as *mut StandIn } else { s.pixels_of };
        // SAFETY: as in si_map; s is not used after this.
        let o = unsafe { &mut *owner };
        if o.panel.len() != o.buf.len() {
            o.panel.resize(o.buf.len(), 0);
        }
        for y in u.top.max(0)..u.bottom {
            let at = u.offset as usize + y as usize * 1920;
            let (l, r) = (at + u.left.max(0) as usize, at + u.right.max(0) as usize);
            if r <= o.buf.len() && l <= r {
                o.panel[l..r].copy_from_slice(&o.buf[l..r]);
            }
        }
        0
    }
    unsafe extern "C" fn si_close(_ctx: *mut std::ffi::c_void) {}
    fn stand_in() -> (fasteink_sys::fe_driver, *mut StandIn) {
        stand_in_over(std::ptr::null_mut())
    }
    /// A stand-in whose pixels are `pixels_of`'s (null: its own).
    fn stand_in_over(pixels_of: *mut StandIn) -> (fasteink_sys::fe_driver, *mut StandIn) {
        let ctx = Box::into_raw(Box::new(StandIn { buf: Vec::new(), updates: Vec::new(), flags: Vec::new(), refuse: 0, fail: 0, pixels_of, wait_ms: 0, panel: Vec::new() }));
        let driver = fasteink_sys::fe_driver {
            ctx: ctx as *mut std::ffi::c_void,
            query: Some(si_query),
            map: Some(si_map),
            unmap: Some(si_unmap),
            update: Some(si_update),
            close: Some(si_close),
        };
        (driver, ctx)
    }

    #[test]
    fn the_keep_awake_and_a_strokes_note_through_a_driver_kept_in_memory() {
        const FIRMWARE: &str = "Chauvet.E103.2610191001.2559_release";
        let (w, h) = (64, 48);
        let (fast_driver, fast) = stand_in();
        let (gray_driver, _gray) = stand_in();
        let mut s = bare(w, h, 0);
        s.open = true;
        s.gray = Some(Session::open_on(gray_driver, Mode::Gray, FIRMWARE, 0, 0, &s.rgba, w, h).expect("a gray session"));
        s.fast = Some(Session::open_on(fast_driver, Mode::FastBinary, FIRMWARE, 0, 0, &s.rgba, w, h).expect("a fast session"));
        // SAFETY: the stand-in is leaked, and only this thread touches it.
        let sent = move || unsafe { (&(*fast).updates).len() };
        let last = move || unsafe { *(&(*fast).updates).last().unwrap() };
        let panel = move |i: i32| unsafe { (&(*fast).buf)[((h - 1) * 1920 + w - 2 + i) as usize] };
        let at = |i: i32| (((h - 1) * w + w - 2 + i) * 4) as usize;
        let c = numbered(w, h);

        // the keep-awake flips the two pixels, and not again within its time
        let own = [live_dot(s.rgba[at(0)], w - 2, h - 1), live_dot(s.rgba[at(1)], w - 1, h - 1)];
        s.keep_warm();
        assert_eq!((sent(), last(), s.last_kind, s.warm_flipped), (1, (w - 2, h - 1, w, h, 9), KIND_WARM, Some(own)));
        assert_eq!([s.rgba[at(0)], s.rgba[at(1)]], [255 - own[0], 255 - own[1]]);
        assert_eq!([panel(0), panel(1)], [(255 - own[0]) >> 4, (255 - own[1]) >> 4]);
        s.keep_warm();
        assert_eq!(sent(), 1);
        // at its next turn it puts them back, and so on by turns
        s.last_update = s.last_update.wrapping_sub(200);
        s.keep_warm();
        assert_eq!((sent(), s.last_kind, s.warm_flipped), (2, KIND_WARM, None));
        assert_eq!([panel(0), panel(1)], [own[0] >> 4, own[1] >> 4]);

        // a stroke: its first four fast updates are taken down with what came before, then the note is closed
        s.stroke_began(40);
        {
            let note = s.stroke.as_ref().expect("a note");
            assert_eq!((note.number, note.near_ms, note.before, note.n), (1, 40, KIND_WARM, 0));
            assert!(note.gap_ms.is_some_and(|g| g < DOZE_MS));
        }
        for i in 0..4 {
            assert_eq!(s.stroke.as_ref().map(|n| n.n), Some(i as usize));
            s.present(&c, Rect { x: 4 + i, y: 4, w: 3, h: 3 }, RefreshMode::Fast, false);
        }
        assert!(s.stroke.is_none(), "closed at the fourth");
        assert_eq!((sent(), last(), s.last_kind), (6, (7, 4, 10, 7, 9), KIND_INK));
        assert_eq!((s.strokes, s.strokes_slow), (1, 0), "none of them waited");
        s.present(&c, Rect { x: 9, y: 4, w: 3, h: 3 }, RefreshMode::Fast, false);
        assert_eq!(sent(), 7);

        // the end of the keep-awake puts them back when they stand flipped, and sends nothing otherwise
        s.warm_rest();
        assert_eq!(sent(), 7);
        s.last_update = s.last_update.wrapping_sub(1000);
        s.keep_warm();
        assert_eq!((sent(), s.warm_flipped), (8, Some(own)));
        s.warm_rest();
        assert_eq!((sent(), s.warm_flipped), (9, None));
        assert_eq!([s.rgba[at(0)], s.rgba[at(1)], panel(0), panel(1)], [own[0], own[1], own[0] >> 4, own[1] >> 4]);

        // a flip the driver's queue did not take leaves them as they were
        s.last_update = s.last_update.wrapping_sub(200);
        // SAFETY: as above.
        unsafe { (*fast).refuse = 1 };
        s.keep_warm();
        assert_eq!((sent(), s.warm_flipped, s.rgba[at(0)], s.rgba[at(1)]), (9, None, own[0], own[1]));
        // and a picture drawn over them while they stand flipped has them as the picture has them
        s.keep_warm();
        assert_eq!((sent(), s.warm_flipped), (10, Some(own)));
        s.present(&c, Rect { x: w - 4, y: h - 4, w: 4, h: 4 }, RefreshMode::Fast, false);
        assert_eq!((sent(), s.warm_flipped, last()), (11, None, (w - 4, h - 4, w, h, 9)));
        assert_eq!(s.rgba[at(1)], live_dot(c.px[((h - 1) * c.stride + w - 1) as usize], w - 1, h - 1));
        assert_eq!(panel(1), s.rgba[at(1)] >> 4);

        // a stroke whose start waited is counted, and a sleep forgets the two pixels
        s.stroke_began(900);
        assert_eq!(s.stroke.as_ref().map(|n| (n.number, n.before)), Some((2, KIND_INK)));
        s.stroke.as_mut().unwrap().add(0, 3);
        s.stroke.as_mut().unwrap().add(47, 1);
        s.last_update = s.last_update.wrapping_sub(200);
        s.keep_warm();
        assert!(s.warm_flipped.is_some());
        s.slept();
        assert_eq!((s.strokes, s.strokes_slow, s.strokes_logged, s.strokes_told, s.warm_flipped), (2, 1, 1, 2, None));
    }

    /// A screen at (x, y) of the panel through drivers kept in memory: the gray session, the fast
    /// session and the planes each on a stand-in of its own, which come back with it.
    fn through_stand_ins(w: i32, h: i32, x: i32, y: i32) -> (Screen, *mut StandIn, *mut StandIn, *mut StandIn) {
        const FIRMWARE: &str = "Chauvet.E103.2610191001.2559_release";
        let (gray_driver, gray) = stand_in();
        let (fast_driver, fast) = stand_in();
        let (planes_driver, planes) = stand_in();
        let mut s = bare(w, h, 0);
        (s.x, s.y) = (x, y);
        s.open = true;
        s.gray = Some(Session::open_on(gray_driver, Mode::Gray, FIRMWARE, x, y, &s.rgba, w, h).expect("a gray session"));
        s.fast = Some(Session::open_on(fast_driver, Mode::FastBinary, FIRMWARE, x, y, &s.rgba, w, h).expect("a fast session"));
        s.planes = Some(Planes::open_on(planes_driver, FIRMWARE).expect("the planes"));
        (s, gray, fast, planes)
    }
    /// What a stand-in took so far, and whether its next update is refused.
    pub(crate) fn took(si: *mut StandIn) -> Vec<(i32, i32, i32, i32, u8)> {
        // SAFETY: the stand-in is leaked, and only this thread touches it.
        unsafe { (*si).updates.clone() }
    }
    /// The flags of each update a stand-in took, in order.
    pub(crate) fn took_flags(si: *mut StandIn) -> Vec<u8> {
        // SAFETY: as in took.
        unsafe { (*si).flags.clone() }
    }
    pub(crate) fn refuse_next(si: *mut StandIn) {
        refuse_times(si, 1);
    }
    pub(crate) fn refuse_times(si: *mut StandIn, n: u32) {
        // SAFETY: as in took.
        unsafe { (*si).refuse = n };
    }
    /// A logical screen of one gray.
    pub(crate) fn plain(w: i32, h: i32, v: u8) -> Canvas {
        let mut c = Canvas::default();
        assert_eq!(canvas_init(&mut c, w, h), 0);
        c.px.fill(v);
        c
    }

    #[test]
    fn a_gray_update_over_fast_damage_still_owed_takes_it_off_the_books() {
        let (w, h) = (64, 48);
        let (mut s, gray, fast, planes) = through_stand_ins(w, h, 8, 4);
        let c = numbered(w, h);
        let whole = Rect { x: 0, y: 0, w, h };

        // A pinch's whole-screen frame, refused by the driver's queue: owed, as a large frame.
        refuse_next(planes);
        assert!(matches!(s.present(&c, whole, RefreshMode::Fast, false), Word::None));
        assert_eq!((s.owed_fast, s.owed_direct, s.direct_busy, took(planes).len()), (whole, true, 1, 0));
        // The lift's settle, a gray Ui of the whole screen, replaces it: nothing is owed now...
        let grays = took(gray).len();
        assert!(matches!(s.present(&c, whole, RefreshMode::Ui, false), Word::Flash));
        assert_eq!(took(gray).len(), grays + 1);
        assert_eq!((s.owed_fast, s.owed_direct), (RECT_EMPTY, false));
        // ...so the next stroke's first update is its own few pixels through the pen's session,
        // not a whole screen of dots through the planes.
        assert!(matches!(s.present(&c, Rect { x: 5, y: 6, w: 3, h: 3 }, RefreshMode::Fast, false), Word::None));
        assert_eq!(took(planes).len(), 0, "no large frame");
        assert_eq!(*took(fast).last().unwrap(), (8 + 5, 4 + 6, 8 + 8, 4 + 9, 9));

        // Small fast damage refused: a gray update that holds it takes it off the books, one that
        // does not hold all of it leaves it owed.
        refuse_next(fast);
        s.present(&c, Rect { x: 20, y: 20, w: 4, h: 4 }, RefreshMode::Fast, false);
        assert_eq!((s.owed_fast, s.owed_direct), (Rect { x: 20, y: 20, w: 4, h: 4 }, false));
        s.present(&plain(w, h, 200), Rect { x: 22, y: 0, w: 30, h: 30 }, RefreshMode::Ui, false);
        assert_eq!(s.owed_fast, Rect { x: 20, y: 20, w: 4, h: 4 }, "only part of it was covered");
        s.present(&plain(w, h, 100), Rect { x: 10, y: 10, w: 20, h: 20 }, RefreshMode::Ui, false);
        assert_eq!(s.owed_fast, RECT_EMPTY);

        // The repaint after a system redraw is a whole gray picture: it replaces any fast damage
        // owed too, also when it is itself owed for a round.
        let path = std::env::temp_dir().join(format!("grimoire-screen-owed-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), (w * h) as usize).unwrap());
        for refused in [false, true] {
            refuse_next(planes);
            s.present(&c, whole, RefreshMode::Fast, false);
            assert!(s.owed_direct);
            if refused {
                refuse_next(gray);
            }
            assert!(s.repaint());
            assert_eq!((s.owed_fast, s.owed_direct), (RECT_EMPTY, false), "repaint, refused {refused}");
            assert_eq!(s.owed_gray, if refused { whole } else { RECT_EMPTY });
        }
        // and the gray damage owed goes out at the next round, not the fast frame
        s.settle_owed();
        assert_eq!((s.owed_gray, took(planes).len()), (RECT_EMPTY, 0));
        // A gray update owed and then taken at the next round replaces fast damage owed under it.
        refuse_next(fast);
        s.present(&c, Rect { x: 30, y: 30, w: 3, h: 3 }, RefreshMode::Fast, false);
        s.owed_gray = Rect { x: 28, y: 28, w: 10, h: 10 };
        s.settle_owed();
        assert_eq!((s.owed_gray, s.owed_fast), (RECT_EMPTY, RECT_EMPTY));
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_large_fast_frame_the_driver_refused_is_asked_for_again_from_the_plane() {
        let (w, h) = (64, 48);
        let (x, y) = (8, 4);
        let (mut s, _gray, _fast, planes) = through_stand_ins(w, h, x, y);
        let c = numbered(w, h);
        let whole = Rect { x: 0, y: 0, w, h };
        let frame = Rect { x: 4, y: 2, w: 40, h: 30 };
        let request = (x + 4, y + 2, x + 44, y + 32, DIRECT_MODE);
        // What the plane holds of the frame: its dots, the fast kind's 0 and 15.
        let dots = |s: &mut Screen| {
            let p = s.planes.as_mut().unwrap();
            let (stride, index) = (p.stride, p.binary_plane);
            let plane = p.plane(index);
            (frame.y..frame.y + frame.h)
                .flat_map(|ly| (frame.x..frame.x + frame.w).map(move |lx| (lx, ly)))
                .all(|(lx, ly)| plane[(ly + y) as usize * stride + (lx + x) as usize] == live_dot(c.px[(ly * c.stride + lx) as usize], lx, ly) >> 4)
        };

        refuse_next(planes);
        s.present(&c, frame, RefreshMode::Fast, false);
        assert_eq!((s.owed_fast, s.owed_direct, took(planes).len()), (frame, true, 0));
        assert!(dots(&mut s), "written into the plane all the same");
        assert!(s.fast_busy(), "busy while it is owed");
        // refused again at the next round: still owed, counted
        refuse_next(planes);
        s.settle_owed();
        assert_eq!((s.owed_fast, s.owed_direct, s.direct_busy, took(planes).len()), (frame, true, 2, 0));
        // taken at the round after: the same request, from the bytes the plane holds
        let before = s.last_update;
        s.settle_owed();
        assert_eq!(took(planes), vec![request]);
        assert_eq!((s.owed_fast, s.owed_direct, s.last_kind), (RECT_EMPTY, false, KIND_LARGE));
        assert!(s.large_at != 0 && s.last_update != before);
        assert!(dots(&mut s));
        assert!(s.fast_busy(), "and busy for LARGE_FRAME_MS after it was taken");
        s.settle_owed();
        assert_eq!(took(planes).len(), 1, "nothing more to ask for");

        // The system drew while one is owed: the plane is not the frame's any more, so it goes
        // out the gray way, from the shared screen.
        refuse_next(planes);
        s.present(&c, frame, RefreshMode::Fast, false);
        s.stale_all();
        assert_eq!((s.owed_fast, s.owed_direct, s.owed_gray), (RECT_EMPTY, false, frame));
        s.owed_gray = RECT_EMPTY;
        // The panel went away while one is owed: the whole picture comes again at the wake.
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        assert!(s.owed_direct);
        s.slept();
        assert_eq!((s.owed_fast, s.owed_direct, s.owed_gray), (RECT_EMPTY, false, RECT_EMPTY));
        // A pause and the resume read in one go (by the work pump) never reach `slept`: the wake
        // drops it as the sleep does, rather than send it the gray way to meet the core's redraw.
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        assert!(s.owed_direct);
        s.woke();
        s.stale_all();
        assert_eq!((s.owed_fast, s.owed_direct, s.owed_gray), (RECT_EMPTY, false, RECT_EMPTY));
        s.settle_owed();
        assert_eq!(took(planes).len(), 1);
    }

    #[test]
    fn a_gray_update_that_only_meets_a_large_frame_still_owed_sends_the_frame_the_gray_way() {
        let (w, h) = (64, 48);
        let (x, y) = (8, 4);
        let (mut s, gray, _fast, planes) = through_stand_ins(w, h, x, y);
        let path = std::env::temp_dir().join(format!("grimoire-screen-meets-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), (w * h) as usize).unwrap());
        let c = numbered(w, h);
        let whole = Rect { x: 0, y: 0, w, h };
        // (the clock corner, say)
        let corner = Rect { x: 50, y: 2, w: 10, h: 6 };
        let last_gray_is_whole = || took(gray).last().map(|u| (u.0, u.1, u.2, u.3)) == Some((x, y, x + w, y + h));

        // A pinch's frame refused, then a small gray Ui that went out where it meets the frame: the
        // frame's bytes in the plane are older than the Ui's there, so the plane is not asked for
        // again. The frame goes the gray way, whole, from the shared screen.
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        assert!(s.owed_direct);
        s.present(&plain(w, h, 120), corner, RefreshMode::Ui, false);
        assert_eq!((s.owed_fast, s.owed_direct, s.owed_gray), (RECT_EMPTY, false, whole));
        let grays = took(gray).len();
        s.settle_owed();
        assert_eq!(took(planes).len(), 0, "the old frame was not asked for again");
        assert_eq!((took(gray).len(), s.owed_gray, s.owed_direct), (grays + 1, RECT_EMPTY, false));
        assert!(last_gray_is_whole());

        // A gray Ui that does not meet it leaves it owed, and the plane is asked for it again.
        let upper = Rect { x: 0, y: 0, w, h: 30 };
        refuse_next(planes);
        s.present(&c, upper, RefreshMode::Fast, false);
        s.present(&plain(w, h, 120), Rect { x: 0, y: 40, w: 10, h: 8 }, RefreshMode::Ui, false);
        assert_eq!((s.owed_fast, s.owed_direct), (upper, true));
        s.settle_owed();
        assert_eq!((took(planes).len(), s.owed_direct, s.owed_gray), (1, false, RECT_EMPTY));

        // The same with the Ui owed (the gray queue full through all of present's tries): the
        // frame goes out with it from the shared screen, and never from the plane, also while the
        // gray queue stays full at the next round.
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        refuse_times(gray, 26 + 1);
        s.present(&plain(w, h, 140), corner, RefreshMode::Ui, false);
        assert_eq!((s.owed_fast, s.owed_direct, s.owed_gray), (RECT_EMPTY, false, whole));
        let (grays, frames) = (took(gray).len(), took(planes).len());
        s.settle_owed();
        assert_eq!((took(gray).len(), took(planes).len(), s.owed_gray), (grays, frames, whole), "the gray queue still full");
        s.settle_owed();
        assert_eq!((took(gray).len(), took(planes).len(), s.owed_gray), (grays + 1, frames, RECT_EMPTY));
        assert!(last_gray_is_whole());

        // A gray update owed from before the frame does not hold the frame back: the frame is the
        // newer, and the gray goes out after it, from the shared screen, which has the frame there.
        refuse_times(gray, 26);
        s.present(&plain(w, h, 160), corner, RefreshMode::Ui, false);
        assert_eq!((s.owed_gray, s.owed_direct), (corner, false));
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        assert!(s.owed_direct);
        let frames = took(planes).len();
        refuse_next(gray);
        s.settle_owed();
        assert_eq!((took(planes).len(), s.owed_direct, s.owed_gray), (frames + 1, false, corner));
        s.settle_owed();
        assert_eq!(s.owed_gray, RECT_EMPTY);

        // Without the shared screen an owed gray is let go at the next round: it takes nothing
        // off the books, and the frame is still asked for from the plane.
        s.shared = None;
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        refuse_times(gray, 26);
        s.present(&plain(w, h, 180), corner, RefreshMode::Ui, false);
        assert_eq!((s.owed_fast, s.owed_direct), (whole, true));
        let frames = took(planes).len();
        s.settle_owed();
        assert_eq!((took(planes).len(), s.owed_direct), (frames + 1, false));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_large_frame_the_driver_keeps_refusing_holds_the_core_back_for_owed_busy_ms_at_most() {
        let (w, h) = (64, 48);
        let (mut s, gray, _fast, planes) = through_stand_ins(w, h, 0, 0);
        let path = std::env::temp_dir().join(format!("grimoire-screen-bound-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), (w * h) as usize).unwrap());
        let c = numbered(w, h);
        let whole = Rect { x: 0, y: 0, w, h };

        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        let first = s.owed_direct_at;
        assert!(first != 0 && s.owed_direct && s.fast_busy());
        // a newer frame refused while one is owed: still counted from the first refusal
        let first = first.wrapping_sub(100);
        s.owed_direct_at = first;
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        assert_eq!((s.owed_direct_at, s.owed_direct), (first, true));
        // busy for OWED_BUSY_MS after that, and then no more, though it is still owed
        s.owed_direct_at = now_ms().wrapping_sub(OWED_BUSY_MS - 50);
        assert!(s.fast_busy());
        s.owed_direct_at = now_ms().wrapping_sub(OWED_BUSY_MS);
        assert!(!s.fast_busy());
        assert!(s.owed_direct);
        // asked for once more at the next round; refused, it goes the gray way
        refuse_next(planes);
        s.settle_owed();
        assert_eq!((s.owed_fast, s.owed_direct, s.owed_gray, s.direct_gray, took(planes).len()), (RECT_EMPTY, false, whole, 1, 0));
        let grays = took(gray).len();
        s.settle_owed();
        assert_eq!((s.owed_gray, took(gray).len(), took(planes).len()), (RECT_EMPTY, grays + 1, 0));
        // taken at that last asking, it is shown as any frame is, and paced as one
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        s.owed_direct_at = now_ms().wrapping_sub(OWED_BUSY_MS + 100);
        assert!(!s.fast_busy());
        s.settle_owed();
        assert_eq!((took(planes).len(), s.owed_direct, s.owed_gray, s.direct_gray), (1, false, RECT_EMPTY, 1));
        assert!(s.fast_busy());
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_large_frames_pace_counts_from_when_the_core_began_making_it() {
        let (w, h) = (64, 48);
        let (mut s, _gray, _fast, planes) = through_stand_ins(w, h, 0, 0);
        let c = numbered(w, h);
        let whole = Rect { x: 0, y: 0, w, h };
        let between = |from: u32, t: u32| t.wrapping_sub(from) <= now_ms().wrapping_sub(from);

        // The core asks just before it makes a preview. Told free, the frame that follows began
        // then (here with 60 ms of compose before its present), and the answer is used up.
        assert!(!s.fast_busy());
        assert!(s.free_told_at != 0);
        let asked = now_ms().wrapping_sub(60).max(1);
        s.free_told_at = asked;
        s.present(&c, whole, RefreshMode::Fast, false);
        assert_eq!((s.large_at, s.free_told_at, took(planes).len()), (asked, 0, 1));
        // so the next may begin LARGE_FRAME_MS after that, not after the present
        assert!(s.fast_busy());
        s.large_at = now_ms().wrapping_sub(LARGE_FRAME_MS).max(1);
        assert!(!s.fast_busy());
        // A frame with no "free" told since the one before began at its present...
        s.free_told_at = 0;
        let before = now_ms();
        s.present(&c, whole, RefreshMode::Fast, false);
        assert!(between(before, s.large_at), "at the present");
        // ...as does one whose last "free" is older than FRAME_MADE_WITHIN_MS (another question's)
        s.free_told_at = now_ms().wrapping_sub(FRAME_MADE_WITHIN_MS + 1).max(1);
        let before = now_ms();
        s.present(&c, whole, RefreshMode::Fast, false);
        assert!(between(before, s.large_at), "at the present");
        // A frame refused and taken at the next round began when the driver took it.
        s.free_told_at = now_ms().wrapping_sub(60).max(1);
        refuse_next(planes);
        s.present(&c, whole, RefreshMode::Fast, false);
        assert!(s.owed_direct);
        let before = now_ms();
        s.settle_owed();
        assert!(!s.owed_direct && between(before, s.large_at) && s.free_told_at == 0);
        // Small fast updates and gray ones neither use up a "free" nor begin a pace.
        s.large_at = now_ms().wrapping_sub(LARGE_FRAME_MS).max(1);
        assert!(!s.fast_busy());
        let told = s.free_told_at;
        s.present(&c, Rect { x: 3, y: 3, w: 4, h: 4 }, RefreshMode::Fast, false);
        s.present(&c, Rect { x: 3, y: 3, w: 20, h: 20 }, RefreshMode::Ui, false);
        assert_eq!(s.free_told_at, told);
        assert!(!s.fast_busy());
    }

    #[test]
    fn the_panel_is_busy_only_after_a_large_fast_frame_for_large_frame_ms() {
        let (w, h) = (64, 48);
        // nothing to pace without the driver
        let mut s = bare(w, h, 0);
        s.owed_direct = true;
        s.large_at = now_ms().max(1);
        assert!(!s.fast_busy());

        let (mut s, _gray, fast, planes) = through_stand_ins(w, h, 0, 0);
        let c = numbered(w, h);
        assert!(!s.fast_busy(), "never a frame yet");
        // the pen's small updates and the keep-awake are not counted
        s.present(&c, Rect { x: 2, y: 2, w: 4, h: 4 }, RefreshMode::Fast, false);
        s.last_update = s.last_update.wrapping_sub(200);
        s.keep_warm();
        assert_eq!((took(fast).len(), s.last_kind, took(planes).len()), (2, KIND_WARM, 0));
        assert!(!s.fast_busy());
        // a large fast frame is, for LARGE_FRAME_MS from when it began
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Fast, false);
        assert_eq!((took(planes).len(), s.last_kind), (1, KIND_LARGE));
        assert!(s.fast_busy());
        s.large_at = now_ms().wrapping_sub(LARGE_FRAME_MS - 100).max(1);
        assert!(s.fast_busy());
        s.large_at = now_ms().wrapping_sub(LARGE_FRAME_MS).max(1);
        assert!(!s.fast_busy(), "past LARGE_FRAME_MS");
        // a gray update, small updates and the keep-awake after it start no new wait
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        s.present(&c, Rect { x: 9, y: 9, w: 4, h: 4 }, RefreshMode::Fast, false);
        s.last_update = s.last_update.wrapping_sub(200);
        s.keep_warm();
        assert!(!s.fast_busy());
        // a refused one is busy while it is owed (OWED_BUSY_MS at most), however long ago the
        // last was taken
        refuse_next(planes);
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Fast, false);
        assert!(s.owed_direct && s.fast_busy());
        // and nothing is busy once the display is closed
        s.open = false;
        assert!(!s.fast_busy());
    }

    #[test]
    fn a_large_refresh_nobody_asked_for_goes_without_the_flash() {
        use RefreshMode::{Clean, Fast, Full, Ui};
        // the rule alone: unasked takes away only the flash for size
        for unasked in [false, true] {
            assert_eq!(flash_follows(false, true, Ui, unasked), !unasked, "a half-panel Ui, unasked {unasked}");
            assert!(!flash_follows(false, false, Ui, unasked));
            for half in [false, true] {
                assert!(flash_follows(false, half, Full, unasked), "a Full always flashes");
                assert!(flash_follows(false, half, Clean, unasked), "a Clean always flashes");
                assert!(!flash_follows(true, half, Fast, unasked), "a fast update never does");
            }
        }

        let (w, h) = (64, 48);
        let (mut s, _gray, _fast, _planes) = through_stand_ins(w, h, 0, 0);
        let c = numbered(w, h);
        let (top, bottom) = (Rect { x: 0, y: 0, w, h: h / 2 }, Rect { x: 0, y: h / 2, w, h: h / 2 });
        // previews filling in half the panel: no flash, and the hint is for that present only
        s.unasked = true;
        assert!(matches!(s.present(&c, top, RefreshMode::Ui, false), Word::None));
        assert!(!s.unasked);
        assert!(matches!(s.present(&c, bottom, RefreshMode::Ui, false), Word::Flash), "asked for: the flash");
        // a Full or a Clean nobody asked for still flashes
        s.unasked = true;
        assert!(matches!(s.present(&plain(w, h, 90), top, RefreshMode::Clean, false), Word::Flash));
        s.unasked = true;
        assert!(matches!(s.present(&plain(w, h, 60), top, RefreshMode::Full, false), Word::Flash));
        // a present that sends nothing takes the hint all the same
        s.unasked = true;
        assert!(matches!(s.present(&c, top, RefreshMode::Ui, true), Word::None));
        assert!(!s.unasked);
        assert!(matches!(s.present(&plain(w, h, 30), top, RefreshMode::Ui, false), Word::Flash));
        // the wake's two whole pictures are as they were: the flash after the second
        s.woke();
        s.unasked = true;
        assert!(matches!(s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false), Word::None));
        s.unasked = true;
        assert!(matches!(s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false), Word::Flash));
        assert!(!s.waking());
    }

    #[test]
    fn live_ink_keeps_its_darkness_in_dots() {
        // black and white stay what they are
        assert_eq!(black_of_64(0), 64);
        assert_eq!(black_of_64(255), 0);
        // a gray's share of black dots is its darkness, to within a dot or two
        for v in [32u8, 64, 128, 160, 200, 230, 250] {
            let want = (255 - v as i32) * 64 / 255;
            let got = black_of_64(v);
            assert!((got - want).abs() <= 2, "gray {v}: {got} black of 64, about {want} wanted");
        }
        // light pencil is still there (a cut at mid-gray showed none of it)
        assert!(black_of_64(215) >= 8);
    }

    // ---- live ink by the core's rule (`ink_rows`) ----

    /// As `through_stand_ins`, but as on the tablet: the gray session, the fast session and the
    /// planes draw on one buffer (its plane 0), and the record for the pen's updates by the core's
    /// rule is kept, as `open` keeps it there. The stand-ins come back: the gray session's (whose
    /// buffer it is), the fast session's and the planes'. Live ink is the split (the test builds
    /// 0.26 to 0.28), where the rule these tests are about is used: the left half.
    pub(crate) fn through_one_plane(w: i32, h: i32, x: i32, y: i32) -> (Screen, *mut StandIn, *mut StandIn, *mut StandIn) {
        const FIRMWARE: &str = "Chauvet.E103.2610191001.2559_release";
        let (gray_driver, gray) = stand_in();
        let (fast_driver, fast) = stand_in_over(gray);
        let (planes_driver, planes) = stand_in_over(gray);
        let mut s = bare(w, h, 0);
        (s.x, s.y) = (x, y);
        s.open = true;
        s.gray = Some(Session::open_on(gray_driver, Mode::Gray, FIRMWARE, x, y, &s.rgba, w, h).expect("a gray session"));
        s.fast = Some(Session::open_on(fast_driver, Mode::FastBinary, FIRMWARE, x, y, &s.rgba, w, h).expect("a fast session"));
        s.planes = Some(Planes::open_on(planes_driver, FIRMWARE).expect("the planes"));
        let n = (w * h) as usize;
        s.shadow = Shadow { image: vec![255; n], sent: vec![255; n], ..Shadow::default() };
        s.lab.live = Live::Split;
        assert!(s.ink_by_rule());
        (s, gray, fast, planes)
    }
    /// The app's rect of plane 0 of the buffer the stand-ins share, row after row of the panel's w.
    pub(crate) fn plane_of(si: *mut StandIn, s: &Screen) -> Vec<u8> {
        // SAFETY: as in took.
        let buf = unsafe { &(*si).buf };
        let mut out = Vec::with_capacity((s.w * s.h) as usize);
        for py in 0..s.h {
            for px in 0..s.w {
                out.push(buf[((py + s.y) * 1920 + px + s.x) as usize]);
            }
        }
        out
    }
    /// What the panel shows of the app's rect, as `plane_of` has the buffer: what the updates the
    /// driver took copied there (0 where none has yet).
    pub(crate) fn panel_of(si: *mut StandIn, s: &Screen) -> Vec<u8> {
        // SAFETY: as in took.
        let panel = unsafe { &(*si).panel };
        let mut out = Vec::with_capacity((s.w * s.h) as usize);
        for py in 0..s.h {
            for px in 0..s.w {
                out.push(panel.get(((py + s.y) * 1920 + px + s.x) as usize).copied().unwrap_or(0));
            }
        }
        out
    }
    pub(crate) fn fail_next(si: *mut StandIn) {
        // SAFETY: as in took.
        unsafe { (*si).fail = 1 };
    }
    fn wait_next(si: *mut StandIn, ms: u64) {
        // SAFETY: as in took.
        unsafe { (*si).wait_ms = ms };
    }
    /// Where logical (lx, ly) is among the panel's pixels: an index into `plane_of` and the record.
    fn panel_index(s: &Screen, lx: i32, ly: i32) -> usize {
        let (px, py) = to_fb(s.rot, s.w, s.h, lx, ly);
        (py * s.w + px) as usize
    }
    /// The core's gray v at logical (lx, ly) of `c`.
    fn gray_at(c: &Canvas, lx: i32, ly: i32) -> u8 {
        c.px[(ly * c.stride + lx) as usize]
    }
    /// A pen update dithered whole (the old way), as the plane holds it: the core's own dither for
    /// the gray at logical (lx, ly), inverted after it, as its devices invert.
    fn dot_whole(v: u8, lx: i32, ly: i32, invert: bool) -> u8 {
        let d = live_dot(v, lx, ly);
        (if invert { 255 - d } else { d }) >> 4
    }

    /// A pencil stroke by the core's own brush, drawn a frame at a time as the editor sends its
    /// damage while the pen moves: from x0 to x1 along y, with a wave in it.
    struct Pencil {
        stroke: Box<Stroke>,
        brush: BrushState,
        x0: f32,
        x1: f32,
        y: f32,
        i: usize,
    }
    const PENCIL_FRAMES: usize = 10;
    const PENCIL_SAMPLES: usize = 6;
    impl Pencil {
        fn new(x0: f32, x1: f32, y: f32) -> Pencil {
            let mut params = ToolParams::default();
            tool_params_default(TOOL_PENCIL, &mut params);
            let mut stroke = stroke_new(TOOL_PENCIL, &params, 12345);
            stroke_mark_tip(&mut stroke);
            let mut brush = BrushState::default();
            stroke_brush_begin(&mut brush, &stroke, 300.0, None, 0, 0, 0);
            Pencil { stroke, brush, x0, x1, y, i: 0 }
        }
        /// The next frame's samples drawn into c: its damage.
        fn frame(&mut self, c: &mut Canvas) -> Rect {
            let n = PENCIL_FRAMES * PENCIL_SAMPLES;
            let mut d = RECT_EMPTY;
            for _ in 0..PENCIL_SAMPLES {
                let t = self.i as f32 / (n - 1) as f32;
                let mut p = PenSample { x: self.x0 + (self.x1 - self.x0) * t, y: self.y + 5.0 * (t * 9.0).sin(), pressure: 0.45, tilt_x: 0.0, tilt_y: 0.0, t_ms: self.i as u32 * 2 };
                sample_as_stored(&mut p);
                stroke_append(&mut self.stroke, &p, 300.0);
                d = rect_union(d, brush_add(&mut self.brush, c, &p));
                self.i += 1;
            }
            rect_intersect(d, Rect { x: 0, y: 0, w: c.w, h: c.h })
        }
    }

    #[test]
    fn the_logical_rect_of_a_panel_rect_is_the_one_it_came_from() {
        for rot in 0..4 {
            let s = bare(12, 20, rot);
            let (lw, lh) = s.logical();
            for r in [Rect { x: 0, y: 0, w: lw, h: lh }, Rect { x: 2, y: 3, w: 5, h: 4 }, Rect { x: lw - 1, y: lh - 2, w: 1, h: 2 }] {
                assert_eq!(s.to_logical(s.to_panel(r)), r, "rot {rot}");
            }
        }
    }

    #[test]
    fn a_pen_update_by_the_rule_leaves_its_unchanged_bytes_as_the_gray_update_left_them() {
        let (w, h) = (160, 120);
        let (mut s, gray, fast, planes) = through_one_plane(w, h, 8, 4);
        let whole = Rect { x: 0, y: 0, w, h };
        // white paper with a gray ruling, and an earlier stroke settled in gray across it
        let mut paper = plain(w, h, 255);
        for x in 0..w {
            for y in [58, 59] {
                paper.px[(y * paper.stride + x) as usize] = 160;
            }
        }
        for y in 30..90 {
            paper.px[(y * paper.stride + 30) as usize] = 90;
        }
        assert!(!s.shadow.known);
        s.present(&paper, whole, RefreshMode::Ui, false);
        assert!(s.shadow.known, "known after a whole gray picture");
        let left = plane_of(gray, &s);
        for y in 0..h {
            for x in 0..w {
                assert_eq!(left[(y * w + x) as usize], gray_at(&paper, x, y) >> 4, "the gray update's bytes at {x},{y}");
            }
        }
        // a pencil stroke over the ruling and the earlier stroke, in the left half
        let mut c = paper.clone();
        let mut pen = Pencil::new(14.0, 60.0, 58.0);
        let (mut damage, mut kept_ruling, mut blacks) = (RECT_EMPTY, 0, 0);
        for f in 0..PENCIL_FRAMES {
            let r = pen.frame(&mut c);
            assert!(!rect_is_empty(r) && r.x + r.w <= w / 2, "frame {f} in the left half");
            s.present(&c, r, RefreshMode::Fast, false);
            assert_eq!(*took(planes).last().unwrap(), (8 + r.x, 4 + r.y, 8 + r.x + r.w, 4 + r.y + r.h, DIRECT_MODE), "frame {f} through the planes");
            damage = rect_union(damage, r);
            let plane = plane_of(gray, &s);
            for y in 0..h {
                for x in 0..w {
                    let (got, was) = (plane[(y * w + x) as usize], left[(y * w + x) as usize]);
                    if gray_at(&c, x, y) == gray_at(&paper, x, y) {
                        assert_eq!(got, was, "frame {f}: unchanged {x},{y} rewritten");
                    } else {
                        // (ink only darkens: black, or the paper as it was)
                        assert!(got == 0 || got == was, "frame {f}: {x},{y} is {got}, from {was}");
                    }
                }
            }
        }
        let plane = plane_of(gray, &s);
        for y in damage.y..damage.y + damage.h {
            for x in damage.x..damage.x + damage.w {
                let i = (y * w + x) as usize;
                if gray_at(&paper, x, y) == 160 && gray_at(&c, x, y) == 160 {
                    kept_ruling += 1;
                }
                if plane[i] == 0 {
                    blacks += 1;
                }
                assert_eq!(s.shadow.image[i] >> 4, plane[i], "the record says what the plane holds at {x},{y}");
                assert_eq!(s.shadow.sent[i], gray_at(&c, x, y));
            }
        }
        assert!(kept_ruling > 0 && blacks > 0, "ruling kept {kept_ruling}, black {blacks}");
        assert!(took(fast).is_empty(), "the pen's updates do not go through the fast session");
        assert_eq!(took(gray).len(), 1);
    }

    #[test]
    fn ink_over_gray_paper_goes_black_or_keeps_the_gray_never_white() {
        let (w, h) = (160, 120);
        let (mut s, gray, _fast, _planes) = through_one_plane(w, h, 0, 0);
        let paper = plain(w, h, 200);
        s.present(&paper, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        let mut c = paper.clone();
        let mut pen = Pencil::new(8.0, 64.0, 60.0);
        let (mut blacks, mut kept) = (0, 0);
        for f in 0..PENCIL_FRAMES {
            let r = pen.frame(&mut c);
            s.present(&c, r, RefreshMode::Fast, false);
            for (i, got) in plane_of(gray, &s).iter().enumerate() {
                assert!(*got == 0 || *got == 200 >> 4, "frame {f}: {} is {got}", i);
            }
        }
        let plane = plane_of(gray, &s);
        for y in 0..h {
            for x in 0..w {
                if gray_at(&c, x, y) != 200 {
                    if plane[(y * w + x) as usize] == 0 {
                        blacks += 1;
                    } else {
                        kept += 1;
                    }
                }
            }
        }
        assert!(blacks > 0 && kept > 0, "black {blacks}, gray kept {kept}");
    }

    #[test]
    fn on_white_paper_the_plane_is_what_the_cores_own_devices_draw_byte_for_byte() {
        let (pw, ph) = (160, 120);
        let (mut s, gray, _fast, _planes) = through_one_plane(pw, ph, 8, 4);
        let n = (pw * ph) as usize;
        for rot in 0..4 {
            for invert in [false, true] {
                s.set_rotation(rot);
                s.set_invert(invert);
                let (lw, lh) = s.logical();
                let mut c = plain(lw, lh, 255);
                // The core's own devices: its framebuffer (8 bits a pixel), its record of the
                // core's grays and its shadow of the framebuffer, filled by its fbpack a logical
                // row at a time (display_fbink.rs, copy_row).
                let (mut fb, mut previous, mut shown) = (vec![0u8; n], vec![0u8; n], vec![0u8; n]);
                let device = |fb: &mut [u8], previous: &mut [u8], shown: &mut [u8], c: &Canvas, r: Rect, fast: bool| {
                    for y in r.y..r.y + r.h {
                        let (fx0, fy0) = to_fb(rot, pw, ph, r.x, y);
                        let (fx1, fy1) = to_fb(rot, pw, ph, r.x + 1, y);
                        let at = (fy0 * pw + fx0) as usize;
                        let step = ((fy1 - fy0) * pw + (fx1 - fx0)) as isize;
                        let src = &c.px[(y * c.stride + r.x) as usize..];
                        fbpack_row_cached(fb, at, step, Some(&mut *previous), Some(&mut *shown), at, step, src, r.w, r.x, y, 8, invert, fast, fast);
                    }
                };
                let whole = Rect { x: 0, y: 0, w: lw, h: lh };
                device(&mut fb, &mut previous, &mut shown, &c, whole, false);
                s.present(&c, whole, RefreshMode::Ui, false);
                assert!(s.shadow.known);
                // a stroke across both halves, ten frames
                let mut pen = Pencil::new(6.0, lw as f32 - 6.0, lh as f32 / 2.0);
                for f in 0..PENCIL_FRAMES {
                    let r = pen.frame(&mut c);
                    assert!(!rect_is_empty(r) && (r.w as i64 * r.h as i64 * DIRECT_FROM) < n as i64, "a pen-sized rect");
                    device(&mut fb, &mut previous, &mut shown, &c, r, true);
                    s.present(&c, r, RefreshMode::Fast, false);
                    let plane = plane_of(gray, &s);
                    let first = (0..n).find(|&i| plane[i] != fb[i] >> 4);
                    assert_eq!(first, None, "rot {rot} invert {invert} frame {f}: the plane differs from the device's framebuffer");
                    assert!(s.shadow.image == shown && s.shadow.sent == previous, "rot {rot} invert {invert} frame {f}: the records differ");
                }
                assert!(fb.contains(&(if invert { 255 } else { 0 })), "rot {rot}: the stroke drew dots");
            }
        }
    }

    #[test]
    fn after_the_panel_may_show_something_else_the_next_pen_update_is_dithered_whole() {
        let (pw, ph) = (160, 120);
        let (mut s, gray, _fast, planes) = through_one_plane(pw, ph, 8, 4);
        let path = std::env::temp_dir().join(format!("grimoire-screen-whole-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), (pw * ph) as usize).unwrap());
        // what happens, and what the log says took the record away
        type Happening = (&'static str, &'static str, fn(&mut Screen, &Canvas));
        let happenings: [Happening; 8] = [
            ("the system drew", "something of the system's over the app", |s, _| s.stale_all()),
            ("a turn", "a turn", |s, _| {
                s.set_rotation(1);
            }),
            ("a turn back", "a turn", |s, _| {
                s.set_rotation(0);
            }),
            ("inversion", "inversion", |s, _| s.set_invert(true)),
            ("a sleep", "a sleep", |s, _| s.slept()),
            ("a wake", "a wake", |s, _| s.woke()),
            ("a large fast frame", "a large fast frame", |s, c| {
                let (lw, lh) = s.logical();
                s.present(c, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Fast, false);
            }),
            ("a refused update", "a refusal", |s, c| {
                // (the next one the planes are asked for: this pen update's)
                s.present(c, Rect { x: 2, y: 2, w: 4, h: 4 }, RefreshMode::Fast, false);
            }),
        ];
        for (what, why, happen) in happenings {
            // a whole gray picture, after a wake as at any other time: known
            s.woke();
            let (lw, lh) = s.logical();
            let paper = plain(lw, lh, 200);
            for _ in 0..2 {
                s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
                assert!(s.shadow.known, "{what}: known after the wake's whole picture");
            }
            if what == "a refused update" {
                fail_next(planes);
            }
            happen(&mut s, &paper);
            assert!(!s.shadow.known, "{what}: not known after it");
            assert_eq!((s.shadow.lost_to, s.shadow.whole_since), (why, 0));
            let (lw, lh) = s.logical();
            let invert = s.invert;
            let mut c = plain(lw, lh, 200);
            c.px[(20 * c.stride + 20) as usize] = 40;
            let r = Rect { x: 12, y: 14, w: 16, h: 12 };
            s.present(&c, r, RefreshMode::Fast, false);
            let plane = plane_of(gray, &s);
            let mut dots = 0;
            for ly in r.y..r.y + r.h {
                for lx in r.x..r.x + r.w {
                    let got = plane[panel_index(&s, lx, ly)];
                    assert_eq!(got, dot_whole(gray_at(&c, lx, ly), lx, ly, invert), "{what}: {lx},{ly} not dithered whole");
                    if got != (if invert { 55 } else { 200 }) >> 4 {
                        dots += 1;
                    }
                }
            }
            assert_eq!(dots, r.w * r.h, "{what}: the paper in dots, as before the rule");
            assert_eq!(s.shadow.whole_since, 1, "{what}: counted for the log");
            // the next whole gray picture brings the rule back, and the log hears of the wait
            let told = s.shadow.told;
            s.present(&c, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
            assert_eq!((s.shadow.known, s.shadow.whole_since, s.shadow.told), (true, 0, told + 1), "{what}");
            s.set_invert(false);
        }
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_pen_update_the_driver_refused_goes_with_the_next_one_and_never_the_gray_way() {
        let (w, h) = (160, 120);
        let (mut s, gray, fast, planes) = through_one_plane(w, h, 8, 4);
        let path = std::env::temp_dir().join(format!("grimoire-screen-pen-owed-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), (w * h) as usize).unwrap());
        let paper = plain(w, h, 200);
        s.present(&paper, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        let mut c = paper.clone();
        let mut pen = Pencil::new(10.0, 60.0, 60.0);
        let r1 = pen.frame(&mut c);
        refuse_next(planes);
        s.present(&c, r1, RefreshMode::Fast, false);
        assert_eq!((s.owed_fast, s.owed_pen, s.owed_direct), (r1, true, false));
        assert!(!s.fast_busy(), "the pen's update never holds the core's previews back");
        // its bytes are in the plane already, as the record says
        let plane = plane_of(gray, &s);
        for y in r1.y..r1.y + r1.h {
            for x in r1.x..r1.x + r1.w {
                let i = (y * w + x) as usize;
                assert_eq!(plane[i], s.shadow.image[i] >> 4);
            }
        }
        // the system drew (its side menu came over the app): still the pen's, not the gray way
        s.stale_all();
        assert_eq!((s.owed_fast, s.owed_pen, s.owed_direct, s.owed_gray), (r1, true, false, RECT_EMPTY));
        // a gray update that meets it partly (the clock's corner): the same
        let corner = Rect { x: r1.x + r1.w - 3, y: 0, w: 30, h: r1.y + 2 };
        assert!(rect_overlaps(corner, r1) && !rect_contains_rect(corner, r1));
        let grays = took(gray).len();
        s.present(&c, corner, RefreshMode::Ui, false);
        assert_eq!(*took(gray).last().unwrap(), (8 + corner.x, 4 + corner.y, 8 + corner.x + corner.w, 4 + corner.y + corner.h, 7));
        assert_eq!((s.owed_fast, s.owed_pen, s.owed_gray), (r1, true, RECT_EMPTY));
        // nothing goes out for it at the rounds of the loop, however long it waits
        let frames = took(planes).len();
        for _ in 0..3 {
            s.settle_owed();
            s.owed_direct_at = now_ms().wrapping_sub(OWED_BUSY_MS + 100).max(1);
        }
        assert_eq!((took(gray).len(), took(planes).len(), s.owed_fast, s.owed_pen, s.owed_gray), (grays + 1, frames, r1, true, RECT_EMPTY));
        assert!(!s.fast_busy());
        // the next pen update takes it along, dithered whole now (the system drew)
        let r2 = pen.frame(&mut c);
        s.present(&c, r2, RefreshMode::Fast, false);
        let u = rect_union(r1, r2);
        assert_eq!(*took(planes).last().unwrap(), (8 + u.x, 4 + u.y, 8 + u.x + u.w, 4 + u.y + u.h, DIRECT_MODE));
        assert_eq!((s.owed_fast, s.owed_pen, s.owed_direct), (RECT_EMPTY, false, false));
        let plane = plane_of(gray, &s);
        for y in u.y..u.y + u.h {
            for x in u.x..u.x + u.w {
                assert_eq!(plane[(y * w + x) as usize], dot_whole(gray_at(&c, x, y), x, y, false), "{x},{y}");
            }
        }
        assert!(took(fast).is_empty());
        // and a gray update that holds all of one still owed takes it off the books
        let r3 = pen.frame(&mut c);
        refuse_next(planes);
        s.present(&c, r3, RefreshMode::Fast, false);
        assert!(s.owed_pen);
        s.present(&c, Rect { x: 0, y: 0, w, h: r3.y + r3.h }, RefreshMode::Ui, false);
        assert_eq!((s.owed_fast, s.owed_pen), (RECT_EMPTY, false));
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_pen_update_the_driver_refused_goes_with_the_next_one_by_the_rule_while_the_picture_is_known() {
        let (w, h) = (160, 120);
        let (mut s, gray, fast, planes) = through_one_plane(w, h, 8, 4);
        // white paper with a gray ruling, as the gray update left it
        let mut paper = plain(w, h, 255);
        for x in 0..w {
            for y in [58, 59] {
                paper.px[(y * paper.stride + x) as usize] = 160;
            }
        }
        s.present(&paper, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        assert!(s.shadow.known);
        let ruled = plane_of(gray, &s);
        // the stroke's first update finds the driver's queue full: nothing asked for, owed as the pen's
        let mut c = paper.clone();
        let mut pen = Pencil::new(14.0, 60.0, 58.0);
        let r1 = pen.frame(&mut c);
        let frames = took(planes).len();
        refuse_next(planes);
        s.present(&c, r1, RefreshMode::Fast, false);
        assert_eq!((took(planes).len(), s.owed_fast, s.owed_pen, s.owed_direct, s.shadow.known), (frames, r1, true, false, true));
        assert!(!s.fast_busy());
        // its changed pixels are in the plane already, by the rule, as the record says
        let owed = plane_of(gray, &s);
        let mut inked = 0;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                assert_eq!(owed[i], s.shadow.image[i] >> 4, "the record says what the plane holds at {x},{y}");
                if gray_at(&c, x, y) == gray_at(&paper, x, y) {
                    assert_eq!(owed[i], ruled[i], "{x},{y}: unchanged, rewritten by the refused update");
                } else if owed[i] == 0 {
                    inked += 1;
                }
            }
        }
        assert!(inked > 0, "the refused update's ink is in the plane");
        // the next one asks for the two together, and leaves what the refused one wrote as it is
        let c1 = c.clone();
        let r2 = pen.frame(&mut c);
        s.present(&c, r2, RefreshMode::Fast, false);
        let u = rect_union(r1, r2);
        assert_eq!(&took(planes)[frames..], &[(8 + u.x, 4 + u.y, 8 + u.x + u.w, 4 + u.y + u.h, DIRECT_MODE)][..]);
        assert_eq!((s.owed_fast, s.owed_pen, s.owed_direct, s.shadow.known), (RECT_EMPTY, false, false, true));
        let plane = plane_of(gray, &s);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                assert_eq!(plane[i], s.shadow.image[i] >> 4, "the record says what the plane holds at {x},{y}");
                if gray_at(&c, x, y) == gray_at(&c1, x, y) {
                    assert_eq!(plane[i], owed[i], "{x},{y}: unchanged since the refused update, rewritten");
                }
                if gray_at(&c, x, y) == gray_at(&paper, x, y) {
                    assert_eq!(plane[i], ruled[i], "{x},{y}: not as the gray update left it");
                }
            }
        }
        assert!(took(fast).is_empty(), "the pen's updates do not go through the fast session");
        assert_eq!(took(gray).len(), 1, "nor the gray way");
    }

    #[test]
    fn a_strokes_note_takes_the_pen_updates_by_the_rule() {
        let (w, h) = (160, 120);
        let (mut s, _gray, fast, planes) = through_one_plane(w, h, 8, 4);
        let paper = plain(w, h, 255);
        s.present(&paper, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        assert_eq!(s.last_kind, KIND_GRAY);
        // a stroke whose updates the driver answers at once: its first four are taken down
        s.stroke_began(40);
        {
            let note = s.stroke.as_ref().expect("a note");
            assert_eq!((note.number, note.near_ms, note.before, note.n), (1, 40, KIND_GRAY, 0));
            assert!(note.gap_ms.is_some_and(|g| g < DOZE_MS));
        }
        let mut c = paper.clone();
        let mut pen = Pencil::new(14.0, 60.0, 40.0);
        let frames = took(planes).len();
        for i in 0..STROKE_FIRST {
            assert_eq!(s.stroke.as_ref().map(|n| n.n), Some(i));
            let r = pen.frame(&mut c);
            s.present(&c, r, RefreshMode::Fast, false);
            assert_eq!(s.last_kind, KIND_INK, "update {i}");
        }
        assert!(s.stroke.is_none(), "closed at the fourth");
        assert_eq!((took(planes).len(), s.strokes, s.strokes_slow), (frames + STROKE_FIRST, 1, 0));
        // a stroke whose second update the driver kept waiting: counted, and written down
        s.stroke_began(900);
        assert_eq!(s.stroke.as_ref().map(|n| (n.number, n.before)), Some((2, KIND_INK)));
        let r = pen.frame(&mut c);
        s.present(&c, r, RefreshMode::Fast, false);
        wait_next(planes, 30);
        let r = pen.frame(&mut c);
        s.present(&c, r, RefreshMode::Fast, false);
        {
            let note = s.stroke.as_ref().expect("still open");
            assert_eq!(note.n, 2);
            assert!(note.waited[1] >= 30, "waited {} ms", note.waited[1]);
        }
        s.strokes_told();
        assert_eq!((s.strokes, s.strokes_slow, s.strokes_logged, s.strokes_told, s.slow_logged), (2, 1, 1, 2, 1));
        assert!(took(fast).is_empty(), "the pen's updates do not go through the fast session");
    }

    #[test]
    fn while_split_the_rule_is_used_on_the_left_half_only_and_todays_dots_dither_the_whole_rect() {
        let (pw, ph) = (160, 120);
        let (mut s, gray, _fast, planes) = through_one_plane(pw, ph, 0, 0);
        for (split, rot) in [(true, 0), (true, 1), (false, 0), (false, 1)] {
            s.set_lab(Lab { live: if split { Live::Split } else { Live::FastBinary }, ..Lab::default() });
            s.set_rotation(rot);
            let (lw, lh) = s.logical();
            let paper = plain(lw, lh, 200);
            s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
            // a pen update across the middle in which the core changed nothing (a stroke's damage
            // is larger than its ink)
            let r = Rect { x: lw / 2 - 10, y: 10, w: 20, h: 12 };
            s.present(&paper, r, RefreshMode::Fast, false);
            let plane = plane_of(gray, &s);
            let mut dots = 0;
            for ly in r.y..r.y + r.h {
                for lx in r.x..r.x + r.w {
                    let got = plane[panel_index(&s, lx, ly)];
                    if !split || lx >= lw / 2 {
                        assert_eq!(got, dot_whole(200, lx, ly, false), "split {split} rot {rot}: {lx},{ly} dithered whole");
                        dots += 1;
                    } else {
                        assert_eq!(got, 200 >> 4, "rot {rot}: left of the line, {lx},{ly} as the gray update left it");
                    }
                }
            }
            assert_eq!(dots, if split { r.w / 2 * r.h } else { r.w * r.h }, "split {split}");
            // the fast kind's mode and flags either way
            assert_eq!(took(planes).last().unwrap().4, DIRECT_MODE);
            assert_eq!(*took_flags(planes).last().unwrap(), DIRECT_FLAGS);
        }
    }

    #[test]
    fn the_record_follows_every_way_the_panel_is_told() {
        let (w, h) = (160, 120);
        let (mut s, gray, _fast, planes) = through_one_plane(w, h, 8, 4);
        let path = std::env::temp_dir().join(format!("grimoire-screen-record-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), (w * h) as usize).unwrap());
        let c = numbered(w, h);
        let at = |x: i32, y: i32| (y * w + x) as usize;
        // A gray update: the gray as told (inverted), and the core's own.
        s.set_invert(true);
        let r = Rect { x: 5, y: 6, w: 20, h: 10 };
        s.present(&c, r, RefreshMode::Ui, false);
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                assert_eq!((s.shadow.image[at(x, y)], s.shadow.sent[at(x, y)]), (255 - gray_at(&c, x, y), gray_at(&c, x, y)));
            }
        }
        assert!(!s.shadow.known, "a part of the panel is not the whole");
        // An owed gray update goes out from the shared screen: the record from it too.
        let owed = Rect { x: 40, y: 30, w: 12, h: 9 };
        s.shared.as_mut().unwrap().bytes()[at(41, 31)] = 77;
        s.owed_gray = owed;
        s.settle_owed();
        assert_eq!((s.owed_gray, s.shadow.image[at(41, 31)], s.shadow.sent[at(41, 31)]), (RECT_EMPTY, 255 - 77, 77));
        // The repaint after the system's toolbar: the whole record from the shared screen, known.
        s.shared.as_mut().unwrap().bytes()[at(100, 100)] = 30;
        assert!(s.repaint());
        assert_eq!((s.shadow.image[at(100, 100)], s.shadow.sent[at(100, 100)]), (225, 30));
        assert!(s.shadow.known);
        // The keep-awake's two pixels: told flipped, then put back.
        let corner = at(w - 2, h - 1);
        let own = [live_dot(s.shadow.image[corner], w - 2, h - 1), live_dot(s.shadow.image[corner + 1], w - 1, h - 1)];
        s.last_update = s.last_update.wrapping_sub(1000);
        s.keep_warm();
        assert_eq!((s.warm_flipped, &s.shadow.image[corner..corner + 2]), (Some(own), &[255 - own[0], 255 - own[1]][..]));
        assert_eq!(&plane_of(gray, &s)[corner..corner + 2], &[(255 - own[0]) >> 4, (255 - own[1]) >> 4][..]);
        s.warm_rest();
        assert_eq!((s.warm_flipped, &s.shadow.image[corner..corner + 2]), (None, &own[..]));
        // A pen update the driver refuses outright: the gray way, the record with it, not known.
        s.set_invert(false);
        let pen = Rect { x: 10, y: 50, w: 6, h: 6 };
        fail_next(planes);
        let grays = took(gray).len();
        s.present(&c, pen, RefreshMode::Fast, false);
        assert_eq!(took(gray).len(), grays + 1, "the gray way");
        for y in pen.y..pen.y + pen.h {
            for x in pen.x..pen.x + pen.w {
                assert_eq!((s.shadow.image[at(x, y)], s.shadow.sent[at(x, y)]), (gray_at(&c, x, y), gray_at(&c, x, y)));
            }
        }
        assert!(!s.shadow.known);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_keep_awakes_two_pixels_go_back_into_the_plane_under_a_pen_update_by_the_rule() {
        let (pw, ph) = (160, 120);
        let (mut s, gray, fast, _planes) = through_one_plane(pw, ph, 8, 4);
        // Held upside down, the panel's last two pixels are the logical screen's first two: in the
        // left half, where the rule leaves unchanged pixels alone.
        s.set_rotation(2);
        let paper = plain(pw, ph, 200);
        s.present(&paper, Rect { x: 0, y: 0, w: pw, h: ph }, RefreshMode::Ui, false);
        let corner = ((ph - 1) * pw + pw - 2) as usize;
        s.last_update = s.last_update.wrapping_sub(1000);
        s.keep_warm();
        let own = s.warm_flipped.expect("flipped");
        assert_eq!(&plane_of(gray, &s)[corner..corner + 2], &[(255 - own[0]) >> 4, (255 - own[1]) >> 4][..]);
        // a pen update over them in which the core changed nothing there: they are put back
        s.present(&paper, Rect { x: 0, y: 0, w: 6, h: 3 }, RefreshMode::Fast, false);
        assert_eq!(s.warm_flipped, None);
        assert_eq!(&s.shadow.image[corner..corner + 2], &own[..]);
        assert_eq!(&plane_of(gray, &s)[corner..corner + 2], &[own[0] >> 4, own[1] >> 4][..]);
        // and the paper around them is as the gray update left it
        assert_eq!(plane_of(gray, &s)[corner - 1], 200 >> 4);
        // a flip the driver's queue refused: the session had written it into the plane, which is
        // put back as the record has it, so the next pen update over them does not send it
        s.last_update = s.last_update.wrapping_sub(1000);
        refuse_next(fast);
        s.keep_warm();
        assert_eq!(s.warm_flipped, None);
        assert_eq!(&s.shadow.image[corner..corner + 2], &own[..]);
        assert_eq!(&plane_of(gray, &s)[corner..corner + 2], &[own[0] >> 4, own[1] >> 4][..]);
        s.present(&paper, Rect { x: 0, y: 0, w: 6, h: 3 }, RefreshMode::Fast, false);
        assert_eq!(&plane_of(gray, &s)[corner..corner + 2], &[own[0] >> 4, own[1] >> 4][..]);
    }

    #[test]
    fn a_turns_first_whole_pictures_are_written_down_and_the_repeat_is_forced_only_where_something_drew() {
        let (pw, ph) = (64, 48);
        let (mut s, gray, _fast, _planes) = through_stand_ins(pw, ph, 0, 0);
        let page = plain(pw, ph, 200);
        s.present(&page, Rect { x: 0, y: 0, w: pw, h: ph }, RefreshMode::Ui, false);
        assert_eq!((s.turn_wholes, s.turns_told), (0, 0), "no turn yet");
        // the first turn to landscape: the whole screen as a Full and again as a Ui (note 6)
        s.set_rotation(1);
        assert_eq!((s.rotation(), s.turn_wholes, s.turns_told), (1, TURN_WHOLES, 1));
        // (another gray, so that the session's skip has something to send: the turned page)
        let turned = plain(ph, pw, 180);
        let whole = Rect { x: 0, y: 0, w: ph, h: pw };
        let before = took(gray).len();
        s.present(&turned, whole, RefreshMode::Full, false);
        assert_eq!(took(gray).len(), before + 1, "the Full goes out");
        assert_eq!(s.turn_wholes, TURN_WHOLES - 1);
        // the Ui of the same picture is left to the gray session's skip: nothing goes out
        s.present(&turned, whole, RefreshMode::Ui, false);
        assert_eq!(took(gray).len(), before + 1, "the repeat is not forced");
        assert_eq!(s.turn_wholes, TURN_WHOLES - 2);
        // where the system may have drawn, the same picture is forced through, and counted
        s.stale_all();
        s.present(&turned, whole, RefreshMode::Ui, false);
        assert_eq!(took(gray).len(), before + 2, "forced after something drew");
        assert_eq!(s.turn_wholes, 0);
        // past the turn's first few, and on a call that turns nothing, nothing is counted
        s.present(&turned, whole, RefreshMode::Ui, false);
        assert_eq!(s.turn_wholes, 0);
        s.set_rotation(1);
        assert_eq!((s.turn_wholes, s.turns_told), (0, 1));
        // and only the first TURNS_TOLD turns are written down
        for k in 0..2 * TURNS_TOLD as i32 {
            s.set_rotation(k & 1);
        }
        assert_eq!(s.turns_told, TURNS_TOLD);
    }

    // ---- the display lab (lab.rs) ----

    /// A shared screen for `s`, in a file of its own: its path, for the caller to remove.
    pub(crate) fn share(s: &mut Screen, name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("grimoire-screen-{name}-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), (s.w * s.h) as usize).unwrap());
        path
    }

    #[test]
    fn the_lab_is_the_defaults_until_it_is_set_and_a_change_is_in_force_at_once() {
        let s = Screen::default();
        assert_eq!(s.lab(), Lab::default());
        assert_eq!(s.by_rule_until(100), 0, "the default dots");
        assert_eq!(s.lut, Lut::default());
        assert!(!s.crisp.on() && !s.crisp_on(), "no ink records by default");
        let mut s = bare(12, 20, 0);
        s.pen_timed = 5;
        s.set_lab(Lab { live: Live::Split, ..Lab::default() });
        assert_eq!((s.pen_timed, s.by_rule_until(100), s.lab_told), (0, 50, true), "the new way is timed in the log again");
        s.pen_timed = 3;
        s.set_lab(s.lab());
        assert_eq!(s.pen_timed, 3, "the same settings again change nothing");
        s.set_lab(Lab { live: Live::Split, tone: lab::Tone::Darker(2), ..Lab::default() });
        assert_eq!((s.by_rule_until(100), s.lut.clone()), (50, Lut::of(lab::Tone::Darker(2))));
        // ink without the panel's record (no driver here): no records, the core's grays
        s.set_lab(Lab { ink: Ink::Crisp, ..Lab::default() });
        assert!(!s.crisp.on() && !s.crisp_on());
        s.set_lab(Lab::default());
        assert_eq!((s.by_rule_until(100), s.lut.clone()), (0, Lut::default()), "Restore: the defaults");
        // through the driver, with the record: kept while ink is on, gone when it is off
        let (mut s, _gray, _fast, _planes) = through_one_plane(16, 12, 0, 0);
        s.set_lab(Lab { ink: Ink::Binary, ..Lab::default() });
        assert!(s.crisp_on());
        assert!(!s.crisp.takes_touches(), "from the next whole picture");
        s.set_lab(Lab { ink: Ink::CrispExtrude, ..Lab::default() });
        assert!(s.crisp_on(), "another ink keeps the records");
        s.set_lab(Lab::default());
        assert!(!s.crisp.on());
    }

    #[test]
    fn the_tone_darkens_what_a_gray_update_stages_and_never_the_live_inks_dots() {
        let (w, h) = (64, 48);
        let (mut s, gray, _fast, _planes) = through_one_plane(w, h, 0, 0);
        let path = share(&mut s, "tone");
        let tone = Lab { tone: lab::Tone::Darker(1), ..Lab::default() };
        s.set_lab(tone);
        let lut = Lut::of(lab::Tone::Darker(1));
        let c = numbered(w, h);
        let whole = Rect { x: 0, y: 0, w, h };
        // a gray update: the plane has the toned gray's four bits; the shared screen and the
        // record have the core's
        s.present(&c, whole, RefreshMode::Ui, false);
        let plane = plane_of(gray, &s);
        let ink = s.shared.as_mut().unwrap().bytes().to_vec();
        let mut darker = 0;
        for y in 0..h {
            for x in 0..w {
                let (i, v) = ((y * w + x) as usize, gray_at(&c, x, y));
                assert_eq!(plane[i], lut.get(v) >> 4, "{x},{y}");
                if lut.get(v) >> 4 < v >> 4 {
                    darker += 1;
                }
                assert_eq!(ink[i], 255 - v, "the shared screen keeps the core's gray");
                assert_eq!((s.shadow.image[i], s.shadow.sent[i]), (v, v), "so does the record");
            }
        }
        assert!(darker > w * h / 4, "{darker} of {} a level darker or more", w * h);
        // the repaint and an owed gray update go out from the shared screen: toned too
        s.shared.as_mut().unwrap().bytes()[(5 * w + 5) as usize] = 255 - 128;
        assert!(s.repaint());
        let plane = plane_of(gray, &s);
        assert_eq!(plane[(5 * w + 5) as usize], lut.get(128) >> 4);
        assert!(plane.iter().zip(s.shared.as_mut().unwrap().bytes().iter()).all(|(p, k)| *p == lut.get(255 - k) >> 4));
        s.shared.as_mut().unwrap().bytes()[(6 * w + 6) as usize] = 255 - 200;
        s.owed_gray = Rect { x: 6, y: 6, w: 1, h: 1 };
        s.settle_owed();
        assert_eq!(plane_of(gray, &s)[(6 * w + 6) as usize], lut.get(200) >> 4);
        // live ink as dots: the tone stays out of them
        let paper = plain(w, h, 200);
        let mut inked = paper.clone();
        for x in 10..20 {
            inked.px[(10 * inked.stride + x) as usize] = 120;
        }
        let r = Rect { x: 8, y: 8, w: 16, h: 6 };
        for live in [Live::FastBinary, Live::Split] {
            s.set_lab(Lab { live, ..tone });
            s.present(&paper, whole, RefreshMode::Ui, false);
            s.present(&inked, r, RefreshMode::Fast, false);
            let plane = plane_of(gray, &s);
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    let got = plane[(y * w + x) as usize];
                    let paper_left = lut.get(200) >> 4;
                    match live {
                        Live::FastBinary => assert!(got == 0 || got == 15, "{x},{y}: {got} is no dot"),
                        // (by the core's rule: the changed pixels black or as they were, the others as they were)
                        _ if gray_at(&inked, x, y) == 120 => assert!(got == 0 || got == paper_left, "{x},{y}: {got}"),
                        _ => assert_eq!(got, paper_left, "{x},{y}: the paper as the toned gray update left it"),
                    }
                    assert_eq!(s.shadow.sent[(y * w + x) as usize], gray_at(&inked, x, y));
                }
            }
        }
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_region_clean_sends_the_refreshed_area_again_from_the_shared_screen_in_the_labs_mode() {
        let (w, h) = (160, 120);
        let (mut s, gray, _fast, planes) = through_one_plane(w, h, 8, 4);
        let path = share(&mut s, "clean");
        let whole = Rect { x: 0, y: 0, w, h };
        // the firmware's flash sends none
        s.set_lab(Lab { clean: lab::Clean::Flash, ..Lab::default() });
        assert_eq!(s.region_clean(), Cleaned::Nothing);
        s.set_lab(Lab { clean: lab::Clean::Region { mode: 4, flags: 0 }, tone: lab::Tone::Darker(2), ..Lab::default() });
        let lut = Lut::of(lab::Tone::Darker(2));
        let c = numbered(w, h);
        // two gray updates: the area is both
        let (a, b) = (Rect { x: 10, y: 10, w: 30, h: 20 }, Rect { x: 100, y: 70, w: 20, h: 30 });
        s.present(&c, a, RefreshMode::Ui, false);
        s.present(&c, b, RefreshMode::Clean, false);
        let area = rect_union(a, b);
        assert_eq!(s.clean_area, area);
        // what live ink left in the plane since, inside the area, and a byte outside it
        {
            let p = s.planes.as_mut().unwrap().plane(0);
            p[(4 + 15) * 1920 + 8 + 15] = 0;
            p[(4 + 5) * 1920 + 8 + 5] = 7;
        }
        let before = plane_of(gray, &s);
        let frames = took(planes).len();
        assert_eq!(s.region_clean(), Cleaned::Sent(area));
        assert_eq!(&took(planes)[frames..], &[(8 + area.x, 4 + area.y, 8 + area.x + area.w, 4 + area.y + area.h, 4)][..], "one region update in the lab's mode");
        assert_eq!(*took_flags(planes).last().unwrap(), 0);
        let plane = plane_of(gray, &s);
        let ink = s.shared.as_mut().unwrap().bytes().to_vec();
        let one = |x, y| Rect { x, y, w: 1, h: 1 };
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if rect_contains_rect(area, one(x, y)) {
                    // (the shared screen has the core's picture where it was presented: a and b)
                    let v = 255 - ink[i];
                    if rect_contains_rect(a, one(x, y)) || rect_contains_rect(b, one(x, y)) {
                        assert_eq!(v, gray_at(&c, x, y));
                    }
                    assert_eq!(plane[i], lut.get(v) >> 4, "{x},{y}: the shared screen's gray, toned");
                    assert_eq!((s.shadow.image[i], s.shadow.sent[i]), (v, v));
                } else {
                    assert_eq!(plane[i], before[i], "{x},{y}: outside the area, not written");
                }
            }
        }
        assert_eq!(plane[(5 * w + 5) as usize], 7);
        assert_eq!((s.clean_area, s.last_kind), (RECT_EMPTY, KIND_CLEAN));
        // nothing refreshed since (a repair): the whole panel, and the record holds for all of it
        s.stale_all();
        assert!(!s.shadow.known);
        assert_eq!(s.region_clean(), Cleaned::Sent(whole));
        assert!(s.shadow.known);
        assert_eq!(*took(planes).last().unwrap(), (8, 4, 8 + w, 4 + h, 4));
        // pen damage still owed inside the area is off the books after it, as after a gray update
        s.present(&c, a, RefreshMode::Ui, false);
        let mut c2 = c.clone();
        c2.px[(15 * c2.stride + 15) as usize] = 3;
        refuse_next(planes);
        s.present(&c2, Rect { x: 14, y: 14, w: 3, h: 3 }, RefreshMode::Fast, false);
        assert!(s.owed_pen);
        assert_eq!(s.region_clean(), Cleaned::Sent(a));
        assert_eq!((s.owed_fast, s.owed_pen), (RECT_EMPTY, false));
        // a queue that stays full: the area waits for the next clean, and the record is not
        // trusted (the plane has the staged grays, the panel what it had)
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        s.flashed();
        assert!(s.shadow.known);
        s.present(&c, b, RefreshMode::Ui, false);
        refuse_times(planes, 26);
        assert_eq!(s.region_clean(), Cleaned::Busy);
        assert_eq!(s.clean_area, b);
        assert!(!s.shadow.known);
        assert_eq!(s.shadow.lost_to, "a region clean the driver's queue did not take");
        // refused outright: the record is not trusted
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        assert!(s.shadow.known);
        fail_next(planes);
        assert_eq!(s.region_clean(), Cleaned::Refused);
        assert!(!s.shadow.known);
        // a firmware flash: the area starts afresh
        s.flashed();
        assert_eq!(s.clean_area, RECT_EMPTY);
        // both: the same region update, in its own mode and flags
        s.set_lab(Lab { clean: lab::Clean::Both { mode: 3, flags: 16 }, ..Lab::default() });
        s.present(&c, b, RefreshMode::Ui, false);
        assert_eq!(s.region_clean(), Cleaned::Sent(b));
        assert_eq!((took(planes).last().unwrap().4, *took_flags(planes).last().unwrap()), (3, 16));
        // a gray update the queue refused is part of the area too
        refuse_times(gray, 26);
        s.present(&c, a, RefreshMode::Ui, false);
        assert_eq!((s.owed_gray, s.clean_area), (a, a));
        // without the driver: nothing
        s.open = false;
        assert_eq!(s.region_clean(), Cleaned::Nothing);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn modes_that_change_the_drivers_state_never_reach_it_whoever_asks() {
        let (w, h) = (64, 48);
        let (mut s, _gray, _fast, planes) = through_one_plane(w, h, 0, 0);
        let path = share(&mut s, "forbidden");
        let c = numbered(w, h);
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        // the modes that change the driver's state, and the ones it refused in probe 0.9
        for mode in [16u8, 17, 18, 19, 20, 21, 0, 22, 23] {
            // (past the lab's own check, as a mistake would be)
            s.lab = Lab { clean: lab::Clean::Region { mode, flags: 0 }, ..Lab::default() };
            assert_eq!(s.region_clean(), Cleaned::Refused, "mode {mode}");
            assert!(lab_update(s.planes.as_mut().unwrap(), 0, 0, 4, 4, 0, mode, 0).is_err());
        }
        // the pen's own updates go in the fast kind's mode and live ink's flags (1 by default),
        // whatever the region clean's are
        let mut c2 = c.clone();
        c2.px[(4 * c2.stride + 4) as usize] = 0;
        s.present(&c2, Rect { x: 3, y: 3, w: 5, h: 5 }, RefreshMode::Fast, false);
        assert_eq!((took(planes).last().unwrap().4, *took_flags(planes).last().unwrap()), (DIRECT_MODE, DIRECT_FLAGS));
        assert!(took(planes).iter().all(|u| !(16..=21).contains(&u.4) && !lab::DRIVER_REFUSES.contains(&u.4)), "{:?}", took(planes));
        // flags the firmware never sends do not reach it either, in an allowed mode
        let before = took(planes).len();
        for flags in [2u8, 3, 4, 8, 32, 128, 255] {
            s.lab = Lab { clean: lab::Clean::Region { mode: 4, flags }, ..Lab::default() };
            assert_eq!(s.region_clean(), Cleaned::Refused, "flags {flags}");
            assert!(lab_update(s.planes.as_mut().unwrap(), 0, 0, 4, 4, 0, 8, flags).is_err());
        }
        assert_eq!(took(planes).len(), before, "no request with those flags");
        assert!(took_flags(planes).iter().all(|f| lab::flags_allowed(*f)), "{:?}", took_flags(planes));
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    // ---- crisp ink (the display lab's Ink, crisp.rs) ----

    /// A Seyes page of w x h, the core's own paper.
    fn seyes(w: i32, h: i32) -> Canvas {
        let mut c = plain(w, h, 255);
        paper_render(&mut c, PAPER_SEYES, Rect { x: 0, y: 0, w, h }, 300.0);
        c
    }

    /// A stroke of `tool` by the core's own brush from logical (x0, y) to (x1, y) with a wave in it,
    /// at the owner's pressure (0.6) and lean (about 35 degrees), drawn into `c` two samples at a
    /// time, each presented as the editor sends its damage (Fast). Ink goes with the core's pen
    /// mode on; an erase stroke (`ink` false) without it. The last frame goes after the pen mode is
    /// off, as the core flushes a stroke's last frame after the lift (when the last samples drew
    /// nothing, as the highlighter's may, there is no last frame, and the pen mode's tail is left
    /// to the next present, as on the tablet). Answers the union of the frames (what the core's
    /// settle refreshes).
    #[allow(clippy::too_many_arguments)]
    fn write(s: &mut Screen, c: &mut Canvas, tool: ToolKind, seed: u32, x0: f32, x1: f32, y: f32, ink: bool) -> Rect {
        write_with(s, c, tool, seed, x0, x1, y, ink, None, None)
    }

    /// What a test looks at after each of a stroke's frames went out: the screen, the core's
    /// picture, the frame's rect (logical).
    type EachFrame<'a> = Option<&'a mut dyn FnMut(&Screen, &Canvas, Rect)>;

    /// `write`, its last frame merged into a Ui update with `tail_with` (logical), which something
    /// else (the toolbar) darkens to 40 at the same moment: the core's one rect at its strongest
    /// mode, when a Ui was pending at the lift. `each` is called after every frame.
    #[allow(clippy::too_many_arguments)]
    fn write_with(s: &mut Screen, c: &mut Canvas, tool: ToolKind, seed: u32, x0: f32, x1: f32, y: f32, ink: bool, tail_with: Option<Rect>, mut each: EachFrame) -> Rect {
        let mut params = ToolParams::default();
        tool_params_default(tool, &mut params);
        let mut stroke = stroke_new(tool, &params, seed);
        stroke_mark_tip(&mut stroke);
        let n = ((x1 - x0) / 2.0).ceil() as usize;
        let pts: Vec<PenSample> = (0..=n)
            .map(|i| {
                let x = x0 + (x1 - x0) * i as f32 / n as f32;
                let mut p = PenSample { x, y: y + 9.0 * (x / 19.0).sin(), pressure: 0.6, tilt_x: 30.0, tilt_y: 20.0, t_ms: 2 * i as u32 };
                sample_as_stored(&mut p);
                p
            })
            .collect();
        for p in &pts {
            stroke_append(&mut stroke, p, 300.0);
        }
        let mut brush = BrushState::default();
        stroke_brush_begin(&mut brush, &stroke, 300.0, None, 0, 0, 0);
        if ink {
            s.set_pen_mode(true);
        }
        let (mut all, mut frame, mut last_sent) = (RECT_EMPTY, RECT_EMPTY, false);
        let logical = Rect { x: 0, y: 0, w: c.w, h: c.h };
        for (i, p) in pts.iter().enumerate() {
            frame = rect_union(frame, brush_add(&mut brush, c, p));
            let last = i + 1 == pts.len();
            if last && ink {
                s.set_pen_mode(false);
            }
            if (i % 2 == 1 || last) && !rect_is_empty(frame) {
                let r = rect_intersect(frame, logical);
                match tail_with.filter(|_| last) {
                    Some(t) => {
                        for ly in t.y..t.y + t.h {
                            for lx in t.x..t.x + t.w {
                                c.px[(ly * c.stride + lx) as usize] = 40;
                            }
                        }
                        s.present(c, rect_union(r, t), RefreshMode::Ui, false);
                    }
                    None => {
                        s.present(c, r, RefreshMode::Fast, false);
                    }
                }
                if let Some(each) = each.as_deref_mut() {
                    each(s, c, r);
                }
                all = rect_union(all, r);
                frame = RECT_EMPTY;
                last_sent = last;
            }
        }
        assert!(!s.pen_mode && (!s.pen_tail || (ink && !last_sent)), "the stroke's last frame took the pen mode's tail");
        all
    }

    /// The record of the panel says what it was told, and the core's grays: at every panel pixel
    /// the plane holds the 4-bit cut of `image` toned (the tone keeps a dot's black and white),
    /// and `sent` is the core's gray.
    fn records_hold(s: &Screen, gray: *mut StandIn, c: &Canvas, what: &str) {
        let plane = plane_of(gray, s);
        let (lw, lh) = s.logical();
        for ly in 0..lh {
            for lx in 0..lw {
                let p = panel_index(s, lx, ly);
                assert_eq!(plane[p], s.lut.get(s.shadow.image[p]) >> 4, "{what}: the plane at {lx},{ly} is not what the record says it was told");
                assert_eq!(s.shadow.sent[p], gray_at(c, lx, ly), "{what}: the record's core gray at {lx},{ly}");
            }
        }
    }

    /// What one Ink makes of a page: a ballpoint word settled, a pencil line below it settled, a
    /// region clean and a repaint, then an erase stroke through the middle of the word, settled.
    struct InkScene {
        s: Screen,
        paper: Canvas,
        /// the core's picture with the word and the line, and after the erase
        written: Canvas,
        erased: Canvas,
        /// where the word, the line and the erase went (logical)
        word: Rect,
        line: Rect,
        rubbed: Rect,
        /// the panel's planes after the two settles, and after the erase's
        settled: Vec<u8>,
        after_erase: Vec<u8>,
        path: std::path::PathBuf,
    }

    fn ink_scene(ink: Ink, rot: i32) -> InkScene {
        ink_scene_with(Lab { ink, ..Lab::default() }, rot, false)
    }

    /// `ink_scene` with the display lab's other settings (its tone), and the screen inverted or not.
    fn ink_scene_with(lab: Lab, rot: i32, invert: bool) -> InkScene {
        let (pw, ph) = (240, 180);
        let (mut s, gray, _fast, planes) = through_one_plane(pw, ph, 8, 4);
        let ink = lab.ink;
        let path = share(&mut s, &format!("ink-{ink:?}-{rot}-{:?}-{invert}", lab.tone));
        s.set_rotation(rot);
        s.set_lab(lab);
        s.set_invert(invert);
        let (lw, lh) = s.logical();
        let logical = Rect { x: 0, y: 0, w: lw, h: lh };
        let paper = seyes(lw, lh);
        let mut c = paper.clone();
        s.present(&c, logical, RefreshMode::Ui, false);
        records_hold(&s, gray, &c, "the page");
        if ink != Ink::Off {
            assert!(s.crisp.takes_touches(), "the records start with the first whole picture");
        }
        // a ballpoint word, then its settle
        let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
        records_hold(&s, gray, &c, "the word's live ink");
        s.present(&c, word, RefreshMode::Ui, false);
        records_hold(&s, gray, &c, "the word settled");
        // a pencil line lower down, then its settle
        let line = write(&mut s, &mut c, TOOL_PENCIL, 8, 16.0, lw as f32 - 16.0, lh as f32 * 0.72, true);
        assert!(!rect_overlaps(word, line), "the word and the line apart");
        s.present(&c, line, RefreshMode::Ui, false);
        records_hold(&s, gray, &c, "the line settled");
        let settled = plane_of(gray, &s);
        // a region clean (the default cleaning) and a repaint send the same picture again
        // (the area the gray updates refreshed since the page's whole picture: all of it)
        let frames = took(planes).len();
        assert_eq!(s.region_clean(), Cleaned::Sent(Rect { x: 0, y: 0, w: pw, h: ph }));
        assert_eq!(took(planes).len(), frames + 1);
        assert_eq!(plane_of(gray, &s), settled, "{ink:?}: the region clean's picture is the settle's");
        records_hold(&s, gray, &c, "the region clean");
        assert!(s.repaint());
        assert_eq!(plane_of(gray, &s), settled, "{ink:?}: the repaint's picture is the settle's");
        records_hold(&s, gray, &c, "the repaint");
        let written = c.clone();
        // an erase stroke down through the word's middle: the paper back, as live ink with no pen
        // mode, then its settle
        let rubbed = Rect { x: lw / 2 - 12, y: 0, w: 24, h: lh / 2 };
        s.set_pen_mode(false);
        for ly in rubbed.y..rubbed.y + rubbed.h {
            for lx in rubbed.x..rubbed.x + rubbed.w {
                c.px[(ly * c.stride + lx) as usize] = gray_at(&paper, lx, ly);
            }
        }
        s.present(&c, rubbed, RefreshMode::Fast, false);
        s.present(&c, rubbed, RefreshMode::Ui, false);
        records_hold(&s, gray, &c, "the erase settled");
        let after_erase = plane_of(gray, &s);
        InkScene { s, paper, written, erased: c, word, line, rubbed, settled, after_erase, path }
    }

    /// The gray an Ink shows a ballpoint pixel at, worked out here from the paper and the core's
    /// gray alone (the word passes the gate): `black_beside` is whether a ballpoint pixel beside it
    /// (left, right, above, below) is black by the curve.
    fn by_the_rule(ink: Ink, base: u8, v: u8, black_beside: bool) -> u8 {
        match ink {
            Ink::Off => v,
            Ink::Crisp => crisp::curve(base, v),
            Ink::CrispExtrude => {
                let out = crisp::curve(base, v);
                if out > 0 && black_beside && crisp::darkness(base, v) >= crisp::EXTRUDE_FROM {
                    0
                } else {
                    out
                }
            }
            Ink::Binary => crisp::binary(base, v),
            Ink::BinaryNoSecond => crisp::solid(base, v),
        }
    }

    #[test]
    fn crisp_ink_changes_the_pens_pixels_as_its_rule_says_and_no_others() {
        for rot in [0, 1] {
            let off = ink_scene(Ink::Off, rot);
            for ink in [Ink::Crisp, Ink::CrispExtrude, Ink::Binary, Ink::BinaryNoSecond] {
                let got = ink_scene(ink, rot);
                let (s, paper, c) = (&got.s, &got.paper, &got.written);
                assert_eq!((got.word, got.line), (off.word, off.line));
                let (lw, lh) = s.logical();
                let one = |x, y| Rect { x, y, w: 1, h: 1 };
                let ballpoint = |lx: i32, ly: i32| {
                    lx >= 0 && ly >= 0 && lx < lw && ly < lh && rect_contains_rect(got.word, one(lx, ly)) && gray_at(c, lx, ly) < gray_at(paper, lx, ly)
                };
                let (mut ink_px, mut black, mut changed) = (0, 0, 0);
                for ly in 0..lh {
                    for lx in 0..lw {
                        let p = panel_index(s, lx, ly);
                        let (base, v) = (gray_at(paper, lx, ly), gray_at(c, lx, ly));
                        if ballpoint(lx, ly) {
                            let beside = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(dx, dy)| {
                                ballpoint(lx + dx, ly + dy) && crisp::curve(gray_at(paper, lx + dx, ly + dy), gray_at(c, lx + dx, ly + dy)) == 0
                            });
                            let want = by_the_rule(ink, base, v, beside);
                            assert_eq!(got.settled[p], want >> 4, "{ink:?} turned {rot}: the ballpoint at {lx},{ly} (paper {base}, core {v})");
                            if !rect_contains_rect(got.rubbed, one(lx, ly)) {
                                // (the records as the erase left them: crisp ink outside it)
                                assert_eq!(s.crisp.flags_at(p) & (crisp::INK | crisp::TREAT), crisp::INK | crisp::TREAT, "{lx},{ly}");
                            }
                            ink_px += 1;
                            black += (want == 0) as i32;
                            changed += (got.settled[p] != off.settled[p]) as i32;
                        } else {
                            // the paper, the rulings, the pencil line: byte for byte what Ink off shows
                            assert_eq!(got.settled[p], off.settled[p], "{ink:?} turned {rot}: {lx},{ly} is no ballpoint ink (paper {base}, core {v})");
                        }
                    }
                }
                assert!(black * 2 > ink_px, "{ink:?}: {black} of {ink_px} ballpoint pixels black");
                assert!(changed * 4 > ink_px, "{ink:?}: {changed} of {ink_px} ballpoint pixels differ from the core's cut");
                // the pencil line: ink to the records, left gray by the gate, and touched nowhere
                let line_ink = (0..lh)
                    .flat_map(|ly| (0..lw).map(move |lx| (lx, ly)))
                    .filter(|&(lx, ly)| rect_contains_rect(got.line, one(lx, ly)) && gray_at(c, lx, ly) < gray_at(paper, lx, ly))
                    .map(|(lx, ly)| panel_index(s, lx, ly))
                    .collect::<Vec<_>>();
                assert!(line_ink.len() > 200);
                assert!(line_ink.iter().all(|&p| s.crisp.flags_at(p) & (crisp::INK | crisp::TREAT) == crisp::INK), "{ink:?}: pencil is ink the gate left gray");
                // erasing: where the eraser went the panel shows the core's own grays (the paper and
                // its rulings again), as with Ink off; the rest of the word is as the rule shows it
                // without the erased part (which only extrude's ring beside the erase can tell)
                let e = &got.erased;
                let left = |lx: i32, ly: i32| ballpoint(lx, ly) && gray_at(e, lx, ly) < gray_at(paper, lx, ly);
                for ly in 0..lh {
                    for lx in 0..lw {
                        let p = panel_index(s, lx, ly);
                        if rect_contains_rect(got.rubbed, one(lx, ly)) {
                            assert_eq!(gray_at(e, lx, ly), gray_at(paper, lx, ly));
                            assert_eq!(got.after_erase[p], gray_at(paper, lx, ly) >> 4, "{ink:?}: erased {lx},{ly} is not the paper");
                            assert_eq!(got.after_erase[p], off.after_erase[p]);
                            assert_eq!(s.crisp.flags_at(p) & crisp::INK, 0, "{ink:?}: erased ink is ink no more");
                        } else if left(lx, ly) {
                            let beside = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(dx, dy)| {
                                left(lx + dx, ly + dy) && crisp::curve(gray_at(paper, lx + dx, ly + dy), gray_at(e, lx + dx, ly + dy)) == 0
                            });
                            let want = by_the_rule(ink, gray_at(paper, lx, ly), gray_at(e, lx, ly), beside);
                            assert_eq!(got.after_erase[p], want >> 4, "{ink:?}: the word at {lx},{ly} after the erase");
                            if !rect_overlaps(rect_inflate(got.rubbed, 1), one(lx, ly)) {
                                assert_eq!(got.after_erase[p], got.settled[p], "{ink:?}: {lx},{ly} away from the erase changed");
                            }
                        } else {
                            assert_eq!(got.after_erase[p], got.settled[p], "{ink:?}: {lx},{ly} outside the erase changed");
                        }
                    }
                }
                drop(got.s);
                let _ = std::fs::remove_file(&got.path);
            }
            drop(off.s);
            let _ = std::fs::remove_file(&off.path);
        }
    }

    #[test]
    fn crisp_ink_is_not_taken_down_off_the_pen_nor_across_a_large_frame_until_a_whole_picture() {
        let (w, h) = (200, 140);
        let (mut s, gray, _fast, _planes) = through_one_plane(w, h, 0, 0);
        let path = share(&mut s, "ink-lost");
        s.set_lab(Lab { ink: Ink::Crisp, ..Lab::default() });
        let whole = Rect { x: 0, y: 0, w, h };
        let paper = seyes(w, h);
        let mut c = paper.clone();
        s.present(&c, whole, RefreshMode::Ui, false);
        // a stroke drawn without the pen mode (the lasso, a drag, an erase stroke): nothing is ink
        let r = write(&mut s, &mut c, TOOL_BALLPOINT, 3, 20.0, 180.0, 40.0, false);
        s.present(&c, r, RefreshMode::Ui, false);
        assert!((0..(w * h) as usize).all(|p| s.crisp.flags_at(p) & crisp::INK == 0));
        let soft = plane_of(gray, &s);
        for y in 0..h {
            for x in 0..w {
                assert_eq!(soft[(y * w + x) as usize], gray_at(&c, x, y) >> 4, "{x},{y}: the core's own cut");
            }
        }
        // a large fast frame (a pinch's): the records are lost, the pen's ink is not taken down,
        // and a settle shows the core's grays
        let big = Rect { x: 0, y: 0, w, h: h / 2 + 10 };
        s.present(&c, big, RefreshMode::Fast, false);
        assert!(!s.crisp.takes_touches());
        let r = write(&mut s, &mut c, TOOL_BALLPOINT, 4, 20.0, 180.0, 100.0, true);
        s.present(&c, r, RefreshMode::Ui, false);
        assert!((0..(w * h) as usize).all(|p| s.crisp.flags_at(p) == 0));
        // the next whole picture starts them again, and the next word is crisp
        s.present(&c, whole, RefreshMode::Ui, false);
        assert!(s.crisp.takes_touches());
        let before = c.clone();
        let r = write(&mut s, &mut c, TOOL_BALLPOINT, 5, 20.0, 180.0, 70.0, true);
        s.present(&c, r, RefreshMode::Ui, false);
        let plane = plane_of(gray, &s);
        let mut black = 0;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if gray_at(&c, x, y) < gray_at(&before, x, y) {
                    assert_eq!(plane[i], crisp::curve(gray_at(&before, x, y), gray_at(&c, x, y)) >> 4, "{x},{y}");
                    black += (plane[i] == 0) as i32;
                } else {
                    assert_eq!(plane[i], gray_at(&c, x, y) >> 4, "{x},{y}: not the new word's ink");
                }
            }
        }
        assert!(black > 100, "{black}");
        // ink turned off: the records go, and the next gray update is the core's cut again
        s.set_lab(Lab::default());
        assert!(!s.crisp.on());
        s.present(&c, whole, RefreshMode::Ui, false);
        let plane = plane_of(gray, &s);
        for y in 0..h {
            for x in 0..w {
                assert_eq!(plane[(y * w + x) as usize], gray_at(&c, x, y) >> 4, "{x},{y}: ink off");
            }
        }
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn crisp_ink_is_toned_and_inverted_as_any_gray() {
        for (tone, invert) in [(lab::Tone::Darker(2), false), (lab::Tone::Off, true), (lab::Tone::Darker(1), true)] {
            let off = ink_scene_with(Lab { tone, ..Lab::default() }, 0, invert);
            for ink in [Ink::Crisp, Ink::CrispExtrude, Ink::Binary, Ink::BinaryNoSecond] {
                let got = ink_scene_with(Lab { tone, ink, ..Lab::default() }, 0, invert);
                let (s, paper, c) = (&got.s, &got.paper, &got.written);
                let (lw, lh) = s.logical();
                let one = |x, y| Rect { x, y, w: 1, h: 1 };
                let ballpoint = |lx: i32, ly: i32| {
                    lx >= 0 && ly >= 0 && lx < lw && ly < lh && rect_contains_rect(got.word, one(lx, ly)) && gray_at(c, lx, ly) < gray_at(paper, lx, ly)
                };
                let mut differ = 0;
                for ly in 0..lh {
                    for lx in 0..lw {
                        let p = panel_index(s, lx, ly);
                        if ballpoint(lx, ly) {
                            let beside = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(dx, dy)| {
                                ballpoint(lx + dx, ly + dy) && crisp::curve(gray_at(paper, lx + dx, ly + dy), gray_at(c, lx + dx, ly + dy)) == 0
                            });
                            let want = by_the_rule(ink, gray_at(paper, lx, ly), gray_at(c, lx, ly), beside);
                            let told = if invert { 255 - want } else { want };
                            assert_eq!(got.settled[p], s.lut.get(told) >> 4, "{ink:?} {tone:?} invert {invert}: the ballpoint at {lx},{ly}");
                            differ += (got.settled[p] != off.settled[p]) as i32;
                        } else {
                            assert_eq!(got.settled[p], off.settled[p], "{ink:?} {tone:?} invert {invert}: {lx},{ly} is no ballpoint ink");
                        }
                    }
                }
                assert!(differ > 100, "{ink:?} {tone:?} invert {invert}: {differ}");
                drop(got.s);
                let _ = std::fs::remove_file(&got.path);
            }
            drop(off.s);
            let _ = std::fs::remove_file(&off.path);
        }
    }

    #[test]
    fn an_extruded_settle_the_drivers_queue_refused_goes_again_with_its_ring() {
        let reference = ink_scene(Ink::CrispExtrude, 0);
        let (pw, ph) = (240, 180);
        let (mut s, gray, _fast, _planes) = through_one_plane(pw, ph, 8, 4);
        let path = share(&mut s, "ink-owed");
        s.set_lab(Lab { ink: Ink::CrispExtrude, ..Lab::default() });
        let (lw, lh) = s.logical();
        let mut c = seyes(lw, lh);
        s.present(&c, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
        let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
        assert_eq!(word, reference.word);
        // the settle, refused for as long as a gray update waits: owed, with the ring around it
        refuse_times(gray, 26);
        s.present(&c, word, RefreshMode::Ui, false);
        let owed = s.owed_gray;
        assert_eq!(owed, rect_intersect(rect_inflate(word, 1), Rect { x: 0, y: 0, w: pw, h: ph }));
        // what the session was given is staged over meanwhile (as the pen's updates may): the next
        // round sends it again from the shared screen and the records
        for y in owed.y..owed.y + owed.h {
            for x in owed.x..owed.x + owed.w {
                let i = (y * pw + x) as usize * 4;
                s.rgba[i..i + 3].fill(128);
            }
        }
        s.settle_owed();
        assert_eq!(s.owed_gray, RECT_EMPTY);
        let mut ring = 0;
        for y in owed.y..owed.y + owed.h {
            for x in owed.x..owed.x + owed.w {
                let p = (y * pw + x) as usize;
                assert_eq!(s.rgba[p * 4] >> 4, reference.settled[p], "{x},{y}: not the settle's picture");
                ring += (!rect_overlaps(word, Rect { x, y, w: 1, h: 1 })) as i32;
            }
        }
        assert!(ring > 0);
        assert_eq!(plane_of(gray, &s), {
            let mut want = plane_of(gray, &s);
            for y in owed.y..owed.y + owed.h {
                for x in owed.x..owed.x + owed.w {
                    let p = (y * pw + x) as usize;
                    want[p] = reference.settled[p];
                }
            }
            want
        });
        drop(s);
        let _ = std::fs::remove_file(&path);
        drop(reference.s);
        let _ = std::fs::remove_file(&reference.path);
    }

    #[test]
    fn a_strokes_last_frame_merged_into_a_ui_update_is_the_pens_and_the_toolbars_change_is_not() {
        let (pw, ph) = (240, 180);
        for (ink, live) in [(Ink::Crisp, Live::FastBinary), (Ink::Binary, Live::FastBinary), (Ink::BinaryNoSecond, Live::FastBinary), (Ink::BinaryNoSecond, Live::Solid)] {
            let (mut s, gray, _fast, _planes) = through_one_plane(pw, ph, 8, 4);
            let path = share(&mut s, &format!("ink-tail-{ink:?}-{live:?}"));
            s.set_lab(Lab { ink, live, ..Lab::default() });
            let (lw, lh) = s.logical();
            let paper = seyes(lw, lh);
            let mut c = paper.clone();
            s.present(&c, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
            // the toolbar's button, far from the stroke (more than TAIL_REACH), changes at the lift
            let toolbar = Rect { x: 4, y: lh - 24, w: 20, h: 20 };
            let word = write_with(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true, Some(toolbar), None);
            assert!(!rect_overlaps(rect_inflate(word, TAIL_REACH), toolbar));
            s.present(&c, word, RefreshMode::Ui, false);
            let plane = plane_of(gray, &s);
            let mut ink_px = 0;
            for ly in 0..lh {
                for lx in 0..lw {
                    let p = panel_index(&s, lx, ly);
                    let (base, v) = (gray_at(&paper, lx, ly), gray_at(&c, lx, ly));
                    if rect_contains_rect(toolbar, Rect { x: lx, y: ly, w: 1, h: 1 }) {
                        assert_eq!(plane[p], 40 >> 4, "{ink:?}: the toolbar at {lx},{ly} is the core's gray");
                        assert_eq!(s.crisp.flags_at(p) & crisp::INK, 0, "{ink:?}: the toolbar is no ink");
                    } else if v < base {
                        // the stroke's every pixel, its last frame's too, by the rule
                        assert_eq!(plane[p], by_the_rule(ink, base, v, false) >> 4, "{ink:?}: the stroke at {lx},{ly} (paper {base}, core {v})");
                        ink_px += 1;
                    }
                }
            }
            assert!(ink_px > 300);
            drop(s);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn a_shape_snapped_under_the_pen_in_a_large_fast_frame_is_the_pens() {
        let (w, h) = (200, 140);
        let (mut s, gray, _fast, _planes) = through_one_plane(w, h, 0, 0);
        let path = share(&mut s, "ink-snap");
        s.set_lab(Lab { ink: Ink::Crisp, ..Lab::default() });
        let whole = Rect { x: 0, y: 0, w, h };
        let paper = seyes(w, h);
        let mut c = paper.clone();
        s.present(&c, whole, RefreshMode::Ui, false);
        // the pen down, the core redraws a region of an eighth of the panel or more as the shape
        // snaps: one fast frame, written in one pass
        s.set_pen_mode(true);
        let mut params = ToolParams::default();
        tool_params_default(TOOL_BALLPOINT, &mut params);
        let mut stroke = stroke_new(TOOL_BALLPOINT, &params, 12);
        stroke_mark_tip(&mut stroke);
        let pts: Vec<PenSample> = (0..=80)
            .map(|i| {
                let mut p = PenSample { x: 20.0 + i as f32 * 2.0, y: 60.0 + 12.0 * (i as f32 / 9.0).sin(), pressure: 0.6, tilt_x: 30.0, tilt_y: 20.0, t_ms: 2 * i as u32 };
                sample_as_stored(&mut p);
                p
            })
            .collect();
        for p in &pts {
            stroke_append(&mut stroke, p, 300.0);
        }
        let mut brush = BrushState::default();
        stroke_brush_begin(&mut brush, &stroke, 300.0, None, 0, 0, 0);
        let mut region = RECT_EMPTY;
        for p in &pts {
            region = rect_union(region, brush_add(&mut brush, &mut c, p));
        }
        let region = rect_intersect(rect_inflate(region, 4), whole);
        assert!(region.w as i64 * region.h as i64 * DIRECT_FROM >= (w * h) as i64, "a large frame: {region:?}");
        s.present(&c, region, RefreshMode::Fast, false);
        assert!(s.crisp.takes_touches(), "the pen's: the records are kept");
        s.set_pen_mode(false);
        s.present(&c, region, RefreshMode::Ui, false);
        let plane = plane_of(gray, &s);
        let mut black = 0;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if gray_at(&c, x, y) < gray_at(&paper, x, y) {
                    assert_eq!(plane[i], crisp::curve(gray_at(&paper, x, y), gray_at(&c, x, y)) >> 4, "{x},{y}");
                    black += (plane[i] == 0) as i32;
                } else {
                    assert_eq!(plane[i], gray_at(&c, x, y) >> 4, "{x},{y}: not the shape's ink");
                }
            }
        }
        assert!(black > 100, "{black}");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    // ---- the notes app's way (0.32): live ink Solid, Ink "binary, no second pass", flags 5 ----

    /// A screen on one plane with a Seyes page drawn whole, turned `rot`, the lab as given, and a
    /// shared screen (its path, to remove): the record holds, and Ink's records started.
    fn notes_way(lab: Lab, rot: i32, name: &str) -> (Screen, *mut StandIn, *mut StandIn, Canvas, std::path::PathBuf) {
        let (pw, ph) = (240, 180);
        let (mut s, gray, _fast, planes) = through_one_plane(pw, ph, 8, 4);
        let path = share(&mut s, name);
        s.set_rotation(rot);
        s.set_lab(lab);
        let (lw, lh) = s.logical();
        let paper = seyes(lw, lh);
        s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
        records_hold(&s, gray, &paper, "the page");
        assert!(s.shadow.known);
        (s, gray, planes, paper, path)
    }

    #[test]
    fn solid_live_ink_sends_only_what_the_pen_darkened_and_only_black() {
        for rot in [0, 1] {
            for flags in lab::LIVE_FLAGS_SEEN {
                let lab = Lab { live: Live::Solid, live_flags: flags, ..Lab::default() };
                let (mut s, gray, planes, paper, path) = notes_way(lab, rot, &format!("solid-{rot}-{flags}"));
                let (lw, lh) = s.logical();
                let mut c = paper.clone();
                let requests = took(planes).len();
                // after every frame: a pixel the frame darkened by a 16th or more against what the
                // panel showed is black on the plane and in the record; one it made lighter goes
                // toward paper by the core's rule, never darker; every other is as it was
                let (mut prev_core, mut prev_plane, mut prev_told) = (c.px.clone(), plane_of(gray, &s), s.shadow.image.clone());
                let (mut blacks, mut left, mut frames) = (0, 0, 0);
                let mut each = |s: &Screen, c: &Canvas, _r: Rect| {
                    frames += 1;
                    let plane = plane_of(gray, s);
                    for ly in 0..lh {
                        for lx in 0..lw {
                            let p = panel_index(s, lx, ly);
                            let (was, v) = (prev_core[(ly * c.stride + lx) as usize], gray_at(c, lx, ly));
                            if v < was && crisp::solid_black(prev_told[p], v) {
                                assert_eq!((plane[p], s.shadow.image[p]), (0, 0), "rot {rot} flags {flags}: {lx},{ly} darkened ({was} to {v} under {}): black", prev_told[p]);
                                blacks += 1;
                            } else if v > was && solid_lighter(v, prev_told[p], lx, ly) {
                                assert_eq!((plane[p], s.shadow.image[p]), (15, 255), "rot {rot} flags {flags}: {lx},{ly} lightened ({was} to {v}): paper");
                            } else {
                                assert_eq!(plane[p], prev_plane[p], "rot {rot} flags {flags}: {lx},{ly} ({was} to {v}) rewritten");
                                assert_eq!(s.shadow.image[p], prev_told[p], "rot {rot}: {lx},{ly}: the record of the panel changed");
                                left += (v < was) as i32;
                            }
                            assert_eq!(s.shadow.sent[p], v, "rot {rot}: {lx},{ly}: the record of the core's gray");
                        }
                    }
                    (prev_core, prev_plane, prev_told) = (c.px.clone(), plane, s.shadow.image.clone());
                };
                let word = write_with(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true, None, Some(&mut each));
                assert!(frames > 20 && blacks > 300 && left > 0, "rot {rot}: {frames} frames, {blacks} black, {left} darkened too little");
                records_hold(&s, gray, &c, "the word's solid live ink");
                // the word as a whole: every pixel a 16th darker than the paper black (its soft rim
                // too, as the notes app's), the fainter ones and the rest the paper as it was
                let plane = plane_of(gray, &s);
                for ly in 0..lh {
                    for lx in 0..lw {
                        let (base, v, p) = (gray_at(&paper, lx, ly), gray_at(&c, lx, ly), panel_index(&s, lx, ly));
                        assert_eq!(plane[p], if crisp::solid_black(base, v) { 0 } else { base >> 4 }, "rot {rot}: {lx},{ly} (paper {base}, core {v})");
                    }
                }
                // every request in mode 9, in the lab's flags; none through the fast session
                let pens = &took(planes)[requests..];
                assert!(!pens.is_empty() && pens.iter().all(|u| u.4 == DIRECT_MODE), "{pens:?}");
                assert!(took_flags(planes)[requests..].iter().all(|f| *f == flags), "rot {rot}: {:?}", &took_flags(planes)[requests..]);
                // an erase stroke (no pen mode) goes by the core's rule: only what it changed moves,
                // toward its new gray, in dots; nothing else is drawn again
                let before = (c.px.clone(), plane_of(gray, &s));
                let rubbed = rect_intersect(Rect { x: lw / 2 - 12, y: word.y, w: 24, h: word.h }, Rect { x: 0, y: 0, w: lw, h: lh });
                for ly in rubbed.y..rubbed.y + rubbed.h {
                    for lx in rubbed.x..rubbed.x + rubbed.w {
                        c.px[(ly * c.stride + lx) as usize] = gray_at(&paper, lx, ly);
                    }
                }
                s.set_pen_mode(false);
                s.present(&c, rubbed, RefreshMode::Fast, false);
                let plane = plane_of(gray, &s);
                let mut whitened = 0;
                for ly in 0..lh {
                    for lx in 0..lw {
                        let p = panel_index(&s, lx, ly);
                        if gray_at(&c, lx, ly) == before.0[(ly * c.stride + lx) as usize] {
                            assert_eq!(plane[p], before.1[p], "rot {rot}: {lx},{ly} unchanged by the erase, drawn again");
                        } else {
                            assert!(plane[p] == 0 || plane[p] == 15, "rot {rot}: {lx},{ly} erased to {}", plane[p]);
                            whitened += (plane[p] == 15) as i32;
                        }
                    }
                }
                assert!(whitened > 50, "{whitened}");
                assert_eq!(*took_flags(planes).last().unwrap(), DIRECT_FLAGS, "the erase is not the pen's: flags 1, whatever the lab's");
                records_hold(&s, gray, &c, "the erase");
                // while the record does not hold (the system drew), the pen's frames are dithered whole
                s.stale_all();
                let lower = write(&mut s, &mut c, TOOL_BALLPOINT, 9, 16.0, lw as f32 - 16.0, lh as f32 * 0.75, true);
                let plane = plane_of(gray, &s);
                let lower_p = s.to_panel(lower);
                for y in lower_p.y..lower_p.y + lower_p.h {
                    for x in lower_p.x..lower_p.x + lower_p.w {
                        let got = plane[(y * s.w + x) as usize];
                        assert!(got == 0 || got == 15, "rot {rot}: {x},{y} is {got}: not dithered whole");
                    }
                }
                drop(s);
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    /// The settled picture of `c` over `paper` for the Ink "binary, no second pass", with the
    /// pixels of `pens` (logical) taken by the gate: theirs by `solid`, every other the core's cut.
    fn settled_solid(s: &Screen, paper: &Canvas, c: &Canvas, pens: &[Rect]) -> Vec<u8> {
        let (lw, lh) = s.logical();
        let mut want = vec![0u8; (s.w * s.h) as usize];
        for ly in 0..lh {
            for lx in 0..lw {
                let (base, v) = (gray_at(paper, lx, ly), gray_at(c, lx, ly));
                let pen = pens.iter().any(|r| rect_contains_rect(*r, Rect { x: lx, y: ly, w: 1, h: 1 }));
                want[panel_index(s, lx, ly)] = if pen && v < base { crisp::solid(base, v) >> 4 } else { v >> 4 };
            }
        }
        want
    }

    /// The panel's box of the pixels where two planes differ (empty: none).
    fn box_of_change(s: &Screen, a: &[u8], b: &[u8]) -> Rect {
        let mut out = RECT_EMPTY;
        for (p, _) in a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y) {
            out = rect_union(out, Rect { x: p as i32 % s.w, y: p as i32 / s.w, w: 1, h: 1 });
        }
        out
    }

    #[test]
    fn binary_with_no_second_pass_sends_nothing_after_solid_ink_and_only_what_differs_otherwise() {
        for rot in [0, 1] {
            let lab = Lab { live: Live::Solid, ink: Ink::BinaryNoSecond, ..Lab::default() };
            let (mut s, gray, planes, paper, path) = notes_way(lab, rot, &format!("no-second-{rot}"));
            let (pw, ph) = (s.w, s.h);
            let (lw, lh) = s.logical();
            let mut c = paper.clone();
            assert!(s.crisp.takes_touches());
            // a ballpoint word drawn solid: the settle finds the panel showing it already, and
            // sends nothing at all
            let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
            let (live, grays) = (plane_of(gray, &s), took(gray).len());
            assert!(matches!(s.present(&c, word, RefreshMode::Ui, false), Word::None));
            assert_eq!(took(gray).len(), grays, "rot {rot}: the word's settle sent nothing");
            assert_eq!(plane_of(gray, &s), live);
            assert_eq!((s.no_second, s.no_second_none), (1, 1));
            assert_eq!(plane_of(gray, &s), settled_solid(&s, &paper, &c, &[word]), "rot {rot}: the word as the Ink shows it, the paper and rulings as they were");
            records_hold(&s, gray, &c, "the word settled");
            let word_ink = (0..lh).flat_map(|ly| (0..lw).map(move |lx| (lx, ly))).filter(|&(lx, ly)| gray_at(&c, lx, ly) < gray_at(&paper, lx, ly)).count();
            let treated = (0..(pw * ph) as usize).filter(|&p| s.crisp.flags_at(p) & (crisp::INK | crisp::TREAT) == crisp::INK | crisp::TREAT).count();
            assert_eq!(treated, word_ink, "rot {rot}: the word was judged a pen's, all of it");
            // a pencil line drawn solid too (the platform cannot tell the tool), left gray by the
            // gate: its settle sends the box of the pixels whose gray differs from the black they
            // were drawn in, as the core's grays; the paper, the rulings and the word stay
            let line = write(&mut s, &mut c, TOOL_PENCIL, 8, 16.0, lw as f32 - 16.0, lh as f32 * 0.72, true);
            assert!(!rect_overlaps(word, line));
            let (live, grays) = (plane_of(gray, &s), took(gray).len());
            s.present(&c, line, RefreshMode::Ui, false);
            let after = plane_of(gray, &s);
            let changed = box_of_change(&s, &live, &after);
            let line_p = s.to_panel(line);
            assert!(!rect_is_empty(changed) && rect_contains_rect(line_p, changed), "rot {rot}: {changed:?} in {line_p:?}");
            assert_eq!(took(gray).len(), grays + 1, "rot {rot}: one gray update");
            assert_eq!(*took(gray).last().unwrap(), (8 + changed.x, 4 + changed.y, 8 + changed.x + changed.w, 4 + changed.y + changed.h, 7), "rot {rot}: only the box of what differs");
            assert_eq!(after, settled_solid(&s, &paper, &c, &[word]), "rot {rot}: the pencil as the core's grays, today's");
            assert!((changed.w * changed.h) < line_p.w * line_p.h, "rot {rot}: {changed:?} is all of {line_p:?}");
            records_hold(&s, gray, &c, "the line settled");
            let settled = plane_of(gray, &s);
            // the region clean (the default cleaning) and a repaint send all of it again, the same
            assert_eq!(s.region_clean(), Cleaned::Sent(Rect { x: 0, y: 0, w: pw, h: ph }));
            assert_eq!(plane_of(gray, &s), settled, "rot {rot}: the region clean's picture is the settle's");
            records_hold(&s, gray, &c, "the region clean");
            assert!(s.repaint());
            assert_eq!(plane_of(gray, &s), settled, "rot {rot}: the repaint's picture is the settle's");
            records_hold(&s, gray, &c, "the repaint");
            // a page turned to (a blank one): drawn whole, nothing of the ink left
            let grays = took(gray).len();
            s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
            assert_eq!(took(gray).len(), grays + 1);
            assert_eq!(*took(gray).last().unwrap(), (8, 4, 8 + pw, 4 + ph, 7), "rot {rot}: the page turn goes whole");
            assert_eq!(plane_of(gray, &s), settled_solid(&s, &paper, &paper, &[]));
            records_hold(&s, gray, &paper, "the page turned");
            assert!(s.shadow.known && s.crisp.takes_touches());
            drop(s);
            let _ = std::fs::remove_file(&path);
            let _ = planes;
        }
    }

    #[test]
    fn a_settle_with_no_second_pass_keeps_the_records_exact_when_the_driver_refuses() {
        let lab = Lab { live: Live::Solid, ink: Ink::BinaryNoSecond, ..Lab::default() };
        let (mut s, gray, planes, paper, path) = notes_way(lab, 0, "no-second-refused");
        let (lw, lh) = s.logical();
        let mut c = paper.clone();
        let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
        s.present(&c, word, RefreshMode::Ui, false);
        // a pencil line whose settle the gray queue refuses for as long as it waits: the box of
        // what differs is owed, and goes out at the next round, from the shared screen and the
        // records, as it would have
        let line = write(&mut s, &mut c, TOOL_PENCIL, 8, 16.0, lw as f32 - 16.0, lh as f32 * 0.72, true);
        let live = plane_of(gray, &s);
        refuse_times(gray, 26);
        s.present(&c, line, RefreshMode::Ui, false);
        let want = settled_solid(&s, &paper, &c, &[word]);
        let owed = s.owed_gray;
        assert_eq!(owed, box_of_change(&s, &live, &want), "the box of what differs is owed");
        // (what the session was given is staged over meanwhile, as the pen's updates may)
        for y in owed.y..owed.y + owed.h {
            for x in owed.x..owed.x + owed.w {
                let i = (y * s.w + x) as usize * 4;
                s.rgba[i..i + 3].fill(128);
            }
        }
        s.settle_owed();
        assert_eq!(s.owed_gray, RECT_EMPTY);
        assert_eq!(plane_of(gray, &s), want);
        records_hold(&s, gray, &c, "the owed settle");
        // a short word whose every pen update the queue refused: all of it owed (still less than a
        // large frame's eighth of the panel), its bytes in the plane and the record, none on the
        // panel; the settle sends it, though nothing differs from the record
        let mut refuse = |_: &Screen, _: &Canvas, _: Rect| refuse_next(planes);
        refuse_next(planes);
        let late = write_with(&mut s, &mut c, TOOL_BALLPOINT, 11, 16.0, 90.0, lh as f32 * 0.5, true, None, Some(&mut refuse));
        refuse_times(planes, 0);
        assert!(s.owed_pen && !rect_is_empty(s.owed_fast));
        let owed_pen = s.owed_fast;
        let grays = took(gray).len();
        s.present(&c, late, RefreshMode::Ui, false);
        assert_eq!(took(gray).len(), grays + 1, "the owed pen update goes with the settle");
        let sent = *took(gray).last().unwrap();
        let sent = Rect { x: sent.0 - 8, y: sent.1 - 4, w: sent.2 - sent.0, h: sent.3 - sent.1 };
        assert!(rect_contains_rect(sent, rect_intersect(owed_pen, s.to_panel(late))), "{sent:?} does not cover {owed_pen:?}");
        assert_eq!((s.owed_fast, s.owed_pen), (RECT_EMPTY, false));
        assert_eq!(plane_of(gray, &s), settled_solid(&s, &paper, &c, &[word, late]));
        shows(&s, gray, &c, "the late word settled");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn without_solid_live_ink_no_second_pass_sends_the_box_of_what_differs_from_the_dots() {
        let lab = Lab { ink: Ink::BinaryNoSecond, ..Lab::default() };
        let (mut s, gray, _planes, paper, path) = notes_way(lab, 0, "no-second-dots");
        let (lw, lh) = s.logical();
        let mut c = paper.clone();
        let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
        let (live, grays) = (plane_of(gray, &s), took(gray).len());
        s.present(&c, word, RefreshMode::Ui, false);
        let after = plane_of(gray, &s);
        let changed = box_of_change(&s, &live, &after);
        assert!(!rect_is_empty(changed));
        assert_eq!(took(gray).len(), grays + 1);
        assert_eq!(*took(gray).last().unwrap(), (8 + changed.x, 4 + changed.y, 8 + changed.x + changed.w, 4 + changed.y + changed.h, 7));
        assert_eq!(after, settled_solid(&s, &paper, &c, &[word]), "the word by the Ink, the rest the core's cut");
        assert_eq!((s.no_second, s.no_second_none), (1, 0));
        records_hold(&s, gray, &c, "the dots settled");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    // ---- lab5 after review: the panel itself, a shape snapped under Solid, flags, the flash ----

    /// The records hold (`records_hold`), and the panel shows what the plane holds: every byte the
    /// app wrote went out with an update the driver took.
    fn shows(s: &Screen, gray: *mut StandIn, c: &Canvas, what: &str) {
        records_hold(s, gray, c, what);
        let (panel, plane) = (panel_of(gray, s), plane_of(gray, s));
        let bad: Vec<usize> = (0..panel.len()).filter(|&i| panel[i] != plane[i]).collect();
        assert!(
            bad.is_empty(),
            "{what}: {} pixels on the panel differ from the plane, the first at {:?} (panel {}, plane {})",
            bad.len(),
            bad.first().map(|&i| (i as i32 % s.w, i as i32 / s.w)),
            panel[bad[0]],
            plane[bad[0]]
        );
    }

    /// The core's picture `c` with `r` (logical) put back to `paper`.
    fn put_back(c: &mut Canvas, paper: &Canvas, r: Rect) {
        for ly in r.y..r.y + r.h {
            for lx in r.x..r.x + r.w {
                c.px[(ly * c.stride + lx) as usize] = gray_at(paper, lx, ly);
            }
        }
    }

    /// One screen on one plane for the no-second-pass tests: turned `rot`, inverted or not, the lab
    /// as given, a Seyes page drawn whole (the panel shows it).
    fn notes_way_with(lab: Lab, rot: i32, invert: bool, name: &str) -> (Screen, *mut StandIn, *mut StandIn, Canvas, std::path::PathBuf) {
        let (mut s, gray, _fast, planes) = through_one_plane(240, 180, 8, 4);
        let path = share(&mut s, name);
        s.set_rotation(rot);
        s.set_lab(lab);
        s.set_invert(invert);
        let (lw, lh) = s.logical();
        let paper = seyes(lw, lh);
        s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
        shows(&s, gray, &paper, "the page");
        assert!(s.shadow.known);
        (s, gray, planes, paper, path)
    }

    #[test]
    fn with_no_second_pass_the_panel_shows_the_record_after_every_settle_in_every_turn() {
        let ways = [
            (lab::Tone::Off, false, Live::Solid),
            (lab::Tone::Darker(2), false, Live::Solid),
            (lab::Tone::Off, true, Live::Solid),
            (lab::Tone::Darker(1), true, Live::Solid),
            (lab::Tone::Off, false, Live::FastBinary),
            (lab::Tone::Darker(1), true, Live::FastBinary),
        ];
        for rot in 0..4 {
            for (tone, invert, live) in ways {
                let what = format!("rot {rot}, tone {tone:?}, invert {invert}, live {live:?}");
                let lab = Lab { live, ink: Ink::BinaryNoSecond, tone, ..Lab::default() };
                let (mut s, gray, planes, paper, path) = notes_way_with(lab, rot, invert, &format!("panel-{rot}-{invert}-{tone:?}-{live:?}"));
                let (pw, ph) = (s.w, s.h);
                let (lw, lh) = s.logical();
                let mut c = paper.clone();
                // a ballpoint word, a pencil line, a highlighter over the word: each settled
                let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
                let grays = took(gray).len();
                s.present(&c, word, RefreshMode::Ui, false);
                if live == Live::Solid {
                    assert_eq!(took(gray).len(), grays, "{what}: the word drawn solid settles with nothing sent");
                }
                shows(&s, gray, &c, &format!("{what}: the word"));
                let line = write(&mut s, &mut c, TOOL_PENCIL, 8, 16.0, lw as f32 - 16.0, lh as f32 * 0.72, true);
                s.present(&c, line, RefreshMode::Ui, false);
                shows(&s, gray, &c, &format!("{what}: the pencil line"));
                let marked = write(&mut s, &mut c, TOOL_HIGHLIGHTER, 9, 16.0, lw as f32 - 16.0, lh as f32 * 0.32, true);
                s.present(&c, marked, RefreshMode::Ui, false);
                shows(&s, gray, &c, &format!("{what}: the highlighter"));
                // an erase stroke down through the middle, settled
                let rubbed = Rect { x: lw / 2 - 12, y: 0, w: 24, h: lh / 2 };
                s.set_pen_mode(false);
                put_back(&mut c, &paper, rubbed);
                s.present(&c, rubbed, RefreshMode::Fast, false);
                s.present(&c, rubbed, RefreshMode::Ui, false);
                shows(&s, gray, &c, &format!("{what}: the erase"));
                // a word whose settle covers the keep-awake's corner just after it flipped it
                let second = write(&mut s, &mut c, TOOL_BALLPOINT, 10, 16.0, lw as f32 - 16.0, lh as f32 * 0.55, true);
                s.last_update = s.last_update.wrapping_sub(5000);
                s.keep_warm();
                assert!(s.warm_flipped.is_some(), "{what}: the keep-awake flipped its pixels");
                let corner = s.to_logical(Rect { x: pw - 2, y: ph - 1, w: 2, h: 1 });
                s.present(&c, rect_union(second, corner), RefreshMode::Ui, false);
                shows(&s, gray, &c, &format!("{what}: the settle over the keep-awake's corner"));
                // a word whose every pen update the queue refused, then an undo of the first word
                // (a Ui while its touches are pending), then its settle
                let mut refuse = |_: &Screen, _: &Canvas, _: Rect| refuse_next(planes);
                refuse_next(planes);
                let late = write_with(&mut s, &mut c, TOOL_BALLPOINT, 11, 16.0, lw as f32 / 2.0, lh as f32 * 0.85, true, None, Some(&mut refuse));
                refuse_times(planes, 0);
                put_back(&mut c, &paper, word);
                s.present(&c, word, RefreshMode::Ui, false);
                records_hold(&s, gray, &c, &format!("{what}: the undo"));
                s.present(&c, late, RefreshMode::Ui, false);
                shows(&s, gray, &c, &format!("{what}: the late word settled"));
                assert!(!s.owed_pen, "{what}: nothing of the pen's still owed");
                drop(s);
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    #[test]
    fn a_pen_update_still_owed_stays_owed_across_a_ui_elsewhere_and_goes_with_its_settle() {
        let lab = Lab { live: Live::Solid, ink: Ink::BinaryNoSecond, ..Lab::default() };
        let (mut s, gray, planes, paper, path) = notes_way_with(lab, 0, false, "owed-across-ui");
        let (lw, lh) = s.logical();
        let mut c = paper.clone();
        let mut refuse = |_: &Screen, _: &Canvas, _: Rect| refuse_next(planes);
        refuse_next(planes);
        let word = write_with(&mut s, &mut c, TOOL_BALLPOINT, 11, 16.0, 120.0, lh as f32 * 0.5, true, None, Some(&mut refuse));
        refuse_times(planes, 0);
        assert!(s.owed_pen);
        // the toolbar changes far from the word, a Ui while the word's touches are pending: only
        // what differs goes, and the pen's update owed outside it stays owed
        let toolbar = Rect { x: lw - 30, y: 4, w: 20, h: 20 };
        assert!(!rect_overlaps(toolbar, word));
        for ly in toolbar.y..toolbar.y + toolbar.h {
            for lx in toolbar.x..toolbar.x + toolbar.w {
                c.px[(ly * c.stride + lx) as usize] = 40;
            }
        }
        s.present(&c, toolbar, RefreshMode::Ui, false);
        records_hold(&s, gray, &c, "the toolbar");
        assert!(s.owed_pen, "the pen's update is still owed");
        s.present(&c, word, RefreshMode::Ui, false);
        shows(&s, gray, &c, "the word settled");
        assert!(!s.owed_pen);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn under_solid_a_shape_snapped_in_a_small_fast_frame_leaves_no_freehand_black() {
        for (rot, invert) in [(0, false), (1, false), (3, true)] {
            let what = format!("rot {rot}, invert {invert}");
            let lab = Lab { live: Live::Solid, ink: Ink::BinaryNoSecond, ..Lab::default() };
            let (mut s, gray, planes, paper, path) = notes_way_with(lab, rot, invert, &format!("snap-{rot}-{invert}"));
            let mut c = paper.clone();
            // the panel's levels of black and paper, as this inversion shows them
            let (black, white) = if invert { (15u8, 0u8) } else { (0, 15) };
            let y0 = 60;
            let wobble = |x: i32| y0 + (x / 5) % 3;
            // a wobbly freehand line, 2 px thick, drawn with the pen mode on in small frames
            s.set_pen_mode(true);
            for x in 20..80 {
                for dy in 0..2 {
                    c.px[((wobble(x) + dy) * c.stride + x) as usize] = 0;
                }
                if x % 4 == 3 {
                    s.present(&c, Rect { x: x - 3, y: y0, w: 4, h: 5 }, RefreshMode::Fast, false);
                }
            }
            let freehand = c.clone();
            let plane = plane_of(gray, &s);
            for x in 20..80 {
                assert_eq!(plane[panel_index(&s, x, wobble(x))], black, "{what}: the freehand at {x} black while drawn");
            }
            records_hold(&s, gray, &c, &format!("{what}: the freehand"));
            // the hold: the core draws the region again without the freehand, and a straight line
            // under it, as one small fast frame (less than an eighth of the panel)
            let region = Rect { x: 18, y: y0 - 2, w: 64, h: 10 };
            put_back(&mut c, &paper, region);
            let snapped = y0 + 6;
            for x in 20..80 {
                c.px[(snapped * c.stride + x) as usize] = 0;
            }
            assert!((region.w * region.h) as i64 * DIRECT_FROM < (s.w * s.h) as i64);
            let requests = took(planes).len();
            s.present(&c, region, RefreshMode::Fast, false);
            assert_eq!(took(planes).len(), requests + 1, "{what}: the preview is the pen's update");
            let plane = plane_of(gray, &s);
            let mut back_to_paper = 0;
            for ly in region.y..region.y + region.h {
                for lx in region.x..region.x + region.w {
                    let (v, was) = (gray_at(&c, lx, ly), gray_at(&freehand, lx, ly));
                    let got = plane[panel_index(&s, lx, ly)];
                    if v == 0 {
                        assert_eq!(got, black, "{what}: the snapped line at {lx},{ly} black");
                    } else if was == 0 && v == 255 {
                        assert_eq!(got, white, "{what}: the freehand at {lx},{ly} left black over paper");
                        back_to_paper += 1;
                    } else if was == 0 {
                        // (over a ruling: dots toward its gray, or not yet, by the core's rule)
                        assert!(got == black || got == white, "{what}: {lx},{ly} is {got}");
                    }
                }
            }
            assert!(back_to_paper > 20, "{what}: {back_to_paper} freehand pixels went back to paper");
            records_hold(&s, gray, &c, &format!("{what}: the hold's preview"));
            // the pen moves on: the freehand back, the line gone
            for ly in region.y..region.y + region.h {
                for lx in region.x..region.x + region.w {
                    c.px[(ly * c.stride + lx) as usize] = gray_at(&freehand, lx, ly);
                }
            }
            s.present(&c, region, RefreshMode::Fast, false);
            let plane = plane_of(gray, &s);
            for x in 20..80 {
                assert_eq!(plane[panel_index(&s, x, wobble(x))], black, "{what}: the freehand at {x} black again");
                if gray_at(&c, x, snapped) == 255 {
                    assert_eq!(plane[panel_index(&s, x, snapped)], white, "{what}: the line at {x} gone");
                }
            }
            records_hold(&s, gray, &c, &format!("{what}: moved on"));
            // the hold once more, kept: the pen lifts, and the settle sends only the box of what
            // differs from the panel (the rulings the freehand crossed), or nothing
            put_back(&mut c, &paper, region);
            for x in 20..80 {
                c.px[(snapped * c.stride + x) as usize] = 0;
            }
            s.present(&c, region, RefreshMode::Fast, false);
            s.set_pen_mode(false);
            let live = plane_of(gray, &s);
            let grays = took(gray).len();
            let settle = rect_union(region, Rect { x: 20, y: y0, w: 60, h: 4 });
            s.present(&c, settle, RefreshMode::Ui, false);
            let after = plane_of(gray, &s);
            let changed = box_of_change(&s, &live, &after);
            if rect_is_empty(changed) {
                assert_eq!(took(gray).len(), grays, "{what}: nothing differs, nothing sent");
            } else {
                assert_eq!(took(gray).len(), grays + 1, "{what}: one gray update");
                assert_eq!(*took(gray).last().unwrap(), (8 + changed.x, 4 + changed.y, 8 + changed.x + changed.w, 4 + changed.y + changed.h, 7), "{what}: only the box of what differs");
            }
            shows(&s, gray, &c, &format!("{what}: the snapped line settled"));
            drop(s);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn live_inks_flags_go_with_the_pens_updates_only() {
        for live in [Live::FastBinary, Live::Solid] {
            let lab = Lab { live, live_flags: 5, ..Lab::default() };
            let (mut s, _gray, planes, paper, path) = notes_way_with(lab, 0, false, &format!("flags-{live:?}"));
            let (lw, lh) = s.logical();
            let mut c = paper.clone();
            let before = took(planes).len();
            write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
            let pens = took_flags(planes)[before..].to_vec();
            assert!(!pens.is_empty() && pens.iter().all(|f| *f == 5), "{live:?}: the pen's in flags 5: {pens:?}");
            // the lasso's drag, the keyboard's strip: fast updates with no pen mode, in flags 1
            let strip = Rect { x: 10, y: lh - 20, w: 60, h: 12 };
            for ly in strip.y..strip.y + strip.h {
                for lx in strip.x..strip.x + strip.w {
                    c.px[(ly * c.stride + lx) as usize] = 0;
                }
            }
            s.present(&c, strip, RefreshMode::Fast, false);
            assert_eq!(*took_flags(planes).last().unwrap(), DIRECT_FLAGS, "{live:?}: not the pen's: flags 1");
            drop(s);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn a_settle_of_half_the_panel_that_sends_a_small_box_brings_no_flash() {
        let lab = Lab { live: Live::Solid, ink: Ink::BinaryNoSecond, ..Lab::default() };
        let (mut s, gray, _planes, paper, path) = notes_way_with(lab, 0, false, "half-small-box");
        let (lw, lh) = s.logical();
        let mut c = paper.clone();
        let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
        // a settle of three quarters of the panel (the word, and a pixel far from it that the core
        // changed meanwhile): only that pixel differs, and a pixel is no reason for a flash
        let big = Rect { x: 0, y: 0, w: lw, h: lh * 3 / 4 };
        assert!(rect_contains_rect(big, word) && big.w * big.h * 2 >= lw * lh);
        c.px[((lh / 2 + 20) * c.stride + 4) as usize] = 0;
        let grays = took(gray).len();
        let said = s.present(&c, big, RefreshMode::Ui, false);
        assert_eq!(took(gray).len(), grays + 1);
        let sent = *took(gray).last().unwrap();
        assert_eq!((sent.2 - sent.0, sent.3 - sent.1), (1, 1), "only the pixel: {sent:?}");
        assert!(matches!(said, Word::None), "no flash for a pixel");
        shows(&s, gray, &c, "the small box");
        // a settle of the same rect whose box is half the panel or more still brings its flash
        let word2 = write(&mut s, &mut c, TOOL_BALLPOINT, 8, 16.0, lw as f32 - 16.0, lh as f32 * 0.6, true);
        assert!(rect_contains_rect(big, word2));
        for ly in big.y..big.y + big.h {
            for lx in big.x..big.x + big.w {
                if lx < 6 || lx >= lw - 6 {
                    c.px[(ly * c.stride + lx) as usize] = 128;
                }
            }
        }
        let said = s.present(&c, big, RefreshMode::Ui, false);
        assert!(matches!(said, Word::Flash), "a box of three quarters of the panel: the flash");
        shows(&s, gray, &c, "the large box");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn solid_lighter_moves_only_toward_paper_and_keeps_the_new_grays_average() {
        for y in 0..8 {
            for x in 0..8 {
                for shown in [0u8, 40, 128, 200, 254, 255] {
                    for v in 0..=255u8 {
                        let lighter = solid_lighter(v, shown, x, y);
                        if v <= shown {
                            assert!(!lighter, "{v} over {shown} at {x},{y}: not lighter, nothing");
                        }
                        if v == 255 && shown < 255 {
                            assert!(lighter, "paper over {shown} at {x},{y}: paper");
                        }
                    }
                }
            }
        }
        // from black, the share of an 8x8 block that goes to paper is the new gray's
        for v in [64u8, 128, 192] {
            let n = (0..64).filter(|i| solid_lighter(v, 0, i % 8, i / 8)).count() as i32;
            assert!((n - v as i32 * 64 / 255).abs() <= 1, "{v}: {n} of 64");
        }
    }

    #[test]
    fn under_solid_a_faint_mark_taken_back_draws_nothing() {
        let lab = Lab { live: Live::Solid, ..Lab::default() };
        let (mut s, gray, _planes, paper, path) = notes_way_with(lab, 0, false, "faint-back");
        let mut c = paper.clone();
        let mark = Rect { x: 40, y: 40, w: 24, h: 24 };
        let page = plane_of(gray, &s);
        s.set_pen_mode(true);
        // darker by less than a 16th (not Solid's black), then a little lighter again (still not
        // paper): neither frame draws anything, no dot on the paper
        for v in [250u8, 253] {
            for ly in mark.y..mark.y + mark.h {
                for lx in mark.x..mark.x + mark.w {
                    if gray_at(&paper, lx, ly) == 255 {
                        c.px[(ly * c.stride + lx) as usize] = v;
                    }
                }
            }
            s.present(&c, mark, RefreshMode::Fast, false);
            assert_eq!(plane_of(gray, &s), page, "the faint mark at {v} drew something");
            records_hold(&s, gray, &c, &format!("the faint mark at {v}"));
        }
        s.set_pen_mode(false);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }
}
