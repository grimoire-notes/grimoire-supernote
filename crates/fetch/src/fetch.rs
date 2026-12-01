//! One fetch: the address, each redirect by hand, then the body to stdout.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ureq::http::header::{CONTENT_LENGTH, LOCATION};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;
use url::{Host, Url};

use crate::args::Args;
use crate::fail::{self, Fail, Target};

/// GitHub's API refuses a request without one.
const USER_AGENT: &str = "grimoire-fetch/1";

/// The core kills a fetch after 45 s and says the repository did not answer in time. These come
/// first, so a stall ends with curl's 28 (which the core says the same way) and curl's words.
/// None of them is for the whole body: a slow download that keeps moving is never cut here.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// for each read and each write on the connection
const IO_TIMEOUT: Duration = Duration::from_secs(30);

/// The redirect answers curl's -L follows (as GET: the core only ever GETs).
fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn malformed() -> Fail {
    Fail::new(3, "URL rejected: Malformed input to a URL function")
}

/// The schemes the widget list allows (`--proto =https`, `--proto-redir =https`).
const HTTPS: [&str; 1] = ["https"];

/// An address a list allows: one of `schemes`, with a host. The fragment is never sent.
pub(crate) fn allowed(mut url: Url, schemes: &[&str], note: &str) -> Result<Url, Fail> {
    if !schemes.contains(&url.scheme()) {
        return Err(Fail::new(1, format!("Protocol \"{}\" disabled{note}", url.scheme())));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(Fail::new(3, "URL rejected: No host part in the URL"));
    }
    url.set_fragment(None);
    Ok(url)
}

/// The address the core asked for (`--proto`, `schemes`).
pub(crate) fn start_address(text: &str, schemes: &[&str]) -> Result<Url, Fail> {
    match Url::parse(text) {
        Ok(url) => allowed(url, schemes, ""),
        // (no scheme: curl guesses http)
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            if !schemes.contains(&"http") {
                return Err(Fail::new(1, "Protocol \"http\" disabled"));
            }
            Url::parse(&format!("http://{text}")).map_err(|_| malformed()).and_then(|url| allowed(url, schemes, ""))
        }
        Err(_) => Err(malformed()),
    }
}

/// Where a redirect goes: its Location against the address that sent it (`--proto-redir`,
/// `schemes`).
pub(crate) fn redirect_address(from: &Url, location: &str, schemes: &[&str]) -> Result<Url, Fail> {
    let to = from.join(location.trim()).map_err(|_| malformed())?;
    allowed(to, schemes, " (in redirect)")
}

/// The addresses of a host name, looked up on a thread of its own so a lookup that hangs is cut
/// after `timeout` (none: no limit) with curl's 28, and a name with no address is curl's 6.
/// `started` is when the exchange started, for the words of a timeout.
pub(crate) fn lookup(name: &str, port: u16, timeout: Option<Duration>, started: Instant) -> Result<Vec<SocketAddr>, Fail> {
    let find = move |name: &str| (name, port).to_socket_addrs().map(Iterator::collect).unwrap_or_else(|_| Vec::new());
    let (tx, rx) = mpsc::channel();
    let owned = name.to_string();
    let found: Vec<SocketAddr> = match std::thread::Builder::new().name("resolve".into()).spawn(move || {
        let _ = tx.send(find(&owned));
    }) {
        Ok(_) => match timeout.map_or_else(|| rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected), |t| rx.recv_timeout(t)) {
            Ok(found) => found,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(Fail::new(28, format!("Resolving timed out after {} milliseconds", started.elapsed().as_millis())));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Vec::new(),
        },
        // (no thread for it: resolve here, with only the core's own timeout)
        Err(_) => find(name),
    };
    if found.is_empty() {
        Err(Fail::new(6, format!("Could not resolve host: {name}")))
    } else {
        Ok(found)
    }
}

/// Resolves the host before the exchange, so a name that does not resolve is told apart from a
/// connection that fails (6, not 7) and a lookup that hangs is cut. The exchange resolves again,
/// from the system's cache.
fn resolve(url: &Url, started: Instant) -> Result<(), Fail> {
    // (an address with an IP in it has nothing to resolve)
    let Some(Host::Domain(name)) = url.host() else { return Ok(()) };
    let port = url.port_or_known_default().unwrap_or(443);
    lookup(name, port, Some(RESOLVE_TIMEOUT), started).map(|_| ())
}

