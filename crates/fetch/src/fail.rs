//! A failed fetch or request as curl reports it: its exit code and one line "curl: (N) reason". For
//! a widget package the core shows "(curl exited N): <that line>" after its own words, reads 28 as
//! "did not answer in time" and 127 as "no curl" (never used here); for an app's request the line
//! is the request's error text, and 63 is "The answer is too large.". So the codes are curl's own:
//!
//! | code | when |
//! |---|---|
//! | 1 | the address or a redirect is not one the list allows (https; for an app, http or https); for an app, an answer that is not HTTP/1 |
//! | 2 | an argument list that is not one of the core's two |
//! | 3 | an address or a redirect that is not a URL |
//! | 6 | the host does not resolve |
//! | 7 | no connection (refused, unreachable, not allowed) |
//! | 8 | an answer that is not HTTP (widget); for an app, a header line without a colon or a Content-Length that is not a number |
//! | 18 | the body ended before its length, or before its last chunk |
//! | 22 | an HTTP answer of 400 or more (-f, the widget list only: for an app such an answer is the answer) |
//! | 23 | stdout (widget) or the answer's file (app) refused the body |
//! | 26 | an app's upload file could not be read |
//! | 28 | a timeout |
//! | 35 | the TLS handshake failed |
//! | 47 | more redirects than --max-redirs |
//! | 52 | the server closed before answering |
//! | 55 | an app's request could not be sent whole |
//! | 56 | any other failure while receiving, a malformed chunk, an app's header lines cut short |
//! | 60 | the server's certificate was refused |
//! | 63 | an app's answer is larger than --max-filesize |

use std::fmt;
use std::io;
use std::time::Duration;

use ureq::Timeout;

#[derive(Debug, PartialEq, Eq)]
pub struct Fail {
    pub code: i32,
    pub reason: String,
}

impl Fail {
    pub fn new(code: i32, reason: impl Into<String>) -> Fail {
        Fail { code, reason: reason.into() }
    }
}

impl fmt::Display for Fail {
    /// Always one line: the core reads stderr whole and keeps its first 180 characters.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = self.reason.split_whitespace().collect::<Vec<_>>().join(" ");
        write!(f, "curl: ({}) {}", self.code, reason)
    }
}

/// Where one exchange was going, for the words of its failure.
pub struct Target<'a> {
    pub host: &'a str,
    pub port: u16,
    /// since the exchange started
    pub elapsed: Duration,
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

/// A timeout, in curl's words for the phase it happened in. `received` bytes of the body had come,
/// of `length` when the answer said its length.
pub(crate) fn timed_out(t: Timeout, to: &Target, received: u64, length: Option<u64>) -> Fail {
    let reason = match (t, length) {
        (Timeout::Resolve, _) => format!("Resolving timed out after {} milliseconds", ms(to.elapsed)),
        (Timeout::Connect, _) => format!("Failed to connect to {} port {} after {} ms: Timeout was reached", to.host, to.port, ms(to.elapsed)),
        (_, Some(n)) => format!("Operation timed out after {} milliseconds with {} out of {} bytes received", ms(to.elapsed), received, n),
        (_, None) => format!("Operation timed out after {} milliseconds with {} bytes received", ms(to.elapsed), received),
    };
    Fail::new(28, reason)
}

/// The words of a certificate refusal, as curl's OpenSSL build says them where it can.
fn certificate(e: &rustls::CertificateError, host: &str) -> Fail {
    use rustls::CertificateError as C;
    let problem = match e {
        C::UnknownIssuer => "unable to get local issuer certificate".to_string(),
        C::Expired | C::ExpiredContext { .. } => "certificate has expired".to_string(),
        C::NotValidYet | C::NotValidYetContext { .. } => "certificate is not yet valid".to_string(),
        C::Revoked => "certificate revoked".to_string(),
        C::BadSignature => "certificate signature failure".to_string(),
        C::NotValidForName | C::NotValidForNameContext { .. } => {
            return Fail::new(60, format!("SSL: no alternative certificate subject name matches target host name '{host}'"));
        }
        other => format!("{other:?}"),
    };
    Fail::new(60, format!("SSL certificate problem: {problem}"))
}

/// A rustls failure: a refused certificate is 60, anything else in the handshake 35.
fn tls(e: &rustls::Error, host: &str) -> Fail {
    match e {
        rustls::Error::InvalidCertificate(c) => certificate(c, host),
        other => Fail::new(35, format!("TLS connect error: {other}")),
    }
}

/// The rustls error inside an io::Error, as rustls hands its failures through io.
fn rustls_inside(e: &io::Error) -> Option<&rustls::Error> {
    e.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>())
}

