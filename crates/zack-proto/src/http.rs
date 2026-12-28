//! The one way to build an HTTP client. On its own reqwest would panic without a process-wide crypto
//! provider, and trust whatever the computer trusts. This brings both along: ring, and the public
//! roots that are built in.
use reqwest::{Client, ClientBuilder};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use std::sync::Arc;

pub fn builder() -> ClientBuilder {
    trusting(None)
}
/// Trusts this root in PEM too.
pub fn trusting(root: Option<&[u8]>) -> ClientBuilder {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if let Some(root) = root {
        let root = CertificateDer::from_pem_slice(root).expect("PEM");
        roots.add(root).expect("a root certificate");
    }
    // What sqlx and every release so far speak too. The other provider needs a C compiler.
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(ring))
        .with_safe_default_protocol_versions()
        .expect("ring speaks TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth();
    // clippy.toml keeps everybody else from calling this.
    #[allow(clippy::disallowed_methods)]
    Client::builder().tls_backend_preconfigured(config)
}
pub fn client() -> Client {
    builder().build().expect("HTTP client")
}
