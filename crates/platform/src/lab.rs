//! The display lab: display options the owner switches on the shell's "Grimoire Lab" screen, so a
//! build can carry the driver tests without a new build for each. The shell keeps his choice in
//! its own storage and tells the program at its start (GRIMOIRE_LAB, grimoire-tablet) and at every
//! resume (wire.rs, LAB), so coming back from the Lab applies it without a restart. Restore puts
//! the defaults back (`Lab::default`, DEFAULT_NUMBERS), and so does a reboot (the shell's Lab.kt).
//!
//! | option | default | the others |
//! |---|---|---|
//! | Live ink | by the rule: only the pixels whose gray the pen's frame changed move, toward what the panel shows (the core's changed-pixels rule, screen.rs `ink_rows`), across the whole width, in mode 9 flags 1 | dots: the pen's rect in black and white dots (fast binary, the default until 0.32); split: the rule left of the middle, the dots right of it (the test builds 0.26 to 0.28) |
//! | Live ink flags | 1 | 5: the notes app's other flags for its pen's mode 9 requests |
//! | Cleaning | a region clean: the area the gray updates refreshed since the last clean, one region update in mode 3 flags 0 (his to change), no flash | the firmware's whole-panel flash; or both |
//! | Tone of grays | off | darker A, B or C: a curve on the 8-bit gray before the 4-bit cut, white and black fixed |
//!
//! Why (2026-11-26): the system's notes app looks darker, sharper and needs no flash. It draws
//! through the firmware's compositor and a pen daemon, which the port does not use; the firmware's
//! own display library sends driver modes 4, 7, 8 and 9 only. Which of the driver's other modes
//! does what was unknown on this tablet, so the cleaning's mode is his to pick, within the ones
//! that are only a picture: 16 to 21 change the driver's state (A2 enter, reset, suspend, resume,
//! power off, force full) and are refused here, in the Lab and before every request (screen.rs).
//! Modes above 23 are in no list of the firmware's, and refused too. The flags are kept to the
//! values the firmware's own library sends (FLAGS_SEEN: 0, 1, 5, 9 and 16): no other bit has been
//! seen, and what one would do is unknown, so those are refused in the same three places.
//!
//! What the 0.30 Lab taught (his tablet, 2026-11-26): a region clean in mode 3 left no ghosts, as
//! the flash leaves none, and sent a whole-panel clean in 19 ms: it is the default from 0.31, the
//! flash an option. The split and the dots looked the same to him. Live ink in gray (mode 12) was
//! refused by the driver with ENOMEM at every pen update: it is gone (an older shell's number for
//! it is the default live ink, with a note). The tone was fine; what was not is the pens, which do
//! not look as crisp and wet black as the notes app's. The notes app's pen daemon writes every pen
//! pixel that is not transparent as black in mode 9, no gray rim at all (the firmware's display
//! library, read on the Mac), while the port settles a stroke as the core's anti-aliased grays in
//! mode 7. Ink (crisp.rs, until 0.33) was the test of that, on the port's side.
//!
//! What the 0.31 Lab taught (his tablet, 2026-11-26): "the crisp + extrude and binary are the
//! closest, but I now think the way strokes are prerendered is the problem with the ink feel...
//! the notes app feels "wet" because there's a smooth transition from off to on in the liquid
//! pixels." The notes app's daemon draws each pixel its pen touches once, solid black, in mode 9,
//! and never draws the stroke again. The port's live ink is dots (an ordered dither, sparse on the
//! stroke's soft edges), and the settle draws the stroke a second time in mode 7: two visible
//! changes per pixel. 0.32 had both halves of the notes app's way to try: live ink Solid (each
//! pixel the pen darkens straight to black, the rest left as it is) and Ink "binary, no second
//! pass" (the settle sends only the pixels whose settled value differs from what the panel shows,
//! so a pen stroke drawn solid is not drawn again), and the flags the notes app also sends its
//! pen's requests with (5, which looked blacker than 1 in one photo of probe 0.9's).
//!
//! 0.33, the core on 2.3: the core draws that way itself now, on every platform. Its Ink edges
//! setting (Settings > Pen > Ink edges, Smooth or Solid: the core's brush.rs) draws the solid pens'
//! strokes black with hard edges, no gray rim, and its settle after writing at Solid asks the
//! platform which part of the screen differs from what the panel shows (display_settle_area). So
//! the Lab's Ink and crisp.rs are retired, and so is live ink Solid's own threshold: the core's
//! Solid frames hold only black and the pixels they leave as they were, and the rule moves only
//! the pixels whose gray changed, so they go black as they are drawn. Live ink Solid without its
//! threshold is that rule across the whole width, "by the rule", the default now; the dots and the
//! split stay as choices to compare with. The Ink number is written 0 and never read, as the two
//! numbers fast gray had.
//!
//! What probe 0.9 saw on his tablet (2026-11-26, photos and its log), mode by mode, as the Lab's
//! help text has it:
//!
//! | mode | probe 0.9 |
//! |---|---|
//! | 0, 22, 23 | refused by the driver (EINVAL): refused here too (`refused_why`) |
//! | 1 | flashes the area to blank (a warning, `caution`) |
//! | 2, 4, 5, 6, 10, 11 | like mode 7 under the probe's raw path |
//! | 3, 14 | flash only their own region and replace the old picture fully, grays kept: a region clean, like the Kindle's rect GC16 (a second white cleaned the faint ghost); the cleaning's default is 3 with flags 0 |
//! | 7 | the gray update: grays kept |
//! | 8 | like 7 in sweep A; in sweep B (flags 0 and 1) black and white only, like 9 (erases cleanly); with flags 9 the area turns black (a warning) |
//! | 9 | live ink, black and white |
//! | 12 | like 7 in sweep A; grays kept in sweep B (flags 0 and 1); as live ink in the 0.30 Lab, refused at every pen update (ENOMEM) |
//! | 13 | turns the area black (a warning) |
//! | 15 | accepted, no visible change |
//!
//! The tone: the panel's 16 levels are the gray's upper four bits (fasteink, src >> 4), a straight
//! line. The firmware's own redraw of the same picture came out darker (a mid gray dark, a ramp's
//! lower five steps black: the port log, 2026-11-12), which fits a curve of its own; one photo does
//! not give its shape. These are gammas on darkness, mild to strong: darkness d = 1 - v/255 becomes
//! d^(1/gamma). The tone is applied where a gray update is staged (the gray session's pixels, a
//! region clean's); the shared screen and the record of the panel (screen.rs, Shadow) keep the
//! core's own values.

