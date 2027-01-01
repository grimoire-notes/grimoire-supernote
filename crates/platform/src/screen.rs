//! The display half: the core's 8-bit gray screen onto the panel.
//!
//! With the driver (the fast path): two sessions over the app's rectangle of the panel, one for
//! gray region updates and one for the fast black and white ones. The core's refresh modes map as
//!
//! | the core asks | the panel gets |
//! |---|---|
//! | Fast (live ink) | a fast binary update: the pixels the pen changed, by the core's rule where the record of the panel holds (`ink_rows`), or the rect in black and white dots (an ordered dither) |
//! | Ui | a gray update of the rect; a flash after it when it is half the panel or more, unless nobody asked for it (note 5) |
//! | Clean | a gray update of the rect, then a flash (note 5) |
//! | Full | a gray update of the whole screen, then a flash (note 5) |
//!
//! The display lab (lab.rs, the shell's "Grimoire Lab" screen) switches these at run time: live
//! ink by the core's rule (the default since 0.33), as dots, or by the rule left of the middle
//! (split), and the flags of its requests (1, or the notes app's 5); a region update of the
//! refreshed area in a mode of the owner's (`region_clean`, the default since 0.31), the firmware's
//! flash, or both; and a tone curve on the grays a gray update stages (`Lut`). Modes that change
//! the driver's state, and the ones the driver refused in probe 0.9 (0, 22, 23), are never sent
//! (`lab_update`). How the pens' strokes are drawn (Smooth, or Solid: black, hard edged) is the
//! core's own Ink edges setting since 0.33; the Lab's Ink (crisp.rs) and live ink Solid's own
//! threshold, the port's tries at that in 0.31 and 0.32, are gone.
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
//! Turned: the core draws a logical screen (the window's size, or its sides swapped when the tablet
//! is held sideways) and names rects on it. The panel, the driver's sessions, the shared screen
//! and the shell's window stay put: `stage` turns the pixels as it copies them, and everything
//! past it is in the panel's own pixels, which are the driver buffer's. Where the driver scans the
//! panel sideways under the upright window (the Nomad: `place`, `SCAN_TURN`), the panel is that
//! buffer and the window is it turned a quarter, so the core's screen is the panel turned by how
//! the tablet is held and that quarter together (`turn`). The shared screen is in the panel's
//! pixels too: the shell turns it the same quarter when it paints its layer (lib.rs says which at
//! ready). The pen's place comes in the window's pixels (pens.rs), so input knows nothing of this.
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
//! is the display lab's live ink (`by_rule_until`): across the whole logical screen by default
//! (live ink Solid until 0.32, without its own threshold now: the core's Solid strokes, Ink edges,
//! reach the plane as the black the rule makes of them, and nothing they leave unchanged moves),
//! nowhere for the dots (every pen update dithered whole, as on port main), the left half for the
//! split (the test builds 0.26 to 0.28, to be judged beside the right half's old way; the owner saw
//! no difference, 2026-11-26). Live ink in gray (mode 12, the 0.30 Lab) is gone: the driver refused
//! it with ENOMEM at every pen update. A pen update the driver's queue refused goes out with the
//! next one (`owed_pen`): never the gray way, for that would put a gray update into a stroke still
//! being drawn. Joined to the next where the two are near each other (`owed_near`); one far from
//! it is not (the core's live symmetry, 2.4, presents each mirrored copy's box on its own, in the
//! page's other quarters, every 12 ms or so): joined, the two would make one rect spanning the page
//! between them, which goes the large frame's way, dithered whole with the record forgotten. Such a
//! box stays owed as a box of its own (`owe_pen`, at most OWED_APART beside the first) and goes on
//! its own just after the next fast update the queue takes, which goes first (`send_apart`).
//!
//! The settle (0.33). With Ink edges at Solid the core's settle after writing asks which part of
//! its rect the panel shows at another level than its screen holds now (its display_settle_area:
//! lib.rs, `settle_with`), and refreshes only that in grays, or nothing. The record answers it
//! (`settle_strip`): each pixel's level as a gray update would stage it now, inverted and toned,
//! against the level the record says the panel shows (`lut(image) >> 4`), lighter pixels as well
//! as darker, padded by the core's margin; with what the driver's queue still owes (an update
//! written into the plane and the record before the driver said no). A solid stroke drawn by the
//! rule is on the panel as the screen has it, so its settle sends nothing, and a long burst's
//! settle sends the part that differs, not half the panel and its flash. The answer is the whole
//! rect wherever the record may not be what the panel shows: no record kept, no shared screen,
//! the record not known (the start, a turn, inversion, a sleep or a wake, the system's drawing, a
//! large fast frame, a tone change, a region clean in a mode probe 0.9 did not see keep the
//! grays: lab.rs, `keeps_grays`), a refusal since a settle last found it known (said apart, as
//! "a refresh failed"), or anything the scan reads changed between two of its strips
//! (`SettleStamp`). The pixels it found the same go into the shared screen as the screen holds
//! them (`settle_adopt`), and a quiet answer ends the pen mode's tail. The counts go into the log
//! at most every 30 s after a gray update, at a sleep and at the end, with the Ink edges in force
//! (as the display lab's line has them).
//!
//! Without the driver (an unknown layout, a firmware that refuses): the shell draws. Either way
//! each present copies its rect into the screen both processes share (except while the panel is
//! away: note 8), because the shell repaints from it when the system redraws around something of
//! its own (its toolbar), and the platform repaints from it when that is gone.

use crate::lab::{self, Lab, Live, Lut};
use fasteink_sys::{Mode, Planes, Presented, Session};
use grimoire::prelude::*;
use grimoire::util::qlog_str;
use std::sync::atomic::{fence, AtomicU32, Ordering::Relaxed, Ordering::Release};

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
    /// when the last whole gray picture went out (now_ms): `Screen::known_since`
    learned_at: u32,
    /// what took that away last, how many pen updates were dithered whole for want of it since
    /// (where the rule would have been used), and how many times the log heard of that
    lost_to: &'static str,
    whole_since: u32,
    told: u32,
    /// how many updates the driver refused, or that were let go unsent, since the display opened:
    /// the settle tells "a refresh failed" from "no frame known" by it (`Screen::settle_begin`)
    refusals: u32,
    /// bumped at every write of the record and every change of `known`: the settle's stamp
    /// (`SettleStamp`) sees by it that the record moved between two of its strips
    epoch: u32,
}

impl Shadow {
    /// The record was written (or what it is worth changed): the settle's stamp moves.
    fn wrote(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }
    /// The panel may show something other than the record now (`why`, for the log).
    fn forget(&mut self, why: &'static str) {
        self.wrote();
        if self.known {
            self.known = false;
            self.lost_to = why;
        }
    }
    /// As `forget`, for an update the driver refused or that was let go unsent: until a whole gray
    /// picture the settle says "a refresh failed" (the core's SettleWhole::RefreshFailed).
    fn forget_refused(&mut self, why: &'static str) {
        self.refusals = self.refusals.wrapping_add(1);
        self.forget(why);
    }
    /// A whole gray picture went out: the record holds for the whole panel. Written down when pen
    /// updates were dithered whole for want of it (the first few times), since a judgment of the
    /// rule by eye needs to know when it was not used: the system's side menu is enough. (Through
    /// ink1 any touch of the side strip was, a resting hand's too: "lost to the system's drawing",
    /// with thousands of pen updates dithered whole, dozens of times a run.)
    fn learn(&mut self) {
        self.wrote();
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
        self.learned_at = now_ms();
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
/// How long after a turn's first whole picture the core's whole pictures want no clean of their own
/// (ms): its repeat of the turned screen comes within a second or two (the turns of 2026-11-28).
const TURN_QUIET_MS: u32 = 2500;
/// How long after a turn's first whole picture its clean is due (ms): past the system's redraw of
/// the shell's layer, which begins within a tenth of a second of that picture and takes a few.
const TURN_CLEAN_MS: u32 = 600;

/// What `ink_rows` leaves in its output for a pixel it did not move: a fast frame's pixels are only
/// ever 0 and 255.
const KEPT: u8 = 1;

/// How many of the pen's updates by the core's rule are written down with what they took, to hold
/// against the fast session's way they replace.
const PEN_TIMED: u32 = 20;

/// The settle's counts go into the log at most this often (ms), after a gray update, as the core's
/// own devices write theirs beside their refresh counts (display_fbink.rs, send_refresh).
const SETTLES_TOLD_EVERY_MS: u32 = 30_000;
/// How many times the log hears of a settle that met an update the driver's queue had not taken.
const SETTLE_OWED_TOLD: u32 = 10;

/// The panel rows a region clean stages between two looks at the shell's records (`region_clean_with`):
/// the settle's strip (display.rs, SETTLE_STRIP_ROWS). The whole panel took 84 to 112 ms to stage on
/// the Manta (2026-12-07), so a strip of its 1920 columns is 2 to 3 ms: about as often as the pen's
/// samples come (482 Hz).
pub(crate) const CLEAN_STRIP_ROWS: i32 = SETTLE_STRIP_ROWS;

/// What the settle's scan reads of the screen's state (`Screen::settle_stamp`), taken as it begins
/// and compared again at every strip and at its end, each under a hold of its own with the pump
/// between them (lib.rs, `settle_with`). The pump only reads the shell's pipe, and the news it
/// reads reaches the screen at the next hold (lib.rs, `panel_news`), where a forget moves `epoch`;
/// were anything here to differ all the same, the rows scanned before were another record's, and
/// the answer is the whole rect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SettleStamp {
    open: bool,
    driver: bool,
    shared: bool,
    rot: i32,
    invert: bool,
    tone: lab::Tone,
    panel: (i32, i32),
    image: usize,
    known: bool,
    epoch: u32,
    owed_gray: Rect,
    owed_fast: Rect,
    owed_pen: bool,
    owed_apart: OwedApart,
}

/// How many boxes of the pen's owed damage are kept apart beside `owed_fast` (`owe_pen`): the
/// core's live symmetry presents at most four places at once (the pen's and three copies': lasso.rs
/// `symmetry_turns`), and the rest is room for another fast update at a place of its own (a lasso's,
/// a keyboard's strip) before two far boxes have to become one.
const OWED_APART: usize = 7;
/// Two boxes of the pen's owed damage this close (px of the panel, either way; 2.7 mm at 300 dpi)
/// go out as one rect: the frames of one stroke, which touch or overlap. Farther apart they stay
/// boxes of their own, so a refused box and the next update at another place never become one
/// rect spanning the page between them.
const OWED_NEAR_PX: i32 = 32;

/// More boxes of the pen's owed damage (`Screen::owed_apart`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct OwedApart {
    b: [Rect; OWED_APART],
    n: usize,
}

/// Whether two boxes of the pen's damage are near enough to go out as one rect (`OWED_NEAR_PX`).
fn owed_near(a: Rect, b: Rect) -> bool {
    let gx = a.x.max(b.x) - (a.x + a.w).min(b.x + b.w);
    let gy = a.y.max(b.y) - (a.y + a.h).min(b.y + b.h);
    gx <= OWED_NEAR_PX && gy <= OWED_NEAR_PX
}

/// A settle's scan as `Screen::settle_begin` sets it up: the rect it scans (the core's r on the
/// logical screen), the state it reads, and each gray's level as a gray update would stage it now
/// (the tone's: `lut(v) >> 4`).
pub(crate) struct SettleScan {
    pub(crate) c: Rect,
    pub(crate) stamp: SettleStamp,
    lvl: [u8; 256],
}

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

/// How a driver that scans the panel sideways sits under the upright window: the window is its
/// buffer turned this many quarters clockwise. The Nomad's firmware turns its 1872x1404 buffer
/// by hwrota=270 onto the 1404x1872 screen: the screen's (x, y) is the buffer's (y, 1403 - x)
/// (third_party/fasteink/DEVICES.md, observed 2026-10-05), which is `to_fb`'s quarter turn.
/// Its digitizer reports the pen's lean in the buffer's frame too (MonoPaint's Device.java,
/// landscapeTilt, checked by hand on a Nomad in all four turns, 2026-10-06), so pens.rs turns the
/// lean by the same quarter (`Pens::base`). The pen's place comes upright from the system.
pub(crate) const SCAN_TURN: i32 = 1;

/// Where the window's rectangle (the shell's view, in the screen's upright pixels) is on a driver
/// buffer of `buffer` (its width and height in its own scan order), and the quarters the window is
/// that rectangle turned (`Screen::base`). A buffer that is landscape under a portrait window is
/// scanned sideways (`SCAN_TURN`); any other is taken as the screen's own, as the Manta's is. The
/// turned rectangle is the core's `to_fb` of the window's, the buffer's height being the screen's
/// width. Whether it fits the buffer is the sessions' to check.
pub(crate) fn place(window: Rect, buffer: (i32, i32)) -> (Rect, i32) {
    let (bw, bh) = buffer;
    if bw > bh && window.h > window.w {
        (Rect { x: window.y, y: bh - (window.x + window.w), w: window.h, h: window.w }, SCAN_TURN)
    } else {
        (window, 0)
    }
}

/// The screen both processes map: one byte a pixel, row after row, as ink (255 black, 0 white),
/// which is what the shell's layer draws with. Behind the pixels, at `count_at`, is a counter of the
/// writes: the shell looks at it before every frame Android draws of its window, and takes the
/// pixels again when it has moved since it last did (LayerFrames.kt). Nothing can write a pixel and
/// not move it (`write`), so the shell never takes an old picture for the newest. Through 2.4.0-beta.1
/// the shell went by a word instead ("changed"), said at most every 150 ms, and a change just after one
/// went unsaid.
pub(crate) struct Shared {
    at: *mut u8,
    len: usize,
}

/// Where the counter lies behind `len` pixels: the next multiple of 64, which LayerFrames.kt works
/// out too (`countAt`). It is a u32 in the machine's own order.
pub(crate) const fn count_at(len: usize) -> usize {
    len.div_ceil(64) * 64
}
const COUNT_BYTES: usize = 4;

/// The shared screen's pixels while they are written. The counter is odd for as long as this lives
/// and even again after it, two on: a reader that finds it odd, or moved when it is done, has read
/// into a write and does not take what it has for the newest picture.
pub(crate) struct Writing<'a> {
    ink: &'a mut [u8],
    count: &'a AtomicU32,
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        // (the pixels before it: Release)
        self.count.store(self.count.load(Relaxed).wrapping_add(1), Release);
    }
}

impl std::ops::Deref for Writing<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.ink
    }
}

impl std::ops::DerefMut for Writing<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        self.ink
    }
}

impl Shared {
    pub(crate) fn open(path: &str, len: usize) -> Result<Shared, String> {
        let c = std::ffi::CString::new(path).map_err(|_| "the screen file's name holds a NUL".to_string())?;
        // (the shell keeps its own mapping while the display is opened again, so the file is never
        // made shorter and the counter goes on from where it was)
        let bytes = count_at(len) + COUNT_BYTES;
        // SAFETY: open reads the NUL-terminated path; ftruncate and mmap act on the descriptor it
        // returned, checked first; the mapping is shared and outlives the descriptor.
        unsafe {
            let fd = libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC, 0o600);
            if fd < 0 {
                return Err(format!("open {path}: {}", std::io::Error::last_os_error()));
            }
            if libc::ftruncate(fd, bytes as libc::off_t) != 0 {
                let e = std::io::Error::last_os_error();
                libc::close(fd);
                return Err(format!("size {path}: {e}"));
            }
            let at = libc::mmap(std::ptr::null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
            let e = std::io::Error::last_os_error();
            libc::close(fd);
            if at == libc::MAP_FAILED {
                return Err(format!("map {path}: {e}"));
            }
            Ok(Shared { at: at as *mut u8, len })
        }
    }

    /// The pixels, to read.
    fn bytes(&self) -> &[u8] {
        // SAFETY: at points at len mapped bytes for as long as self lives, and only this thread
        // writes them, through `write`, which borrows self for as long as it does.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }

    /// The pixels, to write: the only way to, and counted.
    fn write(&mut self) -> Writing<'_> {
        // SAFETY: as in `bytes`; the counter lies past the pixels, in the same mapping, at a
        // multiple of 64 from its start, which is a page's. (The shell reads both; a torn read of
        // the pixels there shows for one frame at most.)
        let (ink, count) = unsafe { (std::slice::from_raw_parts_mut(self.at, self.len), &*(self.at.add(count_at(self.len)) as *const AtomicU32)) };
        // (| 1: a program that ended in the middle of a write left it odd)
        count.store(count.load(Relaxed) | 1, Relaxed);
        // (the odd count before the pixels)
        fence(Release);
        Writing { ink, count }
    }

