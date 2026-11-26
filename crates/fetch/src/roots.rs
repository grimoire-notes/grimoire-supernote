//! The certificates a server's chain must lead to. On the tablet: the system's own store, one file
//! per certificate with a PEM block in it (and the text of the certificate after it, which the
//! PEM reader passes over). Without it, and on a computer: the webpki roots built in.

use std::path::Path;

use rustls_pki_types::pem::PemObject;
use rustls_pki_types::CertificateDer;
use ureq::tls::{Certificate, RootCerts};

/// Android's certificate stores, newest first: the updatable one (Android 14 and later), then the
/// system image's (every Android, the only one on the tablet's Android 11).
#[cfg(target_os = "android")]
const SYSTEM_STORES: [&str; 2] = ["/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts"];

/// The store to verify servers with.
pub fn load() -> RootCerts {
    #[cfg(target_os = "android")]
    for dir in SYSTEM_STORES {
        let certs = from_dir(Path::new(dir));
        if !certs.is_empty() {
            return RootCerts::new_with_certs(&certs);
        }
    }
    RootCerts::WebPki
}

/// Every certificate in the PEM blocks of a folder's files. A file that cannot be read, or has no
/// block, adds nothing; a folder that is not there gives none.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn from_dir(dir: &Path) -> Vec<Certificate<'static>> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut certs = Vec::new();
    for entry in entries.flatten() {
        // (a store file is a few kB; anything far larger is not one)
        if entry.metadata().map_or(true, |m| !m.is_file() || m.len() > 1 << 20) {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else { continue };
        // (map_while: a malformed block ends that file, never the store)
        for der in CertificateDer::pem_slice_iter(&bytes).map_while(Result::ok) {
            certs.push(Certificate::from_der(der.as_ref()).to_owned());
        }
    }
    certs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::TEST_CA;

    #[test]
    fn a_store_folder_gives_each_files_certificate() {
        let dir = std::env::temp_dir().join(format!("grimoire-fetch-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Android's layout: <subject hash>.0, the PEM block, then the certificate as text
        let android = format!("{TEST_CA}Certificate:\n    Data:\n        Version: 3 (0x2)\n        Signature Algorithm: ecdsa-with-SHA256\nSHA1 Fingerprint=00:11:22\n");
        std::fs::write(dir.join("1a2b3c4d.0"), &android).unwrap();
        std::fs::write(dir.join("1a2b3c4d.1"), TEST_CA).unwrap();
        std::fs::write(dir.join("notes.txt"), "no certificate here\n").unwrap();
        std::fs::write(dir.join("broken.0"), "-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        let certs = from_dir(&dir);
        assert_eq!(certs.len(), 2);
        let want = CertificateDer::from_pem_slice(TEST_CA.as_bytes()).unwrap();
        assert!(certs.iter().all(|c| c.der() == want.as_ref()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(from_dir(&dir).is_empty());
    }

    #[test]
    fn a_computer_uses_the_built_in_roots() {
        #[cfg(not(target_os = "android"))]
        assert!(matches!(load(), RootCerts::WebPki));
    }
}
