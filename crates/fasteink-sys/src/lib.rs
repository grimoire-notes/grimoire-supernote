//! The vendored e-ink core's C interface (third_party/fasteink/core/include/fasteink.h), and a
//! small safe wrapper over it. The declarations follow the header line for line; read it for the
//! rules (binary pixels only in fast mode, never sleep on the pen's thread, unknown layouts are
//! refused).

use std::ffi::{c_char, c_int, c_longlong, c_void, CStr, CString};

#[repr(C)]
pub struct fe_error {
    pub message: *const c_char,
    pub errnum: c_int,
}

#[repr(C)]
pub struct fe_update {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub offset: i32,
    pub mode: u8,
    pub flags: u8,
    pub reserved: u8,
    pub padding: u8,
}

#[repr(C)]
pub struct fe_driver {
    pub ctx: *mut c_void,
    pub query: Option<unsafe extern "C" fn(*mut c_void, *mut i32) -> c_int>,
    pub map: Option<unsafe extern "C" fn(*mut c_void, usize) -> *mut u8>,
    pub unmap: Option<unsafe extern "C" fn(*mut c_void, *mut u8, usize)>,
    pub update: Option<unsafe extern "C" fn(*mut c_void, *const fe_update) -> c_int>,
    pub close: Option<unsafe extern "C" fn(*mut c_void)>,
}

#[repr(C)]
pub struct fe_caps {
    pub width: c_int,
    pub height: c_int,
    pub binary_plane: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct fe_image {
    pub pixels: *const u8,
    pub pitch: usize,
    pub width: c_int,
    pub height: c_int,
}

#[repr(C)]
pub struct fe_session {
    _private: [u8; 0],
}

pub const FE_GRAY: c_int = 0;
pub const FE_FAST_BINARY: c_int = 1;
pub const FE_PRESENTED: c_int = 1;
pub const FE_UNCHANGED: c_int = 0;
pub const FE_BUSY: c_int = -1;
pub const FE_FAILED: c_int = -2;

extern "C" {
    pub fn fe_driver_open_ebc(out: *mut fe_driver) -> c_int;
    pub fn fe_firmware_stamp(build: *const c_char) -> c_longlong;
    pub fn fe_probe(driver: *const fe_driver, firmware_stamp: c_longlong, out: *mut fe_caps) -> c_int;
    pub fn fe_open(
        driver: fe_driver,
        mode: c_int,
        firmware_stamp: c_longlong,
        x: c_int,
        y: c_int,
        background: fe_image,
        error: *mut fe_error,
    ) -> *mut fe_session;
    pub fn fe_present(
        session: *mut fe_session,
        image: fe_image,
        left: c_int,
        top: c_int,
        right: c_int,
        bottom: c_int,
        force: c_int,
        error: *mut fe_error,
    ) -> c_int;
    pub fn fe_close(session: *mut fe_session);
}

/// What an update is for (the header's fe_mode).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Normal gray drawing.
    Gray,
    /// Pen feedback in exact black and white. Its pixels outlive ordinary redraws.
    FastBinary,
}

/// fe_present's answers that are not failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    Sent,
    Unchanged,
    /// The display queue is full: keep the damage and try at the next sample.
    Busy,
}

fn error_text(error: &fe_error) -> String {
    if !error.message.is_null() {
        // SAFETY: the core only ever stores pointers to its own string literals here.
        return unsafe { CStr::from_ptr(error.message) }.to_string_lossy().into_owned();
    }
    std::io::Error::from_raw_os_error(error.errnum).to_string()
}

