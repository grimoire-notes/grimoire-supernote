//! The fetcher never takes from its standard input (G02). On the tablet its fd 0 is the core's:
//! the shell's input-record pipe, set non-blocking by the platform (pens.rs), and a fork shares
//! that open file description. So a run of the real program, on any path, must leave every byte
//! in the pipe for the next reader and the pipe's status flags as they were.

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Command, Stdio};

/// The core's argument list (widgetpkg.rs fetch_args) for an address.
fn core_list(url: &str) -> Vec<String> {
    ["-q", "-fsSL", "-g", "--tlsv1.2", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "5", url].map(String::from).to_vec()
}

/// The core's app list (apphost.rs http_args) for a GET of an address, its answer to `out`.
fn app_list(url: &str, out: &str) -> Vec<String> {
    let mut list: Vec<String> = ["-q", "-sS", "-g", "--tlsv1.2", "--proto", "=http,https", "--proto-redir", "=http,https", "-L", "--max-redirs", "5", "--max-time", "30"]
        .map(String::from)
        .to_vec();
    list.extend(["--max-filesize", "8388608", "-X", "GET", "-o", out, "-w", "%{http_code}", "-A", "Grimoire-App/2.3", url].map(String::from));
    list
}

fn status_flags(fd: RawFd) -> libc::c_int {
    // SAFETY: F_GETFL on a descriptor this test owns.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    assert!(flags >= 0, "F_GETFL: {}", io::Error::last_os_error());
    flags
}

/// A port on 127.0.0.1 that nothing listens on.
fn closed_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// Runs the fetcher with `args` and a non-blocking pipe holding `SIZE` bytes as its stdin, as the
/// core's child has it on the tablet. Then checks that it exited with `code`, `stdout` and one curl
/// line, and that the pipe still holds every byte with its flags unchanged.
fn leaves_stdin_alone(args: &[String], code: i32, stdout: &[u8]) {
    const SIZE: usize = 8000; // (under every pipe buffer, so the write never blocks)
    let record: Vec<u8> = (0..SIZE).map(|i| (i % 253) as u8).collect();
    let (reader, mut writer) = io::pipe().unwrap();
    // the test's own handle on the read end: the same open file description the child gets
    let mut kept = reader.try_clone().unwrap();
    // SAFETY: F_SETFL on a descriptor this test owns.
    let set = unsafe { libc::fcntl(kept.as_raw_fd(), libc::F_SETFL, status_flags(kept.as_raw_fd()) | libc::O_NONBLOCK) };
    assert_eq!(set, 0, "F_SETFL: {}", io::Error::last_os_error());
    writer.write_all(&record).unwrap();
    let before = status_flags(kept.as_raw_fd());

    // (the write end stays open here, so a read in the child would find the bytes, not an EOF)
    let out = Command::new(env!("CARGO_BIN_EXE_grimoire-fetch")).args(args).stdin(Stdio::from(reader)).output().unwrap();

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(code), "{args:?}: {stderr}");
    assert_eq!(out.stdout, stdout, "{args:?}");
    assert!(stderr.starts_with(&format!("curl: ({code}) ")) && stderr.lines().count() == 1, "{args:?}: {stderr:?}");
    assert_eq!(status_flags(kept.as_raw_fd()), before, "{args:?}: the pipe's status flags changed");
    let mut left = vec![0u8; SIZE + 1];
    let mut got = 0;
    while got < left.len() {
        match kept.read(&mut left[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => panic!("reading what is left: {e}"),
        }
    }
    assert_eq!(got, SIZE, "{args:?}: {} bytes of the pipe were taken", SIZE.saturating_sub(got));
    assert_eq!(&left[..SIZE], &record[..], "{args:?}");
    drop(writer);
}

#[test]
fn the_pipe_on_stdin_is_left_whole_when_the_arguments_are_refused() {
    leaves_stdin_alone(&["-fsSL".to_string(), "https://example.org/".to_string()], 2, b"");
}

#[test]
fn the_pipe_on_stdin_is_left_whole_when_the_fetch_fails() {
    // (a connection refused on this machine: the whole start, the roots and the agent, then 7)
    leaves_stdin_alone(&core_list(&format!("https://127.0.0.1:{}/x", closed_port())), 7, b"");
    // (.invalid never resolves, RFC 6761: the lookup thread, then 6)
    leaves_stdin_alone(&core_list("https://no-such-host.invalid/x"), 6, b"");
    // (an app's request: its status code, none, on stdout; its file is never made)
    let out = std::env::temp_dir().join(format!("grimoire-fetch-stdin-{}", std::process::id()));
    leaves_stdin_alone(&app_list(&format!("http://127.0.0.1:{}/x", closed_port()), out.to_str().unwrap()), 7, b"000");
    assert!(!out.exists());
}
