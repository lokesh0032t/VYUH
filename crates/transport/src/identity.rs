//! Peer identity extraction from TLS certificates.
//!
//! Mutual TLS proves that a peer holds a certificate issued by the trusted CA.
//! To bind that to a *specific* agent identity, the controller compares the
//! Common Name (CN) of the peer's leaf certificate against the `AgentId` the
//! agent asserts in its `Hello`. This module parses the CN out of the leaf
//! certificate.

use rustls::pki_types::CertificateDer;
use x509_parser::prelude::*;

/// Extract the Common Name from the leaf (first) certificate in a peer chain.
///
/// Returns `None` if the chain is empty, the certificate cannot be parsed, or
/// it carries no CN attribute.
pub fn leaf_common_name(chain: &[CertificateDer<'_>]) -> Option<String> {
    let leaf = chain.first()?;
    let (_, cert) = X509Certificate::from_der(leaf.as_ref()).ok()?;
    let cn = cert
        .subject()
        .iter_common_name()
        .next()
        .and_then(|attr| attr.as_str().ok())
        .map(|s| s.to_string());
    cn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pki::generate_dev_pki;

    #[test]
    fn extracts_agent_id_cn_from_generated_cert() {
        let pki = generate_dev_pki(&["localhost".to_string()]).unwrap();
        let certs = crate::tls::load_certs(pki.agent_cert_pem.as_bytes()).unwrap();
        let cn = leaf_common_name(&certs).expect("cn present");
        // The dev PKI puts the AgentId in the agent cert CN.
        assert_eq!(cn, pki.agent_id.to_string());
    }

    #[test]
    fn empty_chain_yields_none() {
        assert!(leaf_common_name(&[]).is_none());
    }
}