/// The driver buffer's size in its own scan order (landscape on a Nomad), from the driver's own
/// answer matched against the core's table of known layouts (`fe_probe`): what a caller needs to
/// place its rectangle on the buffer before it opens a session there. The node is opened for the
/// question and closed again. An unknown layout is refused, as the sessions refuse it.
pub fn buffer_size(firmware: &str) -> Result<(i32, i32), String> {
    // (checked before the node is opened, so a bad name opens nothing; buffer_size_on makes it again)
    CString::new(firmware).map_err(|_| "firmware name holds a NUL".to_string())?;
    let mut driver = fe_driver { ctx: std::ptr::null_mut(), query: None, map: None, unmap: None, update: None, close: None };
    // SAFETY: fe_driver_open_ebc fills the struct we own, or returns a negative errno and leaves it.
    let opened = unsafe { fe_driver_open_ebc(&mut driver) };
    if opened != 0 {
        return Err(format!("open the display node: {}", std::io::Error::from_raw_os_error(-opened)));
    }
    buffer_size_on(driver, firmware)
}

/// `buffer_size` on a driver of the caller's (a stand-in a test keeps in memory). The driver is
/// closed at the end, whatever the answer.
pub fn buffer_size_on(driver: fe_driver, firmware: &str) -> Result<(i32, i32), String> {
    let answer = match CString::new(firmware) {
        Err(_) => Err("firmware name holds a NUL".to_string()),
        Ok(build) => {
            let mut caps = fe_caps { width: 0, height: 0, binary_plane: -1 };
            // SAFETY: build is NUL-terminated; fe_probe reads the driver we own and fills caps.
            let probed = unsafe { fe_probe(&driver, fe_firmware_stamp(build.as_ptr()), &mut caps) };
            if probed == 0 {
                Ok((caps.width, caps.height))
            } else if probed == -19 {
                // (-ENODEV: the core's word for a layout it does not know)
                Err("no known layout".to_string())
            } else {
                Err(format!("the driver's answer: {}", std::io::Error::from_raw_os_error(-probed)))
            }
        }
    };
    if let Some(close) = driver.close {
        // SAFETY: the driver is ours, and is closed once, here.
        unsafe { close(driver.ctx) };
    }
    answer
}

/// A rectangle of the panel this process draws to through the driver.
pub struct Session {
    raw: *mut fe_session,
    width: i32,
    height: i32,
}

impl Session {
    /// Opens the display node and takes the `width` x `height` rectangle at (`x`, `y`) of the driver's
    /// buffer. `pixels` is RGBA, `width * 4` bytes a row, and seeds what the session believes is shown.
    pub fn open(mode: Mode, firmware: &str, x: i32, y: i32, pixels: &[u8], width: i32, height: i32) -> Result<Session, String> {
        if width <= 0 || height <= 0 || pixels.len() < width as usize * height as usize * 4 {
            return Err("canvas smaller than its size".into());
        }
        let mut driver = fe_driver { ctx: std::ptr::null_mut(), query: None, map: None, unmap: None, update: None, close: None };
        // SAFETY: fe_driver_open_ebc fills the struct we own, or returns a negative errno and leaves it.
        let opened = unsafe { fe_driver_open_ebc(&mut driver) };
        if opened != 0 {
            return Err(format!("open the display node: {}", std::io::Error::from_raw_os_error(-opened)));
        }
        Session::open_on(driver, mode, firmware, x, y, pixels, width, height)
    }

    /// `open` on a driver of the caller's: the display node's own (`open`), or a stand-in that a
    /// test keeps in memory. The session takes the driver over and closes it, also when it fails.
    pub fn open_on(driver: fe_driver, mode: Mode, firmware: &str, x: i32, y: i32, pixels: &[u8], width: i32, height: i32) -> Result<Session, String> {
        let close = |driver: &fe_driver| {
            if let Some(close) = driver.close {
                // SAFETY: the driver is ours until the core takes it, and is closed once.
                unsafe { close(driver.ctx) };
            }
        };
        if width <= 0 || height <= 0 || pixels.len() < width as usize * height as usize * 4 {
            close(&driver);
            return Err("canvas smaller than its size".into());
        }
        let build = match CString::new(firmware) {
            Ok(build) => build,
            Err(_) => {
                close(&driver);
                return Err("firmware name holds a NUL".into());
            }
        };
        // SAFETY: build is NUL-terminated and outlives the call.
        let stamp = unsafe { fe_firmware_stamp(build.as_ptr()) };
        let image = fe_image { pixels: pixels.as_ptr(), pitch: width as usize * 4, width, height };
        let mut error = fe_error { message: std::ptr::null(), errnum: 0 };
        let mode = match mode {
            Mode::Gray => FE_GRAY,
            Mode::FastBinary => FE_FAST_BINARY,
        };
        // SAFETY: fe_open takes the driver over (and closes it on failure); the image is read during
        // the call only, and pixels covers width * height * 4 bytes (checked above).
        let raw = unsafe { fe_open(driver, mode, stamp, x, y, image, &mut error) };
        if raw.is_null() {
            return Err(error_text(&error));
        }
        Ok(Session { raw, width, height })
    }

