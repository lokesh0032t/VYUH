//! Development PKI generation.
//!
//! Generates a self-signed CA and issues a controller (server) certificate
//! and an agent (client) certificate from it, so an operator can stand up a
//! lab with mutual TLS in one command. The agent's stable identity is encoded
//! in the certificate Common Name.
//!
//! This is a convenience for lab/test use. Production deployments are expected
//! to use an operator-managed CA; that path consumes the same PEM inputs via
//! [`crate::tls`].

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose,
};
use thiserror::Error;
use vyuh_core::AgentId;

#[derive(Debug, Error)]
pub enum PkiError {
    #[error("certificate generation failed: {0}")]
    Gen(String),
}

/// PEM-encoded artifacts of a generated development PKI.
pub struct DevPki {
    pub ca_cert_pem: String,
    /// The CA private key. Keep it secret; it is what lets the operator issue
    /// further agent identities later via [`issue_agent_cert`].
    pub ca_key_pem: String,
    pub controller_cert_pem: String,
    pub controller_key_pem: String,
    pub agent_cert_pem: String,
    pub agent_key_pem: String,
    /// The identity embedded in the agent certificate.
    pub agent_id: AgentId,
}

/// A freshly issued agent identity signed by an existing CA.
pub struct IssuedAgent {
    pub agent_id: AgentId,
    pub cert_pem: String,
    pub key_pem: String,
}