    /// The counter as the shell reads it.
    #[cfg(test)]
    fn count(&self) -> u32 {
        // SAFETY: as in `write`.
        unsafe { (*(self.at.add(count_at(self.len)) as *const AtomicU32)).load(std::sync::atomic::Ordering::Acquire) }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the mapping made in open, unmapped once.
        unsafe { libc::munmap(self.at as *mut libc::c_void, count_at(self.len) + COUNT_BYTES) };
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
    /// how the tablet is held: the core's logical screen is the window turned this many quarters
    /// clockwise (and the panel `turn` quarters)
    rot: i32,
    /// the window (the shell's view, upright) is the panel turned this many quarters clockwise:
    /// `SCAN_TURN` where the driver scans the panel sideways under an upright window (the Nomad's
    /// 1872x1404 buffer under its 1404x1872 screen), 0 where the two match (`place`)
    base: i32,
    /// what the driver's answer says of the panel, whether or not the driver draws: `SCAN_TURN`
    /// for a buffer scanned sideways (the pen's lean comes in its frame: pens.rs), else 0
    scan: i32,
    /// the window's rectangle as the shell gave it (`x`, `y`, `w` and `h` before the first `open`,
    /// in the window's upright pixels), kept for every later `open` to place again
    window: Option<Rect>,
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
    /// more of the pen's damage owed, each box far from `owed_fast` and the others (only with
    /// `owed_pen`): the boxes of updates made at other places in one burst, as the core's live
    /// symmetry presents the copies' boxes in the page's other quarters (`owe_pen`)
    owed_apart: OwedApart,
    /// owed boxes of the pen's sent on their own after the update that came next (`send_apart`),
    /// for the log
    apart_sent: u32,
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
    /// a turn whose first whole gray picture has not gone out yet (`relayer_due`), and one whose
    /// picture just went out (`relayer_now`, which lib.rs takes and tells the shell: the system's
    /// copy of the shell's window still holds the picture before the turn, and the panel's own
    /// redraws and flashes bring that copy's lines back as an afterimage until it is redrawn)
    relayer_due: bool,
    pub(crate) relayer_now: bool,
    /// until when (now_ms) a whole gray picture wants no clean of its own: the turn's, whose clean
    /// is the system's redraw of the shell's layer with that picture (the only one that clears the
    /// old layout's afterimage, as the owner's tests of 2026-11-28 showed), and the core's repeat of
    /// it in the moments after (TURN_QUIET_MS)
    turn_quiet_until: u32,
    /// when (now_ms) a turn's clean is due: the core's cleaning (the display lab's, a region clean
    /// by default) after the system's redraw of the shell's layer, so the panel is left in the
    /// core's tones, without the traces a plain repaint over the system's leaves (0 none)
    turn_clean_at: u32,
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
    /// the core's pen mode was on until just now: the next present is still the stroke's (the core
    /// flushes a stroke's last frame after the lift that turns the pen mode off)
    pen_tail: bool,
    /// what the settles answered (quiet, part, whole by reason), and when their line was last
    /// written (now_ms, 0 for never): `settles_told`
    settles: SettleCounts,
    settles_told_at: u32,
    /// `Shadow::refusals` when a settle last found the record known (the core's g_settle_fail)
    settle_refusals: u32,
    /// how many times the log heard of a settle that met an update still owed
    settle_owed_told: u32,
    /// the core's Ink edges as the display lab's last line named it (`lab_said`)
    lab_ink: Option<InkEdges>,
}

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
    /// stopped before the driver's call, staged whole or in part (`region_clean_with`): the area is
    /// kept, and the record is not trusted, as for Busy
    Stopped,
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
        // Where the window is on the driver's buffer, and turned how (`place`). Without the
        // driver's answer it stays the window's own pixels: the shell draws then, from the shared
        // screen as the window has it. (The gray session's refusal below says why.)
        let window = *self.window.get_or_insert(Rect { x: self.x, y: self.y, w: self.w, h: self.h });
        let (panel, scan) = match fasteink_sys::buffer_size(&self.firmware) {
            Ok(buffer) => {
                let (panel, scan) = place(window, buffer);
                if scan != 0 {
                    qlog_str(&format!(
                        "display: the driver scans the panel sideways ({}x{} under a {}x{} window): the window is its {}x{} at ({},{}), turned {scan} quarter",
                        buffer.0, buffer.1, window.w, window.h, panel.w, panel.h, panel.x, panel.y
                    ));
                }
                (panel, scan)
            }
            Err(e) => {
                qlog_str(&format!("display: the driver's buffer is not known ({e}): the window's own pixels"));
                (window, 0)
            }
        };
        (self.x, self.y, self.w, self.h, self.base, self.scan) = (panel.x, panel.y, panel.w, panel.h, scan, scan);
        let n = self.w as usize * self.h as usize;
        self.rgba = vec![255u8; n * 4];
        self.shared = None;
        if let Some(path) = self.screen_file.clone() {
            match Shared::open(&path, n) {
                Ok(mut s) => {
                    s.write().fill(0);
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
        if self.gray.is_none() && self.base != 0 {
            // (the shell draws, in the window's own pixels: the shared screen is the window's again,
            // of the same size)
            (self.x, self.y, self.w, self.h, self.base) = (window.x, window.y, window.w, window.h, 0);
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
            "display: {}x{} at ({},{}) of the panel{}, {}",
            self.w,
            self.h,
            self.x,
            self.y,
            if self.base != 0 { " (the window turned onto it)" } else { "" },
            match (self.gray.is_some(), self.fast.is_some()) {
                (true, true) => "through the driver (gray and fast)",
                (true, false) => "through the driver (gray only)",
                _ => "through the shell (no driver)",
            }
        ));
        self.open = true;
        self.rot = 0;
        self.owed_fast_none();
        self.owed_gray = RECT_EMPTY;
        self.large_at = 0;
        self.free_told_at = 0;
        // (the sessions were seeded with white; the panel shows whatever was there)
        self.gray_stale = Rect { x: 0, y: 0, w: self.w, h: self.h };
        // (the core's screen is the window's, upright)
        (*w, *h) = self.logical();
        *dpi = self.dpi;
        0
    }

    pub(crate) fn close(&mut self) {
        self.strokes_told();
        self.settles_told();
        self.gray = None;
        self.fast = None;
        self.planes = None;
        self.shared = None;
        self.open = false;
    }

    /// The logical screen's size: the panel's, sides swapped when held sideways.
    fn logical(&self) -> (i32, i32) {
        if self.turn() & 1 != 0 {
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
            self.relayer_due = true;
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

    /// The quarters the panel is turned from the core's logical screen: how it is held, and how
    /// the driver scans the panel under the window (`base`).
    fn turn(&self) -> i32 {
        (self.rot + self.base) & 3
    }

    /// How the shared screen sits under the shell's window: the window is it turned this many
    /// quarters clockwise (`base`). The shell paints its layer that way (lib.rs says it at ready).
    pub(crate) fn layer_turn(&self) -> i32 {
        self.base
    }

    /// What the driver's answer said of the panel (`scan`): the quarter the pen's lean is turned by.
    pub(crate) fn scan_turn(&self) -> i32 {
        self.scan
    }

    /// How long until a turn's clean is due (`turn_clean_at`): 0 when it is, None when none is.
    pub(crate) fn turn_clean_wait(&self, now: u32) -> Option<u32> {
        (self.turn_clean_at != 0).then(|| (self.turn_clean_at.wrapping_sub(now) as i32).max(0) as u32)
    }

    /// The turn's clean was asked for, or is not needed any more (one was asked for meanwhile).
    pub(crate) fn turn_clean_take(&mut self) {
        self.turn_clean_at = 0;
    }

    /// A turn's clean due now (lib.rs's tests of the poll).
    #[cfg(test)]
    pub(crate) fn turn_clean_due_now(&mut self) {
        self.turn_clean_at = now_ms().wrapping_sub(1).max(1);
    }

    /// A whole picture just after a turn (`turn_quiet_until`): its clean is the system's redraw of
    /// the shell's layer, not one of the core's.
    fn turn_quiet(&self, r: Rect) -> bool {
        self.turn_quiet_until != 0
            && r.w == self.w
            && r.h == self.h
            && (self.turn_quiet_until.wrapping_sub(now_ms()) as i32) > 0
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
        match self.turn() {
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
        }
        self.invert = on;
    }
    /// The system may have drawn anywhere (the app was away, something of the system's is over
    /// it: lib.rs, panel_news): the next gray updates are forced, whatever the gray session
    /// remembers sending. Not for the side strip's keys, which a resting hand sends too.
    pub(crate) fn stale_all(&mut self) {
        self.stale("something of the system's over the app");
    }
    /// Android drew the shell's window by itself (redrawn.rs): the panel holds that picture, whose
    /// grays are the system's, whatever was sent before it.
    pub(crate) fn redrawn(&mut self) {
        self.stale("Android's own drawing of the app's window");
    }
    fn stale(&mut self, why: &'static str) {
        self.gray_stale = Rect { x: 0, y: 0, w: self.w, h: self.h };
        // Nor is what the panel shows known any more: the pen's updates are dithered whole until
        // the next whole gray picture. (A pen update still owed stays owed: it goes with the next
        // one, dithered whole then, from the core's screen.)
        self.shadow.forget(why);
        // The system writes the driver's planes too: a large fast frame still owed is no longer
        // what its plane holds.
        self.owed_direct_to_gray();
    }
    /// When the last whole gray picture went out (now_ms), if the panel has shown what it was told
    /// ever since; None from the moment anything else may have drawn there.
    pub(crate) fn known_since(&self) -> Option<u32> {
        self.shadow.known.then_some(self.shadow.learned_at)
    }
    /// The large fast frame still owed is not asked for again from the plane: it goes out the gray
    /// way, from the shared screen, which holds the newest picture (fast frames' included). (Without
    /// that screen an owed gray is let go, as any is.)
    fn owed_direct_to_gray(&mut self) {
        if std::mem::take(&mut self.owed_direct) {
            self.owed_gray = rect_union(self.owed_gray, std::mem::replace(&mut self.owed_fast, RECT_EMPTY));
        }
    }

    /// Nothing fast is owed: no large frame, none of the pen's damage.
    fn owed_fast_none(&mut self) {
        self.owed_fast = RECT_EMPTY;
        self.owed_direct = false;
        self.owed_pen = false;
        self.owed_apart = OwedApart::default();
    }
    /// Every box of the pen's owed damage (`owed_fast` and those apart), taken off the books, and
    /// how many there are. (None while a large frame is what is owed.)
    fn take_owed_pen(&mut self) -> ([Rect; OWED_APART + 1], usize) {
        let mut boxes = [RECT_EMPTY; OWED_APART + 1];
        let mut n = 0;
        if self.owed_pen {
            for b in std::iter::once(self.owed_fast).chain(self.owed_apart.b[..self.owed_apart.n].iter().copied()) {
                if !rect_is_empty(b) {
                    boxes[n] = b;
                    n += 1;
                }
            }
            self.owed_fast_none();
        }
        (boxes, n)
    }
    /// A box of the pen's damage the driver's queue did not take: owed with the rest of the pen's.
    /// It joins every owed box near it (`owed_near`), unless that would make a rect a large frame's
    /// (`large_frame`) that neither was; else it is a box of its own. With no room for one more, the
    /// two boxes whose rect together is smallest become one. The first is `owed_fast`, the others
    /// `owed_apart`. (A large frame owed stays what is owed: the pen's damage then goes with it, as
    /// `present` joins it to the next fast update.)
    fn owe_pen(&mut self, r: Rect) {
        if rect_is_empty(r) {
            return;
        }
        if self.owed_direct {
            self.owed_fast = rect_union(self.owed_fast, r);
            return;
        }
        let (owed, mut n) = self.take_owed_pen();
        // (room for r too, before two become one)
        let mut boxes = [RECT_EMPTY; OWED_APART + 2];
        boxes[..n].copy_from_slice(&owed[..n]);
        let mut r = r;
        // (a box joined can bring another near: again until none joins)
        loop {
            let mut joined = false;
            let mut i = 0;
            while i < n {
                let u = rect_union(r, boxes[i]);
                if owed_near(r, boxes[i]) && (!self.large_frame(u) || self.large_frame(r) || self.large_frame(boxes[i])) {
                    r = u;
                    boxes[i] = boxes[n - 1];
                    n -= 1;
                    joined = true;
                } else {
                    i += 1;
                }
            }
            if !joined {
                break;
            }
        }
        boxes[n] = r;
        n += 1;
        while n > OWED_APART + 1 {
            let area = |q: Rect| q.w as i64 * q.h as i64;
            let mut best = (0, 1, i64::MAX);
            for i in 0..n {
                for j in i + 1..n {
                    let a = area(rect_union(boxes[i], boxes[j]));
                    if a < best.2 {
                        best = (i, j, a);
                    }
                }
            }
            let (i, j, _) = best;
            boxes[i] = rect_union(boxes[i], boxes[j]);
            boxes[j] = boxes[n - 1];
            n -= 1;
        }
        self.owed_fast = boxes[0];
        self.owed_pen = true;
        self.owed_apart = OwedApart::default();
        for &b in &boxes[1..n] {
            self.owed_apart.b[self.owed_apart.n] = b;
            self.owed_apart.n += 1;
        }
    }
    /// Whether a fast update of panel rect r is written as a large frame (`present`'s `direct`):
    /// DIRECT_FROM's share of the panel or more.
    fn large_frame(&self, r: Rect) -> bool {
        r.w as i64 * r.h as i64 * DIRECT_FROM >= self.w as i64 * self.h as i64
    }
    /// The pen's owed boxes kept apart from the fast update that just went (`present`), each on its
    /// own after it, the way the pen's own updates go: by the core's rule where it can be had
    /// (`ink_by_rule`: the box's changed pixels into the plane, where the refused update's are
    /// already, and the request in `flags`), else through the fast session, staged again from the
    /// core's screen. Never the gray way and never a large frame. One the driver's queue refuses
    /// again stays owed; one it refuses outright is shown the gray way, as `present` shows a
    /// refused fast update.
    fn send_apart(&mut self, screen: &Canvas, apart: &[Rect], flags: u8) {
        let ink = self.ink_by_rule();
        for &b in apart {
            let mut b = b;
            // (the keep-awake's two pixels go back together, as in `present`)
            if self.warm_flipped.is_some() {
                let corner = Rect { x: self.w - 2, y: self.h - 1, w: 2, h: 1 };
                if !rect_is_empty(rect_intersect(b, corner)) {
                    b = rect_union(b, corner);
                }
            }
            let put_back = self.warm_covered(b);
            self.gray_stale = rect_union(self.gray_stale, b);
            let (left, top, right, bottom) = (b.x, b.y, b.x + b.w, b.y + b.h);
            let result = if ink {
                self.ink_rows(screen, b);
                if put_back {
                    self.warm_plane_back();
                }
                let (x, y) = (self.x, self.y);
                let planes = self.planes.as_mut().unwrap();
                let index = planes.binary_plane;
                match planes.update(left + x, top + y, right + x, bottom + y, index, DIRECT_MODE, flags) {
                    Ok(true) => Ok(Presented::Sent),
                    Ok(false) => Ok(Presented::Busy),
                    Err(e) => Err(e),
                }
            } else {
                self.stage(screen, b, true);
                self.fast.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, true)
            };
            match result {
                Ok(Presented::Sent | Presented::Unchanged) => {
                    self.presents += 1;
                    self.took_update(KIND_INK);
                    self.apart_sent += 1;
                    let n = self.apart_sent;
                    if n <= 5 || n.is_multiple_of(100) {
                        qlog_str(&format!(
                            "display: the pen's update of {}x{} at ({},{}) the driver's queue had refused went on its own, apart from the next, #{n}",
                            b.w, b.h, b.x, b.y
                        ));
                    }
                }
                Ok(Presented::Busy) => self.owe_pen(b),
                Err(e) => {
                    self.failed += 1;
                    if self.failed <= 5 || self.failed.is_multiple_of(100) {
                        qlog_str(&format!("display: update of {}x{} at ({},{}) refused ({e}), #{}", b.w, b.h, b.x, b.y, self.failed));
                    }
                    self.shadow.forget_refused("a refusal");
                    self.stage(screen, b, false);
                    if let Ok(Presented::Sent | Presented::Unchanged) = self.gray.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, true) {
                        self.gray_covers(b);
                        self.refreshed(b);
                    }
                }
            }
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
        self.owed_fast_none();
        self.shadow.forget("a wake");
        if self.open && self.gray.is_some() {
            self.waking.begin();
            self.woke_at = now_ms();
        }
    }
    /// The panel is not the app's any more.
    pub(crate) fn slept(&mut self) {
        self.waking.end();
        // (the wake draws the whole picture again anyway)
        self.turn_clean_at = 0;
        self.strokes_told();
        self.settles_told();
        // (the whole picture is drawn again at the wake, the keep-awake's two pixels with it, and
        // whatever fast damage is owed: the planes are the system's meanwhile)
        self.warm_flipped = None;
        self.owed_fast_none();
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
    /// fast update: `owed_pen`. Of the pen's boxes owed apart, each r holds is not owed any more.)
    fn gray_covers(&mut self, r: Rect) {
        if self.owed_pen {
            let (boxes, n) = self.take_owed_pen();
            for &b in &boxes[..n] {
                if !rect_contains_rect(r, b) {
                    self.owe_pen(b);
                }
            }
        } else if rect_contains_rect(r, self.owed_fast) {
            self.owed_fast_none();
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
        let (x, y) = (self.w - 2, self.h - 1);
        // (the two pixels as the session's picture and the record have them now, either way: put
        // back as they were when nothing goes out)
        let p = (y * self.w + x) as usize;
        let staged: [u8; 8] = self.rgba[p * 4..p * 4 + 8].try_into().unwrap();
        let told: Option<[u8; 2]> = self.shadow.image.get(p..p + 2).map(|b| [b[0], b[1]]);
        self.warm_dots(flip);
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
                // (as after any refusal: the settle answers whole until a whole gray picture)
                self.shadow.forget_refused("a refusal");
            }
        }
        // Nothing went out, a flip or a put-back: the panel has what it had, and so do the session's
        // picture, the record and the plane, byte for byte. (The session wrote the two pixels into
        // the plane before the driver said no, and the pen's updates by the core's rule write only
        // the pixels whose gray changed: left there, the next one over the corner would send what
        // the record says is not there. And the record's own bytes, not the dots they would be: a
        // gray there that the record took for a dot is one the settle would call quiet where a solid
        // stroke meets the corner, with the gray still on the panel.)
        self.warm_flipped = stood;
        self.rgba[p * 4..p * 4 + 8].copy_from_slice(&staged);
        if let Some(told) = told {
            self.shadow.image[p..p + 2].copy_from_slice(&told);
            self.shadow.wrote();
        }
        self.warm_plane_back();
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
                self.shadow.wrote();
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
    /// the record has them, both of them, so that the plane stays what the record says: toned, as a
    /// gray update stages a gray (the tone keeps a dot's black and white).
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
            plane[at + i] = self.lut.get(self.shadow.image[p + i]) >> 4;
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
    /// and at every change (`lab_said`). The record keeps the core's grays whatever the tone, and
    /// holds for dots and grays alike; but the panel shows the grays in the tone they were staged
    /// in, so a change of the tone forgets what it shows (the settle compares toned levels).
    pub(crate) fn set_lab(&mut self, lab: Lab) {
        let changed = lab != self.lab;
        if lab.tone != self.lab.tone {
            self.lut = Lut::of(lab.tone);
            self.shadow.forget("a tone change");
        }
        if lab.live != self.lab.live {
            // (the next pen updates are timed in the log again, the new way's)
            self.pen_timed = 0;
        }
        self.lab = lab;
        if changed || !self.lab_told {
            self.lab_said();
        }
    }
    /// The display lab's line into the log, with the core's Ink edges in force (brush.rs: Smooth,
    /// or Solid, whose settle asks the panel's record), so that the log of any check says which
    /// was. Said again at a gray update when the setting is not the one the last line named
    /// (`present`): the core sets it after the display opens (app_init, from settings.ini), and at
    /// Settings > Pen > Ink edges.
    fn lab_said(&mut self) {
        let ink = ink_edges();
        self.lab_told = true;
        self.lab_ink = Some(ink);
        qlog_str(&self.lab_line(ink));
    }
    fn lab_line(&self, ink: InkEdges) -> String {
        format!("{}; ink edges {} (the core's Settings > Pen)", self.lab.line(), ink.name())
    }
    pub(crate) fn lab(&self) -> Lab {
        self.lab
    }

    /// Where the pen's updates by the core's rule end, on the logical screen's x (`ink_rows`): the
    /// display lab's live ink. The default, by the rule: at the right edge, the rule across the
    /// whole width, so nothing a frame leaves unchanged is dithered again (live ink Solid until
    /// 0.32, without its threshold). Split: the middle. The dots: at the left edge, so every pen
    /// update is dithered whole, as on port main.
    fn by_rule_until(&self, lw: i32) -> i32 {
        match self.lab.live {
            Live::Split => lw / 2,
            Live::FastBinary => 0,
            Live::Rule => lw,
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
    /// A full queue gets the gray update's short wait. Each is written down. The record keeps the
    /// staged grays only in a mode and flags probe 0.9 saw show them (lab.rs, `keeps_grays`); after
    /// any other it is not known until a whole gray picture.
    ///
    /// The area is staged in strips of CLEAN_STRIP_ROWS panel rows, and `go_on` is asked after each,
    /// the last time once the whole area is staged, just before the driver's call (lib.rs,
    /// clean_due): the shell's records are read there, so the pen's samples (Live view's among them)
    /// do not wait out the whole panel's staging (84 to 112 ms on the Manta, in one go through
    /// 2.3.1+wave.1), and what came meanwhile may say the clean must not go now (flash.rs, the notes,
    /// 4). Some(why) stops it there, the rest of the area unstaged: no call, the area kept for the
    /// next clean, and the record not trusted, as after a full queue (the plane holds the grays
    /// staged so far, the panel what it showed before). With no shared screen nothing is staged and
    /// `go_on` is asked once. The log's "staged in N ms in K strips" counts the strips' own staging,
    /// not the looks between them.
    ///
    /// (One walk that asks a callback, not the settle's begin, strip and end (lib.rs, settle_with):
    /// a clean runs inside input_poll's hold of the State, so there is no hold to let go between two
    /// strips, and the callback reads the pens through it; and the screen, borrowed for the whole
    /// walk, cannot change under the rows staged so far, which is what the settle's stamp checks.)
    pub(crate) fn region_clean_with(&mut self, go_on: &mut dyn FnMut() -> Option<String>) -> Cleaned {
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
        let staged = self.shared.is_some();
        let planes = self.planes.as_mut().unwrap();
        let (pstride, index) = (planes.stride, planes.binary_plane);
        let keep_awake = Rect { x: self.w - 2, y: self.h - 1, w: 2, h: 1 };
        let (end, mut next) = (area.y + area.h, area.y);
        let all = (area.h.max(0) as u32).div_ceil(CLEAN_STRIP_ROWS as u32);
        let (mut strips, mut staging) = (0u32, std::time::Duration::ZERO);
        let stop = loop {
            if let Some(shared) = self.shared.as_mut().filter(|_| next < end) {
                let strip_end = (next + CLEAN_STRIP_ROWS).min(end);
                let began = std::time::Instant::now();
                let ink = shared.bytes();
                let plane = planes.plane(index);
                for row in next as usize..strip_end as usize {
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
                if kept {
                    self.shadow.wrote();
                }
                staging += began.elapsed();
                strips += 1;
                if !rect_is_empty(rect_intersect(Rect { x: area.x, y: next, w: area.w, h: strip_end - next }, keep_awake)) {
                    // (the keep-awake's two pixels are the core's own gray now, as after a repaint)
                    self.warm_flipped = None;
                }
                next = strip_end;
            }
            let why = go_on();
            if why.is_some() || !staged || next >= end {
                break why;
            }
        };
        let staged_ms = staging.as_millis();
        let in_strips = if staged && next < end { format!("{strips} of {all} strips") } else { format!("{strips} strips") };
        if let Some(why) = stop {
            self.shadow.forget_refused("a region clean stopped before the driver");
            told(format!("staged in {staged_ms} ms in {in_strips}, stopped before the driver ({why})"));
            return Cleaned::Stopped;
        }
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
        match asked {
            Ok(true) => {
                self.presents += 1;
                self.took_update(KIND_CLEAN);
                self.clean_area = RECT_EMPTY;
                // (it replaced what fast damage was owed inside it, as a gray update does)
                self.gray_covers(area);
                if !lab::keeps_grays(mode, flags) {
                    // (a mode and flags probe 0.9 did not see show the staged grays: black and
                    // white, black, blank or nothing at all. The record says the grays, so it is
                    // not trusted until a whole gray picture: the settle answers whole, and the
                    // pen's updates are dithered whole)
                    self.shadow.forget("a region clean in a mode that may not show the grays");
                } else if staged && area == whole {
                    self.shadow.learn();
                }
                told(format!(
                    "sent{} (staged in {staged_ms} ms in {in_strips}, the driver's call took {ms} ms)",
                    if staged { ", from the shared screen" } else { ", the plane as it stood" }
                ));
                Cleaned::Sent(area)
            }
            Ok(false) => {
                // (the plane holds the staged grays and the panel what it showed before: the pen's
                // updates by the core's rule would move pixels toward a picture the panel does not
                // show, so they are dithered whole until a whole gray picture, as after a refusal)
                self.shadow.forget_refused("a region clean the driver's queue did not take");
                told(format!("the driver's queue stayed full for {ms} ms; the area waits for the next clean"));
                Cleaned::Busy
            }
            Err(e) => {
                self.shadow.forget_refused("a refusal");
                told(format!("refused ({e})"));
                Cleaned::Refused
            }
        }
    }
    /// `region_clean_with` with nothing to stop it (the tests of this file).
    #[cfg(test)]
    pub(crate) fn region_clean(&mut self) -> Cleaned {
        self.region_clean_with(&mut || None)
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
        let rot = self.turn();
        let mut shared = self.shared.as_mut().map(|s| s.write());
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
        if kept {
            self.shadow.wrote();
        }
    }

    /// The panel rect `p` as the logical screen's (the inverse of `to_panel`).
    fn to_logical(&self, p: Rect) -> Rect {
        match self.turn() {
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
    /// the line the display lab's live ink draws (`by_rule_until`: the whole width by default) the
    /// rule is used while the record holds; right of it, or while it does not, every pixel of the
    /// rect is dithered whole and written, as before the rule. The record and the shared screen
    /// follow either way. The core's Solid strokes (Ink edges) need nothing of their own here: their
    /// pixels are black or unchanged, and a lighter one (a shape's hold preview, an undo inside a
    /// frame) moves toward paper by the same rule. Answers how many pixels reached the plane, and
    /// how many of the rect's were by the rule.
    fn ink_rows(&mut self, screen: &Canvas, r: Rect) -> (u32, u32) {
        let lr = self.to_logical(r);
        let (lw, _) = self.logical();
        let by_rule_until = self.by_rule_until(lw);
        let (pw, ph, rot, invert, known) = (self.w, self.h, self.turn(), self.invert, self.shadow.known);
        let (x0, y0) = (self.x as isize, self.y as isize);
        let stride = screen.stride as usize;
        let planes = self.planes.as_mut().unwrap();
        let (pstride, index) = (planes.stride as isize, planes.binary_plane);
        let plane = planes.plane(index);
        let mut shared = self.shared.as_mut().map(|s| s.write());
        if !known && lr.x < by_rule_until {
            self.shadow.whole_since += 1;
        }
        let Shadow { image, sent, .. } = &mut self.shadow;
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
                fbpack_row_cached(out, out_at, out_step, Some(&mut sent[..]), Some(&mut image[..]), at as usize, step, &row[from as usize..], n as i32, from, ly, 8, invert, true, rule);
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
        self.shadow.wrote();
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
            // (let go: there is nothing to send it from. The record holds the staged picture and the
            // panel what it showed before, so it is not trusted, as after a refusal)
            self.owed_gray = RECT_EMPTY;
            self.shadow.forget_refused("a gray update the driver's queue did not take, with no shared screen to send it again from");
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
        if kept {
            self.shadow.wrote();
        }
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
                    self.shadow.forget_refused("a refusal");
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
                // (the record was let go with the frame already; a refusal all the same, for the settle)
                self.shadow.forget_refused("a refusal");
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
            if kept {
                self.shadow.wrote();
            }
        }
        self.warm_flipped = None;
        let whole = Rect { x: 0, y: 0, w: self.w, h: self.h };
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
                self.shadow.forget_refused("a refusal");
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
        // (the pen's owed boxes far from this update: they go on their own after it, `send_apart`)
        let mut apart = [RECT_EMPTY; OWED_APART + 1];
        let mut apart_n = 0;
        if fast {
            if self.owed_pen {
                // The pen's damage the queue refused goes with this update where it is near it. A box
                // far from it (the core's live symmetry presents each copy's box on its own, in the
                // page's other quarters) stays a box of its own: joined, the two would make one rect
                // spanning the page between them, which takes the large frame's way (dithered whole,
                // the record forgotten, the core's previews held back). Unless this update is a large
                // frame's already, which takes them all, as before.
                let (boxes, n) = self.take_owed_pen();
                let large = self.large_frame(r);
                let mut left: Vec<Rect> = boxes[..n].to_vec();
                loop {
                    let before = left.len();
                    left.retain(|&b| {
                        let u = rect_intersect(rect_union(r, b), whole);
                        if large || (owed_near(r, b) && !self.large_frame(u)) {
                            r = u;
                            false
                        } else {
                            true
                        }
                    });
                    if left.len() == before {
                        break;
                    }
                }
                for b in left {
                    apart[apart_n] = b;
                    apart_n += 1;
                }
            } else {
                // what the queue refused last time goes with this one (a large frame's)
                r = rect_intersect(rect_union(r, self.owed_fast), whole);
            }
        }
        // The keep-awake's two pixels go back together (`warm_covered` puts both back in the record
        // and the session's picture): a rect that meets one of them takes the other too, or it would
        // stay flipped on the panel where the record says it is back, and nothing would put it back.
        if self.warm_flipped.is_some() {
            let corner = Rect { x: self.w - 2, y: self.h - 1, w: 2, h: 1 };
            if !rect_is_empty(rect_intersect(r, corner)) {
                r = rect_union(r, corner);
            }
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
        let put_back = self.warm_covered(r);
        if !direct && !ink {
            self.stage(screen, r, fast);
        }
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
            self.shadow.forget("a large fast frame");
            let (pw, ph, stride, invert, rot) = (self.w, self.h, screen.stride as isize, self.invert, self.turn());
            let (x0, y0, w) = (self.x as usize, self.y as usize, self.w as usize);
            let planes = self.planes.as_mut().unwrap();
            let (pstride, index) = (planes.stride, planes.binary_plane);
            let plane = planes.plane(index);
            let mut shared = self.shared.as_mut().map(|s| s.write());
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
            drop(shared);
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
            // (the display lab's flags are the pen's, as the notes app sends its pen's: an erase
            // stroke, the lasso and the keyboard's strips keep the fast kind's own)
            let flags = if pen_live { self.live_flags() } else { DIRECT_FLAGS };
            let (written, ruled) = self.ink_rows(screen, r);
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
                    "display: pen update #{} of {}x{}: {written} pixels written, {ruled} of its {} by the core's rule; made in {made_us} us, the driver's call {call_us} us in flags {flags}{}",
                    self.pen_timed,
                    r.w,
                    r.h,
                    r.w * r.h,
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
        } else {
            // Forced where the fast session or the system has drawn since this session last sent;
            // elsewhere its own skip works, and the same picture is not sent twice (notes, 6).
            let force = !rect_is_empty(rect_intersect(r, self.gray_stale));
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
        if !fast {
            // (the log's notes that wait for a gray update: never in the middle of a stroke)
            if self.lab_told && self.lab_ink != Some(ink_edges()) {
                self.lab_said();
            }
            if self.settles_told_at == 0 || now_ms().wrapping_sub(self.settles_told_at) >= SETTLES_TOLD_EVERY_MS {
                self.settles_told();
            }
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
            // (the turn's picture is on the panel: the shell's layer is to follow it now)
            if std::mem::take(&mut self.relayer_due) {
                self.relayer_now = true;
                self.turn_quiet_until = now_ms().wrapping_add(TURN_QUIET_MS).max(1);
                self.turn_clean_at = now_ms().wrapping_add(TURN_CLEAN_MS).max(1);
            }
        }
        match result {
            Ok(Presented::Unchanged) if !fast => {
                // The panel has this picture from this session already, so nothing went out. A Full
                // or a Clean still gets its flash: wiping what is left on the glass is what the
                // core asked them for, and the flash needs no new update.
                if settling {
                    return self.settled();
                }
                if self.turn_quiet(r) {
                    return Word::None;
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
                    self.owed_fast_none();
                    // (the pen's boxes owed apart from this update, on their own now, after it: its
                    // own frame first)
                    if apart_n > 0 {
                        let flags = if pen_live { self.live_flags() } else { DIRECT_FLAGS };
                        self.send_apart(screen, &apart[..apart_n], flags);
                    }
                } else {
                    self.gray_covers(r);
                    if rect_contains_rect(r, self.gray_stale) {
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
                    // (r holds what was owed before it but the pen's boxes apart, which stay owed,
                    // ahead of r: with a large frame they join it, else each stays a box of its own)
                    self.owed_fast_none();
                    if direct {
                        self.owed_fast = r;
                        self.owed_direct = true;
                        self.direct_refused(r, false);
                    }
                    for &b in &apart[..apart_n] {
                        self.owe_pen(b);
                    }
                    if !direct {
                        self.owe_pen(r);
                    }
                } else {
                    // Never dropped: a region left out would stay wrong on the panel. It goes out
                    // again at the next round of the loop (`settle_owed`), forced, from the shared
                    // screen: over the fast damage owed there too, when there is that screen.
                    self.owed_gray = rect_union(self.owed_gray, r);
                    if rect_contains_rect(r, self.gray_stale) {
                        self.gray_stale = RECT_EMPTY;
                    }
                    if self.shared.is_some() {
                        self.gray_covers(r);
                    }
                }
            }
            Err(e) => {
                self.failed += 1;
                if self.failed <= 5 || self.failed % 100 == 0 {
                    qlog_str(&format!("display: update of {}x{} at ({},{}) refused ({e}), #{}", r.w, r.h, r.x, r.y, self.failed));
                }
                // (as on the core's own devices: after a refusal what the panel shows is not known)
                self.shadow.forget_refused("a refusal");
                // (the pen's boxes apart from it were not asked for: still owed)
                for &b in &apart[..apart_n] {
                    self.owe_pen(b);
                }
                if fast {
                    // The fast mode takes only black and white, which staging made of the rect: a refusal
                    // is the driver's. Show it the gray way so the ink is not lost. (The record follows
                    // the staging.)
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
        // page before (the module's notes, 5). Not one nobody asked for (`flash_follows`).
        let half = r.w as i64 * r.h as i64 * 2 >= self.w as i64 * self.h as i64;
        if flash_follows(fast, half, mode, unasked) && !self.turn_quiet(r) {
            Word::Flash
        } else {
            Word::None
        }
    }

    // ---- the settle (the core's display_settle_area: lib.rs, settle_with) ----

    /// What the settle's scan reads of the state, now (`SettleStamp`).
    pub(crate) fn settle_stamp(&self) -> SettleStamp {
        SettleStamp {
            open: self.open,
            driver: self.driver(),
            shared: self.shared.is_some(),
            rot: self.rot,
            invert: self.invert,
            tone: self.lab.tone,
            panel: (self.w, self.h),
            image: self.shadow.image.len(),
            known: self.shadow.known,
            epoch: self.shadow.epoch,
            owed_gray: self.owed_gray,
            owed_fast: self.owed_fast,
            owed_pen: self.owed_pen,
            owed_apart: self.owed_apart,
        }
    }

    /// The settle's first look, under the first hold: the logical rect to scan, the stamp, and each
    /// gray's toned level; or why the answer is r whole. Not this panel's to answer (no record of
    /// it): no driver, a firmware where the pen's plane is not the gray kind's (the record is not
    /// kept), no shared screen (an owed gray update would have nothing to go again from), a screen
    /// not the logical size. The record not known (the start, a turn, inversion, a sleep or a wake,
    /// the system's drawing, a large fast frame, a tone change): a refresh failed, when the driver
    /// refused one (or one was let go) since a settle last found it known, as the core's own
    /// devices tell them apart (display_fbink.rs); else no frame known.
    pub(crate) fn settle_begin(&mut self, screen: &Canvas, r: Rect) -> Result<SettleScan, SettleWhole> {
        let (lw, lh) = self.logical();
        if !self.driver() || !self.ink_by_rule() || self.shared.is_none() || screen.w != lw || screen.h != lh || screen.px.len() < screen.stride as usize * screen.h as usize {
            return Err(SettleWhole::NoRecord);
        }
        if !self.shadow.known {
            return Err(if self.shadow.refusals != self.settle_refusals { SettleWhole::RefreshFailed } else { SettleWhole::NoFrame });
        }
        self.settle_refusals = self.shadow.refusals;
        Ok(SettleScan { c: rect_intersect(r, Rect { x: 0, y: 0, w: lw, h: lh }), stamp: self.settle_stamp(), lvl: self.settle_levels() })
    }
    /// Each gray's level as a gray update would stage it now: toned, cut to the panel's 16.
    fn settle_levels(&self) -> [u8; 256] {
        std::array::from_fn(|v| self.lut.get(v as u8) >> 4)
    }
    /// What the settles answered so far (the platform's tests).
    #[cfg(test)]
    pub(crate) fn settles(&self) -> SettleCounts {
        self.settles
    }

    /// Logical rows y0..y1 of the scan's rect: each pixel's level as a gray update would stage it
    /// now (inverted, toned: `stage`) against the level the panel shows by the record (the plane
    /// holds `lut(image) >> 4`, and the panel the plane: `records_hold`), lighter pixels as well as
    /// darker ones. The box of the pixels that differ (RECT_EMPTY for none), or None when a row's
    /// pixels are not all in the record. Along a logical row the record moves by a constant step,
    /// as in `ink_rows`. With no tone this is the core's settle_strip_by_bytes over the record.
    pub(crate) fn settle_strip(&self, screen: &Canvas, scan: &SettleScan, y0: i32, y1: i32) -> Option<Rect> {
        let c = scan.c;
        let (pw, ph, rot, image, lvl) = (self.w, self.h, self.turn(), &self.shadow.image, &scan.lvl);
        let flip = if self.invert { 255u8 } else { 0 };
        let mut found = RECT_EMPTY;
        if c.w <= 0 {
            return Some(found);
        }
        for y in y0..y1 {
            let (fx0, fy0) = to_fb(rot, pw, ph, c.x, y);
            let (fx1, fy1) = to_fb(rot, pw, ph, c.x + 1, y);
            let at = fy0 as isize * pw as isize + fx0 as isize;
            let step = (fy1 - fy0) as isize * pw as isize + (fx1 - fx0) as isize;
            let last = at + step * (c.w - 1) as isize;
            if at < 0 || last < 0 || at.max(last) as usize >= image.len() {
                return None;
            }
            let row = &screen.px[(y * screen.stride + c.x) as usize..][..c.w as usize];
            let (mut a, mut b) = (usize::MAX, 0usize);
            let mut p = at;
            for (i, &v) in row.iter().enumerate() {
                if lvl[(v ^ flip) as usize] != lvl[image[p as usize] as usize] {
                    a = a.min(i);
                    b = i;
                }
                p += step;
            }
            if a != usize::MAX {
                found = rect_union(found, Rect { x: c.x + a as i32, y, w: (b - a + 1) as i32, h: 1 });
            }
        }
        Some(found)
    }

    /// The settle's answer, under its last hold: r whole when the scan could not answer (a row out
    /// of the record) or the state it read moved since it began; else what it found (padded and
    /// clipped: display.rs settle_area_strips) with what the record has that the panel may not yet:
    /// an update the driver's queue refused, written into the plane and the record before it said
    /// no and owed since (a gray one, or the pen's, which goes with the next fast update). The
    /// pixels of the rect outside the answer go into the shared screen as the screen holds them
    /// (`settle_adopt`). An empty answer is the end of the pen mode's tail (the core's pen_leave:
    /// the driver here has no pen mode to leave, and no present follows to take the tail). Counted.
    pub(crate) fn settle_end(&mut self, screen: &Canvas, scan: &SettleScan, found: Option<Rect>, r: Rect, out_of_range: bool) -> Rect {
        let Some(found) = found.filter(|_| self.settle_stamp() == scan.stamp) else {
            self.settle_whole(if out_of_range { SettleWhole::RowRange } else { SettleWhole::Changed });
            return r;
        };
        let c = scan.c;
        let mut owed = self.owed_gray;
        if self.owed_pen {
            owed = rect_union(owed, self.owed_fast);
            for &b in &self.owed_apart.b[..self.owed_apart.n] {
                owed = rect_union(owed, b);
            }
        }
        let owed = if rect_is_empty(owed) { RECT_EMPTY } else { rect_intersect(self.to_logical(owed), c) };
        if !rect_is_empty(owed) && self.settle_owed_told < SETTLE_OWED_TOLD {
            self.settle_owed_told += 1;
            qlog_str(&format!("display: a settle met an update the driver's queue had not taken ({}x{}): sent with its answer", owed.w, owed.h));
        }
        let d = rect_union(found, owed);
        self.settle_adopt(screen, c, d);
        if rect_is_empty(d) {
            self.pen_tail = false;
            settle_count_quiet(&mut self.settles);
        } else {
            settle_count_part(&mut self.settles);
        }
        d
    }

    /// The pixels of c (logical) outside d into the shared screen as `stage` writes them (ink, 255
    /// black). The panel shows them at the level the screen holds, so no update sends them; but the
    /// core's compose before its settle may have changed them within a level, and the shared screen
    /// is what `repaint`, a region clean and an owed gray update send again: left as the last
    /// update had them, those would put the older value back on the panel.
    fn settle_adopt(&mut self, screen: &Canvas, c: Rect, d: Rect) {
        let (pw, ph, rot) = (self.w, self.h, self.turn());
        let flip = if self.invert { 255u8 } else { 0 };
        let Some(shared) = self.shared.as_mut() else { return };
        let mut ink = shared.write();
        for y in c.y..c.y + c.h {
            let (fx0, fy0) = to_fb(rot, pw, ph, c.x, y);
            let (fx1, fy1) = to_fb(rot, pw, ph, c.x + 1, y);
            let mut p = fy0 as isize * pw as isize + fx0 as isize;
            let step = (fy1 - fy0) as isize * pw as isize + (fx1 - fx0) as isize;
            // (the answer's columns on this row, in the row's pixels: the core sends those)
            let (skip_from, skip_to) = if y >= d.y && y < d.y + d.h { (d.x - c.x, d.x + d.w - c.x) } else { (0, 0) };
            let row = &screen.px[(y * screen.stride + c.x) as usize..][..c.w.max(0) as usize];
            for (i, &v) in row.iter().enumerate() {
                let i = i as i32;
                if i < skip_from || i >= skip_to {
                    ink[p as usize] = 255 - (v ^ flip);
                }
                p += step;
            }
        }
    }

    /// The settle answered its rect whole: counted, and the log says the first time a reason
    /// occurs (as the core's own devices do: display_fbink.rs, settle_whole).
    pub(crate) fn settle_whole(&mut self, why: SettleWhole) {
        if settle_count_whole(&mut self.settles, why) {
            qlog_str(&format!("display: settle answered all of it: {}", K_SETTLE_WHOLE[why as usize]));
        }
    }

    /// The settles' counts as the log's line (the core's settle_counts_line), with the Ink edges in
    /// force; None when no count rose since the last.
    fn settles_line(&mut self) -> Option<String> {
        settle_counts_line(&mut self.settles).map(|line| format!("{line}; ink edges {}", ink_edges().name()))
    }
    /// The settles' line into the log, when a count rose: after a gray update every
    /// SETTLES_TOLD_EVERY_MS (`present`), at a sleep and at the end.
    fn settles_told(&mut self) {
        if let Some(line) = self.settles_line() {
            qlog_str(&line);
        }
        self.settles_told_at = now_ms() | 1;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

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
    fn every_write_into_the_shared_screen_moves_its_counter_and_no_reading_does() {
        // The shell takes the picture anew when the counter has moved (LayerFrames.kt). Told by a word
        // at most every 150 ms, as before, it never heard of the second of two updates 10 ms apart, and
        // held the first for the newest.
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, _gray, _fast, _planes) = through_one_plane(160, 120, 0, 0);
        let path = share(&mut s, "counter");
        let count = |s: &Screen| s.shared.as_ref().unwrap().count();
        let mut was = count(&s);
        let mut moved = |s: &Screen, what: &str, by: bool| {
            let now = count(s);
            assert!(now & 1 == 0, "{what}: no write goes on");
            assert_eq!(now != was, by, "{what}: {was} to {now}");
            was = now;
        };
        let whole = Rect { x: 0, y: 0, w: 160, h: 120 };
        let small = Rect { x: 40, y: 40, w: 16, h: 16 };
        let mut c = plain(160, 120, 255);
        s.present(&c, whole, RefreshMode::Ui, false);
        moved(&s, "a gray update", true);
        fill(&mut c, small, 0);
        s.present(&c, small, RefreshMode::Ui, false);
        moved(&s, "a second right after it", true);
        s.set_pen_mode(true);
        fill(&mut c, small, 128);
        s.present(&c, small, RefreshMode::Fast, false);
        moved(&s, "live ink by the core's rule", true);
        s.set_pen_mode(false);
        assert!(s.repaint());
        moved(&s, "the picture again, from the shared screen", false);
        assert!(matches!(s.region_clean(), Cleaned::Sent(_)));
        moved(&s, "a region clean", false);
        s.settle_adopt(&c, whole, small);
        moved(&s, "a quiet settle's pixels", true);
        s.present(&c, whole, RefreshMode::Fast, false);
        moved(&s, "a large fast frame", true);
        s.present(&c, whole, RefreshMode::Ui, true);
        moved(&s, "a present while the panel is away", false);
        // while it is written it is odd, also after a program that ended in the middle of a write
        let shared = s.shared.as_mut().unwrap();
        let before = shared.count();
        std::mem::forget(shared.write());
        assert_eq!(shared.count(), before + 1);
        let writing = shared.write();
        assert_eq!(writing.count.load(Relaxed), before + 1);
        drop(writing);
        assert_eq!(shared.count(), before + 2);
        // the display opened again goes on counting, and the pixels end where the counter begins
        let n = shared.len;
        s.shared = None;
        let again = Shared::open(path.to_str().unwrap(), n).unwrap();
        assert_eq!((again.count(), again.bytes().len()), (before + 2, 160 * 120));
        assert_eq!(std::fs::metadata(&path).unwrap().len() as usize, count_at(n) + COUNT_BYTES);
        assert_eq!([0, 1, 64, 65, 1920 * 2560, 1872 * 1404].map(count_at), [0, 64, 64, 128, 4915200, 2628288], "as LayerFramesTest has them");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn nothing_presented_while_the_panel_is_away_reaches_the_shared_screen() {
        let (pw, ph) = (12, 20);
        let path = std::env::temp_dir().join(format!("grimoire-screen-away-{}", std::process::id()));
        let mut s = bare(pw, ph, 0);
        s.open = true;
        let mut shared = Shared::open(path.to_str().unwrap(), (pw * ph) as usize).unwrap();
        shared.write().fill(9);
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
        /// the buffer's width and height, in its own scan order: `MANTA`'s, or `NOMAD`'s
        layout: (i32, i32),
    }
    /// The stand-ins' layouts: the Manta's buffer, the screen's own, and the Nomad's, scanned
    /// sideways (third_party/fasteink/core/src/fasteink.c, LAYOUTS).
    const MANTA: (i32, i32) = (1920, 2560);
    const NOMAD: (i32, i32) = (1872, 1404);
    unsafe extern "C" fn si_query(ctx: *mut std::ffi::c_void, info: *mut i32) -> std::ffi::c_int {
        // SAFETY: the core hands 32 ints; ctx is the StandIn the test leaked for this driver.
        let (info, (w, h)) = unsafe { (std::slice::from_raw_parts_mut(info, 32), (*(ctx as *mut StandIn)).layout) };
        info[1] = w | (h << 16);
        info[2] = w;
        info[3] = w * h;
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
            let at = u.offset as usize + y as usize * o.layout.0 as usize;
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
        stand_in_as(pixels_of, MANTA)
    }
    /// A stand-in of a layout of the test's (`MANTA` or `NOMAD`), its pixels `pixels_of`'s.
    fn stand_in_as(pixels_of: *mut StandIn, layout: (i32, i32)) -> (fasteink_sys::fe_driver, *mut StandIn) {
        let ctx = Box::into_raw(Box::new(StandIn { buf: Vec::new(), updates: Vec::new(), flags: Vec::new(), refuse: 0, fail: 0, pixels_of, wait_ms: 0, panel: Vec::new(), layout }));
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
    /// 0.26 to 0.28): the rule these tests are about on the left half, the dots on the right (the
    /// default, the rule across the whole width, comes with `set_lab(Lab::default())`).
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
        let (buf, bw) = unsafe { (&(*si).buf, (*si).layout.0) };
        let mut out = Vec::with_capacity((s.w * s.h) as usize);
        for py in 0..s.h {
            for px in 0..s.w {
                out.push(buf[((py + s.y) * bw + px + s.x) as usize]);
            }
        }
        out
    }
    /// What the panel shows of the app's rect, as `plane_of` has the buffer: what the updates the
    /// driver took copied there (0 where none has yet).
    pub(crate) fn panel_of(si: *mut StandIn, s: &Screen) -> Vec<u8> {
        // SAFETY: as in took.
        let (panel, bw) = unsafe { (&(*si).panel, (*si).layout.0) };
        let mut out = Vec::with_capacity((s.w * s.h) as usize);
        for py in 0..s.h {
            for px in 0..s.w {
                out.push(panel.get(((py + s.y) * bw + px + s.x) as usize).copied().unwrap_or(0));
            }
        }
        out
    }
    pub(crate) fn fail_next(si: *mut StandIn) {
        // SAFETY: as in took.
        unsafe { (*si).fail = 1 };
    }
    /// The byte at `at` of a stand-in's buffer (a whole layout row is its width), as it stands now.
    pub(crate) fn buf_at(si: *mut StandIn, at: usize) -> u8 {
        // SAFETY: as in took.
        unsafe { (&(*si).buf)[at] }
    }
    /// The shared screen's pixels, to write (panic: none shared).
    pub(crate) fn shared_write(s: &mut Screen) -> Writing<'_> {
        s.shared.as_mut().unwrap().write()
    }
    fn wait_next(si: *mut StandIn, ms: u64) {
        // SAFETY: as in took.
        unsafe { (*si).wait_ms = ms };
    }
    /// Where logical (lx, ly) is among the panel's pixels: an index into `plane_of` and the record.
    fn panel_index(s: &Screen, lx: i32, ly: i32) -> usize {
        let (px, py) = to_fb(s.turn(), s.w, s.h, lx, ly);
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

    // ---- a panel scanned sideways (the Nomad: `place`, `SCAN_TURN`) ----

    #[test]
    fn a_window_is_placed_on_a_buffer_scanned_sideways_as_the_screen_maps_onto_it() {
        // The Manta's buffer is its screen's: the window stays as it is.
        let manta = Rect { x: 0, y: 0, w: 1920, h: 2560 };
        assert_eq!(place(manta, MANTA), (manta, 0));
        // The Nomad's whole screen is its whole buffer, turned.
        assert_eq!(place(Rect { x: 0, y: 0, w: 1404, h: 1872 }, NOMAD), (Rect { x: 0, y: 0, w: 1872, h: 1404 }, SCAN_TURN));
        // A window that is not portrait is taken as the buffer's own (the shell starts upright).
        let wide = Rect { x: 0, y: 0, w: 1872, h: 1404 };
        assert_eq!(place(wide, NOMAD), (wide, 0));
        // A window short of the screen: each of its pixels lands where the screen's own does (the
        // screen's (x, y) is the buffer's (y, 1403 - x): DEVICES.md), at the same place in the rect.
        let (bw, bh) = (20, 12); // a small buffer scanned sideways, under a 12x20 screen
        for window in [Rect { x: 0, y: 0, w: 12, h: 20 }, Rect { x: 0, y: 3, w: 12, h: 17 }, Rect { x: 2, y: 1, w: 9, h: 15 }] {
            let (p, turn) = place(window, (bw, bh));
            assert_eq!(turn, SCAN_TURN);
            for sy in window.y..window.y + window.h {
                for sx in window.x..window.x + window.w {
                    let (ix, iy) = to_fb(SCAN_TURN, p.w, p.h, sx - window.x, sy - window.y);
                    assert_eq!((p.x + ix, p.y + iy), (sy, bh - 1 - sx), "{window:?} at {sx},{sy}");
                }
            }
        }
    }

    /// A screen as `open` makes it on a Nomad: the window (its whole 1404x1872 screen) placed on
    /// the driver's 1872x1404 buffer, turned (`place`); the gray session, the fast session and the
    /// planes on one buffer (its plane 0), the record kept, a shared screen of the panel's pixels,
    /// and live ink by the rule across the whole width (the default). The gray stand-in (whose
    /// buffer it is), the planes' and the shared screen's path come back.
    fn through_a_nomad(name: &str) -> (Screen, *mut StandIn, *mut StandIn, std::path::PathBuf) {
        const FIRMWARE: &str = "Chauvet.E103.2610191001.2559_release";
        let (gray_driver, gray) = stand_in_as(std::ptr::null_mut(), NOMAD);
        let (fast_driver, _fast) = stand_in_as(gray, NOMAD);
        let (planes_driver, planes) = stand_in_as(gray, NOMAD);
        let (panel, turn) = place(Rect { x: 0, y: 0, w: 1404, h: 1872 }, NOMAD);
        let (w, h) = (panel.w, panel.h);
        let mut s = bare(w, h, 0);
        (s.x, s.y, s.base, s.scan) = (panel.x, panel.y, turn, turn);
        s.open = true;
        s.gray = Some(Session::open_on(gray_driver, Mode::Gray, FIRMWARE, s.x, s.y, &s.rgba, w, h).expect("a gray session"));
        s.fast = Some(Session::open_on(fast_driver, Mode::FastBinary, FIRMWARE, s.x, s.y, &s.rgba, w, h).expect("a fast session"));
        s.planes = Some(Planes::open_on(planes_driver, FIRMWARE).expect("the planes"));
        assert_eq!(s.planes.as_ref().map(|p| (p.width, p.height, p.binary_plane)), Some((1872, 1404, 0)));
        let n = (w * h) as usize;
        s.shadow = Shadow { image: vec![255; n], sent: vec![255; n], ..Shadow::default() };
        let path = std::env::temp_dir().join(format!("grimoire-screen-nomad-{name}-{}", std::process::id()));
        s.shared = Some(Shared::open(path.to_str().unwrap(), n).unwrap());
        s.set_lab(Lab::default());
        assert!(s.ink_by_rule());
        (s, gray, planes, path)
    }

    /// Where the pen lands for logical (lx, ly) of the core's screen held `rot` quarters, in the
    /// Nomad's upright window (pens.rs, the input's own mapping), and where the Nomad's buffer has
    /// that window pixel (the screen's (x, y) is the buffer's (y, 1403 - x): DEVICES.md), as an
    /// index into plane 0 and the shared screen. Written out apart from `to_fb` and `place`.
    fn nomad_index(rot: i32, lx: i32, ly: i32) -> usize {
        let mut pens = crate::pens::Pens::default();
        (pens.w, pens.h, pens.rot) = (1404.0, 1872.0, rot);
        let (wx, wy) = pens.to_panel(lx as f32, ly as f32);
        let (bx, by) = (wy as i32, 1403 - wx as i32);
        (by * 1872 + bx) as usize
    }

    #[test]
    fn on_a_nomad_each_logical_pixel_is_shown_and_painted_where_the_pen_lands_on_it() {
        for rot in 0..4 {
            let (mut s, gray, _planes, path) = through_a_nomad(&format!("whole{rot}"));
            s.set_rotation(rot);
            let (lw, lh) = s.logical();
            assert_eq!((lw, lh), if rot & 1 != 0 { (1872, 1404) } else { (1404, 1872) }, "rot {rot}: the core's screen is the window held so");
            let c = numbered(lw, lh);
            s.present(&c, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Full, false);
            assert_eq!(took(gray).last().map(|u| (u.0, u.1, u.2, u.3, u.4)), Some((0, 0, 1872, 1404, 7)), "rot {rot}: one gray update of the whole buffer");
            let plane = plane_of(gray, &s);
            let shared = s.shared.as_mut().unwrap().bytes().to_vec();
            for ly in (0..lh).step_by(3) {
                for lx in (0..lw).step_by(3) {
                    let (at, v) = (nomad_index(rot, lx, ly), gray_at(&c, lx, ly));
                    assert_eq!(plane[at], s.lut.get(v) >> 4, "rot {rot}: the panel at logical {lx},{ly}");
                    // (the shell paints the window's pixel from the shared screen's there: ScreenView,
                    // the layer turned a quarter)
                    assert_eq!(shared[at], 255 - v, "rot {rot}: the shell's layer at logical {lx},{ly}");
                }
            }
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn on_a_nomad_the_pens_ink_goes_to_the_buffers_rect_under_the_pen() {
        for rot in 0..4 {
            let (mut s, gray, planes, path) = through_a_nomad(&format!("pen{rot}"));
            s.set_rotation(rot);
            let (lw, lh) = s.logical();
            s.present(&plain(lw, lh, 255), Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Full, false);
            assert!(s.picture_known(), "rot {rot}: a whole gray picture is the record");
            // a black dab near the logical top left, as live ink
            let mut c = plain(lw, lh, 255);
            let r = Rect { x: 40, y: 60, w: 9, h: 7 };
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    c.px[(y * c.stride + x) as usize] = 0;
                }
            }
            s.present(&c, r, RefreshMode::Fast, false);
            // the buffer's rect under the dab: its corners through the pen's mapping and the buffer's
            let corners = [nomad_index(rot, r.x, r.y), nomad_index(rot, r.x + r.w - 1, r.y + r.h - 1)];
            let (xs, ys) = (corners.map(|i| i as i32 % 1872), corners.map(|i| i as i32 / 1872));
            let want = (xs[0].min(xs[1]), ys[0].min(ys[1]), xs[0].max(xs[1]) + 1, ys[0].max(ys[1]) + 1, DIRECT_MODE);
            assert_eq!(took(planes).last().copied(), Some(want), "rot {rot}: the pen's update");
            // the dab is black there, and the paper around it as it was
            let plane = plane_of(gray, &s);
            for ly in r.y - 2..r.y + r.h + 2 {
                for lx in r.x - 2..r.x + r.w + 2 {
                    let inside = lx >= r.x && lx < r.x + r.w && ly >= r.y && ly < r.y + r.h;
                    assert_eq!(plane[nomad_index(rot, lx, ly)], if inside { 0 } else { s.lut.get(255) >> 4 }, "rot {rot} at logical {lx},{ly}");
                }
            }
            let _ = std::fs::remove_file(path);
        }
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

    /// The core's live symmetry (2.4): the pen's frame, then each mirrored copy's box in a fast
    /// update of its own, the copies in the page's other three quarters. One box the driver's queue
    /// refuses is owed, and the next update, in another quarter, does not take it along: the two
    /// together would span the page and go the large frame's way. It goes on its own, after.
    #[test]
    fn copies_in_four_quarters_one_refused_never_make_an_update_of_the_page() {
        let (w, h) = (320, 240);
        let (mut s, gray, fast, planes) = through_one_plane(w, h, 8, 4);
        let paper = plain(w, h, 255);
        s.present(&paper, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        assert!(s.shadow.known);
        let mut c = paper.clone();
        let (wf, hf) = (w as f32, h as f32);
        // the pen in the top left quarter, its copies in the top right, the bottom left and the bottom right
        let mut pens = [
            Pencil::new(30.0, 120.0, 60.0),
            Pencil::new(wf - 30.0, wf - 120.0, 60.0),
            Pencil::new(30.0, 120.0, hf - 60.0),
            Pencil::new(wf - 30.0, wf - 120.0, hf - 60.0),
        ];
        let at = |b: Rect| (8 + b.x, 4 + b.y, 8 + b.x + b.w, 4 + b.y + b.h, DIRECT_MODE);
        let quarter = |b: Rect| ((b.x + b.w / 2) * 2 / w, (b.y + b.h / 2) * 2 / h);
        let frames = took(planes).len();
        let mut boxes = Vec::new();
        for tick in 0..PENCIL_FRAMES {
            for (k, pen) in pens.iter_mut().enumerate() {
                let b = pen.frame(&mut c);
                assert!(!rect_is_empty(b));
                assert_eq!(quarter(b), ((k % 2) as i32, (k / 2) as i32), "the box in its quarter");
                let before = took(planes).len();
                match (tick, k) {
                    // the top right copy's box refused: owed, nothing asked for
                    (2, 1) => {
                        refuse_next(planes);
                        s.present(&c, b, RefreshMode::Fast, false);
                        assert_eq!((took(planes).len(), s.owed_fast, s.owed_pen, s.owed_direct, s.owed_apart.n), (before, b, true, false, 0));
                        assert!(!s.fast_busy(), "the pen's update never holds the core's previews back");
                    }
                    // the bottom left copy's goes alone, first, and the refused one on its own after it
                    (2, 2) => {
                        let refused = *boxes.last().unwrap();
                        s.present(&c, b, RefreshMode::Fast, false);
                        assert_eq!(&took(planes)[before..], &[at(b), at(refused)][..]);
                        assert_eq!((s.owed_fast, s.owed_pen, s.owed_apart.n), (RECT_EMPTY, false, 0));
                    }
                    // two refused in a row (the top right and the bottom left copies'): two boxes owed
                    // apart, the bottom right copy's goes alone, then each of them on its own
                    (5, 1) => {
                        refuse_times(planes, 2);
                        s.present(&c, b, RefreshMode::Fast, false);
                    }
                    (5, 2) => {
                        s.present(&c, b, RefreshMode::Fast, false);
                        assert_eq!(took(planes).len(), before);
                        assert_eq!((s.owed_fast, s.owed_pen, s.owed_apart.n, s.owed_apart.b[0]), (boxes[boxes.len() - 1], true, 1, b));
                    }
                    (5, 3) => {
                        let (tr, bl) = (boxes[boxes.len() - 2], boxes[boxes.len() - 1]);
                        s.present(&c, b, RefreshMode::Fast, false);
                        assert_eq!(&took(planes)[before..], &[at(b), at(tr), at(bl)][..]);
                        assert_eq!((s.owed_fast, s.owed_pen, s.owed_apart.n), (RECT_EMPTY, false, 0));
                    }
                    _ => {
                        s.present(&c, b, RefreshMode::Fast, false);
                        assert_eq!(&took(planes)[before..], &[at(b)][..]);
                    }
                }
                boxes.push(b);
            }
        }
        // every box went out once, none of them a large frame's, none the gray way
        let sent = &took(planes)[frames..];
        assert_eq!(sent.len(), boxes.len());
        for &(x0, y0, x1, y1, mode) in sent {
            assert_eq!(mode, DIRECT_MODE);
            assert!(((x1 - x0) as i64 * (y1 - y0) as i64) * DIRECT_FROM < (w * h) as i64, "an update of ({x0},{y0})..({x1},{y1}) took the large frame's way");
        }
        for b in &boxes {
            assert!(sent.contains(&at(*b)), "{b:?} never went out");
        }
        assert!(took(fast).is_empty(), "the pen's updates do not go through the fast session");
        assert_eq!(took(gray).len(), 1, "nor the gray way");
        // by the core's rule throughout: the record kept, and what it says is what the plane holds,
        // the ink of all four quarters in it
        assert!(s.shadow.known, "a large frame forgot the record");
        let plane = plane_of(gray, &s);
        let mut inked = [0; 4];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                assert_eq!(plane[i], s.shadow.image[i] >> 4, "the record says what the plane holds at {x},{y}");
                if plane[i] == 0 {
                    inked[((x * 2 / w) + 2 * (y * 2 / h)) as usize] += 1;
                }
            }
        }
        assert!(inked.iter().all(|&n| n > 0), "{inked:?}");
        assert_eq!(s.apart_sent, 3);
    }

    /// The core's desk (2.4: one black pixel in each 2x2, the rest white, fixed to the screen) reaches
    /// the plane as black and white dots every way an update goes: the gray way (toned or not,
    /// inverted or not), the pen's by the core's rule and dithered whole, a large fast frame, and a
    /// region clean from the shared screen. No way makes a dot a gray, so no waveform can draw a
    /// lighter strip of it.
    #[test]
    fn the_desks_dots_reach_the_plane_black_and_white_every_way() {
        use grimoire::editor::desk_px;
        let (w, h) = (160, 120);
        let whole = Rect { x: 0, y: 0, w, h };
        for tone in [lab::Tone::Off, lab::Tone::Darker(2)] {
            for invert in [false, true] {
                let (mut s, gray, _fast, _planes) = through_one_plane(w, h, 8, 4);
                let path = share(&mut s, &format!("desk-{invert}-{tone:?}"));
                s.set_lab(Lab { tone, live: Live::Split, ..Lab::default() });
                s.invert = invert;
                let mut c = plain(w, h, 255);
                for y in 0..h {
                    for x in 0..w {
                        c.px[(y * c.stride + x) as usize] = desk_px(x, y);
                    }
                }
                let dot = |x: i32, y: i32| (if invert { 255 - desk_px(x, y) } else { desk_px(x, y) }) >> 4;
                let desk_holds = |s: &Screen, c: &Canvas, r: Rect, what: &str| {
                    let plane = plane_of(gray, s);
                    for y in r.y..r.y + r.h {
                        for x in r.x..r.x + r.w {
                            if gray_at(c, x, y) == desk_px(x, y) {
                                assert_eq!(plane[(y * w + x) as usize], dot(x, y), "{what} ({tone:?}, inverted {invert}): {x},{y}");
                            }
                        }
                    }
                };
                s.present(&c, whole, RefreshMode::Ui, false);
                desk_holds(&s, &c, whole, "the gray way");
                assert!(s.shadow.known);
                let mut pen = Pencil::new(10.0, 60.0, 60.0);
                let r = pen.frame(&mut c);
                s.present(&c, r, RefreshMode::Fast, false);
                desk_holds(&s, &c, whole, "the pen's update by the rule");
                s.shadow.forget("the test");
                let r = pen.frame(&mut c);
                s.present(&c, r, RefreshMode::Fast, false);
                desk_holds(&s, &c, whole, "the pen's update dithered whole");
                let large = Rect { x: 0, y: 0, w, h: h / 2 };
                assert!(s.large_frame(large));
                s.present(&c, large, RefreshMode::Fast, false);
                desk_holds(&s, &c, whole, "a large fast frame");
                assert!(matches!(s.region_clean(), Cleaned::Sent(_)));
                desk_holds(&s, &c, whole, "a region clean");
                drop(s);
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    /// The pen's owed boxes: one near another joins it, one far stays its own; two near ones never
    /// join into a large frame's rect; with no room left the two whose rect together is smallest
    /// become one; and a gray update over one takes it off the books.
    #[test]
    fn the_pens_owed_boxes_join_only_near_ones() {
        let mut s = bare(320, 240, 0);
        let a = Rect { x: 10, y: 10, w: 20, h: 20 };
        s.owe_pen(a);
        assert_eq!((s.owed_fast, s.owed_pen, s.owed_direct, s.owed_apart.n), (a, true, false, 0));
        let near = Rect { x: 30 + OWED_NEAR_PX, y: 12, w: 10, h: 10 };
        s.owe_pen(near);
        let a = rect_union(a, near);
        assert_eq!((s.owed_fast, s.owed_apart.n), (a, 0));
        // far ones: each its own
        let far = [Rect { x: 290, y: 10, w: 20, h: 20 }, Rect { x: 10, y: 210, w: 20, h: 20 }, Rect { x: 290, y: 210, w: 20, h: 20 }];
        for b in far {
            s.owe_pen(b);
        }
        assert_eq!((s.owed_fast, &s.owed_apart.b[..s.owed_apart.n]), (a, &far[..]));
        // a box that brings two near each other joins them both
        let bridge = Rect { x: 290, y: 30 + OWED_NEAR_PX, w: 20, h: 210 - 30 - 2 * OWED_NEAR_PX };
        s.owe_pen(bridge);
        let right = rect_union(rect_union(far[0], far[2]), bridge);
        assert!(!s.large_frame(right));
        let (boxes, n) = s.take_owed_pen();
        let mut got = boxes[..n].to_vec();
        got.sort_by_key(|b| (b.x, b.y));
        assert_eq!(got, vec![a, far[1], right]);
        assert_eq!((s.owed_fast, s.owed_pen, s.owed_apart.n), (RECT_EMPTY, false, 0));
        // two near boxes that together would be a large frame's stay apart
        let big = Rect { x: 0, y: 0, w: 90, h: 100 };
        let next = Rect { x: 90 + OWED_NEAR_PX, y: 0, w: 40, h: 100 };
        assert!(!s.large_frame(big) && !s.large_frame(next) && s.large_frame(rect_union(big, next)));
        s.owe_pen(big);
        s.owe_pen(next);
        assert_eq!((s.owed_fast, s.owed_apart.n, s.owed_apart.b[0]), (big, 1, next));
        s.owed_fast_none();
        // no room left: the two whose rect together is smallest become one
        let row: Vec<Rect> = (0..OWED_APART as i32 + 2).map(|i| Rect { x: i * 40, y: 0, w: 2, h: 2 }).collect();
        for &b in &row {
            s.owe_pen(b);
        }
        let (boxes, n) = s.take_owed_pen();
        assert_eq!(n, OWED_APART + 1);
        let mut got = boxes[..n].to_vec();
        got.sort_by_key(|b| b.x);
        assert_eq!(got[0], rect_union(row[0], row[1]));
        assert_eq!(&got[1..], &row[2..]);
        // a gray update that holds one takes it off the books, and leaves the others owed
        for b in far {
            s.owe_pen(b);
        }
        s.gray_covers(Rect { x: 280, y: 0, w: 40, h: 40 });
        assert_eq!((s.owed_fast, &s.owed_apart.b[..s.owed_apart.n]), (far[1], &far[2..]));
        // and one owed while a large frame is owed goes with it
        s.owed_fast_none();
        (s.owed_fast, s.owed_direct) = (big, true);
        s.owe_pen(far[0]);
        assert_eq!((s.owed_fast, s.owed_direct, s.owed_pen, s.owed_apart.n), (rect_union(big, far[0]), true, false, 0));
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
    fn by_the_rule_the_whole_rect_keeps_its_unchanged_bytes_split_the_left_half_and_the_dots_none() {
        let (pw, ph) = (160, 120);
        let (mut s, gray, _fast, planes) = through_one_plane(pw, ph, 0, 0);
        for live in [Live::Rule, Live::Split, Live::FastBinary] {
            for rot in [0, 1] {
                s.set_lab(Lab { live, ..Lab::default() });
                s.set_rotation(rot);
                let (lw, lh) = s.logical();
                let paper = plain(lw, lh, 200);
                s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
                // a pen update across the middle in which the core changed nothing (a stroke's
                // damage is larger than its ink)
                let r = Rect { x: lw / 2 - 10, y: 10, w: 20, h: 12 };
                s.present(&paper, r, RefreshMode::Fast, false);
                let plane = plane_of(gray, &s);
                let mut dots = 0;
                for ly in r.y..r.y + r.h {
                    for lx in r.x..r.x + r.w {
                        let got = plane[panel_index(&s, lx, ly)];
                        let by_rule = match live {
                            Live::Rule => true,
                            Live::Split => lx < lw / 2,
                            Live::FastBinary => false,
                        };
                        if by_rule {
                            assert_eq!(got, 200 >> 4, "{live:?} rot {rot}: {lx},{ly} as the gray update left it");
                        } else {
                            assert_eq!(got, dot_whole(200, lx, ly, false), "{live:?} rot {rot}: {lx},{ly} dithered whole");
                            dots += 1;
                        }
                    }
                }
                let want = match live {
                    Live::Rule => 0,
                    Live::Split => r.w / 2 * r.h,
                    Live::FastBinary => r.w * r.h,
                };
                assert_eq!(dots, want, "{live:?} rot {rot}");
                // the fast kind's mode and flags either way
                assert_eq!(took(planes).last().unwrap().4, DIRECT_MODE);
                assert_eq!(*took_flags(planes).last().unwrap(), DIRECT_FLAGS);
            }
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
        s.shared.as_mut().unwrap().write()[at(41, 31)] = 77;
        s.owed_gray = owed;
        s.settle_owed();
        assert_eq!((s.owed_gray, s.shadow.image[at(41, 31)], s.shadow.sent[at(41, 31)]), (RECT_EMPTY, 255 - 77, 77));
        // The repaint after the system's toolbar: the whole record from the shared screen, known.
        s.shared.as_mut().unwrap().write()[at(100, 100)] = 30;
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
    fn the_shell_hears_of_a_turn_once_its_first_whole_picture_went_out() {
        let (pw, ph) = (64, 48);
        let (mut s, _gray, _fast, _planes) = through_stand_ins(pw, ph, 0, 0);
        let page = plain(pw, ph, 200);
        s.present(&page, Rect { x: 0, y: 0, w: pw, h: ph }, RefreshMode::Full, false);
        assert!(!s.relayer_now, "no turn yet");
        // a call that turns nothing says nothing
        s.set_rotation(0);
        s.present(&page, Rect { x: 0, y: 0, w: pw, h: ph }, RefreshMode::Full, false);
        assert!(!s.relayer_now);
        // a turn: not at the turn itself, nor at a part of the screen, but at the whole picture
        s.set_rotation(1);
        assert!(!s.relayer_now);
        let turned = plain(ph, pw, 180);
        s.present(&turned, Rect { x: 0, y: 0, w: 10, h: 10 }, RefreshMode::Ui, false);
        assert!(!s.relayer_now, "a part of the screen is not the turn's picture");
        s.present(&turned, Rect { x: 0, y: 0, w: ph, h: pw }, RefreshMode::Full, false);
        assert!(std::mem::take(&mut s.relayer_now), "the turn's whole picture went out");
        // and its clean is due a moment later, once
        let wait = s.turn_clean_wait(now_ms()).expect("a clean is due after the turn");
        assert!(wait > TURN_CLEAN_MS / 2 && wait <= TURN_CLEAN_MS, "{wait}");
        s.turn_clean_at = now_ms().wrapping_sub(1).max(1);
        assert_eq!(s.turn_clean_wait(now_ms()), Some(0));
        s.turn_clean_take();
        assert_eq!(s.turn_clean_wait(now_ms()), None);
        // once for each turn
        s.present(&turned, Rect { x: 0, y: 0, w: ph, h: pw }, RefreshMode::Full, false);
        assert!(!s.relayer_now);
        s.set_rotation(0);
        s.present(&page, Rect { x: 0, y: 0, w: pw, h: ph }, RefreshMode::Full, false);
        assert!(s.relayer_now, "the turn back");
    }

    #[test]
    fn a_turns_whole_pictures_want_no_clean_of_their_own_for_a_moment() {
        let (pw, ph) = (64, 48);
        let (mut s, _gray, _fast, _planes) = through_stand_ins(pw, ph, 0, 0);
        let page = plain(pw, ph, 200);
        let whole = Rect { x: 0, y: 0, w: pw, h: ph };
        assert!(matches!(s.present(&page, whole, RefreshMode::Full, false), Word::Flash), "a Full wants its clean");
        // the turn's whole picture, and the core's repeat of it just after: the system's redraw of
        // the shell's layer is their clean
        s.set_rotation(1);
        let turned = plain(ph, pw, 150);
        let twhole = Rect { x: 0, y: 0, w: ph, h: pw };
        assert!(matches!(s.present(&turned, twhole, RefreshMode::Full, false), Word::None), "the turn's Full");
        assert!(s.relayer_now);
        let again = plain(ph, pw, 120);
        assert!(matches!(s.present(&again, twhole, RefreshMode::Full, false), Word::None), "its repeat");
        // (unchanged, it still wants none)
        assert!(matches!(s.present(&again, twhole, RefreshMode::Full, false), Word::None), "its repeat, unchanged");
        // a part of the screen of half or more is not the turn's picture: its clean as ever
        let mut part = again.clone();
        for v in part.px.iter_mut() {
            *v = 90;
        }
        assert!(matches!(s.present(&part, Rect { x: 0, y: 0, w: ph, h: pw / 2 + 1 }, RefreshMode::Ui, false), Word::Flash));
        // the moment over, a whole picture wants its clean again
        s.turn_quiet_until = now_ms().wrapping_sub(1).max(1);
        assert!(matches!(s.present(&turned, twhole, RefreshMode::Full, false), Word::Flash), "after the moment");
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
        assert_eq!(s.by_rule_until(100), 100, "the default: by the rule, across the whole width");
        assert_eq!(s.lut, Lut::default());
        let mut s = bare(12, 20, 0);
        s.pen_timed = 5;
        s.set_lab(Lab { live: Live::Split, ..Lab::default() });
        assert_eq!((s.pen_timed, s.by_rule_until(100), s.lab_told), (0, 50, true), "the new way is timed in the log again");
        s.pen_timed = 3;
        s.set_lab(s.lab());
        assert_eq!(s.pen_timed, 3, "the same settings again change nothing");
        s.set_lab(Lab { live: Live::Split, tone: lab::Tone::Darker(2), ..Lab::default() });
        assert_eq!((s.by_rule_until(100), s.lut.clone()), (50, Lut::of(lab::Tone::Darker(2))));
        s.set_lab(Lab { live: Live::FastBinary, ..Lab::default() });
        assert_eq!(s.by_rule_until(100), 0, "the dots: the rule nowhere");
        s.set_lab(Lab::default());
        assert_eq!((s.by_rule_until(100), s.lut.clone()), (100, Lut::default()), "Restore: the defaults");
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
        s.shared.as_mut().unwrap().write()[(5 * w + 5) as usize] = 255 - 128;
        assert!(s.repaint());
        let plane = plane_of(gray, &s);
        assert_eq!(plane[(5 * w + 5) as usize], lut.get(128) >> 4);
        assert!(plane.iter().zip(s.shared.as_mut().unwrap().bytes().iter()).all(|(p, k)| *p == lut.get(255 - k) >> 4));
        s.shared.as_mut().unwrap().write()[(6 * w + 6) as usize] = 255 - 200;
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
        for live in [Live::FastBinary, Live::Split, Live::Rule] {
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
    fn a_region_clean_is_asked_again_once_staged_and_one_stopped_there_keeps_its_area() {
        let (w, h) = (160, 120);
        let (mut s, gray, _fast, planes) = through_one_plane(w, h, 8, 4);
        let path = share(&mut s, "clean-stopped");
        s.set_lab(Lab::default());
        let c = numbered(w, h);
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        s.flashed();
        let a = Rect { x: 10, y: 10, w: 30, h: 20 };
        s.present(&c, a, RefreshMode::Ui, false);
        assert!(s.shadow.known);
        assert_eq!(s.clean_area, a);
        // what live ink left in the plane inside the area: the staging puts the shared screen's gray
        // back there before the clean is asked again
        let at = ((4 + 15) * 1920 + 8 + 15) as usize;
        s.planes.as_mut().unwrap().plane(0)[at] = 1;
        let ink = s.shared.as_mut().unwrap().bytes()[(15 * w + 15) as usize];
        let frames = took(planes).len();
        let mut asked = 0;
        let got = s.region_clean_with(&mut || {
            asked += 1;
            // SAFETY: as in took: the stand-in is leaked, and only this thread touches it.
            let staged = unsafe { (&(*gray).buf)[at] };
            assert_eq!(staged, (255 - ink) >> 4, "staged before it is asked");
            assert_eq!(took(planes).len(), frames, "asked before the driver's call");
            Some("the system's window came over the app".to_string())
        });
        // stopped there: no call, the area waits for the next clean, the record is not trusted
        assert_eq!((got, asked), (Cleaned::Stopped, 1));
        assert_eq!(took(planes).len(), frames);
        assert_eq!(s.clean_area, a);
        assert!(!s.shadow.known);
        assert_eq!(s.shadow.lost_to, "a region clean stopped before the driver");
        // the next one goes, over the same area
        assert_eq!(s.region_clean_with(&mut || None), Cleaned::Sent(a));
        assert_eq!(&took(planes)[frames..], &[(8 + a.x, 4 + a.y, 8 + a.x + a.w, 4 + a.y + a.h, 3)][..]);
        // none to make (the lab's flash): not asked at all
        s.set_lab(Lab { clean: lab::Clean::Flash, ..Lab::default() });
        let mut asked = 0;
        assert_eq!(s.region_clean_with(&mut || {
            asked += 1;
            None
        }), Cleaned::Nothing);
        assert_eq!(asked, 0);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_whole_panel_clean_staged_in_strips_gives_the_plane_and_record_of_one_pass_and_is_asked_after_each() {
        // five strips of CLEAN_STRIP_ROWS, the last of 44 rows, at (8, 4) of the panel
        let (w, h) = (160, 300);
        assert_eq!((h + CLEAN_STRIP_ROWS - 1) / CLEAN_STRIP_ROWS, 5);
        for invert in [false, true] {
            let (mut s, gray, _fast, planes) = through_one_plane(w, h, 8, 4);
            let path = share(&mut s, "clean-strips");
            s.set_lab(Lab { tone: lab::Tone::Darker(1), ..Lab::default() });
            s.invert = invert;
            let lut = Lut::of(lab::Tone::Darker(1));
            // a shared screen of every gray, and a plane of none a staging gives (its bytes are 4 bits)
            let ink: Vec<u8> = (0..w * h).map(|i| ((i % w) * 7 + (i / w) * 13) as u8).collect();
            s.shared.as_mut().unwrap().write().copy_from_slice(&ink);
            s.planes.as_mut().unwrap().plane(0).fill(0xAA);
            s.warm_flipped = Some([0, 255]);
            assert_eq!(s.clean_area, RECT_EMPTY);
            // the one pass the strips are held to: every pixel's toned gray in the plane, the
            // panel's gray in the record, and the core's (before inversion)
            let one_pass = |i: usize| {
                let v = 255 - ink[i];
                (lut.get(v) >> 4, v, if invert { 255 - v } else { v })
            };
            let frames = took(planes).len();
            let mut asked = 0;
            let got = s.region_clean_with(&mut || {
                asked += 1;
                // asked after each strip, before the driver's call: the rows of the strips so far
                // staged, the rest not yet
                let rows = (asked * CLEAN_STRIP_ROWS).min(h);
                assert_eq!(buf_at(gray, ((4 + rows - 1) * 1920 + 8 + 3) as usize), one_pass(((rows - 1) * w + 3) as usize).0, "ask {asked}");
                if rows < h {
                    assert_eq!(buf_at(gray, ((4 + rows) * 1920 + 8 + 3) as usize), 0xAA, "ask {asked}");
                }
                assert_eq!(took(planes).len(), frames, "ask {asked}: before the driver's call");
                None
            });
            assert_eq!((got, asked), (Cleaned::Sent(Rect { x: 0, y: 0, w, h }), 5), "invert {invert}");
            assert_eq!(&took(planes)[frames..], &[(8, 4, 8 + w, 4 + h, 3)][..], "one region update of the whole");
            for (i, &level) in plane_of(gray, &s).iter().enumerate() {
                assert_eq!((level, s.shadow.image[i], s.shadow.sent[i]), one_pass(i), "pixel {i}, invert {invert}");
            }
            // the record holds for the whole panel, and the keep-awake's pixels are the picture's
            assert!(s.shadow.known);
            assert_eq!(s.warm_flipped, None);
            drop(s);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn a_stop_between_strips_leaves_no_driver_call_the_area_kept_and_the_rest_unstaged() {
        let (w, h) = (160, 300);
        let (mut s, gray, _fast, planes) = through_one_plane(w, h, 8, 4);
        let path = share(&mut s, "clean-strips-stopped");
        s.set_lab(Lab::default());
        let c = numbered(w, h);
        s.present(&c, Rect { x: 0, y: 0, w, h }, RefreshMode::Ui, false);
        s.flashed();
        assert!(s.shadow.known);
        // an area of four strips, rows 10 to 259, with what live ink left in the plane over it
        let a = Rect { x: 10, y: 10, w: 100, h: 250 };
        s.clean_area = a;
        s.planes.as_mut().unwrap().plane(0).fill(0xAA);
        s.warm_flipped = Some([0, 255]);
        let row = |y: i32| ((4 + y) * 1920 + 8 + 20) as usize;
        let frames = took(planes).len();
        let mut asked = 0;
        let got = s.region_clean_with(&mut || {
            asked += 1;
            (asked == 2).then(|| "the system's window came over the app".to_string())
        });
        // stopped at the second ask: two strips staged, the rest not, no call, the area waits for
        // the next clean, and the record is not trusted
        assert_eq!((got, asked), (Cleaned::Stopped, 2));
        assert_eq!(took(planes).len(), frames);
        let ink = s.shared.as_mut().unwrap().bytes()[((a.y + 2 * CLEAN_STRIP_ROWS - 1) * w + 20) as usize];
        assert_eq!(buf_at(gray, row(a.y + 2 * CLEAN_STRIP_ROWS - 1)), (255 - ink) >> 4, "the second strip's last row staged");
        assert_eq!((buf_at(gray, row(a.y + 2 * CLEAN_STRIP_ROWS)), buf_at(gray, row(a.y + a.h - 1))), (0xAA, 0xAA), "the third and fourth not");
        assert_eq!(s.clean_area, a);
        assert!(!s.shadow.known);
        assert_eq!(s.shadow.lost_to, "a region clean stopped before the driver");
        assert_eq!(s.warm_flipped, Some([0, 255]), "the keep-awake's row is not the area's");
        // a whole-panel clean stopped at its first ask leaves the keep-awake's pixels as they were:
        // their row, the panel's last, was never staged
        s.clean_area = RECT_EMPTY;
        let mut asked = 0;
        assert_eq!(s.region_clean_with(&mut || {
            asked += 1;
            Some("the panel went away".to_string())
        }), Cleaned::Stopped);
        assert_eq!((asked, s.warm_flipped, took(planes).len()), (1, Some([0, 255]), frames));
        // the next one goes, over the area kept, asked after each of its four strips
        s.clean_area = a;
        let mut asked = 0;
        assert_eq!(s.region_clean_with(&mut || {
            asked += 1;
            None
        }), Cleaned::Sent(a));
        assert_eq!(asked, 4);
        assert_eq!(&took(planes)[frames..], &[(8 + a.x, 4 + a.y, 8 + a.x + a.w, 4 + a.y + a.h, 3)][..]);
        assert_eq!(plane_of(gray, &s)[((a.y + a.h - 1) * w + 20) as usize], (255 - s.shared.as_mut().unwrap().bytes()[((a.y + a.h - 1) * w + 20) as usize]) >> 4);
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

    // ---- the core's own strokes on its own paper ----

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

    // ---- the panel itself (the stand-in's copy of what the driver took) ----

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

    /// `shows` without the record's core grays: the plane holds what the record says the panel was
    /// told (toned), and the panel shows the plane.
    fn told_shows(s: &Screen, gray: *mut StandIn, what: &str) {
        let (panel, plane) = (panel_of(gray, s), plane_of(gray, s));
        let bad: Vec<usize> = (0..panel.len()).filter(|&i| plane[i] != s.lut.get(s.shadow.image[i]) >> 4 || panel[i] != plane[i]).collect();
        assert!(bad.is_empty(), "{what}: {} pixels, the first at {:?}", bad.len(), bad.first().map(|&i| (i as i32 % s.w, i as i32 / s.w)));
    }

    /// The core's picture `c` with `r` (logical) put back to `paper`.
    fn put_back(c: &mut Canvas, paper: &Canvas, r: Rect) {
        for ly in r.y..r.y + r.h {
            for lx in r.x..r.x + r.w {
                c.px[(ly * c.stride + lx) as usize] = gray_at(paper, lx, ly);
            }
        }
    }

    /// One screen on one plane: turned `rot`, inverted or not, the lab as given, a Seyes page drawn
    /// whole (the panel shows it), and a shared screen (its path, to remove).
    fn seyes_page(lab: Lab, rot: i32, invert: bool, name: &str) -> (Screen, *mut StandIn, *mut StandIn, Canvas, std::path::PathBuf) {
        let (s, gray, _fast, planes, paper, path) = seyes_page_all(lab, rot, invert, name);
        (s, gray, planes, paper, path)
    }
    /// `seyes_page`, with the fast session's stand-in too (the keep-awake's): (the screen, the gray
    /// stand-in, the fast one, the planes', the page, the shared screen's path).
    #[allow(clippy::type_complexity)]
    fn seyes_page_all(lab: Lab, rot: i32, invert: bool, name: &str) -> (Screen, *mut StandIn, *mut StandIn, *mut StandIn, Canvas, std::path::PathBuf) {
        let (mut s, gray, fast, planes) = through_one_plane(240, 180, 8, 4);
        let path = share(&mut s, name);
        s.set_rotation(rot);
        s.set_lab(lab);
        s.set_invert(invert);
        let (lw, lh) = s.logical();
        let paper = seyes(lw, lh);
        s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
        shows(&s, gray, &paper, "the page");
        assert!(s.shadow.known);
        (s, gray, fast, planes, paper, path)
    }

    #[test]
    fn the_panel_shows_the_record_after_every_settle_in_every_turn() {
        let ways = [
            (lab::Tone::Off, false, Live::Rule),
            (lab::Tone::Darker(2), false, Live::Rule),
            (lab::Tone::Off, true, Live::Rule),
            (lab::Tone::Darker(1), true, Live::Rule),
            (lab::Tone::Off, false, Live::FastBinary),
            (lab::Tone::Darker(1), true, Live::Split),
        ];
        for rot in 0..4 {
            for (tone, invert, live) in ways {
                let what = format!("rot {rot}, tone {tone:?}, invert {invert}, live {live:?}");
                let lab = Lab { live, tone, ..Lab::default() };
                let (mut s, gray, planes, paper, path) = seyes_page(lab, rot, invert, &format!("panel-{rot}-{invert}-{tone:?}-{live:?}"));
                let (pw, ph) = (s.w, s.h);
                let (lw, lh) = s.logical();
                let mut c = paper.clone();
                // a ballpoint word, a pencil line, a highlighter over the word: each settled
                let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.3, true);
                s.present(&c, word, RefreshMode::Ui, false);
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
                // (a Ui while that update is owed), then its settle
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
        let (mut s, gray, planes, paper, path) = seyes_page(Lab::default(), 0, false, "owed-across-ui");
        let (lw, lh) = s.logical();
        let mut c = paper.clone();
        let mut refuse = |_: &Screen, _: &Canvas, _: Rect| refuse_next(planes);
        refuse_next(planes);
        let word = write_with(&mut s, &mut c, TOOL_BALLPOINT, 11, 16.0, 120.0, lh as f32 * 0.5, true, None, Some(&mut refuse));
        refuse_times(planes, 0);
        assert!(s.owed_pen);
        let owed = s.owed_fast;
        assert!(!rect_is_empty(owed) && rect_contains_rect(word, owed), "{owed:?} in {word:?}");
        // the toolbar changes far from the word, a Ui while the word's pen update is owed: it goes
        // out, and the pen's update owed outside it stays owed
        let toolbar = Rect { x: lw - 30, y: 4, w: 20, h: 20 };
        assert!(!rect_overlaps(toolbar, word));
        for ly in toolbar.y..toolbar.y + toolbar.h {
            for lx in toolbar.x..toolbar.x + toolbar.w {
                c.px[(ly * c.stride + lx) as usize] = 40;
            }
        }
        let grays = took(gray).len();
        s.present(&c, toolbar, RefreshMode::Ui, false);
        assert_eq!(&took(gray)[grays..], &[(8 + toolbar.x, 4 + toolbar.y, 8 + toolbar.x + toolbar.w, 4 + toolbar.y + toolbar.h, 7)][..]);
        records_hold(&s, gray, &c, "the toolbar");
        assert_eq!((s.owed_pen, s.owed_fast), (true, owed), "the pen's update is still owed");
        // the word's settle takes it along: the panel shows the word, and nothing is owed
        s.present(&c, word, RefreshMode::Ui, false);
        let sent = *took(gray).last().unwrap();
        assert!(rect_contains_rect(Rect { x: sent.0 - 8, y: sent.1 - 4, w: sent.2 - sent.0, h: sent.3 - sent.1 }, owed), "{sent:?} does not cover {owed:?}");
        shows(&s, gray, &c, "the word settled");
        assert_eq!((s.owed_pen, s.owed_fast), (false, RECT_EMPTY));
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn live_inks_flags_go_with_the_pens_updates_only() {
        for live in [Live::Rule, Live::FastBinary, Live::Split] {
            let lab = Lab { live, live_flags: 5, ..Lab::default() };
            let (mut s, _gray, planes, paper, path) = seyes_page(lab, 0, false, &format!("flags-{live:?}"));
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

    // ---- the settle (the core's display_settle_area: the record against the screen) ----

    /// The settle as lib.rs walks it (`settle_with`), with no news from the shell and no pump: the
    /// answer for r.
    fn settle(s: &mut Screen, c: &Canvas, r: Rect) -> Rect {
        let scan = match s.settle_begin(c, r) {
            Ok(scan) => scan,
            Err(why) => {
                s.settle_whole(why);
                return r;
            }
        };
        let mut out_of_range = false;
        let found = settle_area_strips(
            scan.c,
            |y0, y1| {
                if s.settle_stamp() != scan.stamp {
                    return None;
                }
                let found = s.settle_strip(c, &scan, y0, y1);
                out_of_range = found.is_none();
                found
            },
            || {},
        );
        s.settle_end(c, &scan, found, r, out_of_range)
    }

    /// The box of the pixels of r (logical) whose level as a gray update would stage it (inverted,
    /// toned) differs from the level the record says the panel shows, pixel by pixel.
    fn differing(s: &Screen, c: &Canvas, r: Rect) -> Rect {
        let (lw, lh) = s.logical();
        let r = rect_intersect(r, Rect { x: 0, y: 0, w: lw, h: lh });
        let mut found = RECT_EMPTY;
        for ly in r.y..r.y + r.h {
            for lx in r.x..r.x + r.w {
                let v = gray_at(c, lx, ly);
                let v = if s.invert { 255 - v } else { v };
                if s.lut.get(v) >> 4 != s.lut.get(s.shadow.image[panel_index(s, lx, ly)]) >> 4 {
                    found = rect_union(found, Rect { x: lx, y: ly, w: 1, h: 1 });
                }
            }
        }
        found
    }

    /// The core's settle rect for strokes whose damage was `d`: grown as its page_to_screen grows a
    /// page rect, and clipped to the logical screen.
    fn settle_rect(s: &Screen, d: Rect) -> Rect {
        let (lw, lh) = s.logical();
        rect_intersect(Rect { x: d.x - 2, y: d.y - 2, w: d.w + 5, h: d.h + 5 }, Rect { x: 0, y: 0, w: lw, h: lh })
    }

    /// The core's c with r (logical) one gray.
    fn fill(c: &mut Canvas, r: Rect, v: u8) {
        for ly in r.y..r.y + r.h {
            for lx in r.x..r.x + r.w {
                c.px[(ly * c.stride + lx) as usize] = v;
            }
        }
    }

    /// xorshift32
    fn rnd(seed: &mut u32) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed
    }

    #[test]
    fn a_settle_after_solid_ink_is_quiet_in_every_turn_tone_and_inversion() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        for rot in 0..4 {
            for tone in [lab::Tone::Off, lab::Tone::Darker(0), lab::Tone::Darker(1)] {
                for invert in [false, true] {
                    let what = format!("rot {rot}, tone {tone:?}, invert {invert}");
                    let (mut s, gray, _planes, paper, path) = seyes_page(Lab { tone, ..Lab::default() }, rot, invert, &format!("quiet-{rot}-{tone:?}-{invert}"));
                    let (lw, lh) = s.logical();
                    let mut c = paper.clone();
                    let grays = took(gray).len();
                    let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 - 16.0, lh as f32 * 0.4, true);
                    // (the core drew it Solid: black where it drew, the page as it was elsewhere)
                    let (mut black, mut other) = (0, 0);
                    for ly in word.y..word.y + word.h {
                        for lx in word.x..word.x + word.w {
                            match gray_at(&c, lx, ly) {
                                0 => black += 1,
                                v if v != gray_at(&paper, lx, ly) => other += 1,
                                _ => {}
                            }
                        }
                    }
                    assert!(black > 100 && other == 0, "{what}: {black} black, {other} neither black nor the page");
                    let r = settle_rect(&s, word);
                    assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "{what}");
                    assert_eq!(took(gray).len(), grays, "{what}: no gray update");
                    shows(&s, gray, &c, &what);
                    assert_eq!((s.settles.quiet, s.settles.part), (1, 0), "{what}");
                    drop(s);
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }

    #[test]
    fn sending_only_the_answer_leaves_the_panel_as_sending_the_rect_whole() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        for (rot, tone, invert) in [(0, lab::Tone::Off, false), (1, lab::Tone::Darker(1), false), (2, lab::Tone::Off, true), (3, lab::Tone::Darker(2), true)] {
            let what = format!("rot {rot}, tone {tone:?}, invert {invert}");
            // Two screens, the same writing on each: a ballpoint word, a pencil word, a highlighter
            // over the ballpoint, an erase across them, a shape's hold preview drawn and taken back
            // (lighter pixels in a live frame), a ballpoint word above and one below, and a gray the
            // core's compose changed within its untoned level (239 to 224, which a tone tells apart).
            let scene = |name: &str| {
                let (mut s, gray, _planes, paper, path) = seyes_page(Lab { tone, ..Lab::default() }, rot, invert, &format!("{name}-{rot}-{invert}"));
                let (lw, lh) = s.logical();
                let (lwf, lhf) = (lw as f32, lh as f32);
                let mut c = paper.clone();
                let toned = Rect { x: lw - 30, y: lh * 9 / 10, w: 12, h: 6 };
                fill(&mut c, toned, if invert { 255 - 239 } else { 239 });
                s.present(&c, toned, RefreshMode::Ui, false);
                fill(&mut c, toned, if invert { 255 - 224 } else { 224 });
                let mut r = rect_union(toned, write(&mut s, &mut c, TOOL_BALLPOINT, 6, 16.0, lwf - 16.0, lhf * 0.1, true));
                r = rect_union(r, write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lwf - 16.0, lhf * 0.3, true));
                r = rect_union(r, write(&mut s, &mut c, TOOL_PENCIL, 8, 16.0, lwf - 16.0, lhf * 0.55, true));
                r = rect_union(r, write(&mut s, &mut c, TOOL_HIGHLIGHTER, 9, 16.0, lwf * 0.6, lhf * 0.32, true));
                let rubbed = Rect { x: lw / 2 - 10, y: lh / 5, w: 20, h: lh / 2 };
                put_back(&mut c, &paper, rubbed);
                s.present(&c, rubbed, RefreshMode::Fast, false);
                r = rect_union(r, rubbed);
                let shape = Rect { x: lw / 4, y: lh / 2, w: 30, h: 12 };
                s.set_pen_mode(true);
                fill(&mut c, shape, 0);
                s.present(&c, shape, RefreshMode::Fast, false);
                put_back(&mut c, &paper, Rect { x: shape.x + 4, y: shape.y + 3, w: shape.w - 8, h: shape.h - 6 });
                s.set_pen_mode(false);
                s.present(&c, shape, RefreshMode::Fast, false);
                r = rect_union(r, shape);
                r = rect_union(r, write(&mut s, &mut c, TOOL_BALLPOINT, 10, 16.0, lwf - 16.0, lhf * 0.85, true));
                let r = settle_rect(&s, r);
                (s, gray, c, r, path)
            };
            let (mut a, gray_a, c, r, path_a) = scene("answer");
            let (mut b, gray_b, c_b, r_b, path_b) = scene("whole");
            assert!(c.px == c_b.px && r == r_b, "{what}: the same scene");
            let d = settle(&mut a, &c, r);
            assert!(!rect_is_empty(d) && rect_contains_rect(r, d) && d.h < r.h, "{what}: {d:?} of {r:?}");
            a.present(&c, d, RefreshMode::Ui, false);
            b.present(&c, r, RefreshMode::Ui, false);
            let (pa, pb) = (panel_of(gray_a, &a), panel_of(gray_b, &b));
            let bad: Vec<usize> = (0..pa.len()).filter(|&i| pa[i] != pb[i]).collect();
            assert!(bad.is_empty(), "{what}: {} pixels differ, the first at {:?} ({} sent alone, {} with the rect)", bad.len(), bad.first().map(|&i| (i as i32 % a.w, i as i32 / a.w)), pa[bad[0]], pb[bad[0]]);
            // (the record's `sent`, fbpack's previous, keeps the older gray where the settle found the
            // level the same and sent nothing, as on the core's own devices: only what the panel was
            // told is held to the panel there)
            told_shows(&a, gray_a, &format!("{what}: the answer"));
            shows(&b, gray_b, &c, &format!("{what}: the rect"));
            drop((a, b));
            let _ = std::fs::remove_file(&path_a);
            let _ = std::fs::remove_file(&path_b);
        }
    }

    /// A gray for the core's screen at logical (lx, ly) whose level as staged differs from the one the
    /// record says the panel shows there: white's, or black's where that is the record's.
    fn unlike(s: &Screen, lx: i32, ly: i32) -> u8 {
        let shown = s.lut.get(s.shadow.image[panel_index(s, lx, ly)]) >> 4;
        let v = if shown == 15 { 0 } else { 255 };
        if s.invert {
            255 - v
        } else {
            v
        }
    }

    #[test]
    fn the_answer_is_the_padded_box_of_every_differing_level_and_lighter_counts() {
        for (rot, tone, invert) in [(0, lab::Tone::Off, false), (1, lab::Tone::Darker(0), true), (2, lab::Tone::Darker(2), false), (3, lab::Tone::Off, true)] {
            let what = format!("rot {rot}, tone {tone:?}, invert {invert}");
            let (mut s, _gray, _planes, paper, path) = seyes_page(Lab { tone, ..Lab::default() }, rot, invert, &format!("box-{rot}-{invert}"));
            let (lw, lh) = s.logical();
            let r = Rect { x: 20, y: 30, w: lw - 60, h: lh - 70 };
            let mut c = paper.clone();
            assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "{what}: the page as the panel shows it");
            // two pixels far apart that the panel was not told
            for (lx, ly) in [(40, 50), (lw - 50, lh - 45)] {
                c.px[(ly * c.stride + lx) as usize] = unlike(&s, lx, ly);
            }
            let want = settle_area_pad(differing(&s, &c, r), r);
            assert!(rect_contains_rect(want, Rect { x: 40, y: 50, w: lw - 89, h: lh - 94 }), "{what}: both differ: {want:?}");
            assert_eq!(settle(&mut s, &c, r), want, "{what}");
            // a pixel on the rect's left edge that the panel was told, then put back (an undo, a shape
            // snapped): counted, and the margin clipped to the rect
            let ly = r.y + 10;
            let at = (ly * c.stride + r.x) as usize;
            c.px[at] = unlike(&s, r.x, ly);
            s.present(&c, Rect { x: r.x, y: ly, w: 1, h: 1 }, RefreshMode::Ui, false);
            c.px[at] = gray_at(&paper, r.x, ly);
            let d = settle(&mut s, &c, r);
            assert_eq!(d, settle_area_pad(differing(&s, &c, r), r), "{what}");
            assert!(d.x == r.x && rect_contains_rect(d, Rect { x: r.x, y: ly, w: 1, h: 1 }), "{what}: {d:?}");
            s.present(&paper, Rect { x: r.x, y: ly, w: 1, h: 1 }, RefreshMode::Ui, false);
            // the rect asked is all that is judged: the pixels outside it change nothing
            let mut outside = paper.clone();
            outside.px[(5 * outside.stride + 5) as usize] = unlike(&s, 5, 5);
            assert_eq!(settle(&mut s, &outside, r), RECT_EMPTY, "{what}");
            assert_eq!(settle(&mut s, &outside, Rect { x: 0, y: 0, w: 20, h: 20 }), Rect { x: 2, y: 2, w: 7, h: 7 }, "{what}");
            // a gray within a level of the panel's is no difference: 250 over the paper's white
            if tone == lab::Tone::Off {
                let mut near = paper.clone();
                let (wx, wy) = (r.x..r.x + r.w).flat_map(|x| (r.y..r.y + r.h).map(move |y| (x, y))).find(|&(x, y)| gray_at(&paper, x, y) == 255).expect("white paper");
                near.px[(wy * near.stride + wx) as usize] = 250;
                assert_eq!(settle(&mut s, &near, r), RECT_EMPTY, "{what}: 250 over 255");
                near.px[(wy * near.stride + wx) as usize] = 239;
                assert_eq!(settle(&mut s, &near, r), settle_area_pad(Rect { x: wx, y: wy, w: 1, h: 1 }, r), "{what}: 239 over 255");
            }
            drop(s);
            let _ = std::fs::remove_file(&path);
        }
    }

    /// The scan of rect c as `settle_begin` sets it up, for a screen with no driver.
    fn scan_of(s: &Screen, c: Rect) -> SettleScan {
        SettleScan { c, stamp: s.settle_stamp(), lvl: s.settle_levels() }
    }

    #[test]
    fn with_no_tone_a_strip_is_the_cores_strip_by_bytes() {
        let (pw, ph) = (37, 53);
        let mut seed = 0x5e77_1e23u32;
        let mut finds = 0;
        for rot in 0..4 {
            for invert in [false, true] {
                let mut s = bare(pw, ph, rot);
                s.invert = invert;
                s.shadow.image = (0..pw * ph).map(|_| rnd(&mut seed) as u8).collect();
                let (lw, lh) = s.logical();
                // the screen as the panel was told it, then a few pixels changed by a random amount
                // (within a level of the panel's or not)
                let mut c = plain(lw, lh, 0);
                for ly in 0..lh {
                    for lx in 0..lw {
                        let told = s.shadow.image[panel_index(&s, lx, ly)];
                        c.px[(ly * c.stride + lx) as usize] = if invert { 255 - told } else { told };
                    }
                }
                for _ in 0..12 {
                    let at = (rnd(&mut seed) as usize) % c.px.len();
                    c.px[at] = c.px[at].wrapping_add((rnd(&mut seed) % 40) as u8);
                }
                for _ in 0..30 {
                    let x = (rnd(&mut seed) % lw as u32) as i32;
                    let y = (rnd(&mut seed) % lh as u32) as i32;
                    let r = Rect { x, y, w: 1 + (rnd(&mut seed) % (lw - x) as u32) as i32, h: 1 + (rnd(&mut seed) % (lh - y) as u32) as i32 };
                    let scan = scan_of(&s, r);
                    let y0 = r.y + (rnd(&mut seed) % r.h as u32) as i32;
                    let y1 = y0 + 1 + (rnd(&mut seed) % (r.y + r.h - y0) as u32) as i32;
                    let row_at = |y: i32| {
                        let (fx0, fy0) = to_fb(rot, pw, ph, r.x, y);
                        let (fx1, fy1) = to_fb(rot, pw, ph, r.x + 1, y);
                        (fy0 as isize * pw as isize + fx0 as isize, (fy1 - fy0) as isize * pw as isize + (fx1 - fx0) as isize)
                    };
                    let want = settle_strip_by_bytes(&c, r, y0, y1, &s.shadow.image, invert, row_at);
                    let got = s.settle_strip(&c, &scan, y0, y1);
                    assert_eq!(got, want, "rot {rot}, invert {invert}, {r:?} rows {y0}..{y1}");
                    finds += got.is_some_and(|f| !rect_is_empty(f)) as u32;
                }
            }
        }
        assert!(finds > 20, "the strips found something now and then: {finds}");
        // With a tone the levels are the tone's: 224 and 239 share a level untoned (14), not toned by
        // darker A (13 and 14); a gray over its own record is the same level either way.
        let mut s = bare(4, 1, 0);
        s.shadow.image = vec![239, 200, 239, 200];
        let mut c = plain(4, 1, 0);
        c.px[..4].copy_from_slice(&[224, 200, 239, 201]);
        let all = Rect { x: 0, y: 0, w: 4, h: 1 };
        assert_eq!(s.settle_strip(&c, &scan_of(&s, all), 0, 1), Some(RECT_EMPTY), "no tone");
        s.set_lab(Lab { tone: lab::Tone::Darker(0), ..Lab::default() });
        assert_eq!((s.lut.get(224) >> 4, s.lut.get(239) >> 4), (13, 14));
        assert_eq!(s.settle_strip(&c, &scan_of(&s, all), 0, 1), Some(Rect { x: 0, y: 0, w: 1, h: 1 }), "darker A");
    }

    #[test]
    fn the_strips_answer_what_one_pass_answers() {
        let mut seed = 0x0333_2023u32;
        for rot in 0..4 {
            let (mut s, _gray, _fast, _planes) = through_one_plane(160, 240, 8, 4);
            let path = share(&mut s, &format!("strips-{rot}"));
            s.set_rotation(rot);
            s.set_lab(Lab::default());
            let (lw, lh) = s.logical();
            let mut page = plain(lw, lh, 255);
            for v in page.px.iter_mut() {
                *v = rnd(&mut seed) as u8;
            }
            s.present(&page, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
            assert!(s.shadow.known);
            let tall = (lh - 1).min(200);
            for h in [1, 63, 64, 65, tall] {
                let r = Rect { x: 3, y: lh - h - 1, w: lw - 9, h };
                for hits in [0, 1, 4] {
                    let mut c = page.clone();
                    for _ in 0..hits {
                        let lx = r.x + (rnd(&mut seed) % r.w as u32) as i32;
                        let ly = r.y + (rnd(&mut seed) % r.h as u32) as i32;
                        c.px[(ly * c.stride + lx) as usize] ^= 0x80;
                    }
                    let what = format!("rot {rot}, {h} rows, {hits} changed");
                    let want = settle_area_pad(differing(&s, &c, r), r);
                    assert_eq!(rect_is_empty(want), hits == 0, "{what}");
                    let scan = s.settle_begin(&c, r).expect("known");
                    let one = s.settle_strip(&c, &scan, r.y, r.y + r.h).map(|f| settle_area_pad(f, r));
                    assert_eq!(one, Some(want), "{what}: one pass");
                    assert_eq!(settle(&mut s, &c, r), want, "{what}: in strips");
                }
            }
            drop(s);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn a_row_outside_the_record_has_no_answer() {
        for rot in [0, 1] {
            let (pw, ph) = (40, 30);
            let mut s = bare(pw, ph, rot);
            s.shadow.image = vec![255u8; (pw * ph) as usize];
            let (lw, lh) = s.logical();
            let c = plain(lw, lh, 255);
            let all = Rect { x: 0, y: 0, w: lw, h: lh };
            assert_eq!(s.settle_strip(&c, &scan_of(&s, all), 0, lh), Some(RECT_EMPTY), "rot {rot}");
            // a record a panel row short: upright the last logical row has no bytes, turned the last
            // column of every logical row
            s.shadow.image.truncate((pw * (ph - 1)) as usize);
            let scan = scan_of(&s, all);
            assert_eq!(s.settle_strip(&c, &scan, 0, lh), None, "rot {rot}");
            if rot == 0 {
                assert_eq!(s.settle_strip(&c, &scan, 0, lh - 1), Some(RECT_EMPTY));
                assert_eq!(s.settle_strip(&c, &scan_of(&s, Rect { x: 0, y: 0, w: lw, h: lh - 1 }), 0, lh - 1), Some(RECT_EMPTY));
            } else {
                assert_eq!(s.settle_strip(&c, &scan_of(&s, Rect { x: 1, y: 0, w: lw - 1, h: lh }), 0, lh), Some(RECT_EMPTY));
            }
            // and the scan in strips answers none then: the rect whole, counted
            assert_eq!(settle_area_strips(all, |y0, y1| s.settle_strip(&c, &scan, y0, y1), || {}), None);
            let r = Rect { x: 1, y: 2, w: 9, h: 8 };
            assert_eq!(s.settle_end(&c, &scan, None, r, true), r);
            assert_eq!(s.settle_end(&c, &scan, None, r, false), r);
            let k = s.settles().whole;
            assert_eq!((k[SettleWhole::RowRange as usize], k[SettleWhole::Changed as usize]), (1, 1), "rot {rot}");
        }
    }

    /// A whole gray picture of c, after which the record holds, and the settle of r is quiet again.
    fn whole_then_quiet(s: &mut Screen, c: &Canvas, r: Rect, what: &str) {
        let (lw, lh) = s.logical();
        s.present(c, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Ui, false);
        assert!(s.shadow.known, "{what}: known after the whole picture");
        assert_eq!(settle(s, c, r), RECT_EMPTY, "{what}: quiet again");
    }

    /// A way the record is lost, by name.
    type Loss<'a> = (&'static str, &'a dyn Fn(&mut Screen));

    #[test]
    fn each_loss_of_the_record_answers_whole_with_its_reason() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, gray, fast, planes, paper, path) = seyes_page_all(Lab::default(), 0, false, "losses");
        let (lw, lh) = s.logical();
        let c = paper.clone();
        let r = Rect { x: 10, y: 10, w: 60, h: 40 };
        let small = Rect { x: 100, y: 60, w: 8, h: 8 };
        // (a change there, so that the gray session's own skip does not keep a gray update from the driver)
        let mut marked = paper.clone();
        fill(&mut marked, small, 0);
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "known: quiet");
        let whole_of = |s: &Screen, why: SettleWhole| s.settles().whole[why as usize];
        // the record not known: no frame known
        let losses: [Loss; 9] = [
            ("a turn to the same quarters", &|s| {
                s.set_rotation(0);
            }),
            ("inversion", &|s| s.set_invert(true)),
            ("inversion back", &|s| s.set_invert(false)),
            ("the system's drawing", &|s| s.stale_all()),
            ("a wake", &|s| s.woke()),
            ("a sleep", &|s| s.slept()),
            ("a large fast frame", &|s| {
                s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Fast, false);
            }),
            ("a tone change", &|s| s.set_lab(Lab { tone: lab::Tone::Darker(1), ..Lab::default() })),
            ("the tone back", &|s| s.set_lab(Lab::default())),
        ];
        let mut no_frame = 0;
        for (what, lose) in losses {
            lose(&mut s);
            assert_eq!(settle(&mut s, &c, r), r, "{what}");
            no_frame += 1;
            assert_eq!(whole_of(&s, SettleWhole::NoFrame), no_frame, "{what}");
            whole_then_quiet(&mut s, &c, r, what);
        }
        // the lab changed in another way: the record holds
        s.set_lab(Lab { live: Live::Split, live_flags: 5, ..Lab::default() });
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "live ink's way is no loss");
        s.set_lab(Lab::default());
        // a real turn: the new logical screen's whole picture
        s.set_rotation(1);
        let turned = seyes(lh, lw);
        let rt = Rect { x: 12, y: 20, w: 50, h: 60 };
        assert_eq!(settle(&mut s, &turned, rt), rt, "a turn");
        no_frame += 1;
        whole_then_quiet(&mut s, &turned, rt, "a turn");
        s.set_rotation(0);
        assert_eq!(settle(&mut s, &c, r), r, "turned back");
        no_frame += 1;
        whole_then_quiet(&mut s, &c, r, "turned back");
        assert_eq!(whole_of(&s, SettleWhole::NoFrame), no_frame);
        // a refusal since a settle last found the record known: a refresh failed, at every settle
        // until a whole gray picture
        let refusals: [Loss; 6] = [
            ("a pen update refused", &|s| {
                fail_next(planes);
                s.set_pen_mode(true);
                s.present(&paper, small, RefreshMode::Fast, false);
                s.set_pen_mode(false);
            }),
            ("a region clean refused", &|s| {
                fail_next(planes);
                assert_eq!(s.region_clean(), Cleaned::Refused);
            }),
            ("a region clean the queue did not take", &|s| {
                refuse_times(planes, 26);
                assert_eq!(s.region_clean(), Cleaned::Busy);
            }),
            ("a gray update refused", &|s| {
                fail_next(gray);
                s.present(&marked, small, RefreshMode::Ui, false);
            }),
            ("a repaint refused", &|s| {
                fail_next(gray);
                assert!(!s.repaint());
            }),
            ("the keep-awake refused", &|s| {
                s.last_update = s.last_update.wrapping_sub(5000);
                fail_next(fast);
                s.keep_warm();
                assert!(s.warm_refused && s.warm_flipped.is_none());
            }),
        ];
        let mut failed = 0;
        for (what, lose) in refusals {
            lose(&mut s);
            assert!(!s.shadow.known, "{what}");
            for again in ["", " (still)"] {
                assert_eq!(settle(&mut s, &c, r), r, "{what}{again}");
                failed += 1;
                assert_eq!(whole_of(&s, SettleWhole::RefreshFailed), failed, "{what}{again}");
            }
            whole_then_quiet(&mut s, &c, r, what);
        }
        // a gray update the queue did not take, then refused when it went again
        refuse_times(gray, 26);
        s.present(&marked, small, RefreshMode::Ui, false);
        assert!(s.shadow.known && !rect_is_empty(s.owed_gray));
        fail_next(gray);
        s.settle_owed();
        assert_eq!((s.owed_gray, s.shadow.known), (RECT_EMPTY, false));
        assert_eq!(settle(&mut s, &c, r), r, "an owed gray update refused");
        failed += 1;
        whole_then_quiet(&mut s, &c, r, "an owed gray update refused");
        assert_eq!(whole_of(&s, SettleWhole::RefreshFailed), failed);
        // a large fast frame the queue did not take, then refused when asked again: a refresh
        // failed (not only the frame's own loss of the record) until the frame has gone the gray
        // way at the next round and a whole gray picture followed
        refuse_next(planes);
        s.present(&paper, Rect { x: 0, y: 0, w: lw, h: lh }, RefreshMode::Fast, false);
        assert!(s.owed_direct);
        fail_next(planes);
        s.settle_owed();
        assert_eq!((s.owed_direct, s.shadow.known), (false, false));
        for again in ["", " (still)"] {
            assert_eq!(settle(&mut s, &c, r), r, "a large fast frame refused when asked again{again}");
            failed += 1;
            assert_eq!(whole_of(&s, SettleWhole::RefreshFailed), failed, "a large fast frame refused when asked again{again}");
        }
        s.settle_owed();
        assert_eq!(s.owed_gray, RECT_EMPTY);
        whole_then_quiet(&mut s, &c, r, "a large fast frame refused when asked again");
        // the refusals are behind a settle that found the record known: a loss now is no frame known
        s.stale_all();
        assert_eq!(settle(&mut s, &c, r), r, "the system's drawing after the refusals");
        no_frame += 1;
        assert_eq!(whole_of(&s, SettleWhole::NoFrame), no_frame);
        whole_then_quiet(&mut s, &c, r, "the system's drawing after the refusals");
        // the log's line: every count (quiet: the first, one after each loss and each refusal, and
        // the lab's other change), the reasons that occurred, the Ink edges in force
        assert_eq!((s.settles().quiet, no_frame, failed), (22, 12, 15));
        assert_eq!(
            s.settles_line().as_deref(),
            Some("display: settles so far: quiet 22, part 0, whole 27 (no frame known 12, a refresh failed 15); ink edges solid")
        );
        assert_eq!(s.settles_line(), None, "nothing rose since");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn what_the_drivers_queue_still_owes_is_in_the_answer() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, gray, planes, paper, path) = seyes_page(Lab::default(), 0, false, "owed-answer");
        let (lw, lh) = s.logical();
        let mut c = paper.clone();
        // a word whose every pen update the queue refused: written into the plane and the record
        // before the driver said no, owed since, and not on the panel
        let mut refuse = |_: &Screen, _: &Canvas, _: Rect| refuse_next(planes);
        refuse_next(planes);
        let word = write_with(&mut s, &mut c, TOOL_BALLPOINT, 11, 16.0, 120.0, lh as f32 * 0.5, true, None, Some(&mut refuse));
        refuse_times(planes, 0);
        assert!(s.owed_pen);
        let owed = s.to_logical(s.owed_fast);
        let r = settle_rect(&s, word);
        assert_eq!(differing(&s, &c, r), RECT_EMPTY, "the record has the word: no level differs");
        let d = settle(&mut s, &c, r);
        assert!(rect_contains_rect(d, rect_intersect(owed, r)), "{d:?} does not cover {owed:?}");
        s.present(&c, d, RefreshMode::Ui, false);
        assert!(!s.owed_pen, "taken off the books");
        shows(&s, gray, &c, "the owed word settled");
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "nothing owed now");
        // a gray update (the toolbar's) the queue would not take: owed, the record has it
        let toolbar = Rect { x: lw - 40, y: 10, w: 24, h: 24 };
        fill(&mut c, toolbar, 40);
        refuse_times(gray, 26);
        s.present(&c, toolbar, RefreshMode::Ui, false);
        assert_eq!(s.owed_gray, toolbar);
        let r = Rect { x: lw - 60, y: 0, w: 60, h: 60 };
        assert_eq!(differing(&s, &c, r), RECT_EMPTY, "the record has the toolbar");
        let d = settle(&mut s, &c, r);
        assert!(rect_contains_rect(d, toolbar), "{d:?}");
        s.present(&c, d, RefreshMode::Ui, false);
        shows(&s, gray, &c, "the owed gray update settled");
        s.settle_owed();
        assert_eq!(s.owed_gray, RECT_EMPTY);
        shows(&s, gray, &c, "and sent again from the shared screen");
        assert_eq!(s.settles().part, 2);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_quiet_answer_ends_the_pen_modes_tail() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, _gray, planes, paper, path) = seyes_page(Lab { live_flags: 5, ..Lab::default() }, 0, false, "tail");
        let (lw, lh) = s.logical();
        let mut c = paper.clone();
        let before = took(planes).len();
        let word = write(&mut s, &mut c, TOOL_BALLPOINT, 7, 16.0, lw as f32 / 2.0, lh as f32 * 0.4, true);
        assert!(took_flags(planes)[before..].iter().all(|f| *f == 5), "the pen's in flags 5");
        // the pen mode on and off with no last frame after it (the lift had nothing left to flush):
        // its tail is left for the next present
        s.set_pen_mode(true);
        s.set_pen_mode(false);
        assert!(s.pen_tail);
        let r = settle_rect(&s, word);
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY);
        assert!(!s.pen_tail, "the quiet answer ended it");
        // so the next fast update, an erase stroke's frame, is not the pen's: flags 1
        let rubbed = Rect { x: word.x + 4, y: word.y, w: 12, h: word.h };
        put_back(&mut c, &paper, rubbed);
        s.present(&c, rubbed, RefreshMode::Fast, false);
        assert_eq!(*took_flags(planes).last().unwrap(), DIRECT_FLAGS);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_keep_awakes_corner_is_compared_as_it_stands() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, gray, fast, _planes, paper, path) = seyes_page_all(Lab::default(), 0, false, "corner");
        let (pw, ph) = (s.w, s.h);
        let (lw, lh) = s.logical();
        let corner = s.to_logical(Rect { x: pw - 2, y: ph - 1, w: 2, h: 1 });
        let r = Rect { x: lw - 40, y: lh - 30, w: 40, h: 30 };
        let c = paper.clone();
        // flipped on the panel: the two pixels differ from the screen, a small part answer
        s.last_update = s.last_update.wrapping_sub(5000);
        s.keep_warm();
        assert!(s.warm_flipped.is_some());
        let flipped = differing(&s, &c, r);
        assert!(!rect_is_empty(flipped) && rect_contains_rect(corner, flipped), "{flipped:?}");
        assert_eq!(settle(&mut s, &c, r), settle_area_pad(flipped, r));
        s.warm_rest();
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "put back");
        shows(&s, gray, &c, "put back");
        // a put-back the queue did not take: still flipped on the panel, as the record and the plane say
        s.last_update = s.last_update.wrapping_sub(5000);
        s.keep_warm();
        refuse_next(fast);
        s.warm_rest();
        assert!(s.warm_flipped.is_some(), "still flipped");
        shows(&s, gray, &c, "the put-back refused");
        assert_eq!(settle(&mut s, &c, r), settle_area_pad(flipped, r), "still differs");
        s.warm_rest();
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "put back at last");
        drop(s);
        let _ = std::fs::remove_file(&path);

        // Under a tone, a gray at the corner and a flip the queue did not take: the record keeps its
        // own bytes (not the dots they would be) and the plane the toned gray.
        let (mut s, gray, fast, _planes, paper, path) = seyes_page_all(Lab { tone: lab::Tone::Darker(1), ..Lab::default() }, 0, false, "corner-tone");
        let mut c = paper.clone();
        let box_ = Rect { x: lw - 4, y: lh - 3, w: 4, h: 3 };
        fill(&mut c, box_, 150);
        s.present(&c, box_, RefreshMode::Ui, false);
        let at = ((ph - 1) * pw + pw - 2) as usize;
        let told = [s.shadow.image[at], s.shadow.image[at + 1]];
        assert_eq!(told, [150, 150]);
        s.last_update = s.last_update.wrapping_sub(5000);
        refuse_next(fast);
        s.keep_warm();
        assert!(s.warm_flipped.is_none());
        assert_eq!([s.shadow.image[at], s.shadow.image[at + 1]], told, "the record's own bytes");
        shows(&s, gray, &c, "the flip refused under a tone");
        // a solid stroke's frame over the corner: the corner's pixels are unchanged, so the rule
        // leaves them, and the settle is quiet
        s.set_pen_mode(true);
        fill(&mut c, Rect { x: lw - 12, y: lh - 7, w: 5, h: 4 }, 0);
        s.set_pen_mode(false);
        let frame = Rect { x: lw - 14, y: lh - 9, w: 14, h: 9 };
        s.present(&c, frame, RefreshMode::Fast, false);
        let r = settle_rect(&s, frame);
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY);
        shows(&s, gray, &c, "the stroke over the corner settled");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_update_over_one_of_the_keep_awakes_pixels_puts_both_back_on_the_panel() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, gray, _fast, _planes, paper, path) = seyes_page_all(Lab::default(), 0, false, "corner-half");
        let (pw, ph) = (s.w, s.h);
        let mut c = paper.clone();
        // white paper at the corner, so that its flipped pixels are black
        let box_ = Rect { x: pw - 8, y: ph - 6, w: 8, h: 6 };
        fill(&mut c, box_, 255);
        s.present(&c, box_, RefreshMode::Ui, false);
        // a rect with the corner's left pixel in it and not its right one, as a gray update and as
        // the pen's update by the rule: both pixels go back, on the panel too
        let half = Rect { x: pw - 6, y: ph - 3, w: 5, h: 3 };
        for (what, mode) in [("a gray update", RefreshMode::Ui), ("a pen update", RefreshMode::Fast)] {
            s.last_update = s.last_update.wrapping_sub(5000);
            s.keep_warm();
            assert!(s.warm_flipped.is_some(), "{what}");
            s.present(&c, half, mode, false);
            assert!(s.warm_flipped.is_none(), "{what}");
            shows(&s, gray, &c, &format!("{what} over one of the corner's pixels"));
            assert_eq!(settle(&mut s, &c, box_), RECT_EMPTY, "{what}");
        }
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_region_clean_in_a_mode_not_seen_to_keep_the_grays_forgets_the_record() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, _gray, _planes, paper, path) = seyes_page(Lab::default(), 0, false, "clean-modes");
        let c = paper.clone();
        let r = Rect { x: 10, y: 10, w: 60, h: 40 };
        let no_frame = |s: &Screen| s.settles().whole[SettleWhole::NoFrame as usize];
        // probe 0.9's black and white (9, and 8 in sweep B), nothing visible (15), black (13),
        // blank (1), and a region clean's mode with flags probe 0.9 never sent it with
        for (mode, flags) in [(9, 1), (8, 0), (8, 1), (15, 0), (13, 0), (1, 0), (3, 16), (14, 1)] {
            let what = format!("mode {mode} flags {flags}");
            s.set_lab(Lab { clean: lab::Clean::Region { mode, flags }, ..Lab::default() });
            assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "{what}: known before");
            let before = no_frame(&s);
            assert!(matches!(s.region_clean(), Cleaned::Sent(_)), "{what}");
            assert!(!s.shadow.known, "{what}");
            assert_eq!(settle(&mut s, &c, r), r, "{what}");
            assert_eq!(no_frame(&s), before + 1, "{what}");
            whole_then_quiet(&mut s, &c, r, &what);
        }
        // the ones it saw keep the grays: the record holds through them
        for (mode, flags) in [(3, 0), (14, 0), (7, 0), (2, 0), (4, 0), (12, 0), (12, 1)] {
            s.set_lab(Lab { clean: lab::Clean::Both { mode, flags }, ..Lab::default() });
            assert!(matches!(s.region_clean(), Cleaned::Sent(_)), "mode {mode} flags {flags}");
            assert!(s.shadow.known, "mode {mode} flags {flags}");
            assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "mode {mode} flags {flags}");
        }
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn with_no_record_kept_the_answer_is_the_rect_whole() {
        let (w, h) = (64, 48);
        let whole = Rect { x: 0, y: 0, w, h };
        let r = Rect { x: 4, y: 4, w: 20, h: 10 };
        let c = plain(w, h, 200);
        let no_record = |s: &Screen| s.settles().whole[SettleWhole::NoRecord as usize];
        // no driver
        let mut s = bare(w, h, 0);
        assert_eq!((settle(&mut s, &c, r), no_record(&s)), (r, 1), "no driver");
        // the driver, but the pen's plane not the gray kind's: no record kept
        let (mut s, ..) = through_stand_ins(w, h, 0, 0);
        let path = share(&mut s, "no-record-planes");
        s.present(&c, whole, RefreshMode::Ui, false);
        assert_eq!((settle(&mut s, &c, r), no_record(&s)), (r, 1), "no record kept");
        drop(s);
        let _ = std::fs::remove_file(&path);
        // the record kept and known, no shared screen
        let (mut s, gray, ..) = through_one_plane(w, h, 0, 0);
        s.present(&c, whole, RefreshMode::Ui, false);
        assert!(s.shadow.known);
        assert_eq!((settle(&mut s, &c, r), no_record(&s)), (r, 1), "no shared screen");
        // an owed gray update let go for want of one: forgotten, as a refusal
        let mut marked = c.clone();
        fill(&mut marked, r, 100);
        refuse_times(gray, 26);
        s.present(&marked, r, RefreshMode::Ui, false);
        assert!(!rect_is_empty(s.owed_gray));
        s.settle_owed();
        assert_eq!((s.owed_gray, s.shadow.known), (RECT_EMPTY, false));
        let path = share(&mut s, "no-record-shared");
        assert_eq!(settle(&mut s, &c, r), r);
        assert_eq!(s.settles().whole[SettleWhole::RefreshFailed as usize], 1, "the owed update let go");
        // with the shared screen and the record known, a screen of another size
        s.present(&c, whole, RefreshMode::Ui, false);
        assert_eq!((settle(&mut s, &plain(h, w, 200), r), no_record(&s)), (r, 2), "another size");
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "the screen's size: quiet");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_quiet_settle_leaves_the_shared_screen_as_the_screen_holds_it() {
        for (rot, invert) in [(0, false), (1, true), (2, false), (3, true)] {
            for then in ["repaint", "region clean"] {
                let what = format!("rot {rot}, invert {invert}, {then}");
                let (mut s, gray, _planes, paper, path) = seyes_page(Lab::default(), rot, invert, &format!("adopt-{rot}-{invert}-{then}"));
                let mut c = paper.clone();
                // a pencil's live frame: dithered into dots by the rule, the shared screen has its gray
                let r = Rect { x: 30, y: 30, w: 40, h: 20 };
                fill(&mut c, r, 128);
                s.set_pen_mode(true);
                s.present(&c, r, RefreshMode::Fast, false);
                s.set_pen_mode(false);
                // the core's compose before its settle: each pixel within a level of what the panel
                // shows, but not the frame's gray
                for ly in r.y..r.y + r.h {
                    for lx in r.x..r.x + r.w {
                        let shown = (s.shadow.image[panel_index(&s, lx, ly)] & 0xf0) | 0x05;
                        c.px[(ly * c.stride + lx) as usize] = if invert { 255 - shown } else { shown };
                    }
                }
                let around = settle_rect(&s, r);
                assert_eq!(settle(&mut s, &c, around), RECT_EMPTY, "{what}");
                // the system's toolbar came and went (the whole picture again from the shared screen),
                // or a clean is due (the refreshed area again from it): the screen's picture, not the
                // frame's grays
                match then {
                    "repaint" => assert!(s.repaint()),
                    _ => assert!(matches!(s.region_clean(), Cleaned::Sent(_))),
                }
                shows(&s, gray, &c, &what);
                drop(s);
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    #[test]
    fn a_settle_of_half_the_panel_that_sends_only_its_answer_brings_no_flash() {
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        let (mut s, gray, _planes, paper, path) = seyes_page(Lab::default(), 0, false, "half");
        let (lw, lh) = s.logical();
        let panel = s.w as i64 * s.h as i64;
        let half = |q: Rect| q.w as i64 * q.h as i64 * 2 >= panel;
        let mut c = paper.clone();
        // a long burst: solid words down most of the page, and a short pencil mark among them
        let mut r = RECT_EMPTY;
        for (i, y) in [0.12f32, 0.3, 0.48, 0.66, 0.84].into_iter().enumerate() {
            r = rect_union(r, write(&mut s, &mut c, TOOL_BALLPOINT, 20 + i as u32, 12.0, lw as f32 - 12.0, lh as f32 * y, true));
        }
        r = rect_union(r, write(&mut s, &mut c, TOOL_PENCIL, 30, 40.0, 80.0, lh as f32 * 0.57, true));
        let r = settle_rect(&s, r);
        assert!(half(r), "the settle's rect is half the panel or more: {r:?}");
        let d = settle(&mut s, &c, r);
        assert!(!rect_is_empty(d) && !half(d) && rect_contains_rect(r, d), "{d:?}");
        // the core sends only the answer: no flash follows it (the rect whole, as the core's 2.2
        // settle sent it, would have brought the half panel's flash)
        assert!(matches!(s.present(&c, d, RefreshMode::Ui, false), Word::None), "a flash after the answer");
        assert!(flash_follows(false, half(r), RefreshMode::Ui, false));
        shows(&s, gray, &c, "the answer sent");
        assert_eq!(settle(&mut s, &c, r), RECT_EMPTY, "settled");
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_lab_line_names_the_ink_edges_in_force() {
        let mut s = bare(12, 20, 0);
        s.set_lab(Lab::default());
        assert_eq!(s.lab_ink, Some(InkEdges::Smooth));
        assert!(s.lab_line(InkEdges::Solid).starts_with("display lab: live ink by the rule"));
        assert!(s.lab_line(InkEdges::Solid).ends_with("; tone off (default); ink edges solid (the core's Settings > Pen)"), "{}", s.lab_line(InkEdges::Solid));
        // the core sets it after the display opens, and at Settings: said again at the next gray update
        let (mut s, _gray, _fast, _planes) = through_one_plane(64, 48, 0, 0);
        s.set_lab(Lab::default());
        let c = plain(64, 48, 255);
        let _solid = InkEdgesScope::new(InkEdges::Solid);
        s.present(&c, Rect { x: 0, y: 0, w: 4, h: 4 }, RefreshMode::Fast, false);
        assert_eq!(s.lab_ink, Some(InkEdges::Smooth), "not at a fast update");
        s.present(&c, Rect { x: 0, y: 0, w: 4, h: 4 }, RefreshMode::Ui, false);
        assert_eq!(s.lab_ink, Some(InkEdges::Solid), "at a gray update");
    }
}