    /// Sends [left, right) x [top, bottom) of `pixels` (the session's size, RGBA). With `force`, even
    /// when the session believes nothing there changed.
    pub fn present(&mut self, pixels: &[u8], left: i32, top: i32, right: i32, bottom: i32, force: bool) -> Result<Presented, String> {
        if pixels.len() < self.width as usize * self.height as usize * 4 {
            return Err("canvas smaller than the session".into());
        }
        let image = fe_image { pixels: pixels.as_ptr(), pitch: self.width as usize * 4, width: self.width, height: self.height };
        let mut error = fe_error { message: std::ptr::null(), errnum: 0 };
        // SAFETY: raw is a live session (closed only in drop); the image covers the session's size
        // (checked above) and is read during the call only; the core checks the rectangle itself.
        let result = unsafe { fe_present(self.raw, image, left, top, right, bottom, force as c_int, &mut error) };
        match result {
            FE_PRESENTED => Ok(Presented::Sent),
            FE_UNCHANGED => Ok(Presented::Unchanged),
            FE_BUSY => Ok(Presented::Busy),
            _ => Err(error_text(&error)),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: raw came from fe_open and is closed exactly once, here.
        unsafe { fe_close(self.raw) };
    }
}

/// The driver's planes, mapped, and one region update of the caller's own making: for a caller
/// that writes a plane itself. The core's sessions stay the way to draw. This is for a frame so
/// large that the core's passes over its pixels (a check, a copy, a second copy for its record)
/// are the wait: the caller makes the plane's bytes in the one pass it needs anyway.
///
/// The layout is the driver's own answer, checked against the core's table of known layouts
/// (`fe_probe`), as the core checks it; an unknown one is refused.
pub struct Planes {
    driver: fe_driver,
    pixels: *mut u8,
    length: usize,
    /// the driver buffer's size and row length, in its own scan order
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    plane_size: usize,
    /// the plane the fast binary kind draws on with this firmware
    pub binary_plane: i32,
}

impl Planes {
    pub fn open(firmware: &str) -> Result<Planes, String> {
        // (checked before the node is opened, so a bad name opens nothing; open_on makes it again)
        CString::new(firmware).map_err(|_| "firmware name holds a NUL".to_string())?;
        let mut driver = fe_driver { ctx: std::ptr::null_mut(), query: None, map: None, unmap: None, update: None, close: None };
        // SAFETY: fe_driver_open_ebc fills the struct we own, or returns a negative errno and leaves it.
        let opened = unsafe { fe_driver_open_ebc(&mut driver) };
        if opened != 0 {
            return Err(format!("open the display node: {}", std::io::Error::from_raw_os_error(-opened)));
        }
        Planes::open_on(driver, firmware)
    }