/// std's words for a failed getaddrinfo (an io::Error with no OS code of its own).
fn is_lookup_failure(e: &io::Error) -> bool {
    e.raw_os_error().is_none() && e.to_string().starts_with("failed to lookup address information")
}

/// A failure before the answer's head was read: resolving (the second time; `fetch` resolved
/// first), connecting, the TLS handshake, sending the request, reading the head.
pub fn before_answer(e: ureq::Error, to: &Target) -> Fail {
    match e {
        ureq::Error::Timeout(t) => timed_out(t, to, 0, None),
        ureq::Error::HostNotFound => Fail::new(6, format!("Could not resolve host: {}", to.host)),
        ureq::Error::Io(io) => before_answer_io(&io, to),
        ureq::Error::Rustls(e) => tls(&e, to.host),
        ureq::Error::Tls(why) => Fail::new(35, format!("TLS connect error: {why}")),
        ureq::Error::Protocol(p) => Fail::new(8, format!("Weird server reply: {p}")),
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => Fail::new(3, "URL rejected: Malformed input to a URL function"),
        ureq::Error::RequireHttpsOnly(_) => Fail::new(1, "Protocol \"http\" disabled"),
        other => Fail::new(56, format!("Recv failure: {other}")),
    }
}

/// The same for a failure the transport handed through io (an app's request has only these).
pub(crate) fn before_answer_io(e: &io::Error, to: &Target) -> Fail {
    if let Some(t) = rustls_inside(e) {
        return tls(t, to.host);
    }
    if is_lookup_failure(e) {
        return Fail::new(6, format!("Could not resolve host: {}", to.host));
    }
    use io::ErrorKind as K;
    match e.kind() {
        // (PermissionDenied: an app without the network permission is refused its socket)
        K::ConnectionRefused | K::HostUnreachable | K::NetworkUnreachable | K::NetworkDown | K::AddrNotAvailable | K::PermissionDenied => {
            Fail::new(7, format!("Failed to connect to {} port {} after {} ms: {}", to.host, to.port, ms(to.elapsed), e))
        }
        K::TimedOut | K::WouldBlock => timed_out(Timeout::Global, to, 0, None),
        // rustls says a bare UnexpectedEof when the peer closes in the handshake; ureq says
        // "Peer disconnected" when it closes before the answer's head
        K::UnexpectedEof if e.get_ref().is_none() => Fail::new(35, "TLS connect error: the server closed the connection in the handshake"),
        K::UnexpectedEof => Fail::new(52, "Empty reply from server"),
        _ => Fail::new(56, format!("Recv failure: {e}")),
    }
}

/// A failure while the body was read, after `received` bytes of it reached stdout. `length` is
/// the answer's Content-Length, if it had one.
pub fn in_body(e: io::Error, to: &Target, received: u64, length: Option<u64>) -> Fail {
    // (the body reader hands ureq's own errors through io; take them back out)
    match ureq::Error::from(e) {
        ureq::Error::Timeout(t) => timed_out(t, to, received, length),
        ureq::Error::Io(io) => match io.kind() {
            io::ErrorKind::UnexpectedEof => match length {
                Some(n) if n > received => Fail::new(18, format!("transfer closed with {} bytes remaining to read", n - received)),
                _ => Fail::new(18, "transfer closed with outstanding read data remaining"),
            },
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => timed_out(Timeout::RecvBody, to, received, length),
            _ => match rustls_inside(&io) {
                Some(t) => Fail::new(56, format!("Recv failure: {t}")),
                None => Fail::new(56, format!("Recv failure: {io}")),
            },
        },
        other => Fail::new(56, format!("Recv failure: {other}")),
    }
}

