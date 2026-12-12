//! Grimoire for the tablet, as its own program: the core's main loop on the tablet's platform.
//!
//! The shell starts it with its standard streams connected (input records in on stdin, a few
//! words back on stdout, the core's log on stderr) and these in its environment:
//!
//! | variable | what |
//! |---|---|
//! | GRIMOIRE_ROOT | the data directory (the core reads it) |
//! | GRIMOIRE_LOCKS | a folder for the core's lock files, on a file system that has file locks (the core reads it) |
//! | GRIMOIRE_STATE | a folder of the core's own outside the shared storage, for what the font check finds of each font (the core reads it and makes the folder) |
//! | GRIMOIRE_STORAGE | the top of the shared storage (/storage/emulated/0), set only when the data root is under it: the one root of Files' places and picks (the core reads it) |
//! | GRIMOIRE_PLACE_DOCUMENTS | the documents folder's name under GRIMOIRE_STORAGE ("Document"), for Files' Documents place (the core reads it) |
//! | GRIMOIRE_PLACE_DOWNLOADS | the downloads folder's name under GRIMOIRE_STORAGE ("Download"), for Files' Downloads place (the core reads it) |
//! | GRIMOIRE_PLACE_FONTS | empty: this system has no fonts folder of its own for Files to offer (the core reads it) |
//! | GRIMOIRE_STORAGE_SYSTEM | the system's own folders at the top of GRIMOIRE_STORAGE ("Android"; more than one split by "/"), kept out of Files' lists as the core's own system folders are (the core reads it) |
//! | GRIMOIRE_FONT_GLYPH_US | the CPU time one glyph's draw may take in the font check, in microseconds (the core reads it). When it is unset, or no figure the core takes (1 to 999999999), this program sets the core's own figure (sandbox.rs, s1::FONT_GLYPH_CPU_MS, the Kindle's) and logs a value it replaced, so the shell need only set it to override that |
//! | GRIMOIRE_PANEL | the app's rectangle of the panel: "x,y,width,height" in the driver's pixels |
//! | GRIMOIRE_DPI | the panel's dots per inch (300 when absent) |
//! | GRIMOIRE_FIRMWARE | the firmware's build name |
//! | GRIMOIRE_SCREEN_FILE | a file the shell maps too, for the screen |
//! | GRIMOIRE_LAB | the display lab's nine numbers, split by commas ("3,0,0,1,3,0,0,0,1" is the defaults): live ink, two not used any more (0), cleaning, its mode, its flags, tone, one not used any more (0: the Ink, retired in 0.33, which the core's Ink edges does), live ink's flags (crates/platform/src/lab.rs); an older shell's eight are taken with live ink flags 1, and seven too. Absent: the defaults |
//! | GRIMOIRE_LINKS | "1" when the system has an app that opens https links (a browser): Settings > Updates' Open then asks the shell to open the release's page (the word "open", crates/platform). Anything else: the core shows the page's address and its QR code |
//! | PATH | the shell's bin folder first, where its curl is the port's fetcher (libgrimoire_fetch.so): the core runs curl by name for widget packages, for apps' HTTP requests and for Settings > Updates' release feed, with an argument list of its own for apps and one for the rest, which the fetcher takes both of |
//!
//! The shell's two pipes do not stay on 0 and 1 (`move_pipes`): the program takes them to numbers
//! above 2 at its start, so the end of this process is the end of the shell's stdout, whatever
//! children it leaves running.
//!
//! When a Supernote `.note` waits in the data root's `import/`, the program starts itself again with
//! `--note-import` beside the core (crates/noteimport, src/scan.rs): that child makes each such file a
//! notebook, under the core's import lock (taken the core's way, in GRIMOIRE_LOCKS), and moves it to
//! `import/done/`. It reads GRIMOIRE_ROOT, GRIMOIRE_LOCKS, GRIMOIRE_PANEL and GRIMOIRE_DPI.