    /// `open` on a driver of the caller's: the display node's own (`open`), or a stand-in that a
    /// test keeps in memory. The planes take the driver over and close it, also when they fail.
    pub fn open_on(driver: fe_driver, firmware: &str) -> Result<Planes, String> {
        let close = |driver: &fe_driver| {
            if let Some(close) = driver.close {
                // SAFETY: the driver is ours, and is closed once, on this failure.
                unsafe { close(driver.ctx) };
            }
        };
        let build = match CString::new(firmware) {
            Ok(build) => build,
            Err(_) => {
                close(&driver);
                return Err("firmware name holds a NUL".into());
            }
        };
        let mut caps = fe_caps { width: 0, height: 0, binary_plane: -1 };
        // SAFETY: build is NUL-terminated; fe_probe reads the driver we own and fills caps.
        let probed = unsafe { fe_probe(&driver, fe_firmware_stamp(build.as_ptr()), &mut caps) };
        let mut info = [0i32; 32];
        // SAFETY: query fills the 32 words of the array we own.
        let queried = match driver.query {
            Some(query) if probed == 0 => unsafe { query(driver.ctx, info.as_mut_ptr()) },
            _ => -1,
        };
        if probed != 0 || queried != 0 || caps.binary_plane < 0 || info[2] <= 0 || info[3] <= 0 {
            close(&driver);
            return Err(format!("no known layout with a fast binary plane (probe {probed}, plane {})", caps.binary_plane));
        }
        let plane_size = info[3] as usize;
        let length = (plane_size * 3 + 95) & !63usize;
        // SAFETY: map returns `length` shared bytes of the device, or null.
        let pixels = match driver.map {
            Some(map) => unsafe { map(driver.ctx, length) },
            None => std::ptr::null_mut(),
        };
        if pixels.is_null() {
            let e = std::io::Error::last_os_error();
            close(&driver);
            return Err(format!("map the planes: {e}"));
        }
        Ok(Planes { driver, pixels, length, width: caps.width, height: caps.height, stride: info[2] as usize, plane_size, binary_plane: caps.binary_plane })
    }

    /// The bytes of plane `index` (0, 1 or 2): one a pixel, the gray's upper four bits, row after
    /// row of `stride`. The system writes these planes too; what is put here is shown by `update`.
    pub fn plane(&mut self, index: i32) -> &mut [u8] {
        let index = index.clamp(0, 2) as usize;
        // SAFETY: the mapping holds three planes of plane_size bytes (length was made from that),
        // and lives as long as self; only this thread writes through it.
        unsafe { std::slice::from_raw_parts_mut(self.pixels.add(index * self.plane_size), self.plane_size.min(self.length - index * self.plane_size)) }
    }

    /// Asks the driver to show [left, right) x [top, bottom) of plane `index` in its `mode` with
    /// `flags`. Ok(false) when its queue is full (ask again later).
    pub fn update(&mut self, left: i32, top: i32, right: i32, bottom: i32, index: i32, mode: u8, flags: u8) -> Result<bool, String> {
        if left < 0 || top < 0 || right <= left || bottom <= top || right > self.width || bottom > self.height || !(0..=2).contains(&index) {
            return Err("region outside the driver buffer".into());
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        let region = fe_update { left, top, right, bottom, offset: index * self.plane_size as i32, mode, flags, reserved: 0, padding: 0 };
        let Some(update) = self.driver.update else { return Err("the driver has no update".into()) };
        // SAFETY: update reads the region we own during the call.
        let result = unsafe { update(self.driver.ctx, &region) };
        if result == 0 {
            Ok(true)
        } else if result == -libc_eagain() || result == -4 {
            Ok(false)
        } else {
            Err(std::io::Error::from_raw_os_error(-result).to_string())
        }
    }
}

/// EAGAIN where the driver runs (Linux: 11) and where the tests do.
fn libc_eagain() -> c_int {
    if cfg!(any(target_os = "linux", target_os = "android")) {
        11
    } else {
        35
    }
}

impl Drop for Planes {
    fn drop(&mut self) {
        // SAFETY: the mapping and the driver made in open, let go once.
        unsafe {
            if let Some(unmap) = self.driver.unmap {
                unmap(self.driver.ctx, self.pixels, self.length);
            }
            if let Some(close) = self.driver.close {
                close(self.driver.ctx);
            }
        }
    }
}
