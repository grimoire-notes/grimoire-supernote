//! One app request: the core's `http_args` list (apphost.rs), made as curl makes it with that list.
//!
//! The core starts curl for an app's request with stdin on /dev/null, stdout and stderr on files of
//! its own and none of the proxy variables. Once curl has ended it reads the exit code (0; 63, an
//! answer over the limit; anything else, a failure), stdout as the status code (`-w %{http_code}`),
//! the `-o` file as the answer, and stderr as the error text. This does what curl does there:
//!
//! - http or https, for the address and for every redirect (else 1); HTTP/1.1, and no proxy;
//! - the method (`-X`) on every request, redirects too, as curl's -X goes; the upload
//!   (`--data-binary @file`, read whole first, 26 when it cannot be) on the first request and
//!   after a 307 or 308, not after a 301, 302 or 303;
//! - the header lines in curl's order: Host, `Authorization: Basic` for a user or password in the
//!   address, User-Agent (`-A`'s), `Accept: */*`, the request's own lines as given, then with an
//!   upload Content-Length and `Content-Type: application/x-www-form-urlencoded`. A line of the
//!   request with one of those names takes its place, and one with no value takes it away. A Host
//!   line goes to the first host only, and Authorization and Cookie lines, the address's
//!   credentials too, to the first host, port and scheme only (the credentials are dropped for good
//!   by a redirect to another port or scheme). A request's own `Transfer-Encoding: chunked` sends
//!   the upload as chunks, and the last chunk alone when there is no upload;
//! - every 3xx answer with a Location is followed (`-L`), at most `--max-redirs` of them (one more
//!   is 47);
//! - the last answer's body to the `-o` file, which is made when its first byte comes, or empty
//!   for an answer that has none. An answer of 400 or more is an answer like any other. With
//!   `--head` the file has the header lines of every answer that came, informational ones too, as
//!   they came;
//! - `--max-filesize`: an answer whose stated length is more is 63 before anything is written, a
//!   redirect too; one that grows past it is written up to it, then 63;
//! - `--max-time`: the whole request, redirects too, takes at most that long (28), each system
//!   call on the socket held to the time left, the TLS handshake's too;
//! - the status line as curl 8 takes it: HTTP/1.0 or 1.1 (or 2, 3) and a code of 100 or more, else
//!   1;
//! - on stdout the status code of the last answer, three digits, 000 when none came, after a
//!   failure too; nothing when the upload cannot be read (curl then starts no request).
//!
//! An address is sent as the URL parser writes it, as fetch.rs says: its path's braces
//! percent-encoded, dot segments folded, the query as it was. curl would also send `Expect:
//! 100-continue` before an upload over 1 MiB and wait a moment for the answer; this sends the
//! upload at once, which a server takes as well.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use rustls_pki_types::{CertificateDer, ServerName};
use ureq::tls::RootCerts;
use ureq::Timeout;
use url::{Host, Position, Url};

use crate::args::Request;
use crate::fail::{self, Fail, Target};
use crate::fetch;

/// The schemes the list allows (`--proto =http,https`, `--proto-redir =http,https`).
const WEB: [&str; 2] = ["http", "https"];
/// The most bytes of header lines one exchange reads, informational answers' too (curl's limit).
const HEADS_MAX: usize = 300 * 1024;
/// The longest line of a chunked body's framing: a chunk's size, a trailer line.
const CHUNK_LINE_MAX: usize = 100 * 1024;
const READ_SIZE: usize = 64 * 1024;

/// The request's time limit (`--max-time`), which every lookup, connection, read and write is held
/// to.
struct Clock {
    started: Instant,
    limit: Option<Duration>,
}

impl Clock {
    fn new(limit: Duration) -> Clock {
        Clock { started: Instant::now(), limit: (!limit.is_zero()).then_some(limit) }
    }

    /// The time left (none: no limit), or a timeout once it is up.
    fn left(&self) -> io::Result<Option<Duration>> {
        let Some(limit) = self.limit else { return Ok(None) };
        match limit.checked_sub(self.started.elapsed()) {
            Some(left) if !left.is_zero() => Ok(Some(left)),
            _ => Err(io::ErrorKind::TimedOut.into()),
        }
    }
}

/// A connection's socket, whose every system call ends by the request's time limit: one read or
/// write of the TLS stream, and one step of its handshake, can make many reads of the socket, and
/// a server that sends a byte now and then must not hold any of them past the limit.
struct Sock<'c> {
    tcp: TcpStream,
    clock: &'c Clock,
}

impl Read for Sock<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(self.clock.left()?)?;
        self.tcp.read(buf)
    }
}

impl Write for Sock<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(self.clock.left()?)?;
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// One connection, plain or TLS, over a socket held to the request's time limit.
enum Wire<'c> {
    Plain(Sock<'c>),
    Tls(Box<StreamOwned<ClientConnection, Sock<'c>>>),
}

impl Read for Wire<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(s) => s.read(buf),
            Wire::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Wire<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(s) => s.write(buf),
            Wire::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Wire::Plain(s) => s.flush(),
            Wire::Tls(s) => s.flush(),
        }
    }
}

/// A connection and what came on it that is not read yet.
struct Reader<'c> {
    wire: Wire<'c>,
    buf: Vec<u8>,
}

impl Reader<'_> {
    /// Reads more onto `buf`: Ok(0) at the end of the stream.
    fn more(&mut self) -> io::Result<usize> {
        let at = self.buf.len();
        self.buf.resize(at + READ_SIZE, 0);
        let read = loop {
            match self.wire.read(&mut self.buf[at..]) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => break other,
            }
        };
        self.buf.truncate(at + *read.as_ref().unwrap_or(&0));
        read
    }
}

/// The TLS client's settings, made at the first https address.
struct Tls {
    roots: RootCerts,
    config: Option<Arc<ClientConfig>>,
}

impl Tls {
    fn config(&mut self) -> Result<Arc<ClientConfig>, Fail> {
        if let Some(config) = &self.config {
            return Ok(config.clone());
        }
        let store = match &self.roots {
            RootCerts::Specific(certs) => {
                let mut store = RootCertStore::empty();
                store.add_parsable_certificates(certs.iter().map(|c| CertificateDer::from(c.der())));
                store
            }
            // (the built-in roots, as the widget fetch has them without the system's)
            _ => RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() },
        };
        let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| Fail::new(35, format!("TLS connect error: {e}")))?
            .with_root_certificates(store)
            .with_no_client_auth();
        let config = Arc::new(config);
        self.config = Some(config.clone());
        Ok(config)
    }
}

/// A failure to connect, or in the TLS handshake: a timeout in curl's words for one there, and
/// anything else as the widget fetch says it (7, 35, 60).
fn connect_failed(e: &io::Error, to: &Target) -> Fail {
    if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
        fail::timed_out(Timeout::Connect, to, 0, None)
    } else {
        fail::before_answer_io(e, to)
    }
}