use grimoire_platform::{configure, flush_log, Config, TABLET};

mod state;

fn panel(text: &str) -> Option<(i32, i32, i32, i32)> {
    let mut parts = text.split(',').map(|p| p.trim().parse::<i32>());
    let (x, y, w, h) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    (parts.next().is_none() && x >= 0 && y >= 0 && w > 0 && h > 0).then_some((x, y, w, h))
}

/// Takes the shell's input pipe off 0 and its words pipe off 1, to numbers above 2 that no exec
/// inherits (CLOEXEC), and returns them: (input, output). Then 0 reads /dev/null and 1 goes where 2
/// goes (the log), so a stray write to stdout is a log line.
///
/// Why: every child the core forks without an exec closes the descriptors above 2 (bgjob.rs,
/// child_setup), and the widget fetcher closes 3 and up. Left on 0 and 1, the pipes stayed open in
/// a background child (an export, the rest of an import left to a detached child at the exit, a font
/// check) until it was done, so the shell saw no end of a core that had exited or crashed, and its
/// input writes to the dead core filled the pipe and blocked its UI thread. Moved, the end of this
/// process is the end of the pipes: the shell reads EOF at once, and a write gets EPIPE. The children
/// that keep every descriptor (a share render, a live viewer) are short and watch their parent.
///
/// If a pipe cannot be moved, both stay where they are (0 and 1), as before. If 0 or 1 cannot be
/// pointed away from them afterwards, the log says so.
fn move_pipes() -> (i32, i32) {
    // SAFETY: descriptor calls on the three standard descriptors this process was started with, a
    // NUL-terminated path literal, and the descriptors those calls return.
    unsafe {
        let input = libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3);
        if input < 0 {
            return (0, 1);
        }
        let output = libc::fcntl(1, libc::F_DUPFD_CLOEXEC, 3);
        if output < 0 {
            libc::close(input);
            return (0, 1);
        }
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if null < 0 {
            eprintln!("grimoire-tablet: no /dev/null ({}): 0 takes the log's descriptor", std::io::Error::last_os_error());
        }
        // (no /dev/null: 0 is the log, where a read fails at once, still not the shell's pipe)
        let spare = if null >= 0 { null } else { 2 };
        if libc::dup2(spare, 0) < 0 {
            eprintln!("grimoire-tablet: 0 still holds the shell's input pipe ({})", std::io::Error::last_os_error());
        }
        // (2 closed: 1 must still let go of the shell's pipe, so it reads /dev/null too)
        if libc::dup2(2, 1) < 0 && libc::dup2(spare, 1) < 0 {
            eprintln!("grimoire-tablet: 1 still holds the shell's words pipe ({})", std::io::Error::last_os_error());
        }
        if null > 2 {
            libc::close(null);
        }
        (input, output)
    }
}

/// A worker run (--work) on Android: the faults go back to killing the worker by their own signal.
/// The system's linker installs crash handlers before main (debuggerd's) whose mask blocks every
/// signal, so under the worker's filter a fault read as death by SIGSYS (signal 31), with no record
/// of a call. SIGSYS stays the filter's (seccomp installs its own handler) and SIGABRT the system's
/// (an abort traps at rt_sigprocmask before it raises anything).
///
/// Reading the log on this arm64 system: "made call 135" is rt_sigprocmask, the worker's own abort
/// (a panic, an allocation that failed, a *_TEST_CRASH hook), where the Kindle logs 175; 134,
/// rt_sigaction, would be a fault handler's re-raise. Neither is a call to allow. With this reset a
/// fault reads "died of signal 11" (or 7, 4, 8, 5), not 31.
#[cfg(target_os = "android")]
fn worker_faults_default() {
    for s in [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGTRAP, libc::SIGSTKFLT] {
        // SAFETY: signal() with SIG_DFL on a fault signal, before any thread of the worker starts.
        unsafe { libc::signal(s, libc::SIG_DFL) };
    }
}

