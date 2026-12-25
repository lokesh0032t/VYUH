//! Mutually-authenticated TLS configuration.
//!
//! Both directions authenticate with X.509 certificates issued by a shared
//! CA:
//! * The **controller** presents a server certificate and *requires* a valid
//!   client certificate from the agent (`WebPkiClientVerifier`).
//! * The **agent** verifies the controller's server certificate against the
//!   CA and presents its own client certificate.
//!
//! This is the mutual-authentication requirement from the security design.
//! Identity binding (matching the certificate to a known `AgentId`) is done
//! one layer up, in the controller, after the TLS handshake.

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ClientConfig, RootCertStore, ServerConfig};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TlsError {
    #[error("failed to parse PEM: {0}")]
    Pem(String),
    #[error("no private key found in PEM input")]
    NoKey,
    #[error("no certificates found in PEM input")]
    NoCerts,
    #[error("invalid certificate for trust store: {0}")]
    TrustStore(String),
    #[error("rustls configuration error: {0}")]
    Rustls(String),
}

/// Parse one or more certificates from PEM bytes.
pub fn load_certs(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, TlsError> {
    let mut rd = std::io::BufReader::new(pem);
    let certs = rustls_pemfile::certs(&mut rd)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| TlsError::Pem(e.to_string()))?;
    if certs.is_empty() {
        return Err(TlsError::NoCerts);
    }
    Ok(certs)
}

/// Parse a single private key (PKCS#8, PKCS#1, or SEC1) from PEM bytes.
pub fn load_key(pem: &[u8]) -> Result<PrivateKeyDer<'static>, TlsError> {
    let mut rd = std::io::BufReader::new(pem);
    let key = rustls_pemfile::private_key(&mut rd).map_err(|e| TlsError::Pem(e.to_string()))?;
    key.ok_or(TlsError::NoKey)
}

fn root_store(ca_pem: &[u8]) -> Result<RootCertStore, TlsError> {
    let mut roots = RootCertStore::empty();
    for cert in load_certs(ca_pem)? {
        roots
            .add(cert)
            .map_err(|e| TlsError::TrustStore(e.to_string()))?;
    }
    Ok(roots)
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    // The `ring` provider is used deliberately; the deprecation note concerns
    // post-quantum algorithms, which are out of scope for this transport.
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Build a controller (server) TLS config that requires client certificates
/// issued by `ca_pem`.
pub fn server_config(
    ca_pem: &[u8],
    cert_pem: &[u8],
    key_pem: &[u8],
) -> Result<Arc<ServerConfig>, TlsError> {
    let roots = Arc::new(root_store(ca_pem)?);
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(roots, provider())
        .build()
        .map_err(|e| TlsError::Rustls(e.to_string()))?;

    let certs = load_certs(cert_pem)?;
    let key = load_key(key_pem)?;

    let cfg = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| TlsError::Rustls(e.to_string()))?
        .with_client_cert_verifier(verifier)
        .with_single_cert(certs, key)
        .map_err(|e| TlsError::Rustls(e.to_string()))?;
    Ok(Arc::new(cfg))
}

/// Build an agent (client) TLS config that verifies the controller against
/// `ca_pem` and presents the agent's own client certificate.
pub fn client_config(
    ca_pem: &[u8],
    cert_pem: &[u8],
    key_pem: &[u8],
) -> Result<Arc<ClientConfig>, TlsError> {
    let roots = root_store(ca_pem)?;
    let certs = load_certs(cert_pem)?;
    let key = load_key(key_pem)?;

    let cfg = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| TlsError::Rustls(e.to_string()))?
        .with_root_certificates(roots)
        .with_client_auth_cert(certs, key)
        .map_err(|e| TlsError::Rustls(e.to_string()))?;
    Ok(Arc::new(cfg))
}