/// A connection to the address's host, each of its addresses in turn, with the TLS handshake done
/// for https.
fn connect<'c>(url: &Url, clock: &'c Clock, tls: &mut Tls) -> Result<Wire<'c>, Fail> {
    let host = url.host_str().unwrap_or_default();
    let port = url.port_or_known_default().unwrap_or(80);
    let to = || Target { host, port, elapsed: clock.started.elapsed() };
    let addresses = match url.host() {
        Some(Host::Ipv4(ip)) => vec![SocketAddr::new(IpAddr::V4(ip), port)],
        Some(Host::Ipv6(ip)) => vec![SocketAddr::new(IpAddr::V6(ip), port)],
        Some(Host::Domain(domain)) => {
            let left = clock.left().map_err(|_| fail::timed_out(Timeout::Resolve, &to(), 0, None))?;
            fetch::lookup(domain, port, left, clock.started)?
        }
        None => return Err(Fail::new(3, "URL rejected: No host part in the URL")),
    };
    let mut failed = io::Error::from(io::ErrorKind::AddrNotAvailable);
    let mut tcp = None;
    for address in addresses {
        let left = clock.left().map_err(|e| connect_failed(&e, &to()))?;
        match left.map_or_else(|| TcpStream::connect(address), |left| TcpStream::connect_timeout(&address, left)) {
            Ok(s) => {
                tcp = Some(s);
                break;
            }
            Err(e) => failed = e,
        }
    }
    let Some(tcp) = tcp else {
        if matches!(failed.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
            return Err(connect_failed(&failed, &to()));
        }
        // (curl's words for every address refused, unreachable or not allowed)
        let to = to();
        return Err(Fail::new(7, format!("Failed to connect to {} port {} after {} ms: Couldn't connect to server", to.host, to.port, to.elapsed.as_millis())));
    };
    // (as curl: a request goes out whole, not held for more)
    let _ = tcp.set_nodelay(true);
    let sock = Sock { tcp, clock };
    if url.scheme() != "https" {
        return Ok(Wire::Plain(sock));
    }
    let name = match url.host() {
        Some(Host::Ipv4(ip)) => ServerName::IpAddress(IpAddr::V4(ip).into()),
        Some(Host::Ipv6(ip)) => ServerName::IpAddress(IpAddr::V6(ip).into()),
        _ => ServerName::try_from(host.to_string()).map_err(|_| Fail::new(35, format!("TLS connect error: {host} is not a name a certificate can have")))?,
    };
    let conn = ClientConnection::new(tls.config()?, name).map_err(|e| Fail::new(35, format!("TLS connect error: {e}")))?;
    let mut stream = StreamOwned::new(conn, sock);
    // (the handshake before anything is sent, so that its failure is told as one: 35, 60)
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock).map_err(|e| connect_failed(&e, &to()))?;
    }
    Ok(Wire::Tls(Box::new(stream)))
}

/// `text` with each %XX as the byte it stands for, as curl decodes an address's user and password;
/// a % with no two hex digits after it stays as it is.
fn percent_decoded(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |at: usize| b.get(at).and_then(|&c| (c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// `bytes` in base64 (RFC 4648's alphabet, with its padding).
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = three.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= three.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// The Basic credentials of an address with a user or a password in it (`user:password@`), as
/// curl takes them from the address: both percent-decoded, `user:password` in base64.
fn basic_of(url: &Url) -> Option<String> {
    if url.username().is_empty() && url.password().is_none() {
        return None;
    }
    let pair = [percent_decoded(url.username()), b":".to_vec(), percent_decoded(url.password().unwrap_or(""))].concat();
    Some(base64(&pair))
}

/// The request's bytes for `url`: its line, its header lines in curl's order and by curl's rules
/// (the module's doc), and the upload. `first` is the address the core asked for, `basic` the
/// credentials of the address (`basic_of`) that curl still holds for this request.
fn request_bytes(req: &Request, url: &Url, first: &Url, basic: Option<&str>, upload: Option<&[u8]>) -> Vec<u8> {
    // each of the request's lines: its name, its value without the white space around it, the line
    let lines: Vec<(&str, &str, &str)> = req.headers.iter().filter_map(|l| l.split_once(':').map(|(name, value)| (name, value.trim(), l.as_str()))).collect();
    let given = |name: &str| lines.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name));
    let same_host = url.host_str().unwrap_or_default().eq_ignore_ascii_case(first.host_str().unwrap_or_default());
    let same_place = same_host && url.scheme() == first.scheme() && url.port_or_known_default() == first.port_or_known_default();
    let mut head = format!("{} {} HTTP/1.1\r\n", req.method, &url[Position::BeforePath..Position::AfterQuery]);
    let mut put = |line: &str| {
        head.push_str(line);
        head.push_str("\r\n");
    };
    match given("Host").filter(|_| same_host) {
        Some((_, "", _)) => {}
        Some((_, _, line)) => put(line),
        None => match url.port() {
            Some(port) => put(&format!("Host: {}:{port}", url.host_str().unwrap_or_default())),
            None => put(&format!("Host: {}", url.host_str().unwrap_or_default())),
        },
    }
    // (the address's credentials, to the first host, port and scheme only, as an Authorization
    // line of the request's own goes; such a line, even an empty one, takes their place)
    if let Some(basic) = basic.filter(|_| same_place && given("Authorization").is_none()) {
        put(&format!("Authorization: Basic {basic}"));
    }
    if given("User-Agent").is_none() {
        put(&format!("User-Agent: {}", req.agent));
    }
    if given("Accept").is_none() {
        put("Accept: */*");
    }
    for (name, value, line) in &lines {
        let only_first = name.eq_ignore_ascii_case("Authorization") || name.eq_ignore_ascii_case("Cookie");
        if value.is_empty() || name.eq_ignore_ascii_case("Host") || (only_first && !same_place) {
            continue;
        }
        put(line);
    }
    // (a request's own Transfer-Encoding: chunked has curl send the upload as chunks, and with no
    // upload the last chunk alone, as the head promises a body)
    let chunked = given("Transfer-Encoding").is_some_and(|(_, value, _)| value.to_ascii_lowercase().contains("chunked"));
    let Some(upload) = upload else {
        head.push_str("\r\n");
        if chunked {
            head.push_str("0\r\n\r\n");
        }
        return head.into_bytes();
    };
    if !chunked && given("Content-Length").is_none() {
        put(&format!("Content-Length: {}", upload.len()));
    }
    if given("Content-Type").is_none() {
        put("Content-Type: application/x-www-form-urlencoded");
    }
    head.push_str("\r\n");
    let mut bytes = head.into_bytes();
    if chunked && !upload.is_empty() {
        bytes.extend_from_slice(format!("{:x}\r\n", upload.len()).as_bytes());
        bytes.extend_from_slice(upload);
        bytes.extend_from_slice(b"\r\n0\r\n\r\n");
    } else if chunked {
        bytes.extend_from_slice(b"0\r\n\r\n");
    } else {
        bytes.extend_from_slice(upload);
    }
    bytes
}

/// An answer's head: its header lines as they came, and what the request needs of them.
struct Head {
    raw: Vec<u8>,
    code: u16,
    length: Option<u64>,
    /// a Transfer-Encoding line, and whether its last coding is chunked
    encoded: bool,
    chunked: bool,
    location: Option<String>,
}

/// A count as an answer states one: decimal digits only.
fn count(text: &str) -> Option<u64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok()).flatten()
}