fn agent(roots: RootCerts) -> Agent {
    let tls = TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(roots).build();
    Agent::config_builder()
        .https_only(true)
        // (redirects by hand: each one's address is checked here, as --proto-redir does)
        .max_redirects(0)
        // (an HTTP error is an answer to read the status of, not a failure of the exchange)
        .http_status_as_error(false)
        // (the environment's proxy settings are not curl's rules for them; the shell sets none)
        .proxy(None)
        .user_agent(USER_AGENT)
        .accept("*/*")
        // (no Accept-Encoding: the body comes as the server keeps it, as curl without --compressed)
        .accept_encoding("")
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_per_read(Some(IO_TIMEOUT))
        .timeout_per_write(Some(IO_TIMEOUT))
        .tls_config(tls)
        .build()
        .new_agent()
}

/// Copies the body to `out` as it comes. A read that fails is the fetch's failure (`failed`, with
/// the bytes already written); a write that fails is 23.
///
/// A body with a Content-Length or chunked encoding that ends early is caught (18). A body
/// with neither, which runs until the connection closes, is not: ureq takes an end of the stream
/// without TLS's close_notify, and a reset connection, as the body's end, so such a body cut short
/// arrives here as a whole one and the fetch exits 0 (curl would say 56 or 18). Telling them apart
/// would need a transport of our own. The core's answers come from GitHub, which always sends a
/// length or chunks, and a package's artifact is checked against its SHA-256 by the core.
fn copy_body(mut body: impl Read, out: &mut dyn Write, failed: impl Fn(u64, io::Error) -> Fail) -> Result<(), Fail> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut written: u64 = 0;
    loop {
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(failed(written, e)),
        };
        out.write_all(&buf[..n]).map_err(|_| fail::write_failed())?;
        written += n as u64;
    }
    out.flush().map_err(|_| fail::write_failed())
}

