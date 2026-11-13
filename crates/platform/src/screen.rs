//! The display half: the core's 8-bit gray screen onto the panel.
//!
//! With the driver (the fast path): two sessions over the app's rectangle of the panel, one for
//! gray region updates and one for the fast black and white ones. The core's refresh modes map as
//!
//! | the core asks | the panel gets |
//! |---|---|
//! | Fast (live ink) | a fast binary update: the rect in black and white dots (an ordered dither) |
//! | Ui | a gray update of the rect |
//! | Clean | a gray update of the rect, then a flash (note 5) |
//! | Full | a gray update of the whole screen, then a flash (note 5) |
//!
//! Every update is sent, whatever was sent before. What the panel taught (the owner's tablet,
//! 2026-11-11 and 12, the last of it by a ten-square test in the probe app):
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
//!    Full and Clean are the refreshes that are meant to wipe that, so after their gray update
//!    the shell is asked for a flash (`Word::Flash`); how it gets one is the shell's business.
//!
//! Without the driver (an unknown layout, a firmware that refuses): the shell draws. Either way
//! each present copies its rect into the screen both processes share, because the shell repaints
//! from it when the system redraws around something of its own (its toolbar), and the platform
//! repaints from it when that is gone.

use fasteink_sys::{Mode, Presented, Session};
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
    open: bool,
    gray: Option<Session>,
    fast: Option<Session>,
    /// the rect being presented, as the driver's sessions take it (RGBA, the screen's size)
    rgba: Vec<u8>,
    shared: Option<Shared>,
    invert: bool,
    pen_mode: bool,
    /// fast binary damage the driver's queue did not take yet
    owed_fast: Rect,
    /// gray damage the driver's queue did not take, however long this side waited
    owed_gray: Rect,
    presents: u32,
    failed: u32,
}