/// The shell's numbers for the options (wire.rs LAB, GRIMOIRE_LAB), in their order: live ink, two
/// that are not used any more (fast gray's mode and flags until 0.30: written 0, never read),
/// cleaning, its mode, its flags, tone, one not used any more (the Ink, 0.31 and 0.32: written 0,
/// never read), live ink's flags.
pub const NUMBERS: usize = 9;
/// A shell of the 0.29 and 0.30 builds sends seven (no ink number): taken, live ink flags 1.
pub const NUMBERS_BEFORE_INK: usize = 7;
/// A shell of the 0.31 builds sends eight (no live ink flags): taken, live ink flags 1.
pub const NUMBERS_BEFORE_FLAGS: usize = 8;

/// Live ink's options. 1 was fast gray until 0.30: an older shell's 1 is the default, with a note.
/// 3 was Solid in 0.32 (its own threshold, retired in 0.33): by the rule since, the default.
pub const LIVE_FAST_BINARY: u8 = 0;
pub const LIVE_FAST_GRAY_GONE: u8 = 1;
pub const LIVE_SPLIT: u8 = 2;
pub const LIVE_RULE: u8 = 3;
/// Cleaning's options.
pub const CLEAN_FLASH: u8 = 0;
pub const CLEAN_REGION: u8 = 1;
pub const CLEAN_BOTH: u8 = 2;
/// The tone's options: off, then darker A, B and C.
pub const TONE_OFF: u8 = 0;

/// Live ink's flags (its mode 9 requests): 1, as ever, or 5. The notes app's pen sends its strokes
/// in mode 9 with flags 1, or 5 when a bit of its own call is set (the firmware's display library,
/// read on the Mac); in probe 0.9's photo flags 5 looked blacker than 1 (one photo, weak), and the
/// driver took it (one 57 ms wait in 20 updates, none for 1). No other value is taken. Only the
/// pen's own updates take them (its pen mode on, and the stroke's last frame); an erase stroke,
/// the lasso and the keyboard's strips keep flags 1 (screen.rs).
pub const LIVE_FLAGS_FIRST: u8 = 1;
pub const LIVE_FLAGS_SEEN: [u8; 2] = [1, 5];