/// The fetch the list asks for. Ok once the whole body is on `out`.
pub fn run(args: &Args, roots: RootCerts, out: &mut dyn Write) -> Result<(), Fail> {
    let agent = agent(roots);
    let mut url = start_address(&args.url, &HTTPS)?;
    let mut followed = 0u32;
    loop {
        let host = url.host_str().unwrap_or_default().to_string();
        let port = url.port_or_known_default().unwrap_or(443);
        let started = Instant::now();
        let target = || Target { host: &host, port, elapsed: started.elapsed() };
        resolve(&url, started)?;
        let answer = agent.get(url.as_str()).call().map_err(|e| fail::before_answer(e, &target()))?;
        let status = answer.status().as_u16();
        // (a redirect without a Location is the answer itself, as with curl)
        if is_redirect(status) {
            if let Some(location) = answer.headers().get(LOCATION) {
                if followed >= args.max_redirs {
                    return Err(Fail::new(47, format!("Maximum ({}) redirects followed", args.max_redirs)));
                }
                url = redirect_address(&url, &String::from_utf8_lossy(location.as_bytes()), &HTTPS)?;
                followed += 1;
                continue;
            }
        }
        // -f: an HTTP error writes nothing
        if status >= 400 {
            return Err(Fail::new(22, format!("The requested URL returned error: {status}")));
        }
        let length = answer.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        // into_reader: no limit of its own (read_to_vec would stop at 10 MB); the core keeps one
        return copy_body(answer.into_body().into_reader(), out, |written, e| fail::in_body(e, &target(), written, length));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{serve, serve_at, test_roots};

    fn args(url: &str, max_redirs: u32) -> Args {
        Args { max_redirs, url: url.to_string() }
    }

    /// The fetch's stdout and its result.
    fn fetch(url: &str, max_redirs: u32) -> (Vec<u8>, Result<(), Fail>) {
        let mut out = Vec::new();
        let result = run(&args(url, max_redirs), test_roots(), &mut out);
        (out, result)
    }

    fn answer(status: &str, headers: &[&str], body: &[u8]) -> Vec<u8> {
        let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
        for h in headers {
            head.push_str(h);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        let mut all = head.into_bytes();
        all.extend_from_slice(body);
        all
    }

    fn sized(status: &str, body: &[u8]) -> Vec<u8> {
        answer(status, &[&format!("Content-Length: {}", body.len())], body)
    }

    #[test]
    fn the_body_goes_to_stdout_as_it_came_and_the_request_is_a_plain_get() {
        let server = serve(|path| sized("200 OK", format!("{{\"path\":\"{path}\"}}").as_bytes()));
        let (out, result) = fetch(&format!("https://localhost:{}/repos/a/b#ignored", server.port), 5);
        assert_eq!(result, Ok(()));
        assert_eq!(out, b"{\"path\":\"/repos/a/b\"}");
        let head = server.requests()[0].to_ascii_lowercase();
        assert!(head.starts_with("get /repos/a/b http/1.1\r\n"), "{head}");
        assert!(head.contains("\r\nuser-agent: grimoire-fetch/1\r\n"), "{head}");
        assert!(head.contains("\r\naccept: */*\r\n"), "{head}");
        assert!(!head.contains("accept-encoding"), "{head}");
    }

    /// Settings > Updates' release list (crates/platform RELEASE_FEED): the query goes with the path,
    /// under the same generic User-Agent, which GitHub's API asks of every request.
    #[test]
    fn a_release_lists_query_goes_with_its_path() {
        let list = br#"[{"tag_name":"v2.4.0","draft":false,"prerelease":false,"html_url":"https://example.org/r/v2.4.0","body":"Notes."}]"#;
        let server = serve(|_| sized("200 OK", list));
        let (out, result) = fetch(&format!("https://localhost:{}/repos/o/r/releases?per_page=20", server.port), 5);
        assert_eq!((out.as_slice(), result), (&list[..], Ok(())));
        let head = server.requests()[0].to_ascii_lowercase();
        assert!(head.starts_with("get /repos/o/r/releases?per_page=20 http/1.1\r\n"), "{head}");
        assert!(head.contains("\r\nuser-agent: grimoire-fetch/1\r\n"), "{head}");
    }

    #[test]
    fn chunked_and_close_delimited_bodies_come_whole() {
        let server = serve(|path| match path {
            "/chunked" => answer("200 OK", &["Transfer-Encoding: chunked"], b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"),
            _ => answer("200 OK", &[], b"until the end"),
        });
        assert_eq!(fetch(&format!("https://localhost:{}/chunked", server.port), 5), (b"hello world".to_vec(), Ok(())));
        assert_eq!(fetch(&format!("https://localhost:{}/closed", server.port), 5), (b"until the end".to_vec(), Ok(())));
    }

    #[test]
    fn a_body_past_10_mb_is_streamed_whole() {
        const SIZE: usize = 12 * 1024 * 1024 + 7;
        let server = serve(|_| {
            let body: Vec<u8> = (0..SIZE).map(|i| (i % 251) as u8).collect();
            sized("200 OK", &body)
        });
        let (out, result) = fetch(&format!("https://localhost:{}/big", server.port), 5);
        assert_eq!(result, Ok(()));
        assert_eq!(out.len(), SIZE);
        assert!(out.iter().enumerate().all(|(i, &b)| b == (i % 251) as u8));
    }

    #[test]
    fn an_http_error_is_22_with_nothing_on_stdout() {
        let server = serve(|path| match path {
            "/gone" => sized("404 Not Found", b"<html>not here</html>"),
            _ => sized("500 Internal Server Error", b"oops"),
        });
        let (out, result) = fetch(&format!("https://localhost:{}/gone", server.port), 5);
        assert_eq!(result, Err(Fail::new(22, "The requested URL returned error: 404")));
        assert!(out.is_empty());
        let (out, result) = fetch(&format!("https://localhost:{}/broken", server.port), 5);
        assert_eq!(result.unwrap_err().code, 22);
        assert!(out.is_empty());
    }

    #[test]
    fn redirects_are_followed_by_hand_as_get() {
        // (the 307's and 308's Locations name the port the server got)
        let server = serve_at(|port, path| match path {
            "/a/start" => answer("301 Moved Permanently", &["Location: next", "Content-Length: 3"], b"301"),
            "/a/next" => answer("302 Found", &["Location: /b/third?x=1"], b""),
            "/b/third?x=1" => answer("303 See Other", &["Location: ../c/fourth#frag", "Content-Length: 0"], b""),
            "/c/fourth" => answer("307 Temporary Redirect", &[&format!("Location: //localhost:{port}/d"), "Content-Length: 0"], b""),
            "/d" => answer("308 Permanent Redirect", &[&format!("Location: https://localhost:{port}/done"), "Content-Length: 0"], b""),
            "/done" => sized("200 OK", b"arrived"),
            other => sized("404 Not Found", other.as_bytes()),
        });
        let (out, result) = fetch(&format!("https://localhost:{}/a/start", server.port), 5);
        assert_eq!(result, Ok(()));
        assert_eq!(out, b"arrived");
        let paths: Vec<String> = server.requests().iter().map(|h| h.lines().next().unwrap_or("").to_string()).collect();
        assert_eq!(paths, ["GET /a/start HTTP/1.1", "GET /a/next HTTP/1.1", "GET /b/third?x=1 HTTP/1.1", "GET /c/fourth HTTP/1.1", "GET /d HTTP/1.1", "GET /done HTTP/1.1"]);
    }

    #[test]
    fn one_redirect_more_than_allowed_is_47() {
        // /hop/N sends to /hop/N-1; /hop/0 answers
        let server = serve(|path| {
            let n: u32 = path.trim_start_matches("/hop/").parse().unwrap_or(0);
            if n == 0 {
                sized("200 OK", b"end")
            } else {
                answer("302 Found", &[&format!("Location: /hop/{}", n - 1), "Content-Length: 0"], b"")
            }
        });
        let at = |n: u32| format!("https://localhost:{}/hop/{n}", server.port);
        assert_eq!(fetch(&at(5), 5), (b"end".to_vec(), Ok(())));
        assert_eq!(fetch(&at(6), 5), (Vec::new(), Err(Fail::new(47, "Maximum (5) redirects followed"))));
        assert_eq!(fetch(&at(0), 0), (b"end".to_vec(), Ok(())));
        assert_eq!(fetch(&at(1), 0).1.unwrap_err().code, 47);
    }

    #[test]
    fn a_redirect_to_http_is_refused_with_1() {
        let server = serve(|_| answer("302 Found", &["Location: http://localhost/plain", "Content-Length: 0"], b""));
        let (out, result) = fetch(&format!("https://localhost:{}/x", server.port), 5);
        assert_eq!(result, Err(Fail::new(1, "Protocol \"http\" disabled (in redirect)")));
        assert!(out.is_empty());
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn a_redirect_without_a_location_is_the_answer() {
        let server = serve(|_| sized("302 Found", b"no location"));
        assert_eq!(fetch(&format!("https://localhost:{}/x", server.port), 5), (b"no location".to_vec(), Ok(())));
    }

    #[test]
    fn the_address_must_be_https() {
        let refused = |url: &str| fetch(url, 5).1.unwrap_err();
        assert_eq!(refused("http://example.org/x"), Fail::new(1, "Protocol \"http\" disabled"));
        assert_eq!(refused("ftp://example.org/x").code, 1);
        assert_eq!(refused("example.org/x").code, 1);
        assert_eq!(refused("https://").code, 3);
        assert_eq!(refused("https://exa mple.org/").code, 3);
    }

    #[test]
    fn a_short_body_is_18_after_what_came() {
        let server = serve(|path| match path {
            "/chunked" => answer("200 OK", &["Transfer-Encoding: chunked"], b"5\r\nhello\r\n6\r\n wo"),
            _ => answer("200 OK", &["Content-Length: 100"], b"0123456789"),
        });
        let (out, result) = fetch(&format!("https://localhost:{}/short", server.port), 5);
        assert_eq!(result, Err(Fail::new(18, "transfer closed with 90 bytes remaining to read")));
        assert_eq!(out, b"0123456789");
        // (chunks that stop before the last one, the zero-length chunk)
        let (out, result) = fetch(&format!("https://localhost:{}/chunked", server.port), 5);
        assert_eq!(result, Err(Fail::new(18, "transfer closed with outstanding read data remaining")));
        assert!(b"hello wo".starts_with(&out), "{out:?}");
    }

    #[test]
    fn a_server_that_says_nothing_is_52_and_one_that_says_no_http_is_8() {
        let server = serve(|path| match path {
            "/silent" => Vec::new(),
            _ => b"this is not http\r\n\r\n".to_vec(),
        });
        assert_eq!(fetch(&format!("https://localhost:{}/silent", server.port), 5).1, Err(Fail::new(52, "Empty reply from server")));
        assert_eq!(fetch(&format!("https://localhost:{}/garbage", server.port), 5).1.unwrap_err().code, 8);
    }

    #[test]
    fn a_certificate_from_an_unknown_issuer_or_for_another_name_is_60() {
        let server = serve(|_| sized("200 OK", b"secret"));
        let mut out = Vec::new();
        let result = run(&args(&format!("https://localhost:{}/", server.port), 5), RootCerts::WebPki, &mut out);
        assert_eq!(result, Err(Fail::new(60, "SSL certificate problem: unable to get local issuer certificate")));
        assert!(out.is_empty());
        // the test certificate is for localhost only
        let (out, result) = fetch(&format!("https://127.0.0.1:{}/", server.port), 5);
        assert_eq!(result, Err(Fail::new(60, "SSL: no alternative certificate subject name matches target host name '127.0.0.1'")));
        assert!(out.is_empty());
    }

    #[test]
    fn a_refused_connection_is_7_and_an_unknown_host_6() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let f = fetch(&format!("https://127.0.0.1:{port}/"), 5).1.unwrap_err();
        assert_eq!(f.code, 7, "{f}");
        assert!(f.reason.starts_with(&format!("Failed to connect to 127.0.0.1 port {port} after ")), "{f}");
        // (.invalid never resolves, RFC 6761)
        assert_eq!(fetch("https://no-such-host.invalid/x", 5).1, Err(Fail::new(6, "Could not resolve host: no-such-host.invalid")));
    }

    #[test]
    fn stdout_refusing_the_body_is_23() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let server = serve(|_| sized("200 OK", b"body"));
        let result = run(&args(&format!("https://localhost:{}/", server.port), 5), test_roots(), &mut Closed);
        assert_eq!(result, Err(Fail::new(23, "Failure writing output to destination")));
    }

    #[test]
    fn the_address_is_sent_as_the_url_parser_writes_it() {
        // Not byte for byte what `curl -g` sends: the address goes through Url::parse, which
        // percent-encodes braces in the path, turns a backslash into a slash and folds dot
        // segments. Brackets and the query stay as they were. (The core's own addresses, on
        // raw.githubusercontent.com and api.github.com, have none of these.)
        let server = serve(|_| sized("200 OK", b"ok"));
        let (out, result) = fetch(&format!("https://localhost:{}/a/./{{b}}/[c]\\d/../e?q={{1}}", server.port), 5);
        assert_eq!((out, result), (b"ok".to_vec(), Ok(())));
        let head = &server.requests()[0];
        assert_eq!(head.lines().next(), Some("GET /a/%7Bb%7D/[c]/e?q={1} HTTP/1.1"), "{head}");
    }

    #[test]
    fn redirect_addresses_resolve_as_a_browser_would() {
        let base = Url::parse("https://github.com/a/b/archive/v1.tar.gz").unwrap();
        let to = |loc: &str| redirect_address(&base, loc, &HTTPS).map(|u| u.to_string());
        assert_eq!(to("https://codeload.github.com/a/b/tar.gz/v1"), Ok("https://codeload.github.com/a/b/tar.gz/v1".into()));
        assert_eq!(to("/c"), Ok("https://github.com/c".into()));
        assert_eq!(to("v2.tar.gz"), Ok("https://github.com/a/b/archive/v2.tar.gz".into()));
        assert_eq!(to("../../x"), Ok("https://github.com/a/x".into()));
        assert_eq!(to("//other.example/y#z"), Ok("https://other.example/y".into()));
        assert_eq!(to(" /padded "), Ok("https://github.com/padded".into()));
        assert_eq!(to("HTTP://github.com/").unwrap_err().code, 1);
    }
}
