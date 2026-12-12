//! The program with the core's app list (apphost.rs http_args), end to end: the answer in its
//! file, the status code on stdout, and curl's exit code, as the core reads them.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;

/// The core's list for a GET with one header line, its answer to `out`.
fn app_list(url: &str, out: &str) -> Vec<String> {
    let mut list: Vec<String> = ["-q", "-sS", "-g", "--tlsv1.2", "--proto", "=http,https", "--proto-redir", "=http,https", "-L", "--max-redirs", "5", "--max-time", "30"]
        .map(String::from)
        .to_vec();
    list.extend(["--max-filesize", "8388608", "-X", "GET", "-o", out, "-w", "%{http_code}", "-A", "Grimoire-App/2.3", "-H", "X-A: 1", url].map(String::from));
    list
}

#[test]
fn an_app_request_answers_in_its_file_with_its_status_code_on_stdout() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && s.read(&mut byte).unwrap() == 1 {
            head.push(byte[0]);
        }
        s.write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 5\r\n\r\nworld").unwrap();
        String::from_utf8(head).unwrap()
    });
    let dir = std::env::temp_dir().join(format!("grimoire-fetch-app-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("answer");
    let out = out.to_str().unwrap();

    let run = Command::new(env!("CARGO_BIN_EXE_grimoire-fetch")).args(app_list(&format!("http://127.0.0.1:{port}/a"), out)).output().unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!((run.status.code(), run.stdout.as_slice(), stderr.as_ref()), (Some(0), &b"201"[..], ""));
    assert_eq!(std::fs::read(out).unwrap(), b"world");
    let head = served.join().unwrap();
    assert!(head.starts_with("GET /a HTTP/1.1\r\n") && head.contains("\r\nX-A: 1\r\n") && head.contains("\r\nUser-Agent: Grimoire-App/2.3\r\n"), "{head}");

    // A failure: curl's code and its one line, and the status code of no answer.
    std::fs::remove_file(out).unwrap();
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let run = Command::new(env!("CARGO_BIN_EXE_grimoire-fetch")).args(app_list(&format!("http://127.0.0.1:{closed}/a"), out)).output().unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!((run.status.code(), run.stdout.as_slice()), (Some(7), &b"000"[..]), "{stderr}");
    assert!(stderr.starts_with("curl: (7) Failed to connect to 127.0.0.1 port ") && stderr.lines().count() == 1, "{stderr:?}");
    assert!(!std::path::Path::new(out).exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
