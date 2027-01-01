//! What the shell sends the core: input and lifecycle, as records on a byte stream.
//!
//! A record is a 4-byte header (u16 kind, u16 payload length, little-endian) and its payload. A
//! reader skips kinds it does not know by their length, so either side can grow first.
//!
//! | kind | payload |
//! |---|---|
//! | 1 PEN | u8 action, u8 tool, u8 buttons, u8 flags, f32 x, f32 y, f32 pressure, f32 tilt_x, f32 tilt_y, i64 time |
//! | 2 TOUCH | u8 action, u8 count, u8 index, u8 0, i64 time, then count times: i32 id, f32 x, f32 y, f32 major, f32 pressure |
//! | 3 KEY | u8 action, u8 from, u16 repeat count, i32 key code, i32 scan code, i64 time, i32 device |
//! | 4 LIFE | u8 what |
//! | 5 BATTERY | i8 percent, u8 charging |
//! | 6 TURN | u8 quarter turns clockwise the tablet is held at (0 upright), from the system's sensor |
//! | 7 HID | i32 device, u8 came (1) or went (0), u8 controller (1) or keyboard (0), u16 vendor, u16 product, u8 name length, the name |
//! | 8 HAT | i32 device, u8 axis (0 across, 1 down), i8 value (-1, 0, 1) |
//! | 9 LAB | the display lab's nine numbers (lab.rs): u8 live ink, two u8 not used any more (0: fast gray's mode and flags until 0.30), u8 cleaning, u8 its mode, u8 its flags, u8 tone, u8 not used any more (0: the Ink of 0.31 and 0.32, retired in 0.33), u8 live ink's flags; a shell of 0.31 sends the first eight (live ink flags 1), of 0.29 or 0.30 the first seven (no ink number: 0) |
//! | 10 RADIOS | u8 Wi-Fi, u8 Bluetooth: each 0 off, 1 on, 2 not known (the system does not say) |
//! | 11 LINKS | u8 1 when an app on the system opens https links (a browser), 0 when none does: before every LIFE_RESUME, and after an open that failed |
//!
//! A key's scan code is the device's own number for it (the Linux input code), which is what the
//! core's shortcuts are written in; `device` is the system's id for the keyboard or controller it
//! came from, as HID announced it (-1 from a shell that does not say).
//!
//! LAB comes before every LIFE_RESUME (and the same numbers in GRIMOIRE_LAB at the start), so a
//! change made on the shell's Lab screen is in force for the core's redraw at the resume.
//!
//! Positions are screen pixels. Times are nanoseconds on the clock the system stamps input with
//! (CLOCK_MONOTONIC). Tilt is in degrees from upright, x lean and y lean.

pub const PEN: u16 = 1;
pub const TOUCH: u16 = 2;
pub const KEY: u16 = 3;
pub const LIFE: u16 = 4;
pub const BATTERY: u16 = 5;
pub const TURN: u16 = 6;
pub const HID: u16 = 7;
pub const HAT: u16 = 8;
pub const LAB: u16 = 9;
pub const RADIOS: u16 = 10;
pub const LINKS: u16 = 11;

pub const HEADER: usize = 4;

/// PEN actions.
pub const PEN_DOWN: u8 = 0;
pub const PEN_MOVE: u8 = 1;
pub const PEN_UP: u8 = 2;
pub const PEN_HOVER: u8 = 3;
pub const PEN_LEAVE: u8 = 4;
/// PEN tools.
pub const TOOL_TIP: u8 = 0;
pub const TOOL_ERASER: u8 = 1;
/// PEN buttons (bits).
pub const BUTTON_FIRST: u8 = 1;
pub const BUTTON_SECOND: u8 = 2;

/// KEY from: a keyboard or anything unnamed, a game controller, the tablet's own side strip (the
/// system's: pens.rs only counts its keys).
pub const FROM_KEYBOARD: u8 = 0;
pub const FROM_CONTROLLER: u8 = 1;
pub const FROM_STRIP: u8 = 2;

/// TOUCH actions: the first finger down, any finger moved, a further finger down or up (index
/// says which), the last finger up, and the system taking the contacts away.
pub const TOUCH_DOWN: u8 = 0;
pub const TOUCH_MOVE: u8 = 1;
pub const TOUCH_MORE: u8 = 2;
pub const TOUCH_LESS: u8 = 3;
pub const TOUCH_UP: u8 = 4;
pub const TOUCH_CANCEL: u8 = 5;