/// The status code of a status line as curl 8 reads one: "HTTP/", a version (1.0 or 1.1, or 2 or
/// 3), a space or a tab, three digits, and white space or nothing after them. Err for a line curl
/// refuses, in its words.
fn status_code(line: &str) -> Result<u16, Fail> {
    let subversion = || Fail::new(1, "Unsupported HTTP/1 subversion in response");
    let version = line.strip_prefix("HTTP/").unwrap_or(line).as_bytes();
    let rest = match version {
        [b'1', b'.', b'0' | b'1', b' ' | b'\t', rest @ ..] => rest,
        [b'1', ..] => return Err(subversion()),
        [b'2' | b'3', b' ' | b'\t', rest @ ..] => rest,
        // (curl reads no status line in these, and no answer here)
        [b'2' | b'3', ..] => return Err(subversion()),
        _ => return Err(Fail::new(1, "Unsupported HTTP version in response")),
    };
    match rest {
        [a, b, c, after @ ..] if [a, b, c].iter().all(|d| d.is_ascii_digit()) && after.first().is_none_or(u8::is_ascii_whitespace) => {
            Ok([a, b, c].iter().fold(0, |n, &&d| n * 10 + u16::from(d - b'0')))
        }
        _ => Err(subversion()),
    }
}

/// Where the head at the start of `buf` ends, after its empty line, once it has come whole.
fn head_end(buf: &[u8]) -> Option<usize> {
    let mut at = 0;
    while let Some(nl) = buf[at..].iter().position(|&b| b == b'\n') {
        let line = &buf[at..at + nl];
        if at > 0 && line.strip_suffix(b"\r").unwrap_or(line).is_empty() {
            return Some(at + nl + 1);
        }
        at += nl + 1;
    }
    None
}

/// What a head says. `status` is its status code once the status line is read, whatever comes
/// after it (curl's -w has it then).
fn parse_head(raw: Vec<u8>, status: &mut u16) -> Result<Head, Fail> {
    let text = String::from_utf8_lossy(&raw).into_owned();
    let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let code = status_code(lines.next().unwrap_or_default())?;
    *status = code;
    // (curl's -w has such a code, and then refuses the answer)
    if code < 100 {
        return Err(Fail::new(1, "Unsupported response code in HTTP response"));
    }
    let mut head = Head { raw: Vec::new(), code, length: None, encoded: false, chunked: false, location: None };
    for line in lines.take_while(|l| !l.is_empty()) {
        // (a line folded onto the one before it: part of a value, which nothing here reads)
        if line.starts_with([' ', '\t']) {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else { return Err(Fail::new(8, "Header without colon")) };
        let value = value.trim();
        if name.eq_ignore_ascii_case("Content-Length") {
            // (the last one, as curl)
            head.length = Some(count(value).ok_or_else(|| Fail::new(8, "Invalid Content-Length: value"))?);
        } else if name.eq_ignore_ascii_case("Transfer-Encoding") {
            head.encoded = true;
            head.chunked = value.rsplit(',').next().is_some_and(|c| c.trim().eq_ignore_ascii_case("chunked"));
        } else if name.eq_ignore_ascii_case("Location") && head.location.is_none() && !value.is_empty() {
            head.location = Some(value.to_string());
        }
    }
    head.raw = raw;
    Ok(head)
}

/// Reads one answer's head. `budget`: the bytes of header lines the exchange may still read;
/// `status`: as parse_head.
fn read_head<'t>(r: &mut Reader, budget: &mut usize, status: &mut u16, to: &dyn Fn() -> Target<'t>) -> Result<Head, Fail> {
    loop {
        // (the first bytes say whether this is HTTP at all)
        let n = r.buf.len().min(5);
        if r.buf[..n] != b"HTTP/"[..n] {
            return Err(Fail::new(1, "Received HTTP/0.9 when not allowed"));
        }
        if let Some(end) = head_end(&r.buf).filter(|end| *end <= *budget) {
            *budget -= end;
            return parse_head(r.buf.drain(..end).collect(), status);
        }
        if r.buf.len() > *budget {
            return Err(Fail::new(56, format!("Too large response headers: {} > {HEADS_MAX}", HEADS_MAX - *budget + r.buf.len())));
        }
        let cut = match r.more() {
            Ok(0) => true,
            Ok(_) => false,
            // (a TLS stream that ended without its close: the same here)
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => true,
            Err(e) => return Err(fail::in_body(e, &to(), 0, None)),
        };
        if cut && r.buf.is_empty() {
            return Err(Fail::new(52, "Empty reply from server"));
        }
        if cut {
            return Err(Fail::new(56, "Recv failure: Connection closed before the end of the header lines"));
        }
    }
}

/// The answer's file (`-o`), made when its first byte comes and held to `--max-filesize`.
struct Output<'a> {
    path: &'a str,
    file: Option<File>,
    written: u64,
    most: Option<u64>,
}

impl Output<'_> {
    fn file(&mut self) -> Result<&mut File, Fail> {
        let file = match self.file.take() {
            Some(file) => file,
            None => File::create(self.path).map_err(|_| fail::write_failed())?,
        };
        Ok(self.file.insert(file))
    }

    /// The next bytes of the answer. Those past `--max-filesize` are not written and end it (63).
    fn write(&mut self, data: &[u8]) -> Result<(), Fail> {
        let room = self.most.map_or(u64::MAX, |most| most.saturating_sub(self.written));
        let take = data.len().min(usize::try_from(room).unwrap_or(usize::MAX));
        if take > 0 {
            self.file()?.write_all(&data[..take]).map_err(|_| fail::write_failed())?;
            self.written += take as u64;
        }
        if take < data.len() {
            return Err(Fail::new(63, format!("Exceeded the maximum allowed file size ({}) with {} bytes", self.most.unwrap_or(0), self.written)));
        }
        Ok(())
    }

    /// The answer is whole: its file is there, empty for an answer with no body.
    fn finish(&mut self) -> Result<(), Fail> {
        self.file().map(|_| ())
    }
}

/// How the last answer's body ends.
enum Body {
    None,
    Length(u64),
    Chunked,
    /// when the connection closes
    Close,
}

fn body_of(head: &Head) -> Body {
    if head.code == 204 || head.code == 304 {
        Body::None
    } else if head.encoded {
        if head.chunked { Body::Chunked } else { Body::Close }
    } else {
        head.length.map_or(Body::Close, Body::Length)
    }
}

/// A failure while the body was read, after `received` bytes of it.
type Failed<'f> = &'f dyn Fn(u64, io::Error) -> Fail;

/// The next `n` bytes of the body, to `out`.
fn copy_exactly(r: &mut Reader, n: u64, out: &mut Output, failed: Failed) -> Result<(), Fail> {
    let mut got = 0u64;
    loop {
        let take = r.buf.len().min(usize::try_from(n - got).unwrap_or(usize::MAX));
        if take > 0 {
            out.write(&r.buf[..take])?;
            r.buf.drain(..take);
            got += take as u64;
        }
        if got == n {
            return Ok(());
        }
        match r.more() {
            Ok(0) => return Err(failed(out.written, io::ErrorKind::UnexpectedEof.into())),
            Ok(_) => {}
            Err(e) => return Err(failed(out.written, e)),
        }
    }
}