/// What the display half wants said to the shell after a present.
pub(crate) enum Word {
    None,
    /// Without the driver: the shell draws this rect from the shared screen.
    Damage(Rect),
    /// The whole panel should be refreshed.
    Refresh,
    /// Through the driver: a gray update went out that should also wipe what earlier pictures
    /// left on the panel (the module's notes, 5).
    Flash,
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
        self.owed_fast = RECT_EMPTY;
        self.owed_gray = RECT_EMPTY;
        *w = self.w;
        *h = self.h;
        *dpi = self.dpi;
        0
    }

    pub(crate) fn close(&mut self) {
        self.gray = None;
        self.fast = None;
        self.shared = None;
        self.open = false;
    }

    pub(crate) fn set_invert(&mut self, on: bool) {
        self.invert = on;
    }
    pub(crate) fn set_pen_mode(&mut self, on: bool) {
        self.pen_mode = on;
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

    /// Copies r of `screen` into the session's RGBA (as gray, or as black and white dots for the
    /// fast mode) and into the shared screen (always as gray).
    fn stage(&mut self, screen: &Canvas, r: Rect, binary: bool) {
        let (w, invert) = (self.w as usize, self.invert);
        let mut shared = self.shared.as_mut().map(|s| s.bytes());
        for row in r.y..r.y + r.h {
            let from = row as usize * screen.stride as usize + r.x as usize;
            let src = &screen.px[from..from + r.w as usize];
            let to = row as usize * w + r.x as usize;
            let dst = &mut self.rgba[to * 4..(to + r.w as usize) * 4];
            for (i, &v) in src.iter().enumerate() {
                let v = if invert { 255 - v } else { v };
                let shown = if binary { live_dot(v, r.x + i as i32, row) } else { v };
                dst[i * 4] = shown;
                dst[i * 4 + 1] = shown;
                dst[i * 4 + 2] = shown;
                dst[i * 4 + 3] = 255;
                if let Some(s) = shared.as_deref_mut() {
                    s[to + i] = 255 - v;
                }
            }
        }
    }

    /// The gray update the driver's queue refused, again, from the copy both processes share
    /// (the session's own pixels may have been staged over since). Called at every round of the loop.
    pub(crate) fn settle_owed(&mut self) {
        let r = self.owed_gray;
        if rect_is_empty(r) || !self.open || self.gray.is_none() {
            return;
        }
        let w = self.w as usize;
        let Some(shared) = self.shared.as_mut() else {
            self.owed_gray = RECT_EMPTY;
            return;
        };
        let ink = shared.bytes();
        for row in r.y..r.y + r.h {
            let at = row as usize * w + r.x as usize;
            for i in 0..r.w as usize {
                let v = 255 - ink[at + i];
                let px = &mut self.rgba[(at + i) * 4..(at + i) * 4 + 4];
                px[0] = v;
                px[1] = v;
                px[2] = v;
                px[3] = 255;
            }
        }
        if let Some(gray) = self.gray.as_mut() {
            if !matches!(gray.present(&self.rgba, r.x, r.y, r.x + r.w, r.y + r.h, true), Ok(Presented::Busy)) {
                self.owed_gray = RECT_EMPTY;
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
        if let Some(s) = self.shared.as_mut() {
            let ink = s.bytes();
            for i in 0..n {
                let v = 255 - ink[i];
                self.rgba[i * 4] = v;
                self.rgba[i * 4 + 1] = v;
                self.rgba[i * 4 + 2] = v;
                self.rgba[i * 4 + 3] = 255;
            }
        }
        match self.gray.as_mut().map(|gray| gray.present(&self.rgba, 0, 0, self.w, self.h, true)) {
            Some(Ok(Presented::Busy)) => {
                // (the queue was full: the whole screen is owed, and goes out at the next round)
                self.owed_gray = Rect { x: 0, y: 0, w: self.w, h: self.h };
                true
            }
            Some(Ok(_)) => true,
            _ => false,
        }
    }

    /// `away`: the panel is not the app's now (the system sleeps, or another app is in front).
    /// Nothing goes to the driver then, which would draw over whoever has the panel; the shared
    /// screen is still kept current, and the app repaints everything when it is back.
    pub(crate) fn present(&mut self, screen: &Canvas, r: Rect, mode: RefreshMode, away: bool) -> Word {
        if !self.open || screen.w != self.w || screen.h != self.h || screen.px.len() < screen.stride as usize * screen.h as usize {
            return Word::None;
        }
        let whole = Rect { x: 0, y: 0, w: self.w, h: self.h };
        let mut r = rect_intersect(if mode == RefreshMode::Full { whole } else { r }, whole);
        if rect_is_empty(r) {
            return Word::None;
        }
        if away {
            self.stage(screen, r, false);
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
        }
        self.stage(screen, r, fast);
        let (left, top, right, bottom) = (r.x, r.y, r.x + r.w, r.y + r.h);
        // Forced, always: a session's own record of what it sent says nothing of what the other
        // session or the system has drawn there since (the module's notes, 2).
        let result = if fast {
            self.fast.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, true)
        } else {
            let gray = self.gray.as_mut().unwrap();
            let mut result = gray.present(&self.rgba, left, top, right, bottom, true);
            // A gray update is never the pen's: a full queue is worth a short wait.
            let mut tries = 0;
            while matches!(result, Ok(Presented::Busy)) && tries < 25 {
                sleep_ms(2);
                tries += 1;
                result = gray.present(&self.rgba, left, top, right, bottom, true);
            }
            result
        };
        match result {
            Ok(Presented::Sent) | Ok(Presented::Unchanged) => {
                self.presents += 1;
                if fast {
                    self.owed_fast = RECT_EMPTY;
                }
            }
            Ok(Presented::Busy) => {
                if fast {
                    self.owed_fast = r;
                } else {
                    // Never dropped: a region left out would stay wrong on the panel. It goes out
                    // again at the next round of the loop (`settle_owed`).
                    self.owed_gray = rect_union(self.owed_gray, r);
                }
            }
            Err(e) => {
                self.failed += 1;
                if self.failed <= 5 || self.failed % 100 == 0 {
                    qlog_str(&format!("display: update of {}x{} at ({},{}) refused ({e}), #{}", r.w, r.h, r.x, r.y, self.failed));
                }
                if fast {
                    // The fast mode takes only black and white, which staging made of the rect: a refusal
                    // is the driver's. Show it the gray way so the ink is not lost.
                    self.stage(screen, r, false);
                    let _ = self.gray.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, true);
                }
                return Word::None;
            }
        }
        // (an update still owed goes out at the next round of the loop, before the shell acts on the word)
        if !fast && matches!(mode, RefreshMode::Full | RefreshMode::Clean) {
            Word::Flash
        } else {
            Word::None
        }
    }
}

#[cfg(test)]
mod tests {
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
}