/// LIFE: the screen is no longer the user's (asleep, or another app in front), is the user's
/// again, the shell is going away, something of the system's was drawn over the app and is gone
/// (the panel wants the app's picture again, cleanly), and something of the system's is over the
/// app now or on its way (its side menu, its toolbar, a dialog: the window lost the focus, the
/// system's two-finger gesture, the system's own word that its side bar or status bar shows).
/// COVERED holds until EXPOSED, a pause or a resume (pens.rs, `covered`). REDRAWN: Android drew the
/// shell's window by itself, with nothing of the system's over the app, and the panel holds that
/// frame (redrawn.rs).
pub const LIFE_PAUSE: u8 = 0;
pub const LIFE_RESUME: u8 = 1;
pub const LIFE_QUIT: u8 = 2;
pub const LIFE_EXPOSED: u8 = 3;
pub const LIFE_COVERED: u8 = 4;
pub const LIFE_REDRAWN: u8 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pen {
    pub action: u8,
    pub tool: u8,
    pub buttons: u8,
    pub flags: u8,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub t_ns: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Finger {
    pub id: i32,
    pub x: f32,
    pub y: f32,
    pub major: f32,
    pub pressure: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Touch {
    pub action: u8,
    pub index: u8,
    pub t_ns: i64,
    pub fingers: Vec<Finger>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    Pen(Pen),
    Touch(Touch),
    /// `code` is the system's name for the key, `scan` the device's own number for it.
    Key { down: bool, from: u8, repeat: u16, code: i32, scan: i32, t_ns: i64, device: i32 },
    /// A keyboard or controller came or went.
    Hid { device: i32, came: bool, controller: bool, vendor: u16, product: u16, name: Vec<u8> },
    /// A controller's direction pad, where it reports one as an axis.
    Hat { device: i32, axis: u8, value: i8 },
    Life(u8),
    Battery { percent: i32, charging: bool },
    /// How the tablet is held: quarter turns clockwise, 0..3.
    Turn(u8),
    /// The display lab's numbers, as the shell has them (lab.rs reads them).
    Lab([u8; crate::lab::NUMBERS]),
    /// Whether Wi-Fi and Bluetooth are on, as the system tells the shell (None: it does not say).
    Radios { wifi: Option<bool>, bluetooth: Option<bool> },
    /// Whether the system has a browser for Settings > Updates' Open, as the shell found it now.
    Links(bool),
    /// A kind this build does not know, or a payload too short for its kind: skipped.
    Other(u16),
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn i32_at(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn i64_at(b: &[u8], at: usize) -> i64 {
    let mut v = [0u8; 8];
    v.copy_from_slice(&b[at..at + 8]);
    i64::from_le_bytes(v)
}

/// The first record of `buf` and how many bytes it took; None while it is not all there yet.
pub fn parse(buf: &[u8]) -> Option<(Record, usize)> {
    if buf.len() < HEADER {
        return None;
    }
    let kind = u16::from_le_bytes([buf[0], buf[1]]);
    let len = u16::from_le_bytes([buf[2], buf[3]]) as usize;
    if buf.len() < HEADER + len {
        return None;
    }
    let p = &buf[HEADER..HEADER + len];
    let record = match kind {
        PEN if len >= 32 => Record::Pen(Pen {
            action: p[0],
            tool: p[1],
            buttons: p[2],
            flags: p[3],
            x: f32_at(p, 4),
            y: f32_at(p, 8),
            pressure: f32_at(p, 12),
            tilt_x: f32_at(p, 16),
            tilt_y: f32_at(p, 20),
            t_ns: i64_at(p, 24),
        }),
        TOUCH if len >= 12 && len >= 12 + p[1] as usize * 20 => {
            let mut fingers = Vec::with_capacity(p[1] as usize);
            for i in 0..p[1] as usize {
                let at = 12 + i * 20;
                fingers.push(Finger {
                    id: i32_at(p, at),
                    x: f32_at(p, at + 4),
                    y: f32_at(p, at + 8),
                    major: f32_at(p, at + 12),
                    pressure: f32_at(p, at + 16),
                });
            }
            Record::Touch(Touch { action: p[0], index: p[2], t_ns: i64_at(p, 4), fingers })
        }
        KEY if len >= 20 => Record::Key {
            down: p[0] == 0,
            from: p[1],
            repeat: u16::from_le_bytes([p[2], p[3]]),
            code: i32_at(p, 4),
            scan: i32_at(p, 8),
            t_ns: i64_at(p, 12),
            device: if len >= 24 { i32_at(p, 20) } else { -1 },
        },
        HID if len >= 11 && len >= 11 + p[10] as usize => Record::Hid {
            device: i32_at(p, 0),
            came: p[4] != 0,
            controller: p[5] != 0,
            vendor: u16::from_le_bytes([p[6], p[7]]),
            product: u16::from_le_bytes([p[8], p[9]]),
            name: p[11..11 + p[10] as usize].to_vec(),
        },
        HAT if len >= 6 => Record::Hat { device: i32_at(p, 0), axis: p[4], value: p[5] as i8 },
        LIFE if len >= 1 => Record::Life(p[0]),
        BATTERY if len >= 2 => Record::Battery { percent: p[0] as i8 as i32, charging: p[1] != 0 },
        TURN if len >= 1 => Record::Turn(p[0] & 3),
        RADIOS if len >= 2 => Record::Radios { wifi: radio_of(p[0]), bluetooth: radio_of(p[1]) },
        LINKS if len >= 1 => Record::Links(p[0] == 1),
        LAB if len >= crate::lab::NUMBERS_BEFORE_INK => match crate::lab::numbers_of(&p[..len.min(crate::lab::NUMBERS)]) {
            Some(n) => Record::Lab(n),
            None => Record::Other(LAB),
        },
        other => Record::Other(other),
    };
    Some((record, HEADER + len))
}

/// A radio's byte in RADIOS: 0 off, 1 on, anything else not known.
fn radio_of(b: u8) -> Option<bool> {
    match b {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}
fn radio_byte(r: Option<bool>) -> u8 {
    match r {
        Some(false) => 0,
        Some(true) => 1,
        None => 2,
    }
}

/// The writer's half, as the shell does it (Kotlin there; this one serves the tests).
pub fn encode(record: &Record, out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&[0, 0, 0, 0]);
    let kind = match record {
        Record::Pen(p) => {
            out.extend_from_slice(&[p.action, p.tool, p.buttons, p.flags]);
            for v in [p.x, p.y, p.pressure, p.tilt_x, p.tilt_y] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&p.t_ns.to_le_bytes());
            PEN
        }
        Record::Touch(t) => {
            out.extend_from_slice(&[t.action, t.fingers.len() as u8, t.index, 0]);
            out.extend_from_slice(&t.t_ns.to_le_bytes());
            for f in &t.fingers {
                out.extend_from_slice(&f.id.to_le_bytes());
                for v in [f.x, f.y, f.major, f.pressure] {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
            TOUCH
        }
        Record::Key { down, from, repeat, code, scan, t_ns, device } => {
            out.extend_from_slice(&[if *down { 0 } else { 1 }, *from]);
            out.extend_from_slice(&repeat.to_le_bytes());
            out.extend_from_slice(&code.to_le_bytes());
            out.extend_from_slice(&scan.to_le_bytes());
            out.extend_from_slice(&t_ns.to_le_bytes());
            out.extend_from_slice(&device.to_le_bytes());
            KEY
        }
        Record::Hid { device, came, controller, vendor, product, name } => {
            out.extend_from_slice(&device.to_le_bytes());
            out.extend_from_slice(&[*came as u8, *controller as u8]);
            out.extend_from_slice(&vendor.to_le_bytes());
            out.extend_from_slice(&product.to_le_bytes());
            let n = name.len().min(255);
            out.push(n as u8);
            out.extend_from_slice(&name[..n]);
            HID
        }
        Record::Hat { device, axis, value } => {
            out.extend_from_slice(&device.to_le_bytes());
            out.extend_from_slice(&[*axis, *value as u8]);
            HAT
        }
        Record::Life(what) => {
            out.push(*what);
            LIFE
        }
        Record::Battery { percent, charging } => {
            out.extend_from_slice(&[*percent as i8 as u8, *charging as u8]);
            BATTERY
        }
        Record::Turn(quarters) => {
            out.push(*quarters);
            TURN
        }
        Record::Lab(n) => {
            out.extend_from_slice(n);
            LAB
        }
        Record::Radios { wifi, bluetooth } => {
            out.extend_from_slice(&[radio_byte(*wifi), radio_byte(*bluetooth)]);
            RADIOS
        }
        Record::Links(on) => {
            out.push(*on as u8);
            LINKS
        }
        Record::Other(kind) => *kind,
    };
    let len = (out.len() - start - HEADER) as u16;
    out[start..start + 2].copy_from_slice(&kind.to_le_bytes());
    out[start + 2..start + 4].copy_from_slice(&len.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_come_back_as_they_went() {
        let records = vec![
            Record::Pen(Pen { action: PEN_DOWN, tool: TOOL_ERASER, buttons: BUTTON_FIRST, flags: 1, x: 12.5, y: 2559.75, pressure: 0.5, tilt_x: -30.0, tilt_y: 12.0, t_ns: 8_520_422_738_000 }),
            Record::Touch(Touch { action: TOUCH_MORE, index: 1, t_ns: 77, fingers: vec![Finger { id: 0, x: 1.0, y: 2.0, major: 60.0, pressure: 0.5 }, Finger { id: 3, x: 100.0, y: 200.0, major: 90.0, pressure: 0.9 }] }),
            Record::Key { down: true, from: FROM_STRIP, repeat: 3, code: 309, scan: 199, t_ns: 5, device: 7 },
            Record::Hid { device: 12, came: true, controller: true, vendor: 0x2dc8, product: 0x6101, name: b"A controller".to_vec() },
            Record::Hat { device: 12, axis: 1, value: -1 },
            Record::Life(LIFE_PAUSE),
            Record::Life(LIFE_COVERED),
            Record::Battery { percent: -1, charging: true },
            Record::Turn(3),
            Record::Radios { wifi: Some(true), bluetooth: Some(false) },
            Record::Radios { wifi: None, bluetooth: Some(true) },
            Record::Links(true),
            Record::Links(false),
            Record::Lab([2, 0, 0, 2, 4, 0, 3, 1, 5]),
            Record::Lab(crate::lab::Lab::default().numbers()),
        ];
        let mut bytes = Vec::new();
        for r in &records {
            encode(r, &mut bytes);
        }
        let mut at = 0;
        for want in &records {
            let (got, used) = parse(&bytes[at..]).expect("a whole record");
            assert_eq!(&got, want);
            at += used;
        }
        assert_eq!(at, bytes.len());
    }

    #[test]
    fn a_record_cut_short_waits_and_an_unknown_one_is_skipped() {
        let mut bytes = Vec::new();
        encode(&Record::Life(LIFE_QUIT), &mut bytes);
        for cut in 0..bytes.len() {
            assert!(parse(&bytes[..cut]).is_none(), "cut at {cut}");
        }
        // a kind from a newer shell, with a payload, then one this build knows
        let mut stream = vec![99, 0, 3, 0, 1, 2, 3];
        encode(&Record::Life(LIFE_RESUME), &mut stream);
        let (first, used) = parse(&stream).unwrap();
        assert_eq!(first, Record::Other(99));
        assert_eq!(used, 7);
        assert_eq!(parse(&stream[used..]).unwrap().0, Record::Life(LIFE_RESUME));
        // a known kind whose payload is too short for it is skipped by its length too
        let short = [PEN as u8, 0, 2, 0, 9, 9];
        assert_eq!(parse(&short), Some((Record::Other(PEN), 6)));
        let short = [LAB as u8, 0, 6, 0, 1, 8, 1, 2, 4, 0];
        assert_eq!(parse(&short), Some((Record::Other(LAB), 10)));
        // a LAB from a 0.29 or 0.30 shell: its seven numbers, no ink number (0)
        let older = [LAB as u8, 0, 7, 0, 1, 12, 0, 1, 3, 0, 2];
        assert_eq!(parse(&older), Some((Record::Lab([1, 12, 0, 1, 3, 0, 2, 0, crate::lab::LIVE_FLAGS_FIRST]), 11)));
        // a LAB from a 0.31 shell: its eight numbers, live ink flags 1
        let lab4 = [LAB as u8, 0, 8, 0, 0, 0, 0, 1, 3, 0, 0, 3];
        assert_eq!(parse(&lab4), Some((Record::Lab([0, 0, 0, 1, 3, 0, 0, 3, crate::lab::LIVE_FLAGS_FIRST]), 12)));
        // a LAB from a newer shell with more numbers: the nine are read, the rest skipped
        let long = [LAB as u8, 0, 11, 0, 2, 0, 0, 1, 4, 0, 1, 3, 5, 78, 99];
        assert_eq!(parse(&long), Some((Record::Lab([2, 0, 0, 1, 4, 0, 1, 3, 5]), 15)));
    }

    #[test]
    fn the_lab_record_is_what_the_shells_writer_puts() {
        // Wire.kt's lab(): kind 9, length 9, the nine numbers in the Lab's order (the retired Ink's,
        // the eighth, written 0)
        let mut bytes = Vec::new();
        encode(&Record::Lab([2, 0, 0, 2, 4, 0, 3, 0, 1]), &mut bytes);
        assert_eq!(bytes, [9, 0, 9, 0, 2, 0, 0, 2, 4, 0, 3, 0, 1]);
        let (lab, notes) = crate::lab::Lab::from_numbers([2, 0, 0, 2, 4, 0, 3, 0, 1]);
        assert!(notes.is_empty());
        assert_eq!(lab.line(), "display lab: live ink split (Kindle rule left, dithered right); cleaning region clean in mode 4 flags 0 and the firmware flash; tone darker C (gamma 1.8 on darkness)");
    }
}
