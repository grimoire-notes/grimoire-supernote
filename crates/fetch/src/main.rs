//! The stand-in for `curl` that Grimoire runs on the tablet, which has no curl. The core runs
//! "curl" by name, found on PATH, with one of two lists, and this program takes exactly those two
//! and nothing else (exit 2), and answers as curl does with each.
//!
//! A widget package's files: the core's `WidgetFetch` (widgetpkg.rs) forks, points stdout and
//! stderr at two pipes, closes every other descriptor from 3 up and execvp's "curl" with
//!
//! ```text
//! curl -q -fsSL -g --proto =https --proto-redir =https --max-redirs N URL
//! ```
//!
//! - the body on stdout, streamed as it comes, with no limit of its own (the core keeps the limit);
//! - https only, for the address and for every redirect (exit 1);
//! - 301, 302, 303, 307 and 308 followed by hand as GET, at most N of them (one more: exit 47);
//! - an answer of 400 or more: nothing on stdout, exit 22 (fetch.rs).
//!
//! An app's HTTP request (`network:http`): the core's `http_start` (apphost.rs) starts "curl" with
//! stdin on /dev/null and stdout and stderr on files of its own, and the list of `http_args`:
//!
//! ```text
//! curl -q -sS -g --proto =http,https --proto-redir =http,https -L --max-redirs N --max-time T
//!      (--head | --max-filesize B -X METHOD) -o FILE -w %{http_code} -A AGENT
//!      [-H LINE]... [--data-binary @FILE] URL
//! ```
//!
//! - http or https, the method or --head, the header lines and the upload, every 3xx with a
//!   Location followed, the answer (or with --head its header lines) to the -o file, an answer of
//!   400 or more as any other, and the last status code on stdout (app.rs);
//! - an answer over --max-filesize: exit 63; past --max-time: exit 28.
//!
//! Any failure: curl's exit code (6 DNS, 7 connect, 35 TLS, 60 certificate, 18 short body, 56
//! receive, 23 write, 28 timeout, and a few more, see `fail.rs`) and exactly one line "curl: (N)
//! reason" on stderr, which the core shows after its own words or as the request's error.
//!
//! It never exits 126 or 127 (the core reads 127 as "no curl"), and it never reads its standard
//! input: on the tablet the core's fd 0 is the shell's stream of pen and touch records, which this
//! program inherits from a widget fetch.

mod app;
mod args;
mod fail;
mod fetch;
mod roots;
#[cfg(test)]
mod testserver;

use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;

/// Puts /dev/null on fd 0. The core's fd 0 is the shell's input-record pipe, and a fork shares its
/// open file description: a byte read here would be a record the core never sees (its parser has
/// no resync), and a flag changed here would change the core's too. So this runs first and fd 0 is
/// never read, polled or changed before it. (The Rust runtime's start only asked poll(2) whether
/// fds 0 to 2 are open, with no events and no wait; that reads nothing and changes nothing.)
fn stdin_to_null() {
    // SAFETY: open/dup2/close on descriptors this process owns, with a NUL-terminated path.
    unsafe {
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if null < 0 {
            // (no /dev/null: closing our fd 0 still keeps the core's pipe out of reach)
            libc::close(0);
            return;
        }
        if null != 0 {
            libc::dup2(null, 0);
            libc::close(null);
        }
    }
}

fn main() {
    stdin_to_null();
    // A panic would abort (the release profile's panic = "abort") with a backtrace note: say it in
    // curl's one line instead, with an exit code the core reads as a failed fetch.
    std::panic::set_hook(Box::new(|info| {
        let line = fail::Fail::new(2, format!("the fetcher stopped: {info}"));
        let _ = writeln!(std::io::stderr(), "{line}");
        std::process::exit(line.code);
    }));
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    // stdout unbuffered: every piece of the body reaches the core as it arrives.
    // SAFETY: fd 1 is this process's stdout, open for its whole life; ManuallyDrop never closes it.
    let mut out = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
    let (status, result) = match args::parse(&args) {
        Err(f) => (None, Err(f)),
        Ok(args::Asked::Package(a)) => (None, fetch::run(&a, roots::load(), &mut *out)),
        Ok(args::Asked::App(r)) => app::run(&r, roots::load()),
    };
    // (an app's request: -w %{http_code}, after the request, whatever its outcome)
    if let Some(status) = status {
        let _ = write!(out, "{status:03}");
    }
    let code = match result {
        Ok(()) => 0,
        Err(f) => {
            let _ = writeln!(std::io::stderr(), "{f}");
            f.code
        }
    };
    std::process::exit(code);
}