/// Whether flags may go with live ink's requests (LIVE_FLAGS_SEEN).
pub fn live_flags_allowed(flags: u8) -> bool {
    LIVE_FLAGS_SEEN.contains(&flags)
}

/// The region clean's first values, from probe 0.9: 3 with flags 0 flashed only its own region and
/// fully replaced the old picture, grays kept, a region clean like the Kindle's rect GC16 (14 did
/// the same); in the 0.30 Lab it left no ghosts.
pub const CLEAN_MODE_FIRST: u8 = 3;
pub const CLEAN_FLAGS_FIRST: u8 = 0;

/// The defaults as the shell's numbers (Lab.kt's DEFAULT reads them here): live ink by the rule,
/// the region clean in mode 3 flags 0, no tone, live ink in flags 1.
pub const DEFAULT_NUMBERS: [u8; NUMBERS] = [3, 0, 0, 1, 3, 0, 0, 0, 1];

/// The darker tones' gammas on darkness: A, B and C.
pub const GAMMAS: [f64; 3] = [1.25, 1.5, 1.8];

/// Whether a driver mode may be sent from the lab: 1 to 15. Never 16 to 21, which change the
/// driver's state; nor 0, 22 and 23, which the driver refused in probe 0.9 (EINVAL); nor any mode
/// above 23, in no list of the firmware's.
pub fn mode_allowed(mode: u8) -> bool {
    matches!(mode, 1..=15)
}

/// The modes the driver itself refused in probe 0.9 (EINVAL).
pub const DRIVER_REFUSES: [u8; 3] = [0, 22, 23];

/// Why a mode is refused, for the log.
pub fn refused_why(mode: u8) -> &'static str {
    if (16..=21).contains(&mode) {
        "modes 16 to 21 change the driver's state"
    } else if DRIVER_REFUSES.contains(&mode) {
        "the driver refuses modes 0, 22 and 23 (EINVAL in probe 0.9)"
    } else {
        "no mode of the firmware's list"
    }
}

/// Whether a region update in this mode and flags leaves the panel showing the grays staged for
/// it, as probe 0.9 saw: 3 and 14 (a region clean), 7 (the gray update), 2, 4, 5, 6, 10, 11 and
/// 12 (like 7), each with flags 0 as sweep A sent them, and 12 with flags 1 too (sweep B). Not 8,
/// which kept them in sweep A and not in sweep B, nor 9 (black and white), 13 (black), 1 (blank)
/// or 15 (no visible change), nor any mode with flags probe 0.9 did not send it with: after a
/// region clean in those, what the panel shows is not known (screen.rs, `region_clean`).
pub fn keeps_grays(mode: u8, flags: u8) -> bool {
    matches!((mode, flags), (2..=7 | 10..=12 | 14, 0) | (12, 1))
}