/// Issue a new agent certificate signed by an existing CA, given the CA's
/// certificate and private key in PEM. This is the core of dynamic agent
/// generation: each generated agent gets a distinct identity (a fresh
/// [`AgentId`] in the certificate Common Name) that the controller already
/// trusts, because it is signed by the same CA.
pub fn issue_agent_cert(ca_cert_pem: &str, ca_key_pem: &str) -> Result<IssuedAgent, PkiError> {
    let ca_key = KeyPair::from_pem(ca_key_pem).map_err(|e| PkiError::Gen(e.to_string()))?;
    let ca_params = CertificateParams::from_ca_cert_pem(ca_cert_pem)
        .map_err(|e| PkiError::Gen(e.to_string()))?;
    let ca_cert = ca_params
        .self_signed(&ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    let agent_id = AgentId::new();
    let agent_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
    let mut agent_params =
        CertificateParams::new(Vec::<String>::new()).map_err(|e| PkiError::Gen(e.to_string()))?;
    agent_params
        .distinguished_name
        .push(DnType::CommonName, agent_id.to_string());
    agent_params.use_authority_key_identifier_extension = true;
    agent_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    agent_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
    let agent_cert = agent_params
        .signed_by(&agent_key, &ca_cert, &ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    Ok(IssuedAgent {
        agent_id,
        cert_pem: agent_cert.pem(),
        key_pem: agent_key.serialize_pem(),
    })
}

/// Issue an operator client certificate signed by an existing CA. The operator
/// team server uses the certificate Common Name (`name`) as the operator's
/// identity, so `vyuh ctl` and the TUI can authenticate against a controller
/// whose CA they share. Same CA inputs as [`issue_agent_cert`].
pub fn issue_operator_cert(
    ca_cert_pem: &str,
    ca_key_pem: &str,
    name: &str,
) -> Result<DevOperator, PkiError> {
    let ca_key = KeyPair::from_pem(ca_key_pem).map_err(|e| PkiError::Gen(e.to_string()))?;
    let ca_params = CertificateParams::from_ca_cert_pem(ca_cert_pem)
        .map_err(|e| PkiError::Gen(e.to_string()))?;
    let ca_cert = ca_params
        .self_signed(&ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    let op_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
    let mut op_params =
        CertificateParams::new(Vec::<String>::new()).map_err(|e| PkiError::Gen(e.to_string()))?;
    op_params.distinguished_name.push(DnType::CommonName, name);
    op_params.use_authority_key_identifier_extension = true;
    op_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    op_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
    let op_cert = op_params
        .signed_by(&op_key, &ca_cert, &ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    Ok(DevOperator {
        name: name.to_string(),
        cert_pem: op_cert.pem(),
        key_pem: op_key.serialize_pem(),
    })
}

/// Generate a CA plus one controller and one agent certificate.
///
/// `server_sans` are the subject-alternative names the controller cert should
/// be valid for (hostnames/IPs the agent will connect to), e.g.
/// `["localhost", "127.0.0.1"]`.
pub fn generate_dev_pki(server_sans: &[String]) -> Result<DevPki, PkiError> {
    // --- CA ---
    let ca_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
    let mut ca_params =
        CertificateParams::new(Vec::<String>::new()).map_err(|e| PkiError::Gen(e.to_string()))?;
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "Vyuh Development CA");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
    ca_params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    let ca_cert = ca_params
        .self_signed(&ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    // --- Controller (server) ---
    let ctrl_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
    let mut ctrl_params = CertificateParams::new(server_sans.to_vec())
        .map_err(|e| PkiError::Gen(e.to_string()))?;
    ctrl_params
        .distinguished_name
        .push(DnType::CommonName, "vyuh-controller");
    ctrl_params.use_authority_key_identifier_extension = true;
    ctrl_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    ctrl_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let ctrl_cert = ctrl_params
        .signed_by(&ctrl_key, &ca_cert, &ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    // --- Agent (client) ---
    let agent_id = AgentId::new();
    let agent_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
    let mut agent_params =
        CertificateParams::new(Vec::<String>::new()).map_err(|e| PkiError::Gen(e.to_string()))?;
    agent_params
        .distinguished_name
        .push(DnType::CommonName, agent_id.to_string());
    agent_params.use_authority_key_identifier_extension = true;
    agent_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    agent_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
    let agent_cert = agent_params
        .signed_by(&agent_key, &ca_cert, &ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    Ok(DevPki {
        ca_cert_pem: ca_cert.pem(),
        ca_key_pem: ca_key.serialize_pem(),
        controller_cert_pem: ctrl_cert.pem(),
        controller_key_pem: ctrl_key.serialize_pem(),
        agent_cert_pem: agent_cert.pem(),
        agent_key_pem: agent_key.serialize_pem(),
        agent_id,
    })
}

/// One additional agent identity issued under the same CA.
pub struct DevAgent {
    pub agent_id: AgentId,
    pub cert_pem: String,
    pub key_pem: String,
}

/// One operator identity issued under the same CA, for the operator team
/// server. The `name` becomes the certificate Common Name and the operator's
/// display identity.
pub struct DevOperator {
    pub name: String,
    pub cert_pem: String,
    pub key_pem: String,
}

/// A development PKI with a CA, a controller cert, `n` agent certs, and `m`
/// operator certs — for labs/tests that need multiple distinct agents (e.g.
/// agent-to-agent chaining) or operators (team server). All are signed by the
/// one CA the controller trusts.
pub struct DevPkiMulti {
    pub ca_cert_pem: String,
    pub controller_cert_pem: String,
    pub controller_key_pem: String,
    pub agents: Vec<DevAgent>,
    pub operators: Vec<DevOperator>,
}

/// Generate a CA, a controller cert, `n_agents` distinct agent certs, and
/// `n_operators` operator certs (named `operator-1`, `operator-2`, ...).
pub fn generate_dev_pki_multi(
    server_sans: &[String],
    n_agents: usize,
    n_operators: usize,
) -> Result<DevPkiMulti, PkiError> {
    let ca_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
    let mut ca_params =
        CertificateParams::new(Vec::<String>::new()).map_err(|e| PkiError::Gen(e.to_string()))?;
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "Vyuh Development CA");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
    ca_params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    let ca_cert = ca_params
        .self_signed(&ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    let ctrl_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
    let mut ctrl_params = CertificateParams::new(server_sans.to_vec())
        .map_err(|e| PkiError::Gen(e.to_string()))?;
    ctrl_params
        .distinguished_name
        .push(DnType::CommonName, "vyuh-controller");
    ctrl_params.use_authority_key_identifier_extension = true;
    ctrl_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    ctrl_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let ctrl_cert = ctrl_params
        .signed_by(&ctrl_key, &ca_cert, &ca_key)
        .map_err(|e| PkiError::Gen(e.to_string()))?;

    let mut agents = Vec::with_capacity(n_agents);
    for _ in 0..n_agents {
        let agent_id = AgentId::new();
        let agent_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
        let mut agent_params = CertificateParams::new(Vec::<String>::new())
            .map_err(|e| PkiError::Gen(e.to_string()))?;
        agent_params
            .distinguished_name
            .push(DnType::CommonName, agent_id.to_string());
        agent_params.use_authority_key_identifier_extension = true;
        agent_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        agent_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let agent_cert = agent_params
            .signed_by(&agent_key, &ca_cert, &ca_key)
            .map_err(|e| PkiError::Gen(e.to_string()))?;
        agents.push(DevAgent {
            agent_id,
            cert_pem: agent_cert.pem(),
            key_pem: agent_key.serialize_pem(),
        });
    }

    let mut operators = Vec::with_capacity(n_operators);
    for i in 0..n_operators {
        let name = format!("operator-{}", i + 1);
        let op_key = KeyPair::generate().map_err(|e| PkiError::Gen(e.to_string()))?;
        let mut op_params = CertificateParams::new(Vec::<String>::new())
            .map_err(|e| PkiError::Gen(e.to_string()))?;
        op_params
            .distinguished_name
            .push(DnType::CommonName, name.clone());
        op_params.use_authority_key_identifier_extension = true;
        op_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        op_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let op_cert = op_params
            .signed_by(&op_key, &ca_cert, &ca_key)
            .map_err(|e| PkiError::Gen(e.to_string()))?;
        operators.push(DevOperator {
            name,
            cert_pem: op_cert.pem(),
            key_pem: op_key.serialize_pem(),
        });
    }

    Ok(DevPkiMulti {
        ca_cert_pem: ca_cert.pem(),
        controller_cert_pem: ctrl_cert.pem(),
        controller_key_pem: ctrl_key.serialize_pem(),
        agents,
        operators,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_parseable_pki() {
        let pki = generate_dev_pki(&["localhost".to_string()]).unwrap();
        // Each artifact should parse back through the tls loaders.
        crate::tls::load_certs(pki.ca_cert_pem.as_bytes()).unwrap();
        crate::tls::load_certs(pki.controller_cert_pem.as_bytes()).unwrap();
        crate::tls::load_key(pki.controller_key_pem.as_bytes()).unwrap();
        crate::tls::load_certs(pki.agent_cert_pem.as_bytes()).unwrap();
        crate::tls::load_key(pki.agent_key_pem.as_bytes()).unwrap();
    }
}
