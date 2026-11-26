//! A local https server for the tests, with a certificate for localhost from a test CA made for
//! these tests only (testdata/: the CA's key was never kept). Each connection gets one canned
//! answer, as raw bytes, so a test can send a short body or a head that is not HTTP; then the
//! server closes.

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
    /// The request heads the server read, in order.
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

/// Serves `answer(path)` to every request, on a port of its own, until the test ends.
pub fn serve(answer: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Server {
    serve_at(move |_, path| answer(path))
}

/// The same, for answers that name the server's own port.
pub fn serve_at(answer: impl Fn(u16, &str) -> Vec<u8> + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let certs = vec![CertificateDer::from_pem_slice(LOCALHOST_CERT.as_bytes()).unwrap()];
    let key = PrivateKeyDer::from_pem_slice(LOCALHOST_KEY.as_bytes()).unwrap();
    let config = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(certs, key).unwrap();
    let config = Arc::new(config);
    let answer = Arc::new(answer);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    std::thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let (config, answer, seen) = (config.clone(), answer.clone(), seen.clone());
            std::thread::spawn(move || {
                let Ok(conn) = ServerConnection::new(config) else { return };
                let mut tls = StreamOwned::new(conn, tcp);
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    match tls.read(&mut byte) {
                        Ok(1) => head.push(byte[0]),
                        // (a client that refused the certificate, or left)
                        _ => return,
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                seen.lock().unwrap().push(head);
                let _ = tls.write_all(&answer(port, &path));
                let _ = tls.flush();
                tls.conn.send_close_notify();
                let _ = tls.conn.complete_io(&mut tls.sock);
            });
        }
    });
    Server { port, requests }
}
