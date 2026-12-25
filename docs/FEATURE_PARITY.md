# Vyuh — Feature parity & gap plan (vs ligolo-ng and ligolo-mp)

_Goal: Vyuh should cover the operator-facing capabilities of **both** ligolo-ng
and ligolo-mp, and add features that address the pain points of both — while
staying inside Vyuh's spec (authorized pentest/VAPT/red-team use only; **no
stealth, persistence, process injection, credential theft, or AV/EDR evasion**)._

Sources: ligolo-ng README (nicocha30/ligolo-ng), ligolo-mp README
(ttpreport/ligolo-mp), and standard documented command sets. Status reflects
Vyuh as of 2026-12-24 (58 tests passing).

Legend: ✅ done & tested · 🟡 partial/in progress · ⛔ not started · 🚫 deliberately
out of scope (ethics/spec).

## Parity matrix

| Capability | ligolo-ng | ligolo-mp | Vyuh now | Gap / action |
|---|---|---|---|---|
| TUN routed connectivity (userland stack) | ✅ (gVisor) | ✅ | ✅ (smoltcp, TCP) | Add UDP + ICMP termination |
| SOCKS5 proxy pivot | via TUN | ✅ | ✅ | At parity |
| HTTP proxy | ⛔ | ✅ | ⛔ | Add HTTP CONNECT proxy connector |
| Multiple concurrent tunnels | ✅ | ✅ (unlimited) | ✅ (stream mux) | At parity |
| Reverse TLS + bind agent connect | ✅ | ✅ | 🟡 (reverse mTLS) | Add bind/listen mode |
| mutual TLS (mTLS) | 🟡 (was TODO) | ✅ | ✅ (enforced, CN-bound) | **Ahead** of ng |
| Automatic OS route management | ✅ (multi-OS) | ✅ (auto-restore) | ✅ (netlink, Linux) | Add Windows/macOS/BSD route backends |
| Listeners / redirectors (port fwd both ways) | ✅ | ✅ (independent) | ⛔ | **Build listener/redirector subsystem** |
| Agent-to-agent chaining (double pivot) | ✅ | ✅ | ⛔ | **Add relay-through-agent** |
| UDP | ✅ | ✅ | 🟡 (scaffolded) | Finish UDP termination + SOCKS5 UDP ASSOCIATE |
| ICMP (echo) | ✅ | — | ⛔ | Add ICMP echo relay |
| Multi-operator / team server | web UI | ✅ (client-server) | ⛔ | **Add multi-operator server + auth** |
| Dynamic agent generation | — | ✅ (+ obfuscation) | ⛔ | Add agent build (config/cert embed). Obfuscation 🚫 |
| Certificate / PKI management | ✅ (Let's Encrypt) | ✅ (simplified) | 🟡 (dev PKI, gen-pki) | Add secure enrollment + cert lifecycle |
| Config file (save tunnels/proxy) | ✅ | ✅ | 🟡 (TOML config) | Add session/profile save & restore |
| Daemon / service mode | ✅ | ✅ | ⛔ | Add headless controller daemon |
| Auto-bind (open tunnel on agent connect) | ✅ | ✅ | 🟡 (CLI --auto-*) | Add per-agent auto-rules |
| WebSocket transport | ✅ | — | ⛔ | Optional: WS transport for restrictive egress |
| Remote agent kill | ✅ | ✅ | ⛔ | Add operator-issued agent terminate |
| Terminal GUI dashboard | — | ✅ | ✅ (new dashboard) | At parity (topology/detail/tables) |
| Cross-platform agents | ✅ (multi-OS) | ✅ (incl. Win7+) | 🟡 (Linux) | Build Windows + macOS/BSD agents |
| No admin/root on agent | ✅ | ✅ | ✅ | At parity |
| Agent obfuscation / evasion | — | ✅ | 🚫 | **Excluded by spec** (see note) |
| Persistence / autostart on target | — | wiki | 🚫 | **Excluded by spec** |

## Features beyond both (Vyuh's differentiators)

These address real pain points neither tool solves well, and are already in the
spec:

1. **Honest reachability model.** Vyuh separates _configured_ → _OS-installed_ →
   _verified-reachable_ routes and never reports a route "working" because it was
   configured. ng/mp show configured state as if it were live. (Designed; route
   manager already enforces the distinction.)
2. **Tunnel-explanation panel.** Plain-language "what this tunnel does, how
   traffic flows, is it verified" per tunnel — nothing equivalent in either tool.
3. **Live topology + agent-scoped detail** in the TUI, with real interface
   enumeration and per-tunnel byte/throughput stats.
4. **Memory-safe Rust** single static binary (both competitors are Go); fewer
   footguns in the packet path, easy cross-compilation.
5. **Secure enrollment + audit logging + log redaction** (planned) — operator
   accountability that fits team use and engagements with reporting requirements.
6. **Restrained, accessible dark theme** (light/dark, monochrome fallback) vs
   default terminal colors.

## Note on excluded features (ethics / spec)

ligolo-mp's **agent obfuscation** and any **persistence/autostart** are
deliberately **not** implemented. Vyuh is authorized-use infrastructure; evasion
and persistence are explicitly forbidden by its spec. This is a principled
difference, not a capability gap — Vyuh competes on operator experience,
honesty, and safety, not on hiding from defenders.

## Proposed build order (to reach "both + more")

Prioritized by operator value and dependency order:

1. **Finish UDP** termination + SOCKS5 UDP ASSOCIATE (in progress). _(parity)_
2. **Listeners / redirectors** — bidirectional port forwarding + independent
   listeners. High operator value; neither pivot type covers it today. _(parity)_
3. **Agent-to-agent chaining** (double pivot) — route through one agent to reach
   another. Core pivoting capability. _(parity)_
4. **Multi-operator server** — multiple concurrent operators against one
   controller, with per-operator identity (ties into secure enrollment + audit).
   _(mp parity + Vyuh audit differentiator)_
5. **Dynamic agent generation** — build an agent binary with embedded
   controller address + enrollment cert (NO obfuscation). _(mp parity, scoped)_
6. **Tunnel-explanation panel + honest reachability UI** — Vyuh differentiators,
   now that the dashboard exists.
7. **Windows agent** (then macOS/BSD) + per-OS route backends. _(parity)_
8. **HTTP proxy, remote agent kill, daemon mode, session profiles, auto-rules,
   WebSocket transport** — breadth to fully match both. _(parity)_
9. **Monitoring (throughput/latency) + reporting/export** — engagement value.

Items 1–3 are pure pivoting capability and should land first; 4–5 unlock the
"multiplayer" story; 6 is the standout differentiator; 7–9 are breadth.
