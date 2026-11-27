//! A local https server for the tests, with a certificate for localhost from a test CA made for
//! these tests only (testdata/: the CA's key was never kept), and the same over plain http. Each
//! connection gets one canned answer, as raw bytes, so a test can send a short body or a head that
//! is not HTTP; then the server closes.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use rustls::{ServerConfig, ServerConnection, StreamOwned};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use ureq::tls::{Certificate, RootCerts};

pub const TEST_CA: &str = include_str!("testdata/ca.pem");
const LOCALHOST_CERT: &str = include_str!("testdata/localhost.pem");
const LOCALHOST_KEY: &str = include_str!("testdata/localhost.key");

/// A store with only the test CA in it.
pub fn test_roots() -> RootCerts {
    RootCerts::new_with_certs(&[Certificate::from_pem(TEST_CA.as_bytes()).unwrap()])
}

pub struct Server {
    pub port: u16,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// The requests the server read, in order: each one's head, and the upload its Content-Length
    /// stated.
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

/// Serves `answer(path)` to every request, on a port of its own, until the test ends.
pub fn serve(answer: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Server {
    start(true, move |_, path| answer(path))
}

/// The same, for answers that name the server's own port.
pub fn serve_at(answer: impl Fn(u16, &str) -> Vec<u8> + Send + Sync + 'static) -> Server {
    start(true, answer)
}

/// The same over plain http.
pub fn serve_plain_at(answer: impl Fn(u16, &str) -> Vec<u8> + Send + Sync + 'static) -> Server {
    start(false, answer)
}

/// Reads one request (its head, and the upload its Content-Length states), keeps it in `seen`
/// and writes the answer. False when the client left first.
fn exchange(stream: &mut (impl Read + Write), port: u16, answer: &dyn Fn(u16, &str) -> Vec<u8>, seen: &Mutex<Vec<String>>) -> bool {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            // (a client that refused the certificate, or left)
            _ => return false,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let stated = head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case("content-length"))).map_or(0, |(_, v)| v.trim().parse().unwrap_or(0));
    let mut upload = vec![0u8; stated];
    if stream.read_exact(&mut upload).is_err() {
        return false;
    }
    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
    seen.lock().unwrap().push(format!("{head}{}", String::from_utf8_lossy(&upload)));
    let _ = stream.write_all(&answer(port, &path));
    let _ = stream.flush();
    true
}

/// The server side of the test certificate for localhost.
pub fn tls_config() -> Arc<ServerConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let certs = vec![CertificateDer::from_pem_slice(LOCALHOST_CERT.as_bytes()).unwrap()];
    let key = PrivateKeyDer::from_pem_slice(LOCALHOST_KEY.as_bytes()).unwrap();
    Arc::new(ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(certs, key).unwrap())
}

fn start(tls: bool, answer: impl Fn(u16, &str) -> Vec<u8> + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = tls_config();
    let answer = Arc::new(answer);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    std::thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let (config, answer, seen) = (config.clone(), answer.clone(), seen.clone());
            std::thread::spawn(move || {
                if !tls {
                    // (the end of the thread closes the connection: the end of a body with no length)
                    let mut tcp = tcp;
                    exchange(&mut tcp, port, &*answer, &seen);
                    return;
                }
                let Ok(conn) = ServerConnection::new(config) else { return };
                let mut tls = StreamOwned::new(conn, tcp);
                if exchange(&mut tls, port, &*answer, &seen) {
                    tls.conn.send_close_notify();
                    let _ = tls.conn.complete_io(&mut tls.sock);
                }
            });
        }
    });
    Server { port, requests }
}
