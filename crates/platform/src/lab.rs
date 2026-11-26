//! The display lab: display options the owner switches on the shell's "Grimoire Lab" screen, so a
//! build can carry the driver tests without a new build for each. The shell keeps his choice in
//! its own storage and tells the program at its start (GRIMOIRE_LAB, grimoire-tablet) and at every
//! resume (wire.rs, LAB), so coming back from the Lab applies it without a restart. The first option
//! of each is what the port did before the lab: Restore is the first of each.
//!
//! | option | first (today) | the others |
//! |---|---|---|
//! | Live ink | fast binary: the pen's rect in black and white dots, in mode 9 flags 1 | fast gray: the pen's grays as they are, in a mode and flags of his (no dither); split: the core's changed-pixels rule left of the middle, today's dots right of it (the test build 0.26 to 0.28) |
//! | Cleaning | the firmware's whole-panel flash | a region clean: the area the gray updates refreshed since the last clean, one region update in a mode and flags of his, no flash; or both |
//! | Tone of grays | off | darker A, B or C: a curve on the 8-bit gray before the 4-bit cut, white and black fixed |
//!
//! Why (2026-11-26): the system's notes app looks darker, sharper and needs no flash. It draws
//! through the firmware's compositor, whose tone stage ("darker", "extrude", user gamma) and
//! waveforms the port does not use; the firmware's own display library sends driver modes 4, 7, 8
//! and 9 only. Which of the driver's other modes does what is unknown on this tablet (probe 0.7
//! sent mode 2 and saw no difference), so the modes are his to pick, within the ones that are only a
//! picture: 16 to 21 change the driver's state (A2 enter, reset, suspend, resume, power off, force
//! full) and are refused here, in the Lab and before every request (screen.rs). Modes above 23 are
//! in no list of the firmware's, and refused too. The flags are kept to the values the firmware's
//! own library sends (FLAGS_SEEN: 0, 1, 5, 9 and 16): no other bit has been seen, and what one
//! would do is unknown, so those are refused in the same three places.
//!
//! The tone: the panel's 16 levels are the gray's upper four bits (fasteink, src >> 4), a straight
//! line. The firmware's own redraw of the same picture came out darker (a mid gray dark, a ramp's
//! lower five steps black: the port log, 2026-11-12), which fits a curve of its own; one photo does
//! not give its shape. These are gammas on darkness, mild to strong: darkness d = 1 - v/255 becomes
//! d^(1/gamma). The tone is applied where a gray update is staged (the gray session's pixels, a
//! region clean's) and to live ink only when that is gray; the shared screen and the record of the
//! panel (screen.rs, Shadow) keep the core's own values.

/// The shell's numbers for the options (wire.rs LAB, GRIMOIRE_LAB), in their order: live ink, its
/// mode, its flags, cleaning, its mode, its flags, tone.
pub const NUMBERS: usize = 7;

/// Live ink's options.
pub const LIVE_FAST_BINARY: u8 = 0;
pub const LIVE_FAST_GRAY: u8 = 1;
pub const LIVE_SPLIT: u8 = 2;
/// Cleaning's options.
pub const CLEAN_FLASH: u8 = 0;
pub const CLEAN_REGION: u8 = 1;
pub const CLEAN_BOTH: u8 = 2;
/// The tone's options: off, then darker A, B and C.
pub const TONE_OFF: u8 = 0;

/// The experimental modes' first values, the driver modes inventory's best candidates: 8 with
/// flags 1 is the firmware's own highlighter pen (which draws gray), 4 is what the firmware sends
/// for its GL (a gray that may drive every pixel of its rect).
pub const LIVE_MODE_FIRST: u8 = 8;
pub const LIVE_FLAGS_FIRST: u8 = 1;
pub const CLEAN_MODE_FIRST: u8 = 4;
pub const CLEAN_FLAGS_FIRST: u8 = 0;

/// The darker tones' gammas on darkness: A, B and C.
pub const GAMMAS: [f64; 3] = [1.25, 1.5, 1.8];

