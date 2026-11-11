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
        let build = CString::new(firmware).map_err(|_| "firmware name holds a NUL".to_string())?;
        let mut driver = fe_driver { ctx: std::ptr::null_mut(), query: None, map: None, unmap: None, update: None, close: None };
        // SAFETY: fe_driver_open_ebc fills the struct we own, or returns a negative errno and leaves it.
        let opened = unsafe { fe_driver_open_ebc(&mut driver) };
        if opened != 0 {
            return Err(format!("open the display node: {}", std::io::Error::from_raw_os_error(-opened)));
        }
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
