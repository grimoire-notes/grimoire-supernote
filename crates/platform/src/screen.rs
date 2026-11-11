//! The display half: the core's 8-bit gray screen onto the panel.
//!
//! With the driver (the fast path): two sessions over the app's rectangle of the panel, one for
//! gray region updates and one for the fast black and white ones. The core's refresh modes map as
//!
//! | the core asks | the panel gets |
//! |---|---|
//! | Fast (live ink) | fast binary: the rect in black and white dots (an ordered dither) |
//! | Ui | a gray update of what changed in the rect |
//! | Clean | a gray update of the whole rect, changed or not |
//! | Full | nothing here: a word to the shell, which has the firmware flash the whole picture |
//!
//! One rule above the table, learned on the panel: **never two updates of the same pixels in
//! flight.** The driver does not copy an update's pixels when the update is asked for; it reads
//! them when it gets to it. Pixels changed again before then come out as a mix of both pictures,
//! in bands ("oddly segmented"), and the mix stays ("marks that don't go away") because this side
//! believes the newer picture is up. So nothing here shows a passing state (no black blink before
//! a picture), and while the firmware flashes a full picture nothing is sent at all.
//!
//! The flash is the panel's ghost remover. A gray update alone drives each pixel from what the
//! driver believes it shows to its new gray and leaves the traces of earlier pictures (the owner's
//! first report of them: "lots of bleed from previous elements"). Driving every pixel of the area
//! to black first makes the gray update that follows a full swing for each of them, which wipes the
//! traces, as a flashing refresh does on the core's other devices. The firmware's own full-refresh
//! call showed nothing when an app made it, so the flash is built from the two update kinds that
//! are known to work here. Its first form (black, then white, 140 ms each) was "indeed too slow";
//! the timings can be changed while the app runs (`flash_file`).
//!
//! A full refresh is the firmware's own. Its display manager has a call that makes the next
//! frame the system draws go out as one full flashing refresh (it sets a flag; with no frame after
//! it nothing happens, which is why the call alone "showed nothing"). So for Full the picture is
//! only put into the shared screen, and the shell makes that call and redraws its layer once
//! ("refresh"). Until that flash has had its time, what the core draws is held here and shown
//! after it. The blink described above is kept in the code, off (its holds are 0), for trials.
//!
//! Without it (an unknown layout, a firmware that refuses): the shell draws. Either way each
//! present copies its rect into the screen both processes share, because the shell repaints from
//! it whenever the system asks: a system redraw replaces the panel's gray pixels with whatever
//! the shell's layer holds.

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