/// Whether a driver mode may be sent from the lab: one the firmware lists as a picture (0 to 15,
/// 22 and 23). Never 16 to 21, which change the driver's state.
pub fn mode_allowed(mode: u8) -> bool {
    matches!(mode, 0..=15 | 22 | 23)
}

/// Why a mode is refused, for the log.
pub fn refused_why(mode: u8) -> &'static str {
    if (16..=21).contains(&mode) {
        "modes 16 to 21 change the driver's state"
    } else {
        "no mode of the firmware's list"
    }
}

/// The flags the firmware's own display library sends with a region update: 0 (its GL, its
/// highlighter), 1 (its pen, its highlighter), 5 (its pen, bit 2), 9 (its highlighter, bit 3) and
/// 16 (a rotated bitmap). The lab sends no others: their bits have never been seen.
pub const FLAGS_SEEN: [u8; 5] = [0, 1, 5, 9, 16];

/// Whether flags may be sent from the lab (FLAGS_SEEN).
pub fn flags_allowed(flags: u8) -> bool {
    FLAGS_SEEN.contains(&flags)
}

/// Whether a mode and flags may go out from the lab, and if not, why (for the log).
pub fn sendable(mode: u8, flags: u8) -> Result<(), String> {
    if !mode_allowed(mode) {
        Err(format!("mode {mode}: {}", refused_why(mode)))
    } else if !flags_allowed(flags) {
        Err(format!("flags {flags}: the firmware only ever sends flags 0, 1, 5, 9 and 16"))
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Live {
    /// Today: dots in mode 9 flags 1, the pen's whole rect dithered.
    FastBinary,
    /// The pen's grays as 4-bit values, no dither, in this mode and flags: only the pixels whose
    /// gray changed while the panel's picture is known, else the whole rect.
    FastGray { mode: u8, flags: u8 },
    /// The test builds 0.26 to 0.28: the core's rule left of the middle, today's dots right of it.
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clean {
    /// Today: the firmware's whole-panel flash.
    Flash,
    /// One region update of the refreshed area in this mode and flags, no flash.
    Region { mode: u8, flags: u8 },
    /// The region update, and the flash after it.
    Both { mode: u8, flags: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Off,
    /// Darker A, B or C (0, 1, 2): GAMMAS.
    Darker(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lab {
    pub live: Live,
    pub clean: Clean,
    pub tone: Tone,
}

impl Default for Lab {
    /// Today's: the first option of each.
    fn default() -> Lab {
        Lab { live: Live::FastBinary, clean: Clean::Flash, tone: Tone::Off }
    }
}

impl Lab {
    /// The shell's numbers as options. One it does not know, or a mode or flags refused
    /// (`sendable`), is that option's first instead, and said in the notes (the Lab refuses those
    /// too: these are from a shell of another build, or a hand-made GRIMOIRE_LAB).
    pub fn from_numbers(n: [u8; NUMBERS]) -> (Lab, Vec<String>) {
        let mut notes = Vec::new();
        let live = match n[0] {
            LIVE_FAST_BINARY => Live::FastBinary,
            LIVE_FAST_GRAY if ok(&mut notes, "live ink", n[1], n[2]) => Live::FastGray { mode: n[1], flags: n[2] },
            LIVE_FAST_GRAY => Live::FastBinary,
            LIVE_SPLIT => Live::Split,
            other => {
                notes.push(format!("display lab: live ink option {other} unknown: today's instead"));
                Live::FastBinary
            }
        };
        let clean = match n[3] {
            CLEAN_FLASH => Clean::Flash,
            CLEAN_REGION if ok(&mut notes, "cleaning", n[4], n[5]) => Clean::Region { mode: n[4], flags: n[5] },
            CLEAN_BOTH if ok(&mut notes, "cleaning", n[4], n[5]) => Clean::Both { mode: n[4], flags: n[5] },
            CLEAN_REGION | CLEAN_BOTH => Clean::Flash,
            other => {
                notes.push(format!("display lab: cleaning option {other} unknown: today's instead"));
                Clean::Flash
            }
        };
        let tone = match n[6] {
            TONE_OFF => Tone::Off,
            t @ 1..=3 => Tone::Darker(t - 1),
            other => {
                notes.push(format!("display lab: tone option {other} unknown: off instead"));
                Tone::Off
            }
        };
        (Lab { live, clean, tone }, notes)
    }

    /// As the shell's numbers (the tests' writer, and the round trip's other half). An option's
    /// mode and flags are the first values where it has none.
    pub fn numbers(&self) -> [u8; NUMBERS] {
        let (live, live_mode, live_flags) = match self.live {
            Live::FastBinary => (LIVE_FAST_BINARY, LIVE_MODE_FIRST, LIVE_FLAGS_FIRST),
            Live::FastGray { mode, flags } => (LIVE_FAST_GRAY, mode, flags),
            Live::Split => (LIVE_SPLIT, LIVE_MODE_FIRST, LIVE_FLAGS_FIRST),
        };
        let (clean, clean_mode, clean_flags) = match self.clean {
            Clean::Flash => (CLEAN_FLASH, CLEAN_MODE_FIRST, CLEAN_FLAGS_FIRST),
            Clean::Region { mode, flags } => (CLEAN_REGION, mode, flags),
            Clean::Both { mode, flags } => (CLEAN_BOTH, mode, flags),
        };
        let tone = match self.tone {
            Tone::Off => TONE_OFF,
            Tone::Darker(i) => i + 1,
        };
        [live, live_mode, live_flags, clean, clean_mode, clean_flags, tone]
    }

    /// The log's line for the settings in force.
    pub fn line(&self) -> String {
        let live = match self.live {
            Live::FastBinary => "fast binary dithered (today)".to_string(),
            Live::FastGray { mode, flags } => format!("fast gray in mode {mode} flags {flags}"),
            Live::Split => "split (Kindle rule left, dithered right)".to_string(),
        };
        let clean = match self.clean {
            Clean::Flash => "firmware flash (today)".to_string(),
            Clean::Region { mode, flags } => format!("region clean in mode {mode} flags {flags}, no flash"),
            Clean::Both { mode, flags } => format!("region clean in mode {mode} flags {flags} and the firmware flash"),
        };
        let tone = match self.tone {
            Tone::Off => "off (today)".to_string(),
            Tone::Darker(i) => format!("darker {} (gamma {} on darkness)", (b'A' + i) as char, GAMMAS[i as usize % 3]),
        };
        format!("display lab: live ink {live}; cleaning {clean}; tone {tone}")
    }

    /// The driver mode and flags of a region clean, None while cleaning is the flash alone.
    pub fn clean_mode(&self) -> Option<(u8, u8)> {
        match self.clean {
            Clean::Flash => None,
            Clean::Region { mode, flags } | Clean::Both { mode, flags } => Some((mode, flags)),
        }
    }

    /// Whether the firmware's flash is said when a clean is due (alone, or after a region clean).
    pub fn says_flash(&self) -> bool {
        !matches!(self.clean, Clean::Region { .. })
    }
}

/// Whether an option's mode and flags may be sent (`sendable`); a refusal goes into the notes.
fn ok(notes: &mut Vec<String>, what: &str, mode: u8, flags: u8) -> bool {
    match sendable(mode, flags) {
        Ok(()) => true,
        Err(why) => {
            notes.push(format!("display lab: {what} refused ({why}): today's {what} instead"));
            false
        }
    }
}

/// GRIMOIRE_LAB: the seven numbers, split by commas ("0,8,1,0,4,0,0"). None for anything else.
pub fn parse_numbers(text: &str) -> Option<[u8; NUMBERS]> {
    let mut out = [0u8; NUMBERS];
    let mut parts = text.split(',');
    for v in out.iter_mut() {
        *v = parts.next()?.trim().parse::<u8>().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The tone as a table from the 8-bit gray to the one staged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lut(pub [u8; 256]);

impl Default for Lut {
    fn default() -> Lut {
        Lut::of(Tone::Off)
    }
}

impl Lut {
    pub fn of(tone: Tone) -> Lut {
        let mut t = [0u8; 256];
        for (v, out) in t.iter_mut().enumerate() {
            *out = match tone {
                Tone::Off => v as u8,
                Tone::Darker(i) => {
                    let d = (255 - v) as f64 / 255.0;
                    let d = d.powf(1.0 / GAMMAS[i as usize % 3]);
                    (255.0 - 255.0 * d).round().clamp(0.0, 255.0) as u8
                }
            };
        }
        Lut(t)
    }
    #[inline]
    pub fn get(&self, v: u8) -> u8 {
        self.0[v as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todays_display_is_the_first_option_of_each() {
        let today = Lab::default();
        assert_eq!(today, Lab { live: Live::FastBinary, clean: Clean::Flash, tone: Tone::Off });
        assert_eq!(today.numbers(), [0, 8, 1, 0, 4, 0, 0], "the Lab's first values");
        assert_eq!(Lab::from_numbers(today.numbers()), (today, Vec::new()));
        assert!(today.says_flash() && today.clean_mode().is_none());
        assert_eq!(today.line(), "display lab: live ink fast binary dithered (today); cleaning firmware flash (today); tone off (today)");
        assert_eq!(Lut::default(), Lut::of(Tone::Off));
        for v in 0..=255u8 {
            assert_eq!(Lut::default().get(v), v, "off is no tone at all");
        }
    }

    #[test]
    fn every_option_comes_back_as_it_went() {
        let lives = [Live::FastBinary, Live::FastGray { mode: 8, flags: 1 }, Live::FastGray { mode: 23, flags: 9 }, Live::Split];
        let cleans = [Clean::Flash, Clean::Region { mode: 4, flags: 0 }, Clean::Both { mode: 3, flags: 16 }];
        let tones = [Tone::Off, Tone::Darker(0), Tone::Darker(1), Tone::Darker(2)];
        for live in lives {
            for clean in cleans {
                for tone in tones {
                    let lab = Lab { live, clean, tone };
                    let (back, notes) = Lab::from_numbers(lab.numbers());
                    assert_eq!((back, notes), (lab, Vec::new()));
                    let text = lab.numbers().iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",");
                    assert_eq!(parse_numbers(&text), Some(lab.numbers()));
                }
            }
        }
        assert_eq!(Lab { live: Live::Split, clean: Clean::Both { mode: 4, flags: 0 }, tone: Tone::Darker(2) }.line(),
            "display lab: live ink split (Kindle rule left, dithered right); cleaning region clean in mode 4 flags 0 and the firmware flash; tone darker C (gamma 1.8 on darkness)");
        assert!(!Lab { clean: Clean::Region { mode: 4, flags: 0 }, ..Lab::default() }.says_flash());
        assert_eq!(Lab { clean: Clean::Region { mode: 4, flags: 5 }, ..Lab::default() }.clean_mode(), Some((4, 5)));
    }

    #[test]
    fn modes_that_change_the_drivers_state_are_never_taken() {
        for mode in 0..=255u8 {
            assert_eq!(mode_allowed(mode), mode <= 15 || mode == 22 || mode == 23, "mode {mode}");
        }
        for mode in 16..=21u8 {
            assert!(!mode_allowed(mode));
            let (lab, notes) = Lab::from_numbers([LIVE_FAST_GRAY, mode, 1, CLEAN_REGION, mode, 0, 0]);
            assert_eq!(lab, Lab::default(), "mode {mode}: today's instead");
            assert_eq!(notes.len(), 2, "{notes:?}");
            assert!(notes[0].contains(&format!("live ink refused (mode {mode}: modes 16 to 21 change the driver's state)")), "{notes:?}");
            let (lab, _) = Lab::from_numbers([LIVE_SPLIT, 8, 1, CLEAN_BOTH, mode, 0, 2]);
            assert_eq!(lab, Lab { live: Live::Split, clean: Clean::Flash, tone: Tone::Darker(1) });
        }
        // above the firmware's list
        let (lab, notes) = Lab::from_numbers([LIVE_FAST_GRAY, 24, 1, CLEAN_FLASH, 4, 0, 0]);
        assert_eq!((lab.live, notes.len()), (Live::FastBinary, 1));
        assert!(notes[0].contains("no mode of the firmware's list"));
        // options a shell of another build may send
        let (lab, notes) = Lab::from_numbers([7, 8, 1, 9, 4, 0, 4]);
        assert_eq!((lab, notes.len()), (Lab::default(), 3));
    }

    #[test]
    fn only_the_flags_the_firmware_sends_are_taken() {
        for flags in 0..=255u8 {
            assert_eq!(flags_allowed(flags), matches!(flags, 0 | 1 | 5 | 9 | 16), "flags {flags}");
            assert_eq!(sendable(8, flags).is_ok(), flags_allowed(flags));
        }
        for flags in [2u8, 3, 4, 8, 17, 32, 64, 128, 255] {
            let (lab, notes) = Lab::from_numbers([LIVE_FAST_GRAY, 8, flags, CLEAN_BOTH, 4, flags, 1]);
            assert_eq!(lab, Lab { tone: Tone::Darker(0), ..Lab::default() }, "flags {flags}: today's instead");
            assert_eq!(notes.len(), 2, "{notes:?}");
            assert!(notes[0].contains(&format!("live ink refused (flags {flags}: the firmware only ever sends flags 0, 1, 5, 9 and 16)")), "{notes:?}");
            assert!(notes[1].starts_with("display lab: cleaning refused"), "{notes:?}");
        }
        // a refused mode is said before the flags
        assert_eq!(sendable(17, 2), Err("mode 17: modes 16 to 21 change the driver's state".to_string()));
        for flags in FLAGS_SEEN {
            let (lab, notes) = Lab::from_numbers([LIVE_FAST_GRAY, 9, flags, CLEAN_REGION, 4, flags, 0]);
            assert!(notes.is_empty(), "{notes:?}");
            assert_eq!(lab.live, Live::FastGray { mode: 9, flags });
            assert_eq!(lab.clean, Clean::Region { mode: 4, flags });
        }
    }

    #[test]
    fn the_environments_numbers_are_seven_bytes_or_nothing() {
        assert_eq!(parse_numbers("0,8,1,0,4,0,0"), Some([0, 8, 1, 0, 4, 0, 0]));
        assert_eq!(parse_numbers(" 1, 9 ,5,2,3,16,3"), Some([1, 9, 5, 2, 3, 16, 3]));
        for bad in ["", "0,8,1,0,4,0", "0,8,1,0,4,0,0,0", "0,8,1,0,4,0,x", "0,8,1,0,4,0,256", "0;8;1;0;4;0;0", "-1,8,1,0,4,0,0"] {
            assert_eq!(parse_numbers(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_darker_tones_keep_white_and_black_and_never_lighten_or_reorder_a_gray() {
        let luts = [Lut::of(Tone::Darker(0)), Lut::of(Tone::Darker(1)), Lut::of(Tone::Darker(2))];
        for (i, lut) in luts.iter().enumerate() {
            assert_eq!((lut.get(0), lut.get(255)), (0, 255), "tone {i}: black and white fixed");
            for v in 1..=255usize {
                assert!(lut.0[v] >= lut.0[v - 1], "tone {i}: monotone at {v}");
            }
            for v in 0..=255u8 {
                assert!(lut.get(v) <= v, "tone {i}: {v} lightened to {}", lut.get(v));
            }
            // every gray between is darker, and the 4-bit cut still has its two ends
            for v in 3..=254u8 {
                assert!(lut.get(v) < v, "tone {i}: {v} not darker");
            }
            assert_eq!((lut.get(0) >> 4, lut.get(255) >> 4), (0, 15));
        }
        // mild to strong, at every gray between
        for v in 1..=254usize {
            assert!(luts[0].0[v] >= luts[1].0[v] && luts[1].0[v] >= luts[2].0[v], "A >= B >= C at {v}");
        }
        // mid gray and a light pencil gray, as the log's reader will want them
        assert_eq!([luts[0].get(128), luts[1].get(128), luts[2].get(128)], [109, 95, 82]);
        assert_eq!([luts[0].get(200) >> 4, luts[1].get(200) >> 4, luts[2].get(200) >> 4], [11, 10, 9]);
        assert_eq!(200u8 >> 4, 12, "untoned");
    }
}
