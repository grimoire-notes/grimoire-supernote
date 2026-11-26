//! The font check's verdicts in GRIMOIRE_STATE hold for the glyph limit they were made under, and the
//! core does not write that limit into them (only VERDICT_NUMBER, which moves with the Kindle's own
//! figure). Off the Kindle the limit is GRIMOIRE_FONT_GLYPH_US, read by the core's fontcheck.rs
//! (glyph_limit_us), and it can change without the core changing: this program came to set it, the
//! shell may one day name a figure measured on this tablet. So the figure the verdicts were made under
//! is kept beside their folder, in GRIMOIRE_STATE + ".limit" ("glyph-us 20000"), and when the figure
//! in force is another the folder is emptied: the core makes it again (mode 0700) and checks every
//! font again in the background, the text reading in Terminess until the font in use passes.
//!
//! No marker: every verdict there was made under the core's own figure for when none is named (5 s a
//! glyph), the only one the port used before its marker. Fonts/.cache on the shared storage is not
//! touched: with GRIMOIRE_STATE set the core keeps no verdict there.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The core's figure off the Kindle when GRIMOIRE_FONT_GLYPH_US names none (fontcheck.rs, glyph_limit_us),
/// in microseconds: what the verdicts were made under before there was a marker.
const UNNAMED_US: u64 = 5_000_000;
/// The largest figure the core takes from the variable (fontcheck.rs, RECORD_MAX): a larger one is UNNAMED_US.
const MOST_US: u64 = 999_999_999;

/// The glyph limit the core will check under, from GRIMOIRE_FONT_GLYPH_US's value, as fontcheck.rs reads it.
fn in_force(var: Option<&str>) -> u64 {
    var.and_then(|v| v.parse::<u64>().ok()).filter(|v| (1..=MOST_US).contains(v)).unwrap_or(UNNAMED_US)
}

fn marker_of(state: &Path) -> PathBuf {
    let mut name = OsString::from(state.as_os_str());
    name.push(".limit");
    PathBuf::from(name)
}

/// Empties GRIMOIRE_STATE when its verdicts were made under another glyph limit than the one in force, and
/// says so in the log. Before the core's main loop, once the glyph limit is set (main).
pub fn forget_verdicts_of_another_limit() {
    let Some(state) = std::env::var_os("GRIMOIRE_STATE").filter(|v| !v.is_empty()) else { return };
    let limit = in_force(std::env::var("GRIMOIRE_FONT_GLYPH_US").ok().as_deref());
    match forget(Path::new(&state), limit) {
        Ok(Some(was)) => eprintln!("fonts: the checks were made under a glyph limit of {was}, not {limit} us: every font is checked again"),
        Ok(None) => {}
        // (the marker is left as it was: the next start tries again)
        Err(e) => eprintln!("fonts: the checks made under another glyph limit could not be cleared: {e}"),
    }
}

/// The work of forget_verdicts_of_another_limit: when the limit is another than the marker's, the folder goes
/// and the marker then names `limit`. Some(the figure the marker named) when a folder went; None when there
/// was nothing to empty.
fn forget(state: &Path, limit: u64) -> io::Result<Option<String>> {
    // (an absolute path only, as the core takes it: nothing is emptied under the working directory)
    if !state.is_absolute() {
        return Ok(None);
    }
    let marker = marker_of(state);
    let was = match fs::read_to_string(&marker) {
        Ok(text) => text.trim().to_string(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => format!("glyph-us {UNNAMED_US}"),
        Err(e) => return Err(e),
    };
    let now = format!("glyph-us {limit}");
    if was == now {
        return Ok(None);
    }
    // (remove_dir_all takes a link at that name away, never what it points to)
    let emptied = match fs::remove_dir_all(state) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    fs::write(&marker, format!("{now}\n"))?;
    Ok(emptied.then(|| if was.is_empty() { "(an empty marker)".to_string() } else { was.trim_start_matches("glyph-us ").to_string() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_in_force_is_read_as_the_core_reads_it() {
        assert_eq!(in_force(None), 5_000_000);
        assert_eq!(in_force(Some("20000")), 20_000);
        assert_eq!(in_force(Some("")), 5_000_000);
        assert_eq!(in_force(Some("0")), 5_000_000);
        assert_eq!(in_force(Some("-1")), 5_000_000);
        assert_eq!(in_force(Some("20 ms")), 5_000_000);
        assert_eq!(in_force(Some("999999999")), 999_999_999);
        assert_eq!(in_force(Some("1000000000")), 5_000_000);
    }

    #[test]
    fn the_verdicts_go_once_for_each_change_of_the_limit() {
        let base = std::env::temp_dir().join(format!("grimoire-state-limit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let state = base.join("state");
        let marker = base.join("state.limit");
        let verdict = state.join("0123456789abcdef/fonts/x.font");
        let put = || {
            fs::create_dir_all(verdict.parent().unwrap()).unwrap();
            fs::write(&verdict, "v").unwrap();
        };

        // Before any marker the verdicts were made under 5 s: kept while that is still the limit.
        put();
        assert_eq!(forget(&state, 5_000_000).unwrap(), None);
        assert!(verdict.exists() && !marker.exists());
        // The program's own figure comes in: emptied once, and the marker names it.
        assert_eq!(forget(&state, 20_000).unwrap().as_deref(), Some("5000000"));
        assert!(!state.exists());
        assert_eq!(fs::read_to_string(&marker).unwrap(), "glyph-us 20000\n");
        // The core makes the folder again; the next starts leave it.
        put();
        assert_eq!(forget(&state, 20_000).unwrap(), None);
        assert!(verdict.exists());
        // Another figure (one the shell names): emptied once more.
        assert_eq!(forget(&state, 30_000).unwrap().as_deref(), Some("20000"));
        assert!(!state.exists());
        assert_eq!(fs::read_to_string(&marker).unwrap(), "glyph-us 30000\n");
        // No folder yet (a first start): nothing to empty or to say, the marker still comes to name the limit.
        assert_eq!(forget(&state, 20_000).unwrap(), None);
        assert_eq!(fs::read_to_string(&marker).unwrap(), "glyph-us 20000\n");
        // A marker that says something else (an older shell's): emptied.
        put();
        fs::write(&marker, "glyph-limit-1\n").unwrap();
        assert_eq!(forget(&state, 20_000).unwrap().as_deref(), Some("glyph-limit-1"));
        assert!(!state.exists());
        // A link at the folder's name goes, never what it points to.
        put();
        let elsewhere = base.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("keep"), "k").unwrap();
        fs::remove_dir_all(&state).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &state).unwrap();
        assert_eq!(forget(&state, 40_000).unwrap().as_deref(), Some("20000"));
        assert!(fs::symlink_metadata(&state).is_err() && elsewhere.join("keep").exists());
        // A relative name is never emptied.
        assert_eq!(forget(Path::new("state"), 1).unwrap(), None);

        fs::remove_dir_all(&base).unwrap();
    }
}