/// How long the flash's black fill is left before the picture goes over it, and its white fill
/// (0: none), in ms. Guesses to be tuned on the panel.
const FLASH_BLACK_MS: i32 = 0;
const FLASH_WHITE_MS: i32 = 0;
/// How long the firmware's full flash is given before anything is sent through the driver again
/// (ms): the time for the system to compose the frame and for the panel's full waveform. A guess.
const FULL_QUIET_MS: u32 = 600;
/// The least a fill waits, however small its area.
const FLASH_FLOOR_MS: i32 = 20;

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
    /// A file with the flash's two holds in ms, "black white" (0 leaves a fill out), read at each
    /// flash so the timing can be tuned on the device without a restart. Absent: the defaults.
    pub flash_file: Option<String>,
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
    flashes: u32,
    /// the firmware is flashing a full picture until then (now_ms, 0 for not): nothing is sent
    quiet_until: u32,
    /// what the core drew meanwhile (already in `rgba` as gray), to send when the quiet ends
    held: Rect,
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

    /// The flash's holds: (black, white) in ms, from the tuning file when there is one.
    fn flash_holds(&self) -> (i32, i32) {
        let read = self.flash_file.as_deref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| {
            let mut n = t.split_whitespace().map(|v| v.parse::<i32>().ok());
            Some((n.next()??, n.next()??))
        });
        match read {
            Some((b, w)) if (0..=1000).contains(&b) && (0..=1000).contains(&w) => (b, w),
            _ => (FLASH_BLACK_MS, FLASH_WHITE_MS),
        }
    }

    /// The ghost remover: every pixel of r to black (and then to white, when that fill is on),
    /// through the fast mode. A fill is given time to finish before the same pixels change again
    /// (the driver reads the pixels when it gets to the request, not when the request is made).
    /// The caller draws the picture over it in gray. Nothing without the fast mode.
    fn flash(&mut self, r: Rect) {
        let (black_ms, white_ms) = self.flash_holds();
        // The holds are a whole screen's. The driver takes a fill in proportion to its area (at 80 ms
        // a whole screen was only partly black when the picture went over it: "it refreshes in
        // segments"), so a smaller area waits its share, and never less than a floor.
        let share = (r.w as i64 * r.h as i64 * 1000 / (self.w as i64 * self.h as i64).max(1)) as i32;
        let scaled = |full: i32| if full <= 0 { 0 } else { (FLASH_FLOOR_MS + full * share / 1000).min(full.max(FLASH_FLOOR_MS)) };
        let (black_ms, white_ms) = (scaled(black_ms), scaled(white_ms));
        let Some(fast) = self.fast.as_mut() else { return };
        let w = self.w as usize;
        for (shade, hold) in [(0u8, black_ms), (255u8, white_ms)] {
            if hold <= 0 {
                continue;
            }
            for row in r.y..r.y + r.h {
                let at = (row as usize * w + r.x as usize) * 4;
                for px in self.rgba[at..at + r.w as usize * 4].chunks_exact_mut(4) {
                    px[0] = shade;
                    px[1] = shade;
                    px[2] = shade;
                    px[3] = 255;
                }
            }
            let mut tries = 0;
            // (forced: the session may believe the area already is this shade)
            while matches!(fast.present(&self.rgba, r.x, r.y, r.x + r.w, r.y + r.h, true), Ok(Presented::Busy)) && tries < 25 {
                sleep_ms(4);
                tries += 1;
            }
            sleep_ms(hold);
        }
        self.flashes += 1;
    }

    /// The firmware's flash is under way: nothing may go to the driver.
    fn quiet(&self) -> bool {
        self.quiet_until != 0 && (now_ms().wrapping_sub(self.quiet_until) as i32) < 0
    }

    /// The whole picture (in `rgba`, as gray) is about to be put on the panel by the firmware's
    /// flash: the sessions are opened again on it, so what they believe is shown is that picture,
    /// and the quiet begins.
    fn hand_to_firmware(&mut self) {
        let had_fast = self.fast.is_some();
        self.gray = None;
        self.fast = None;
        match Session::open(Mode::Gray, &self.firmware, self.x, self.y, &self.rgba, self.w, self.h) {
            Ok(s) => self.gray = Some(s),
            Err(e) => qlog_str(&format!("display: the gray session did not open again ({e}); the shell draws from here on")),
        }
        if had_fast && self.gray.is_some() {
            self.fast = Session::open(Mode::FastBinary, &self.firmware, self.x, self.y, &self.rgba, self.w, self.h).ok();
        }
        self.owed_fast = RECT_EMPTY;
        self.held = RECT_EMPTY;
        self.quiet_until = now_ms().wrapping_add(FULL_QUIET_MS) | 1;
    }

    /// Sends what was held back during the firmware's flash, once it is over. Called at every
    /// round of the loop and before each present.
    pub(crate) fn commit(&mut self) {
        if self.quiet_until == 0 || self.quiet() {
            return;
        }
        self.quiet_until = 0;
        let r = self.held;
        self.held = RECT_EMPTY;
        if rect_is_empty(r) {
            return;
        }
        if let Some(gray) = self.gray.as_mut() {
            let _ = gray.present(&self.rgba, r.x, r.y, r.x + r.w, r.y + r.h, false);
        }
    }

    /// The whole picture again, from the copy both processes share: after something of the
    /// system's was drawn over the app and left its traces. True when the firmware should flash
    /// it (the caller says so to the shell). Nothing without that copy.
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
        self.hand_to_firmware();
        true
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
        if mode == RefreshMode::Full {
            // The firmware's flash shows the whole picture: nothing of it goes through the driver.
            self.stage(screen, whole, false);
            self.hand_to_firmware();
            self.presents += 1;
            return Word::Refresh;
        }
        self.commit();
        if self.quiet() {
            // The flash is under way: keep this for after it (as gray, whatever mode was asked).
            self.stage(screen, r, false);
            self.held = rect_union(self.held, r);
            return Word::None;
        }
        let fast = mode == RefreshMode::Fast && self.fast.is_some();
        if fast {
            // what the queue refused last time goes with this one
            r = rect_intersect(rect_union(r, self.owed_fast), whole);
        }
        if mode == RefreshMode::Clean {
            self.flash(r);
        }
        self.stage(screen, r, fast);
        let (left, top, right, bottom) = (r.x, r.y, r.x + r.w, r.y + r.h);
        let result = if fast {
            self.fast.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, false)
        } else {
            let force = matches!(mode, RefreshMode::Clean | RefreshMode::Full);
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
                    qlog_str("display: the driver's queue stayed full for a gray update; it is dropped");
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
                    let _ = self.gray.as_mut().unwrap().present(&self.rgba, left, top, right, bottom, false);
                }
            }
        }
        Word::None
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
