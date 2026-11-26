//! Grimoire for the tablet, as its own program: the core's main loop on the tablet's platform.
//!
//! The shell starts it with its standard streams connected (input records in on stdin, a few
//! words back on stdout, the core's log on stderr) and these in its environment:
//!
//! | variable | what |
//! |---|---|
//! | GRIMOIRE_ROOT | the data directory (the core reads it) |
//! | GRIMOIRE_LOCKS | a folder for the core's lock files, on a file system that has file locks (the core reads it) |
//! | GRIMOIRE_PANEL | the app's rectangle of the panel: "x,y,width,height" in the driver's pixels |
//! | GRIMOIRE_DPI | the panel's dots per inch (300 when absent) |
//! | GRIMOIRE_FIRMWARE | the firmware's build name |
//! | GRIMOIRE_SCREEN_FILE | a file the shell maps too, for the screen |

use grimoire_platform::{configure, flush_log, Config, TABLET};

mod state;

fn panel(text: &str) -> Option<(i32, i32, i32, i32)> {
    let mut parts = text.split(',').map(|p| p.trim().parse::<i32>());
    let (x, y, w, h) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    (parts.next().is_none() && x >= 0 && y >= 0 && w > 0 && h > 0).then_some((x, y, w, h))
}

fn main() {
    // (args_os: any bytes are an argument; only the core's own few words mean anything)
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    // The core's safe loader runs this same program again with --work, for one job and no screen:
    // that run needs no platform.
    if !args.get(1).is_some_and(|a| a == "--work" || a == "--version" || a == "--help" || a == "-h") {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let Some((x, y, w, h)) = var("GRIMOIRE_PANEL").as_deref().and_then(panel) else {
            eprintln!("grimoire-tablet: GRIMOIRE_PANEL must be \"x,y,width,height\"");
            std::process::exit(2);
        };
        configure(Config {
            x,
            y,
            w,
            h,
            dpi: var("GRIMOIRE_DPI").and_then(|v| v.parse().ok()).unwrap_or(300.0),
            firmware: var("GRIMOIRE_FIRMWARE").unwrap_or_default(),
            screen_file: var("GRIMOIRE_SCREEN_FILE"),
            input_fd: 0,
            output_fd: 1,
        });
        grimoire::platform::register(&TABLET);
        // The font check's verdicts made under another glyph limit than the one in force go (state.rs).
        state::forget_verdicts_of_another_limit();
    }
    let status = grimoire::mainloop::main(args);
    flush_log();
    std::process::exit(status);
}