/// A warning for a mode and flags the lab may send but probe 0.9 saw do harm to the picture (the
/// area black or blank), for the log; None for the others. Sent anyway: the owner picked it, and
/// Restore or a reboot undoes it.
pub fn caution(mode: u8, flags: u8) -> Option<&'static str> {
    match (mode, flags) {
        (13, _) => Some("probe 0.9 saw mode 13 turn the area black"),
        (1, _) => Some("probe 0.9 saw mode 1 flash the area to blank"),
        (8, 9) => Some("probe 0.9 saw mode 8 with flags 9 turn the area black"),
        _ => None,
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
    /// Dots in mode 9, the pen's whole rect dithered (the default until 0.32).
    FastBinary,
    /// The test builds 0.26 to 0.28: the core's rule left of the middle, the dots right of it.
    Split,
    /// The default: the core's rule across the whole width, while the record of the panel holds
    /// (screen.rs): only the pixels whose gray the frame changed move, toward what the panel shows,
    /// so the core's Solid strokes (Ink edges) go black as they are drawn and nothing else moves.
    /// Live ink Solid until 0.32, without its own threshold now.
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clean {
    /// The firmware's whole-panel flash (the port's way until 0.30).
    Flash,
    /// One region update of the refreshed area in this mode and flags, no flash (the default, in
    /// mode 3 flags 0).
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
    /// the flags of live ink's mode 9 requests (LIVE_FLAGS_SEEN)
    pub live_flags: u8,
}

impl Default for Lab {
    /// The defaults (DEFAULT_NUMBERS): live ink by the rule, the region clean in mode 3 flags 0, no
    /// tone, live ink in flags 1.
    fn default() -> Lab {
        Lab { live: Live::Rule, clean: Clean::Region { mode: CLEAN_MODE_FIRST, flags: CLEAN_FLAGS_FIRST }, tone: Tone::Off, live_flags: LIVE_FLAGS_FIRST }
    }
}

impl Lab {
    /// The shell's numbers as options. One it does not know, or a mode or flags refused
    /// (`sendable`), is that option's default instead, and said in the notes (the Lab refuses those
    /// too: these are from a shell of another build, or a hand-made GRIMOIRE_LAB). So is live ink
    /// in gray, which an older shell may still name. A picked mode that probe 0.9 saw blank or
    /// blacken the area is kept, with a warning in the notes (`caution`). The numbers not used any
    /// more (fast gray's two, the Ink's) are never read.
    pub fn from_numbers(n: [u8; NUMBERS]) -> (Lab, Vec<String>) {
        let mut notes = Vec::new();
        let default = Lab::default();
        let live = match n[0] {
            LIVE_FAST_BINARY => Live::FastBinary,
            LIVE_SPLIT => Live::Split,
            LIVE_RULE => Live::Rule,
            LIVE_FAST_GRAY_GONE => {
                notes.push("display lab: live ink in gray is gone (the driver refused mode 12 with ENOMEM at every pen update in the 0.30 Lab): the default instead".to_string());
                default.live
            }
            other => {
                notes.push(format!("display lab: live ink option {other} unknown: the default instead"));
                default.live
            }
        };
        let clean = match n[3] {
            CLEAN_FLASH => Clean::Flash,
            CLEAN_REGION if ok(&mut notes, "cleaning", n[4], n[5]) => Clean::Region { mode: n[4], flags: n[5] },
            CLEAN_BOTH if ok(&mut notes, "cleaning", n[4], n[5]) => Clean::Both { mode: n[4], flags: n[5] },
            CLEAN_REGION | CLEAN_BOTH => default.clean,
            other => {
                notes.push(format!("display lab: cleaning option {other} unknown: the default instead"));
                default.clean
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
        let live_flags = if live_flags_allowed(n[8]) {
            n[8]
        } else {
            notes.push(format!("display lab: live ink flags {} refused (only 1 and 5, the notes app's pen's): flags {LIVE_FLAGS_FIRST} instead", n[8]));
            LIVE_FLAGS_FIRST
        };
        (Lab { live, clean, tone, live_flags }, notes)
    }

    /// As the shell's numbers (the tests' writer, and the round trip's other half). The cleaning's
    /// mode and flags are its first values where it has none; the numbers not used any more are 0.
    pub fn numbers(&self) -> [u8; NUMBERS] {
        let live = match self.live {
            Live::FastBinary => LIVE_FAST_BINARY,
            Live::Split => LIVE_SPLIT,
            Live::Rule => LIVE_RULE,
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
        [live, 0, 0, clean, clean_mode, clean_flags, tone, 0, self.live_flags]
    }

    /// The log's line for the settings in force.
    pub fn line(&self) -> String {
        let default = Lab::default();
        let mark = |is: bool| if is { " (default)" } else { "" };
        let live = match self.live {
            Live::FastBinary => "dots (fast binary dithered)",
            Live::Split => "split (Kindle rule left, dithered right)",
            Live::Rule => "by the rule (only the pixels the pen changed, toward what the panel shows)",
        };
        let flags = if self.live_flags == LIVE_FLAGS_FIRST { String::new() } else { format!(" in mode 9 flags {} (the notes app's other flags)", self.live_flags) };
        let clean = match self.clean {
            Clean::Flash => "firmware flash".to_string(),
            Clean::Region { mode, flags } => format!("region clean in mode {mode} flags {flags}, no flash"),
            Clean::Both { mode, flags } => format!("region clean in mode {mode} flags {flags} and the firmware flash"),
        };
        let tone = match self.tone {
            Tone::Off => "off".to_string(),
            Tone::Darker(i) => format!("darker {} (gamma {} on darkness)", (b'A' + i) as char, GAMMAS[i as usize % 3]),
        };
        format!(
            "display lab: live ink {live}{flags}{}; cleaning {clean}{}; tone {tone}{}",
            mark(self.live == default.live && self.live_flags == default.live_flags),
            mark(self.clean == default.clean),
            mark(self.tone == default.tone)
        )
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

/// Whether an option's mode and flags may be sent (`sendable`); a refusal goes into the notes, and
/// so does a warning (`caution`) for one that is sent.
fn ok(notes: &mut Vec<String>, what: &str, mode: u8, flags: u8) -> bool {
    match sendable(mode, flags) {
        Ok(()) => {
            if let Some(why) = caution(mode, flags) {
                notes.push(format!("display lab: {what} in mode {mode} flags {flags}: {why} (sent: his pick)"));
            }
            true
        }
        Err(why) => {
            notes.push(format!("display lab: {what} refused ({why}): the default {what} instead"));
            false
        }
    }
}

/// The numbers a LAB record or GRIMOIRE_LAB holds: nine, an older shell's eight (live ink flags
/// 1) or seven (no ink number either: 0). None for any other count.
pub fn numbers_of(given: &[u8]) -> Option<[u8; NUMBERS]> {
    if ![NUMBERS, NUMBERS_BEFORE_FLAGS, NUMBERS_BEFORE_INK].contains(&given.len()) {
        return None;
    }
    let mut out = [0; NUMBERS];
    out[NUMBERS - 1] = LIVE_FLAGS_FIRST;
    out[..given.len()].copy_from_slice(given);
    Some(out)
}

/// GRIMOIRE_LAB: the nine numbers (or an older shell's eight or seven), split by commas
/// ("3,0,0,1,3,0,0,0,1" is the defaults). None for anything else.
pub fn parse_numbers(text: &str) -> Option<[u8; NUMBERS]> {
    let mut given = Vec::with_capacity(NUMBERS);
    for part in text.split(',') {
        given.push(part.trim().parse::<u8>().ok()?);
        if given.len() > NUMBERS {
            return None;
        }
    }
    numbers_of(&given)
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
    fn the_defaults_are_the_region_clean_the_rule_and_no_tone() {
        let d = Lab::default();
        assert_eq!(d, Lab { live: Live::Rule, clean: Clean::Region { mode: 3, flags: 0 }, tone: Tone::Off, live_flags: 1 });
        assert_eq!(d.numbers(), DEFAULT_NUMBERS);
        assert_eq!(DEFAULT_NUMBERS, [3, 0, 0, 1, 3, 0, 0, 0, 1], "the Lab's defaults (Lab.kt reads this list)");
        assert_eq!(LIVE_RULE, 3, "the number live ink Solid had: an older shell's Solid is the rule");
        assert_eq!(Lab::from_numbers(d.numbers()), (d, Vec::new()));
        assert!(!d.says_flash(), "a region clean alone: no flash");
        assert_eq!(d.clean_mode(), Some((CLEAN_MODE_FIRST, CLEAN_FLAGS_FIRST)));
        assert_eq!(
            d.line(),
            "display lab: live ink by the rule (only the pixels the pen changed, toward what the panel shows) (default); cleaning region clean in mode 3 flags 0, no flash (default); tone off (default)"
        );
        assert_eq!(Lut::default(), Lut::of(Tone::Off));
        for v in 0..=255u8 {
            assert_eq!(Lut::default().get(v), v, "off is no tone at all");
        }
    }

    #[test]
    fn every_option_comes_back_as_it_went() {
        let lives = [Live::Rule, Live::FastBinary, Live::Split];
        let cleans = [Clean::Flash, Clean::Region { mode: 3, flags: 0 }, Clean::Both { mode: 14, flags: 16 }];
        let tones = [Tone::Off, Tone::Darker(0), Tone::Darker(1), Tone::Darker(2)];
        for live in lives {
            for clean in cleans {
                for tone in tones {
                    for live_flags in LIVE_FLAGS_SEEN {
                        let lab = Lab { live, clean, tone, live_flags };
                        let (back, notes) = Lab::from_numbers(lab.numbers());
                        assert_eq!((back, notes), (lab, Vec::new()));
                        assert_eq!((&lab.numbers()[1..3], lab.numbers()[7]), (&[0, 0][..], 0), "the numbers not used any more");
                        let text = lab.numbers().iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",");
                        assert_eq!(parse_numbers(&text), Some(lab.numbers()));
                    }
                }
            }
        }
        assert_eq!(
            Lab { live: Live::Split, clean: Clean::Both { mode: 4, flags: 0 }, tone: Tone::Darker(2), live_flags: 1 }.line(),
            "display lab: live ink split (Kindle rule left, dithered right); cleaning region clean in mode 4 flags 0 and the firmware flash; tone darker C (gamma 1.8 on darkness)"
        );
        assert_eq!(
            Lab { live: Live::FastBinary, live_flags: 5, ..Lab::default() }.line(),
            "display lab: live ink dots (fast binary dithered) in mode 9 flags 5 (the notes app's other flags); cleaning region clean in mode 3 flags 0, no flash (default); tone off (default)"
        );
        // flags 5 alone: live ink is not the default any more
        assert!(Lab { live_flags: 5, ..Lab::default() }
            .line()
            .starts_with("display lab: live ink by the rule (only the pixels the pen changed, toward what the panel shows) in mode 9 flags 5 (the notes app's other flags); cleaning"));
        assert!(Lab { clean: Clean::Flash, ..Lab::default() }.says_flash());
        assert!(Lab { clean: Clean::Both { mode: 4, flags: 0 }, ..Lab::default() }.says_flash());
        assert_eq!(Lab { clean: Clean::Region { mode: 4, flags: 5 }, ..Lab::default() }.clean_mode(), Some((4, 5)));
        assert_eq!(Lab { clean: Clean::Flash, ..Lab::default() }.clean_mode(), None);
    }

    #[test]
    fn an_older_shells_live_ink_in_gray_is_the_default_and_its_mode_is_never_read() {
        // the 0.30 shell's numbers for fast gray in mode 12 flags 0 (seven: no ink)
        let (lab, notes) = Lab::from_numbers(numbers_of(&[1, 12, 0, 0, 3, 0, 2]).unwrap());
        assert_eq!(lab.live_flags, LIVE_FLAGS_FIRST, "an older shell's: flags 1");
        assert_eq!(lab, Lab { clean: Clean::Flash, tone: Tone::Darker(1), ..Lab::default() }, "only the removed option changes");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("live ink in gray is gone") && notes[0].ends_with("the default instead"), "{notes:?}");
        // whatever the two numbers hold, a mode that changes the driver's state included: never read
        for (a, b) in [(17u8, 2u8), (0, 255), (13, 9)] {
            let (lab, notes) = Lab::from_numbers([LIVE_SPLIT, a, b, CLEAN_REGION, 3, 0, 0, 0, 1]);
            assert_eq!((lab.live, notes), (Live::Split, Vec::<String>::new()));
        }
    }

    #[test]
    fn retired_numbers_change_nothing() {
        // the Ink's number (0.31 and 0.32), whatever an older shell kept there (crisp, binary, no
        // second pass, or a number no build had): never read, never noted, written 0
        for live in [LIVE_RULE, LIVE_FAST_BINARY, LIVE_SPLIT] {
            let (want, _) = Lab::from_numbers([live, 0, 0, CLEAN_BOTH, 4, 0, 2, 0, 5]);
            for ink in 0..=255u8 {
                let (lab, notes) = Lab::from_numbers([live, 0, 0, CLEAN_BOTH, 4, 0, 2, ink, 5]);
                assert_eq!((lab, notes), (want, Vec::<String>::new()), "live {live}, ink {ink}");
                assert_eq!(lab.numbers(), [live, 0, 0, CLEAN_BOTH, 4, 0, 2, 0, 5], "live {live}, ink {ink}");
            }
        }
        // the 0.32 shell's notes app's way (live ink Solid, binary with no second pass, flags 5):
        // the rule, in flags 5
        let (lab, notes) = Lab::from_numbers(parse_numbers("3,0,0,1,3,0,0,4,5").unwrap());
        assert_eq!((lab, notes), (Lab { live_flags: 5, ..Lab::default() }, Vec::<String>::new()));
        assert_eq!(lab.numbers(), [3, 0, 0, 1, 3, 0, 0, 0, 5]);
    }

    #[test]
    fn modes_that_change_the_drivers_state_are_never_taken() {
        for mode in 0..=255u8 {
            assert_eq!(mode_allowed(mode), (1..=15).contains(&mode), "mode {mode}");
        }
        for mode in 16..=21u8 {
            assert!(!mode_allowed(mode));
            let (lab, notes) = Lab::from_numbers([LIVE_RULE, 0, 0, CLEAN_REGION, mode, 0, 0, 0, 1]);
            assert_eq!(lab, Lab::default(), "mode {mode}: the default instead");
            assert_eq!(notes.len(), 1, "{notes:?}");
            assert!(notes[0].contains(&format!("cleaning refused (mode {mode}: modes 16 to 21 change the driver's state)")), "{notes:?}");
            let (lab, _) = Lab::from_numbers([LIVE_SPLIT, 0, 0, CLEAN_BOTH, mode, 0, 2, 0, 1]);
            assert_eq!(lab, Lab { live: Live::Split, tone: Tone::Darker(1), ..Lab::default() });
        }
        // above the firmware's list
        let (lab, notes) = Lab::from_numbers([LIVE_FAST_BINARY, 0, 0, CLEAN_REGION, 24, 0, 0, 0, 1]);
        assert_eq!((lab.clean, notes.len()), (Lab::default().clean, 1));
        assert!(notes[0].contains("no mode of the firmware's list"));
        // options a shell of another build may send (live ink, cleaning, tone and flags: four notes;
        // the numbers not used any more say nothing)
        let (lab, notes) = Lab::from_numbers([7, 8, 1, 9, 4, 0, 4, 9, 2]);
        assert_eq!((lab, notes.len()), (Lab::default(), 4), "{notes:?}");
    }

    #[test]
    fn the_modes_the_driver_refused_in_probe_09_are_never_taken() {
        assert_eq!(DRIVER_REFUSES, [0, 22, 23]);
        for mode in DRIVER_REFUSES {
            assert!(!mode_allowed(mode), "mode {mode}");
            assert_eq!(sendable(mode, 0), Err(format!("mode {mode}: the driver refuses modes 0, 22 and 23 (EINVAL in probe 0.9)")));
            let (lab, notes) = Lab::from_numbers([LIVE_RULE, 0, 0, CLEAN_BOTH, mode, 0, 1, 0, 1]);
            assert_eq!(lab, Lab { tone: Tone::Darker(0), ..Lab::default() }, "mode {mode}: the default instead");
            assert_eq!(notes.len(), 1, "{notes:?}");
            assert!(notes[0].starts_with("display lab: cleaning refused"), "{notes:?}");
            assert!(notes[0].contains(&format!("(mode {mode}: the driver refuses modes 0, 22 and 23")), "{notes:?}");
        }
    }

    #[test]
    fn the_modes_that_blacken_or_blank_the_area_are_taken_with_a_warning() {
        for (mode, flags) in [(13u8, 0u8), (13, 1), (1, 0), (1, 9), (8, 9)] {
            assert!(caution(mode, flags).is_some(), "{mode}/{flags}");
            let (lab, notes) = Lab::from_numbers([LIVE_FAST_BINARY, 0, 0, CLEAN_REGION, mode, flags, 0, 0, 1]);
            assert_eq!(lab.clean, Clean::Region { mode, flags }, "kept: his pick");
            assert_eq!(notes.len(), 1, "{notes:?}");
            assert!(notes[0].starts_with(&format!("display lab: cleaning in mode {mode} flags {flags}: probe 0.9 saw mode {mode}")), "{notes:?}");
        }
        assert!(caution(13, 0).unwrap().ends_with("turn the area black"));
        assert!(caution(1, 0).unwrap().ends_with("flash the area to blank"));
        // the first values and the others probe 0.9 saw draw a picture: no warning
        for (mode, flags) in [(CLEAN_MODE_FIRST, CLEAN_FLAGS_FIRST), (12, 0), (14, 0), (8, 0), (8, 1), (7, 0), (9, 1), (15, 0)] {
            assert_eq!(caution(mode, flags), None, "{mode}/{flags}");
            assert!(sendable(mode, flags).is_ok(), "{mode}/{flags}");
        }
        // the flash sends no mode of his: no warning, whatever its fields hold
        assert!(Lab::from_numbers([LIVE_FAST_BINARY, 0, 0, CLEAN_FLASH, 13, 9, 0, 0, 1]).1.is_empty());
    }

    #[test]
    fn only_the_flags_the_firmware_sends_are_taken() {
        for flags in 0..=255u8 {
            assert_eq!(flags_allowed(flags), matches!(flags, 0 | 1 | 5 | 9 | 16), "flags {flags}");
            assert_eq!(sendable(8, flags).is_ok(), flags_allowed(flags));
        }
        for flags in [2u8, 3, 4, 8, 17, 32, 64, 128, 255] {
            let (lab, notes) = Lab::from_numbers([LIVE_RULE, 0, 0, CLEAN_BOTH, 4, flags, 1, 0, 1]);
            assert_eq!(lab, Lab { tone: Tone::Darker(0), ..Lab::default() }, "flags {flags}: the default instead");
            assert_eq!(notes.len(), 1, "{notes:?}");
            assert!(notes[0].contains(&format!("cleaning refused (flags {flags}: the firmware only ever sends flags 0, 1, 5, 9 and 16)")), "{notes:?}");
        }
        // a refused mode is said before the flags
        assert_eq!(sendable(17, 2), Err("mode 17: modes 16 to 21 change the driver's state".to_string()));
        for flags in FLAGS_SEEN {
            let (lab, notes) = Lab::from_numbers([LIVE_FAST_BINARY, 0, 0, CLEAN_REGION, 4, flags, 0, 0, 1]);
            assert!(notes.is_empty(), "{notes:?}");
            assert_eq!(lab.clean, Clean::Region { mode: 4, flags });
        }
    }

    #[test]
    fn the_environments_numbers_are_nine_or_an_older_shells_eight_or_seven() {
        assert_eq!(parse_numbers("3,0,0,1,3,0,0,0,1"), Some(DEFAULT_NUMBERS));
        assert_eq!(parse_numbers("3,0,0,1,3,0,0,4,5"), Some([3, 0, 0, 1, 3, 0, 0, 4, 5]));
        assert_eq!(parse_numbers(" 2, 9 ,5,2,3,16,3 , 3, 5"), Some([2, 9, 5, 2, 3, 16, 3, 3, 5]));
        assert_eq!(parse_numbers("0,0,0,1,3,0,0,2"), Some([0, 0, 0, 1, 3, 0, 0, 2, LIVE_FLAGS_FIRST]), "a 0.31 shell's eight: flags 1");
        assert_eq!(parse_numbers("0,12,0,0,3,0,0"), Some([0, 12, 0, 0, 3, 0, 0, 0, LIVE_FLAGS_FIRST]), "a 0.30 shell's seven: no ink number (0), flags 1");
        for bad in ["", "0,8,1,0,4,0", "0,8,1,0,4,0,0,0,1,0", "0,8,1,0,4,0,0,0,x", "0,8,1,0,4,0,0,256", "0;8;1;0;4;0;0;0;1", "-1,8,1,0,4,0,0,0,1"] {
            assert_eq!(parse_numbers(bad), None, "{bad:?}");
        }
        assert_eq!(numbers_of(&[1, 2, 3, 4, 5, 6, 7, 8, 9]), Some([1, 2, 3, 4, 5, 6, 7, 8, 9]));
        assert_eq!(numbers_of(&[1, 2, 3, 4, 5, 6, 7, 8]), Some([1, 2, 3, 4, 5, 6, 7, 8, LIVE_FLAGS_FIRST]));
        assert_eq!(numbers_of(&[1, 2, 3, 4, 5, 6]), None);
        assert_eq!(numbers_of(&[0; 10]), None);
    }

    #[test]
    fn live_inks_flags_are_1_or_the_notes_apps_5_and_nothing_else() {
        assert_eq!(LIVE_FLAGS_SEEN, [1, 5]);
        for flags in 0..=255u8 {
            assert_eq!(live_flags_allowed(flags), flags == 1 || flags == 5, "flags {flags}");
            let (lab, notes) = Lab::from_numbers([LIVE_SPLIT, 0, 0, CLEAN_REGION, 3, 0, 2, 0, flags]);
            assert_eq!((lab.live, lab.tone), (Live::Split, Tone::Darker(1)), "flags {flags}: the rest is kept");
            if live_flags_allowed(flags) {
                assert_eq!((lab.live_flags, notes.len()), (flags, 0));
            } else {
                assert_eq!(lab.live_flags, LIVE_FLAGS_FIRST, "flags {flags}: 1 instead");
                assert_eq!(notes.len(), 1, "{notes:?}");
                assert!(notes[0].starts_with(&format!("display lab: live ink flags {flags} refused (only 1 and 5")), "{notes:?}");
            }
        }
        // (both are flags the firmware sends: the region clean's list has them too)
        assert!(LIVE_FLAGS_SEEN.iter().all(|f| flags_allowed(*f)));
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