/// The font check's glyph limit (GRIMOIRE_FONT_GLYPH_US): the core's own figure, unless the shell
/// names one the core takes, a whole number of microseconds from 1 to GLYPH_US_MAX. Off the Kindle
/// the core reads anything else (nothing, a typo, 0) as 5 s per glyph (fontcheck.rs, glyph_limit_us),
/// which leaves its check of slow glyphs as good as off. Called before anything else, while the
/// process has one thread (edition 2021: set_var is safe to call).
fn default_glyph_limit() {
    const NAME: &str = "GRIMOIRE_FONT_GLYPH_US";
    let named = std::env::var_os(NAME);
    let takes = named.as_deref().and_then(|v| v.to_str()).and_then(|v| v.parse::<u64>().ok()).is_some_and(|us| (1..=GLYPH_US_MAX).contains(&us));
    if !takes {
        let us = grimoire::sandbox::s1::FONT_GLYPH_CPU_MS * 1000;
        if let Some(v) = named.filter(|v| !v.is_empty()) {
            eprintln!("grimoire-tablet: {NAME} {:?} is no figure the core takes; the core's own {us} us instead", v.to_string_lossy());
        }
        std::env::set_var(NAME, us.to_string());
    }
}

/// The tablet has no curl: the shell links its stand-in (crates/fetch) as `curl` in the first folder of PATH, and
/// the core starts a fetcher only by an absolute path, so that link is named to the core here, by its whole path.
fn name_fetcher() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("curl"))
        .find(|c| std::fs::metadata(c).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0));
    if let Some(curl) = found.and_then(|c| c.to_str().map(str::to_owned)) {
        grimoire::widgetpkg::set_platform_curl(&curl);
    }
}

/// The most the core takes for GRIMOIRE_FONT_GLYPH_US: its RECORD_MAX (fontcheck.rs, private there).
const GLYPH_US_MAX: u64 = 999_999_999;

fn main() {
    // (args_os: any bytes are an argument; only the core's own few words mean anything)
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    // The .note import's child (below): no platform, no core main loop.
    if args.get(1).is_some_and(|a| a == noteimport::scan::CHILD_ARG) {
        std::process::exit(noteimport::scan::run_child());
    }
    default_glyph_limit();
    name_fetcher();
    // The core's safe loader runs this same program again with --work, for one job and no screen:
    // that run needs no platform.
    let work = args.get(1).is_some_and(|a| a == "--work");
    if work {
        #[cfg(target_os = "android")]
        worker_faults_default();
    } else if !args.get(1).is_some_and(|a| a == "--version" || a == "--help" || a == "-h") {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let Some((x, y, w, h)) = var("GRIMOIRE_PANEL").as_deref().and_then(panel) else {
            eprintln!("grimoire-tablet: GRIMOIRE_PANEL must be \"x,y,width,height\"");
            std::process::exit(2);
        };
        let (input_fd, output_fd) = move_pipes();
        configure(Config {
            x,
            y,
            w,
            h,
            dpi: var("GRIMOIRE_DPI").and_then(|v| v.parse().ok()).unwrap_or(300.0),
            firmware: var("GRIMOIRE_FIRMWARE").unwrap_or_default(),
            screen_file: var("GRIMOIRE_SCREEN_FILE"),
            input_fd,
            output_fd,
            lab: var("GRIMOIRE_LAB"),
            links: var("GRIMOIRE_LINKS").as_deref() == Some("1"),
        });
        grimoire::platform::register(&TABLET);
        // The font check's verdicts made under another glyph limit than the one in force go (state.rs).
        state::forget_verdicts_of_another_limit();
        // A .note dropped into import/ is made a notebook by a child of this program while the core starts.
        if let Ok(exe) = std::env::current_exe() {
            noteimport::scan::start_child(&exe);
        }
    }
    let status = grimoire::mainloop::main(args);
    flush_log();
    std::process::exit(status);
}
