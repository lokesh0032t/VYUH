# Vyuh Security Model & Threat Model

Vyuh is **authorized-use security infrastructure**. This document states the
security properties the framework aims to provide, what it deliberately does
**not** do, the current threat model, and the gaps that are not yet closed
(tracked in `DEVELOPMENT_STATUS.md`).

## Intended use and non-goals

Vyuh is for operators conducting **authorized** penetration tests, internal VAPT,
and controlled red-team assessments. Every agent, tunnel, and route is chosen
explicitly by the operator.

Vyuh **does not and will not** implement:

- covert persistence or auto-start;
- AV/EDR evasion or security-tool bypass;
- process injection;
- credential theft;
- unauthorized or hidden deployment / remote access.

These exclusions are design constraints, not configuration options.

## Security properties

### Implemented and verified

| Property | Mechanism | Evidence |
|----------|-----------|----------|
| Mutual authentication | TLS with client+server certs issued by a shared CA (`rustls` `WebPkiClientVerifier`) | `TEST_RESULTS.md`: a cert from a foreign CA is rejected at handshake (`BadSignature`) |
| Confidentiality & integrity in transit | TLS 1.2/1.3 | rustls defaults |
| Bounded memory from peers | 16 MiB frame cap; configurable `max_agents` | `codec` tests; registry limit test |
| In-session reorder/replay detection | Per-connection monotonic frame sequence | `conn` test; `transport` sequence check |
| Secret-at-rest hygiene (dev PKI) | Private keys written `0600` on Unix | `gen-pki` sets mode |
| Protocol version gating | Major-version mismatch rejected before app data | `version` tests; `admit` logic |
| Agent identity ⇄ certificate binding | Controller parses the leaf client-cert CN and rejects (`CertificateMismatch`) unless it equals the `AgentId` asserted in `Hello` | `transport::identity` unit tests; e2e `agent_claiming_wrong_id_is_rejected` |
| Cryptographic session nonce | `Hello.nonce` is filled from the `ring` system CSPRNG | `vyuh-agent` uses `ring::rand::SystemRandom` |

### Designed, not yet implemented (gaps)

These are **known gaps**. Do not rely on them yet.

| Gap | Current state | Plan |
|-----|---------------|------|
| **Secure enrollment** | Dev PKI issues agent certs locally; there is no enrollment/attestation flow. | Design an operator-driven enrollment that mints per-agent identities. |
| **Nonce not yet used in a challenge** | The nonce is now a CSPRNG value, but it is carried for future use; replay protection still rests on TLS, not on an explicit challenge-response. | Incorporate the nonce into a challenge once enrollment is designed. |
| **Audit logging** | Events are modeled (`vyuh-monitoring::Event`) but not yet persisted to a durable, tamper-evident audit log. | Append-only audit sink on the controller. |
| **Secret redaction in logs** | Tracing output is developer-oriented; no explicit redaction pass yet. | Redaction layer before any secret-bearing field is logged. |
| **Duplicate-session handling** | `DuplicateSession` reason exists but the controller currently replaces an existing record for the same `AgentId` rather than enforcing a policy. | Define and enforce a reconnection policy. |

## Threat model

Scope: the controller, the agent, the control protocol, the TUI, local network
configuration, and session management.

### Controller
- **Threats:** unauthenticated connection attempts; resource exhaustion
  (connection floods, oversized frames); a compromised/rogue agent certificate.
- **Mitigations now:** mutual TLS; leaf-cert CN bound to the claimed `AgentId`;
  `max_agents` limit; 16 MiB frame cap; per-connection tasks isolate failures.
- **Residual:** no rate limiting / per-source connection throttling on accept yet.

### Agent
- **Threats:** connecting to an impostor controller; credential exposure on the
  host.
- **Mitigations now:** the agent verifies the controller certificate against the
  CA and checks the server name. Keys are expected to be stored with restrictive
  permissions.
- **Residual:** the agent trusts its configured controller address; no pinning
  beyond the CA.

### Protocol
- **Threats:** replay, reordering, injection, version-downgrade.
- **Mitigations now:** TLS integrity; per-connection sequence numbers; explicit
  version gating (no silent downgrade across majors).
- **Residual:** nonce is cryptographic (CSPRNG) but not yet used in a challenge-response.

### TUI
- **Threats:** rendering untrusted agent-reported strings (hostnames, labels).
- **Mitigations now:** the TUI only renders; it performs no transport or shell
  actions. Agent-supplied strings are displayed as plain cells.
- **Residual:** no explicit length/charset clamping on displayed metadata yet.

### Local network configuration (routing/TUN)
- **Threats:** installing routes that hijack unintended traffic; leaving routes
  or interfaces behind after shutdown; operating without privileges.
- **Mitigations now:** route *installation* is not implemented yet, so no OS
  state is changed. CIDR conflict detection logic exists and is tested. A
  privilege probe (`vyuh-tun::can_create_tun`) gives a clear diagnostic.
- **Design commitment:** routes will never be reported active merely because
  configured; application-configured vs OS-installed vs verified-reachable are
  distinct states. Cleanup on shutdown is a hard requirement before the feature
  ships.

### Session management
- **Threats:** stale sessions masquerading as live; unbounded session growth.
- **Mitigations now:** heartbeat-based stale detection; disconnected records are
  retained for operator visibility, not silently purged.

## Reporting

This is pre-release software with documented gaps. Security-relevant issues
should be tracked against the gap table above until a disclosure process is
established.