/// stdout refused a write (the core closed its end, or the pipe broke).
pub fn write_failed() -> Fail {
    Fail::new(23, "Failure writing output to destination")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to() -> Target<'static> {
        Target { host: "example.org", port: 443, elapsed: Duration::from_millis(1234) }
    }

    fn code(e: ureq::Error) -> i32 {
        before_answer(e, &to()).code
    }

    fn io(kind: io::ErrorKind) -> ureq::Error {
        ureq::Error::Io(io::Error::from(kind))
    }

    fn tls_io(e: rustls::Error) -> ureq::Error {
        // rustls's complete_io hands a handshake failure through io as InvalidData
        ureq::Error::Io(io::Error::new(io::ErrorKind::InvalidData, e))
    }

    #[test]
    fn the_line_is_curls_and_one_line() {
        let f = Fail::new(22, "The requested URL returned error: 404");
        assert_eq!(f.to_string(), "curl: (22) The requested URL returned error: 404");
        assert_eq!(Fail::new(56, "a\nb\r\n  c").to_string(), "curl: (56) a b c");
    }

    #[test]
    fn resolving_is_6() {
        assert_eq!(code(ureq::Error::HostNotFound), 6);
        let gai = io::Error::other("failed to lookup address information: nodename nor servname provided, or not known");
        let f = before_answer(ureq::Error::Io(gai), &to());
        assert_eq!(f, Fail::new(6, "Could not resolve host: example.org"));
    }

    #[test]
    fn connecting_is_7() {
        use io::ErrorKind as K;
        for kind in [K::ConnectionRefused, K::HostUnreachable, K::NetworkUnreachable, K::NetworkDown, K::AddrNotAvailable, K::PermissionDenied] {
            let f = before_answer(io(kind), &to());
            assert_eq!(f.code, 7, "{kind:?}");
            assert!(f.reason.starts_with("Failed to connect to example.org port 443 after 1234 ms: "), "{}", f.reason);
        }
    }

    #[test]
    fn timeouts_are_28() {
        for t in [Timeout::Resolve, Timeout::Connect, Timeout::RecvResponse, Timeout::PerRead, Timeout::Global] {
            assert_eq!(code(ureq::Error::Timeout(t)), 28, "{t:?}");
        }
        assert_eq!(code(io(io::ErrorKind::TimedOut)), 28);
        // a timeout in the body, handed through io by the body reader
        let wrapped = ureq::Error::Timeout(Timeout::RecvBody).into_io();
        assert_eq!(in_body(wrapped, &to(), 10, None).code, 28);
        assert_eq!(in_body(io::Error::from(io::ErrorKind::TimedOut), &to(), 10, None).code, 28);
        // curl's words: with the answer's length when it said one
        let words = |length| in_body(io::Error::from(io::ErrorKind::TimedOut), &to(), 10, length).reason;
        assert_eq!(words(Some(100)), "Operation timed out after 1234 milliseconds with 10 out of 100 bytes received");
        assert_eq!(words(None), "Operation timed out after 1234 milliseconds with 10 bytes received");
    }

    #[test]
    fn a_refused_certificate_is_60_and_another_tls_failure_35() {
        use rustls::CertificateError as C;
        for c in [C::UnknownIssuer, C::Expired, C::NotValidYet, C::NotValidForName, C::BadSignature, C::Revoked, C::BadEncoding] {
            let f = before_answer(tls_io(rustls::Error::InvalidCertificate(c.clone())), &to());
            assert_eq!(f.code, 60, "{c:?}");
        }
        let f = before_answer(tls_io(rustls::Error::InvalidCertificate(C::NotValidForName)), &to());
        assert_eq!(f.reason, "SSL: no alternative certificate subject name matches target host name 'example.org'");
        let f = before_answer(tls_io(rustls::Error::InvalidCertificate(C::UnknownIssuer)), &to());
        assert_eq!(f.reason, "SSL certificate problem: unable to get local issuer certificate");
        assert_eq!(code(tls_io(rustls::Error::AlertReceived(rustls::AlertDescription::HandshakeFailure))), 35);
        assert_eq!(code(ureq::Error::Rustls(rustls::Error::HandshakeNotComplete)), 35);
        assert_eq!(code(ureq::Error::Tls("Rustls invalid dns name error")), 35);
        // the peer closing in the handshake (rustls: a bare UnexpectedEof)
        assert_eq!(code(io(io::ErrorKind::UnexpectedEof)), 35);
    }

    #[test]
    fn receiving_is_56_and_an_empty_reply_52() {
        assert_eq!(code(io(io::ErrorKind::ConnectionReset)), 56);
        assert_eq!(code(io(io::ErrorKind::BrokenPipe)), 56);
        // ureq's words when the peer closes before the answer's head
        let gone = ureq::Error::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "Peer disconnected"));
        assert_eq!(before_answer(gone, &to()), Fail::new(52, "Empty reply from server"));
        assert_eq!(code(ureq::Error::BadUri("x".into())), 3);
    }

    #[test]
    fn a_short_body_is_18_and_other_body_failures_56() {
        let gone = || io::Error::new(io::ErrorKind::UnexpectedEof, "Peer disconnected");
        assert_eq!(in_body(gone(), &to(), 40, Some(100)), Fail::new(18, "transfer closed with 60 bytes remaining to read"));
        assert_eq!(in_body(gone(), &to(), 40, None), Fail::new(18, "transfer closed with outstanding read data remaining"));
        assert_eq!(in_body(io::Error::from(io::ErrorKind::ConnectionReset), &to(), 40, None).code, 56);
        let tls_mid_body = io::Error::new(io::ErrorKind::InvalidData, rustls::Error::DecryptError);
        assert_eq!(in_body(tls_mid_body, &to(), 40, None).code, 56);
        assert_eq!(write_failed().code, 23);
    }
}