fn malformed_chunk() -> Fail {
    Fail::new(56, "Malformed encoding found in chunked-encoding")
}

/// The next line of a chunked body's framing, without its line end.
fn chunk_line(r: &mut Reader, received: u64, failed: Failed) -> Result<Vec<u8>, Fail> {
    loop {
        if let Some(nl) = r.buf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = r.buf.drain(..=nl).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(line);
        }
        if r.buf.len() > CHUNK_LINE_MAX {
            return Err(malformed_chunk());
        }
        match r.more() {
            Ok(0) => return Err(failed(received, io::ErrorKind::UnexpectedEof.into())),
            Ok(_) => {}
            Err(e) => return Err(failed(received, e)),
        }
    }
}

/// A chunk's size: its hex digits, then white space or an extension (`;`) or nothing.
fn chunk_size(line: &[u8]) -> Result<u64, Fail> {
    let digits = line.iter().take_while(|b| b.is_ascii_hexdigit()).count();
    if digits == 0 {
        return Err(Fail::new(56, format!("chunk hex-length char not a hex digit: 0x{:02x}", line.first().copied().unwrap_or(b'\r'))));
    }
    if digits > 16 {
        return Err(Fail::new(56, "chunk hex-length longer than 16"));
    }
    if line[digits..].iter().find(|b| !matches!(b, b' ' | b'\t')).is_some_and(|&b| b != b';') {
        return Err(malformed_chunk());
    }
    Ok(line[..digits].iter().fold(0u64, |n, &b| n << 4 | u64::from((b as char).to_digit(16).unwrap_or(0))))
}

/// An answer whose stated length is more than `--max-filesize`: 63 before anything of it is
/// written, the answer to follow to another address too, as curl checks every answer's length.
fn stated_too_large(body: &Body, out: &Output) -> Result<(), Fail> {
    match body {
        Body::Length(n) if out.most.is_some_and(|most| *n > most) => Err(Fail::new(63, "Maximum file size exceeded")),
        _ => Ok(()),
    }
}

/// The last answer's body, to `out`.
fn read_body<'t>(r: &mut Reader, body: Body, out: &mut Output, to: &dyn Fn() -> Target<'t>) -> Result<(), Fail> {
    stated_too_large(&body, out)?;
    match body {
        Body::None => Ok(()),
        Body::Length(n) => {
            copy_exactly(r, n, out, &|received, e| fail::in_body(e, &to(), received, Some(n)))
        }
        Body::Chunked => {
            let failed = |received, e| fail::in_body(e, &to(), received, None);
            loop {
                let size = chunk_size(&chunk_line(r, out.written, &failed)?)?;
                if size == 0 {
                    // (the trailer lines, to an empty one)
                    while !chunk_line(r, out.written, &failed)?.is_empty() {}
                    return Ok(());
                }
                copy_exactly(r, size, out, &failed)?;
                if !chunk_line(r, out.written, &failed)?.is_empty() {
                    return Err(malformed_chunk());
                }
            }
        }
        Body::Close => loop {
            out.write(&r.buf)?;
            r.buf.clear();
            match r.more() {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                // A TLS stream that ended without its close: the body may have been cut short
                // (curl over OpenSSL 3 says so too).
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    return Err(Fail::new(56, "Recv failure: the connection closed without TLS close_notify"));
                }
                Err(e) => return Err(fail::in_body(e, &to(), out.written, None)),
            }
        },
    }
}

/// A request that could not be sent whole.
fn send_failed(e: &io::Error, to: &Target) -> Fail {
    if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
        return fail::timed_out(Timeout::SendRequest, to, 0, None);
    }
    let words = e.to_string();
    // (curl's words: the system's, without Rust's "(os error N)")
    let words = words.rsplit_once(" (os error ").map_or(words.as_str(), |(w, _)| w);
    Fail::new(55, format!("Send failure: {words}"))
}

/// The request, its redirects followed, and its answer to `out`. `code` is the last answer's
/// status code so far.
fn exchange(req: &Request, mut upload: Option<Vec<u8>>, roots: RootCerts, code: &mut u16) -> Result<(), Fail> {
    let clock = Clock::new(req.max_time);
    let first = fetch::start_address(&req.url, &WEB)?;
    let mut tls = Tls { roots, config: None };
    let mut out = Output { path: &req.out, file: None, written: 0, most: req.max_filesize };
    let mut url = first.clone();
    // The address's credentials, as curl holds them: dropped by a redirect to another port or
    // scheme, and those of a redirect's own address in their place.
    let mut basic = basic_of(&first);
    let mut followed = 0u32;
    loop {
        let host = url.host_str().unwrap_or_default().to_string();
        let port = url.port_or_known_default().unwrap_or(80);
        let to = || Target { host: &host, port, elapsed: clock.started.elapsed() };
        let mut r = Reader { wire: connect(&url, &clock, &mut tls)?, buf: Vec::new() };
        let request = request_bytes(req, &url, &first, basic.as_deref(), upload.as_deref());
        r.wire.write_all(&request).and_then(|()| r.wire.flush()).map_err(|e| send_failed(&e, &to()))?;
        let mut budget = HEADS_MAX;
        let head = loop {
            let head = read_head(&mut r, &mut budget, code, &to)?;
            if req.head {
                out.write(&head.raw)?;
            }
            if !(100..200).contains(&head.code) {
                break head;
            }
        };
        if let Some(location) = head.location.as_deref().filter(|_| (300..400).contains(&head.code)) {
            stated_too_large(&body_of(&head), &out)?;
            if followed >= req.max_redirs {
                return Err(Fail::new(47, format!("Maximum ({}) redirects followed", req.max_redirs)));
            }
            let next = fetch::redirect_address(&url, location, &WEB)?;
            if next.port_or_known_default() != url.port_or_known_default() || next.scheme() != url.scheme() {
                basic = None;
            }
            basic = basic_of(&next).or(basic);
            url = next;
            if matches!(head.code, 301..=303) {
                upload = None;
            }
            followed += 1;
            continue;
        }
        if !req.head {
            read_body(&mut r, body_of(&head), &mut out, &to)?;
        }
        return out.finish();
    }
}

/// The request `req` asks for. Gives the status code for stdout (`-w %{http_code}`; none when the
/// upload could not be read and no request started) and the outcome.
pub fn run(req: &Request, roots: RootCerts) -> (Option<u16>, Result<(), Fail>) {
    let upload = match &req.upload {
        Some(path) => match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(_) => return (None, Err(Fail::new(26, "option --data-binary: error encountered when reading a file"))),
        },
        None => None,
    };
    let mut code = 0;
    let result = exchange(req, upload, roots, &mut code);
    (Some(code), result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{serve, serve_plain_at, test_roots};

    /// A folder of one test's own, for the answer's file and an upload.
    fn scratch(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("grimoire-fetch-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_str().unwrap().to_string()
    }

    /// What the core's list says for a request, its answer to `dir`/answer.
    fn request(method: &str, url: &str, headers: &[&str], dir: &str) -> Request {
        let head = method == "HEAD";
        Request {
            max_redirs: 5,
            max_time: Duration::from_secs(30),
            head,
            max_filesize: (!head).then_some(8_388_608),
            method: method.to_string(),
            out: format!("{dir}/answer"),
            agent: "Grimoire-App/2.3".to_string(),
            headers: headers.iter().map(|h| h.to_string()).collect(),
            upload: None,
            url: url.to_string(),
        }
    }

    /// Runs a request with the test CA as the only root: the status code for stdout, the outcome,
    /// and the answer's file (none when it was not made).
    fn ask(req: &Request) -> (Option<u16>, Result<(), Fail>, Option<Vec<u8>>) {
        let _ = std::fs::remove_file(&req.out);
        let (code, result) = run(req, test_roots());
        (code, result, std::fs::read(&req.out).ok())
    }

    fn answer(status: &str, headers: &[&str], body: &[u8]) -> Vec<u8> {
        let mut all = format!("HTTP/1.1 {status}\r\n").into_bytes();
        for h in headers {
            all.extend_from_slice(format!("{h}\r\n").as_bytes());
        }
        all.extend_from_slice(b"\r\n");
        all.extend_from_slice(body);
        all
    }

    fn sized(status: &str, body: &[u8]) -> Vec<u8> {
        answer(status, &[&format!("Content-Length: {}", body.len())], body)
    }

    fn ok(body: &[u8]) -> (Option<u16>, Result<(), Fail>, Option<Vec<u8>>) {
        (Some(200), Ok(()), Some(body.to_vec()))
    }

    #[test]
    fn a_get_sends_its_header_lines_in_curls_order_and_brings_its_answer_and_status_code() {
        let dir = scratch("get");
        let server = serve(|path| match path {
            "/gone" => sized("404 Not Found", b"nope"),
            _ => sized("200 OK", b"arrived"),
        });
        // the address as written (-g), a header line, and the request's own User-Agent in -A's place
        let req = request("GET", &format!("https://localhost:{}/a?b=[1]&c={{x,y}}", server.port), &["X-A: 1", "user-agent: mine/2"], &dir);
        assert_eq!(ask(&req), ok(b"arrived"));
        let port = server.port;
        assert_eq!(server.requests()[0], format!("GET /a?b=[1]&c={{x,y}} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: */*\r\nX-A: 1\r\nuser-agent: mine/2\r\n\r\n"));
        // -A's User-Agent; an answer of 400 or more is an answer, with its status code
        let req = request("GET", &format!("https://localhost:{port}/gone"), &[], &dir);
        assert_eq!(ask(&req), (Some(404), Ok(()), Some(b"nope".to_vec())));
        assert_eq!(server.requests()[1], format!("GET /gone HTTP/1.1\r\nHost: localhost:{port}\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\n\r\n"));
    }

    #[test]
    fn a_post_sends_its_upload_again_after_a_307_and_not_after_a_302_and_keeps_its_method() {
        let dir = scratch("post");
        std::fs::write(format!("{dir}/upload"), "hello").unwrap();
        let server = serve_plain_at(|_, path| match path {
            "/r302" => answer("302 Found", &["Location: /done", "Content-Length: 5"], b"moved"),
            "/r307" => answer("307 Temporary Redirect", &["Location: /done", "Content-Length: 0"], b""),
            "/done" => sized("200 OK", b"arrived"),
            _ => sized("200 OK", b"ok"),
        });
        let port = server.port;
        let at = |path: &str, headers: &[&str]| {
            let mut req = request("POST", &format!("http://127.0.0.1:{port}{path}"), headers, &dir);
            req.upload = Some(format!("{dir}/upload"));
            ask(&req)
        };
        let host = format!("Host: 127.0.0.1:{port}\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\n");
        let with_upload = "Content-Length: 5\r\nContent-Type: application/x-www-form-urlencoded\r\n\r\nhello";
        assert_eq!(at("/x", &[]), ok(b"ok"));
        assert_eq!(at("/r302", &[]), ok(b"arrived"));
        assert_eq!(at("/r307", &[]), ok(b"arrived"));
        assert_eq!(at("/y", &["Content-Type: application/json"]), ok(b"ok"));
        assert_eq!(
            server.requests(),
            [
                format!("POST /x HTTP/1.1\r\n{host}{with_upload}"),
                format!("POST /r302 HTTP/1.1\r\n{host}{with_upload}"),
                format!("POST /done HTTP/1.1\r\n{host}\r\n"),
                format!("POST /r307 HTTP/1.1\r\n{host}{with_upload}"),
                format!("POST /done HTTP/1.1\r\n{host}{with_upload}"),
                format!("POST /y HTTP/1.1\r\n{host}Content-Type: application/json\r\nContent-Length: 5\r\n\r\nhello"),
            ]
        );
    }

    #[test]
    fn plain_http_and_redirects_between_http_and_https_but_no_other_scheme() {
        let dir = scratch("plain");
        let secure = serve(|_| sized("200 OK", b"secure"));
        let secure_port = secure.port;
        let plain = serve_plain_at(move |port, path| match path {
            "/to-https" => answer("302 Found", &[&format!("Location: https://localhost:{secure_port}/s"), "Content-Length: 0"], b""),
            "/to-ftp" => answer("302 Found", &["Location: ftp://127.0.0.1:1/a", "Content-Length: 0"], b""),
            "/back" => answer("301 Moved Permanently", &[&format!("Location: http://127.0.0.1:{port}/plain"), "Content-Length: 0"], b""),
            _ => sized("200 OK", b"plain"),
        });
        let to_plain = serve(move |_| answer("308 Permanent Redirect", &[&format!("Location: http://127.0.0.1:{}/back", plain.port), "Content-Length: 0"], b""));
        let at = |url: String| ask(&request("GET", &url, &[], &dir));
        assert_eq!(at(format!("http://127.0.0.1:{}/plain", plain.port)), ok(b"plain"));
        assert_eq!(at(format!("http://localhost:{}/to-https", plain.port)), ok(b"secure"));
        assert_eq!(at(format!("https://localhost:{}/", to_plain.port)), ok(b"plain"));
        assert_eq!(at(format!("http://127.0.0.1:{}/to-ftp", plain.port)), (Some(302), Err(Fail::new(1, "Protocol \"ftp\" disabled (in redirect)")), None));
        assert_eq!(at("ftp://127.0.0.1:1/a".into()), (Some(0), Err(Fail::new(1, "Protocol \"ftp\" disabled")), None));
        let firsts: Vec<String> = plain.requests().iter().map(|r| r.lines().next().unwrap_or("").to_string()).collect();
        assert_eq!(firsts, ["GET /plain HTTP/1.1", "GET /to-https HTTP/1.1", "GET /back HTTP/1.1", "GET /plain HTTP/1.1", "GET /to-ftp HTTP/1.1"]);
        assert_eq!(secure.requests().len(), 1);
    }

    #[test]
    fn one_redirect_more_than_allowed_is_47_with_the_last_status_code() {
        let dir = scratch("hops");
        // /hop/N sends to /hop/N-1; /hop/0 answers
        let server = serve_plain_at(|_, path| match path.trim_start_matches("/hop/").parse::<u32>() {
            Ok(n) if n > 0 => answer("302 Found", &[&format!("Location: /hop/{}", n - 1), "Content-Length: 5"], b"moved"),
            _ => sized("200 OK", b"end"),
        });
        let at = |n: u32, max_redirs: u32| {
            let mut req = request("GET", &format!("http://127.0.0.1:{}/hop/{n}", server.port), &[], &dir);
            req.max_redirs = max_redirs;
            ask(&req)
        };
        assert_eq!(at(5, 5), ok(b"end"));
        assert_eq!(at(6, 5), (Some(302), Err(Fail::new(47, "Maximum (5) redirects followed")), None));
        assert_eq!(at(0, 0), ok(b"end"));
        assert_eq!(at(1, 0), (Some(302), Err(Fail::new(47, "Maximum (0) redirects followed")), None));
        let firsts: Vec<String> = server.requests().iter().map(|r| r.lines().next().unwrap_or("").to_string()).collect();
        let asked: Vec<String> = [5, 4, 3, 2, 1, 0, 6, 5, 4, 3, 2, 1, 0, 1].map(|n| format!("GET /hop/{n} HTTP/1.1")).to_vec();
        assert_eq!(firsts, asked);
    }

    #[test]
    fn an_answer_over_max_filesize_is_63_before_a_byte_when_stated_and_at_the_limit_when_not() {
        let dir = scratch("filesize");
        let a = |n: usize| vec![b'a'; n];
        let server = serve_plain_at(move |_, path| match path {
            "/stated" => sized("200 OK", &a(101)),
            "/grows" => answer("200 OK", &[], &a(101)),
            "/chunks" => answer("200 OK", &["Transfer-Encoding: chunked"], &[&b"65\r\n"[..], &a(101), b"\r\n0\r\n\r\n"].concat()),
            "/exactly" => sized("200 OK", &a(100)),
            // (a redirect with a body over the limit: refused, not followed)
            "/moved" => answer("302 Found", &["Location: /exactly", "Content-Length: 101"], &a(101)),
            "/moved-chunks" => answer("302 Found", &["Location: /exactly", "Transfer-Encoding: chunked"], &[&b"65\r\n"[..], &a(101), b"\r\n0\r\n\r\n"].concat()),
            _ => answer("200 OK", &[], &a(100)),
        });
        let at = |path: &str| {
            let mut req = request("GET", &format!("http://127.0.0.1:{}{path}", server.port), &[], &dir);
            req.max_filesize = Some(100);
            ask(&req)
        };
        assert_eq!(at("/stated"), (Some(200), Err(Fail::new(63, "Maximum file size exceeded")), None));
        let grown = (Some(200), Err(Fail::new(63, "Exceeded the maximum allowed file size (100) with 100 bytes")), Some(a(100)));
        assert_eq!(at("/grows"), grown);
        assert_eq!(at("/chunks"), grown);
        assert_eq!(at("/exactly"), ok(&a(100)));
        assert_eq!(at("/exactly-grows"), ok(&a(100)));
        assert_eq!(at("/moved"), (Some(302), Err(Fail::new(63, "Maximum file size exceeded")), None));
        // (no length stated: followed, as curl)
        assert_eq!(at("/moved-chunks"), ok(&a(100)));
        let firsts: Vec<String> = server.requests().iter().map(|r| r.lines().next().unwrap_or("").to_string()).collect();
        assert_eq!(firsts[5..], ["GET /moved HTTP/1.1", "GET /moved-chunks HTTP/1.1", "GET /exactly HTTP/1.1"]);
    }

    #[test]
    fn a_head_request_brings_the_header_lines_of_each_answer_as_they_came() {
        let dir = scratch("head");
        let moved = "HTTP/1.1 302 Found\r\nLocation: /hop/0\r\nContent-Length: 5\r\nConnection: close\r\n\r\n";
        let early = "HTTP/1.1 103 Early Hints\r\nLink: </a>\r\n\r\n";
        // (a length past any limit: a HEAD answer's length is not its own)
        let arrived = "HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\ncontent-type: text/plain\r\n\r\n";
        let server = serve_plain_at(move |_, path| match path {
            "/hop/1" => moved.as_bytes().to_vec(),
            _ => format!("{early}{arrived}").into_bytes(),
        });
        let req = request("HEAD", &format!("http://127.0.0.1:{}/hop/1", server.port), &["X-A: 1"], &dir);
        assert_eq!(ask(&req), ok(format!("{moved}{early}{arrived}").as_bytes()));
        let requests = server.requests();
        assert!(requests[0].starts_with("HEAD /hop/1 HTTP/1.1\r\n") && requests[1].starts_with("HEAD /hop/0 HTTP/1.1\r\n"), "{requests:?}");
        assert!(requests.iter().all(|r| r.contains("\r\nX-A: 1\r\n")), "{requests:?}");
    }

    #[test]
    fn failures_before_an_answer_have_curls_codes_and_status_000() {
        let dir = scratch("before");
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (code, result, file) = ask(&request("GET", &format!("http://127.0.0.1:{closed}/"), &[], &dir));
        let f = result.unwrap_err();
        assert_eq!((code, f.code, file), (Some(0), 7, None), "{f}");
        assert!(f.reason.starts_with(&format!("Failed to connect to 127.0.0.1 port {closed} after ")) && f.reason.ends_with(" ms: Couldn't connect to server"), "{f}");
        // (.invalid never resolves, RFC 6761)
        assert_eq!(ask(&request("GET", "https://no-such-host.invalid/x", &[], &dir)), (Some(0), Err(Fail::new(6, "Could not resolve host: no-such-host.invalid")), None));
        // an upload that cannot be read: no request, and nothing for stdout
        let mut req = request("POST", &format!("http://127.0.0.1:{closed}/"), &[], &dir);
        req.upload = Some(format!("{dir}/no-such-upload"));
        assert_eq!(ask(&req), (None, Err(Fail::new(26, "option --data-binary: error encountered when reading a file")), None));
        // a listener that never answers, and one that stops after 10 of 100 bytes: the time is up
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let stalls = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let stalls_at = stalls.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = stalls.accept().unwrap();
            let mut got = Vec::new();
            let mut byte = [0u8; 1];
            while !got.ends_with(b"\r\n\r\n") && s.read(&mut byte).unwrap_or(0) == 1 {
                got.push(byte[0]);
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n0123456789").unwrap();
            std::thread::sleep(Duration::from_secs(5));
        });
        for (port, code, words, file) in [
            (silent.local_addr().unwrap().port(), 0, "with 0 bytes received", None),
            (stalls_at, 200, "with 10 out of 100 bytes received", Some(b"0123456789".to_vec())),
        ] {
            let mut req = request("GET", &format!("http://127.0.0.1:{port}/"), &[], &dir);
            req.max_time = Duration::from_millis(300);
            let started = Instant::now();
            let (status, result, got) = ask(&req);
            let f = result.unwrap_err();
            assert_eq!((status, f.code, got), (Some(code), 28, file), "{f}");
            assert!(f.reason.starts_with("Operation timed out after ") && f.reason.ends_with(words), "{f}");
            assert!(started.elapsed() >= Duration::from_millis(300) && started.elapsed() < Duration::from_secs(3));
        }
    }

    #[test]
    fn broken_answers_have_curls_codes_and_whole_ones_their_body() {
        let dir = scratch("broken");
        let server = serve_plain_at(|_, path| match path {
            "/empty" => Vec::new(),
            "/garbage" => b"this is not http\r\n\r\n".to_vec(),
            "/status" => sized("abc OK", b"ok"),
            "/colon" => answer("200 OK", &["This is not a header", "Content-Length: 2"], b"ok"),
            "/length" => answer("200 OK", &["Content-Length: abc"], b"ok"),
            "/short" => answer("200 OK", &["Content-Length: 100"], b"0123456789"),
            "/cut" => answer("200 OK", &["Transfer-Encoding: chunked"], b"5\r\nhello\r\n6\r\n wo"),
            "/hex" => answer("200 OK", &["Transfer-Encoding: chunked"], b"zz\r\nok\r\n0\r\n\r\n"),
            "/head-cut" => b"HTTP/1.1 200 OK\r\nContent-Le".to_vec(),
            "/chunks" => answer("200 OK", &["Transfer-Encoding: gzip, chunked"], b"5;ext=1\r\nhello\r\n6 \r\n world\r\n0\r\nX-T: 1\r\n\r\n"),
            "/none" => answer("204 No Content", &[], b""),
            "/zero" => sized("200 OK", b""),
            "/lf" => b"HTTP/1.1 200 OK\nContent-Length: 2\n\nok".to_vec(),
            "/info" => [&answer("103 Early Hints", &["Link: </a>"], b"")[..], &sized("200 OK", b"ok")].concat(),
            "/lengths" => answer("200 OK", &["Content-Length: 3", "Content-Length: 4"], b"xyzw"),
            "/http12" => b"HTTP/1.2 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            "/http1" => b"HTTP/1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            "/http4" => b"HTTP/4 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            "/http2" => b"HTTP/2 200\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            "/code99" => b"HTTP/1.1 099 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            "/tab" => b"HTTP/1.0\t200\tOK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
            _ => sized("404 Not Found", path.as_bytes()),
        });
        let at = |path: &str| ask(&request("GET", &format!("http://127.0.0.1:{}{path}", server.port), &[], &dir));
        let failed = |status: u16, code: i32, reason: &str| (Some(status), Err(Fail::new(code, reason)), None);
        assert_eq!(at("/empty"), failed(0, 52, "Empty reply from server"));
        assert_eq!(at("/garbage"), failed(0, 1, "Received HTTP/0.9 when not allowed"));
        assert_eq!(at("/status"), failed(0, 1, "Unsupported HTTP/1 subversion in response"));
        assert_eq!(at("/colon"), failed(200, 8, "Header without colon"));
        assert_eq!(at("/length"), failed(200, 8, "Invalid Content-Length: value"));
        assert_eq!(at("/head-cut"), failed(0, 56, "Recv failure: Connection closed before the end of the header lines"));
        assert_eq!(at("/hex"), failed(200, 56, "chunk hex-length char not a hex digit: 0x7a"));
        assert_eq!(at("/short"), (Some(200), Err(Fail::new(18, "transfer closed with 90 bytes remaining to read")), Some(b"0123456789".to_vec())));
        assert_eq!(at("/cut"), (Some(200), Err(Fail::new(18, "transfer closed with outstanding read data remaining")), Some(b"hello wo".to_vec())));
        assert_eq!(at("/chunks"), ok(b"hello world"));
        assert_eq!(at("/none"), (Some(204), Ok(()), Some(Vec::new())));
        assert_eq!(at("/zero"), ok(b""));
        assert_eq!(at("/lf"), ok(b"ok"));
        assert_eq!(at("/info"), ok(b"ok"));
        assert_eq!(at("/lengths"), ok(b"xyzw"));
        // the status line: HTTP/1.0 or 1.1, 2 or 3, and a code of 100 or more
        assert_eq!(at("/http12"), failed(0, 1, "Unsupported HTTP/1 subversion in response"));
        assert_eq!(at("/http1"), failed(0, 1, "Unsupported HTTP/1 subversion in response"));
        assert_eq!(at("/http4"), failed(0, 1, "Unsupported HTTP version in response"));
        assert_eq!(at("/code99"), failed(99, 1, "Unsupported response code in HTTP response"));
        assert_eq!(at("/http2"), ok(b"ok"));
        assert_eq!(at("/tab"), ok(b"ok"));
    }

    #[test]
    fn the_request_lines_follow_curls_rules() {
        let first = Url::parse("http://a.example/x").unwrap();
        let mut req = request("PUT", first.as_str(), &["Accept:", "User-Agent:", "Host: b.example", "Authorization: Bearer t", "Cookie: c=1", "X-A: 1", "X-B:"], "/d");
        let sent = |req: &Request, url: &str, upload: Option<&[u8]>| String::from_utf8(request_bytes(req, &Url::parse(url).unwrap(), &first, None, upload)).unwrap();
        // a line with no value takes curl's line of that name away; Host takes curl's place
        assert_eq!(sent(&req, "http://a.example/x", None), "PUT /x HTTP/1.1\r\nHost: b.example\r\nAuthorization: Bearer t\r\nCookie: c=1\r\nX-A: 1\r\n\r\n");
        // another host: curl's Host, and no Authorization or Cookie
        assert_eq!(sent(&req, "http://C.example/y?q", None), "PUT /y?q HTTP/1.1\r\nHost: c.example\r\nX-A: 1\r\n\r\n");
        // the same host on another port or scheme: its Host line still, Authorization and Cookie not
        assert_eq!(sent(&req, "https://a.example:8443/y", None), "PUT /y HTTP/1.1\r\nHost: b.example\r\nX-A: 1\r\n\r\n");
        assert_eq!(sent(&req, "https://a.example/y", None), "PUT /y HTTP/1.1\r\nHost: b.example\r\nX-A: 1\r\n\r\n");
        // an upload: a Content-Length of the request's own takes curl's place, an empty Host takes it away
        req.headers = vec!["Content-Length: 3".into(), "Host:".into()];
        assert_eq!(
            sent(&req, "http://a.example:8080/x", Some(b"hello")),
            "PUT /x HTTP/1.1\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\nContent-Length: 3\r\nContent-Type: application/x-www-form-urlencoded\r\n\r\nhello"
        );
        // Transfer-Encoding: chunked has the upload go as chunks, with no Content-Length
        req.headers = vec!["Transfer-Encoding: chunked".into(), "Content-Type:".into()];
        assert_eq!(
            sent(&req, "http://a.example:8080/x", Some(b"hello")),
            "PUT /x HTTP/1.1\r\nHost: a.example:8080\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n"
        );
        // and with no upload (a GET, or a POST whose upload a 302 dropped) the last chunk alone
        assert_eq!(sent(&req, "http://a.example/x", None), "PUT /x HTTP/1.1\r\nHost: a.example\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n");
    }

    #[test]
    fn the_addresss_user_and_password_go_as_basic_to_the_first_place_only() {
        // percent-decoded, then base64 (curl: u:p is dTpw, u alone dTo=)
        assert_eq!(basic_of(&Url::parse("http://u:p@a.example/").unwrap()).as_deref(), Some("dTpw"));
        assert_eq!(basic_of(&Url::parse("http://u@a.example/").unwrap()).as_deref(), Some("dTo="));
        assert_eq!(basic_of(&Url::parse("https://us%65r:p%40ss%3a@a.example/").unwrap()).as_deref(), Some(base64(b"user:p@ss:").as_str()));
        assert_eq!(basic_of(&Url::parse("http://a.example/").unwrap()), None);
        assert_eq!([base64(b""), base64(b"f"), base64(b"fo"), base64(b"foo"), base64(b"foob")], ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
        assert_eq!(percent_decoded("a%2"), b"a%2");
        let first = Url::parse("http://u:p@a.example/x").unwrap();
        let mut req = request("GET", first.as_str(), &["X-A: 1"], "/d");
        let sent = |req: &Request, url: &str| String::from_utf8(request_bytes(req, &Url::parse(url).unwrap(), &first, Some("dTpw"), None)).unwrap();
        // after Host, before User-Agent; never in the request line or the Host line
        assert_eq!(sent(&req, "http://u:p@a.example/x"), "GET /x HTTP/1.1\r\nHost: a.example\r\nAuthorization: Basic dTpw\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\nX-A: 1\r\n\r\n");
        // another host, port or scheme: none
        for other in ["http://b.example/x", "http://a.example:81/x", "https://a.example/x"] {
            assert!(!sent(&req, other).contains("Authorization"), "{other}");
        }
        // the request's own Authorization line, even an empty one, takes their place
        req.headers = vec!["Authorization: Bearer t".into()];
        assert_eq!(sent(&req, "http://a.example/x"), "GET /x HTTP/1.1\r\nHost: a.example\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\nAuthorization: Bearer t\r\n\r\n");
        req.headers = vec!["Authorization:".into()];
        assert_eq!(sent(&req, "http://a.example/x"), "GET /x HTTP/1.1\r\nHost: a.example\r\nUser-Agent: Grimoire-App/2.3\r\nAccept: */*\r\n\r\n");
    }

    #[test]
    fn credentials_in_the_address_go_to_its_server_and_its_redirects_there_but_not_to_another_host() {
        let dir = scratch("basic");
        // (another port of the same host: its /back sends to the first server's /auth)
        let first_port = Arc::new(std::sync::atomic::AtomicU16::new(0));
        let back_to = first_port.clone();
        let elsewhere = serve_plain_at(move |_, path| match path {
            "/back" => answer("302 Found", &[&format!("Location: http://127.0.0.1:{}/auth", back_to.load(std::sync::atomic::Ordering::SeqCst)), "Content-Length: 0"], b""),
            _ => sized("200 OK", b"elsewhere"),
        });
        let elsewhere_port = elsewhere.port;
        let server = serve_plain_at(move |port, path| match path {
            "/here" => answer("302 Found", &["Location: /auth", "Content-Length: 0"], b""),
            "/same" => answer("302 Found", &[&format!("Location: http://127.0.0.1:{port}/auth"), "Content-Length: 0"], b""),
            "/away" => answer("302 Found", &[&format!("Location: http://localhost:{elsewhere_port}/auth"), "Content-Length: 0"], b""),
            "/and-back" => answer("302 Found", &[&format!("Location: http://127.0.0.1:{elsewhere_port}/back"), "Content-Length: 0"], b""),
            "/other-user" => answer("302 Found", &[&format!("Location: http://v:w@127.0.0.1:{port}/auth"), "Content-Length: 0"], b""),
            _ => sized("200 OK", b"ok"),
        });
        let port = server.port;
        first_port.store(port, std::sync::atomic::Ordering::SeqCst);
        let at = |url: String| ask(&request("GET", &url, &[], &dir));
        assert_eq!(at(format!("http://u:p@127.0.0.1:{port}/auth")), ok(b"ok"));
        assert_eq!(at(format!("http://u@127.0.0.1:{port}/auth")), ok(b"ok"));
        assert_eq!(at(format!("http://u:p@127.0.0.1:{port}/here")), ok(b"ok"));
        assert_eq!(at(format!("http://u:p@127.0.0.1:{port}/same")), ok(b"ok"));
        assert_eq!(at(format!("http://u:p@127.0.0.1:{port}/away")), ok(b"elsewhere"));
        // a redirect to another port drops them, so none come back with the next one (curl's
        // "Clear auth, redirects to port"), and a redirect's own take their place
        assert_eq!(at(format!("http://u:p@127.0.0.1:{port}/and-back")), ok(b"ok"));
        assert_eq!(at(format!("http://u:p@127.0.0.1:{port}/other-user")), ok(b"ok"));
        let auth: Vec<Option<String>> = server.requests().iter().map(|r| r.lines().find_map(|l| l.strip_prefix("Authorization: ")).map(str::to_string)).collect();
        let basic = |b: &str| Some(format!("Basic {b}"));
        assert_eq!(auth, [basic("dTpw"), basic("dTo="), basic("dTpw"), basic("dTpw"), basic("dTpw"), basic("dTpw"), basic("dTpw"), basic("dTpw"), None, basic("dTpw"), basic("djp3")]);
        let requests = elsewhere.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| !r.contains("Authorization")), "{requests:?}");
    }

    /// A server that answers the first bytes it reads with the start of a TLS record of 16384
    /// bytes, then sends one more byte of it every 50 ms for 5 s: in the handshake (`tls` false:
    /// plain TCP, the record a handshake one), or after it (`tls` true: the test certificate's
    /// handshake, the request read, then an application data record).
    fn drips(tls: bool) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut tcp, _) = listener.accept().unwrap();
            let (mut tcp, kind) = if tls {
                let conn = rustls::ServerConnection::new(crate::testserver::tls_config()).unwrap();
                let mut s = StreamOwned::new(conn, tcp);
                let mut got = Vec::new();
                let mut byte = [0u8; 1];
                while !got.ends_with(b"\r\n\r\n") && s.read(&mut byte).unwrap_or(0) == 1 {
                    got.push(byte[0]);
                }
                (s.sock, 0x17)
            } else {
                let mut hello = [0u8; 4096];
                let _ = tcp.read(&mut hello);
                (tcp, 0x16)
            };
            if tcp.write_all(&[kind, 0x03, 0x03, 0x40, 0x00]).is_err() {
                return;
            }
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(50));
                if tcp.write_all(&[0]).is_err() {
                    return;
                }
            }
        });
        port
    }

    #[test]
    fn a_server_that_drips_a_tls_record_is_cut_at_max_time() {
        let dir = scratch("drips");
        for (tls, words) in [(false, " ms: Timeout was reached"), (true, " milliseconds with 0 bytes received")] {
            let mut req = request("GET", &format!("https://localhost:{}/", drips(tls)), &[], &dir);
            req.max_time = Duration::from_millis(300);
            let started = Instant::now();
            let (status, result, got) = ask(&req);
            let f = result.unwrap_err();
            assert_eq!((status, f.code, got), (Some(0), 28, None), "{f}");
            assert!(f.reason.ends_with(words), "{f}");
            assert!(started.elapsed() >= Duration::from_millis(300) && started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        }
    }
}
