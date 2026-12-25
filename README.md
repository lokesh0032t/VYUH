# vyuh
### यत्र मार्गः, तत्र व्यूहः।
*Where there is a path, there is a strategy.*

Vyuh is a network pivoting and tunneling framework written in Rust, for
**authorized** security testing. You run a controller on your own machine and an
agent on a host inside the network you are assessing. The agent connects back
over mutual TLS, and you reach the internal network through it using a SOCKS5
proxy, a port forward, or a routed TUN interface. It covers the same ground as
Ligolo-ng, and adds a multi-operator server, a terminal dashboard and a desktop
app.

> [!IMPORTANT]
> **Authorized use only.** Use Vyuh only on systems you own or have explicit
> written permission to test. By design it has **no** stealth, persistence,
> process injection, credential theft, or AV/EDR evasion, and contributions that
> add them are out of scope. The agent is an ordinary foreground process that
> logs what it does and stops when you stop it.

![VYUH desktop app](desktop/screenshots/desktop-overview.png)

## Contents

- [Features](#features)
- [Install](#install)
- [Quick start on one machine](#quick-start-on-one-machine)
- [Using it across a network](#using-it-across-a-network)
- [User manual](#user-manual)
- [Command reference](#command-reference)
- [Configuration files](#configuration-files)
- [Desktop app](#desktop-app)
- [Building agents for other platforms](#building-agents-for-other-platforms)
- [Architecture](#architecture)
- [Security model](#security-model)
- [Troubleshooting](#troubleshooting)
- [Known limits](#known-limits)
- [Development](#development)
- [License](#license)

## Features

| Feature | How you use it |
|---|---|
| Mutual-TLS control plane, with each agent ID bound to its certificate | always on |
| SOCKS5 proxy through an agent (TCP and UDP ASSOCIATE) | `controller --auto-socks5`, TUI, desktop app |
| Routed TUN interface carrying TCP, UDP and ICMP echo (Linux controller, IPv4) | `controller --auto-tun`, TUI, desktop app |
| Local port forward through an agent | `controller --auto-forward` |
| Reverse listener (a port on the agent, forwarded back to you) | operator API only, see [below](#reverse-listeners-and-agent-chaining) |
| Agent-to-agent chaining (double pivot) | operator API only, see [below](#reverse-listeners-and-agent-chaining) |
| Multi-operator team server with a live event stream | `operator_listen`, `vyuh ctl` |
| Agent bundles: one file with a fresh identity and its certificates | `gen-agent` |
| HTTP CONNECT and SOCKS5 proxies with local egress | `http-proxy`, `socks5` |
| Background (daemon) mode on Linux | `controller --daemon` |
| Terminal dashboard | `tui` |
| Desktop app (Tauri 2 and React) | [`desktop/`](desktop/) |
| Agent for Linux (x86_64, ARM64) and Windows (x86_64) | [`dist/`](dist/) |

## Install

### Option 1: ready-made packages

The packages are in [`dist/`](dist/). Clone the repository or download the file
you need, then check it:

```sh
cd dist && sha256sum -c SHA256SUMS
```

| System | Install |
|---|---|
| Debian, Ubuntu, Kali (x86_64) | `sudo apt install ./vyuh_0.1.0_amd64.deb` |
| Debian, Ubuntu, Kali (ARM64) | `sudo apt install ./vyuh_0.1.0_arm64.deb` |
| Fedora, RHEL (x86_64) | `sudo dnf install ./vyuh-0.1.0-1.x86_64.rpm` |
| Fedora, RHEL (ARM64) | `sudo dnf install ./vyuh-0.1.0-1.aarch64.rpm` |
| Any Linux | `tar xzf vyuh-0.1.0-linux-x86_64.tar.gz` (or `aarch64`) |
| Windows (agent only) | unzip `vyuh-0.1.0-windows-x86_64.zip` |

The Linux packages install two programs: `vyuh`, which does everything, and
`vyuh-agent`, a small agent-only program for the remote host. Check the install
with `vyuh --version`.

### Option 2: build from source

You need Rust 1.90 or newer ([rustup.rs](https://rustup.rs)) and a C compiler
(`sudo apt install build-essential`).

```sh
git clone https://github.com/lokesh0032t/vyuh.git
cd vyuh
cargo build --release
sudo install -m 755 target/release/vyuh target/release/vyuh-agent /usr/local/bin/
```

For the desktop app, see [Desktop app](#desktop-app).

## Quick start on one machine

This runs the controller and an agent on the same machine, so you can see it
working before you use it on a real network.

**1. Create the certificates and sample configuration.**

```sh
vyuh gen-pki --out ./lab
```

**2. Start the controller** with a SOCKS5 proxy that opens when an agent connects.

```sh
vyuh controller --config ./lab/controller.toml --auto-socks5 127.0.0.1:1080
```

**3. Start the agent** in a second terminal.

```sh
vyuh agent --config ./lab/agent.toml
```

The agent prints `registered`, and the controller prints
`auto-socks5: tunnel opened`.

**4. Send traffic through the agent** from a third terminal.

```sh
curl --socks5-hostname 127.0.0.1:1080 http://example.com/
```

**5. See what is connected.**

```sh
vyuh ctl --connect 127.0.0.1:11701 --ca ./lab/ca.pem \
    --cert ./lab/operator.pem --key ./lab/operator.key agents
```

Press `Ctrl+C` in each terminal to stop.

## Using it across a network

In this example the controller machine is `203.0.113.10`, and the agent runs on a
host that can reach the internal network `10.10.0.0/16`.

**1. On the controller,** create the certificates.

```sh
vyuh gen-pki --out ./lab
```

**2. Let agents reach it.** `gen-pki` writes a configuration that only accepts
connections from the same machine. In `lab/controller.toml`, change `listen` to:

```toml
listen = "0.0.0.0:11601"
```

Allow TCP port 11601 through your firewall, ideally only from the network you are
testing.

**3. Create a bundle for the agent.** This is one file holding a new identity and
its certificates.

```sh
vyuh gen-agent --ca-cert ./lab/ca.pem --ca-key ./lab/ca.key \
    --controller 203.0.113.10:11601 --out agent-bundle.toml
```

`--controller` must be an IP address and port. Hostnames are not accepted.
Create a separate bundle for every host.

**4. Start the controller** with whichever tunnels you need.

```sh
sudo vyuh controller --config ./lab/controller.toml \
    --auto-tun 10.10.0.0/16 --auto-socks5 127.0.0.1:1080
```

Only `--auto-tun` needs `sudo`.

**5. On the remote host,** copy over `vyuh-agent` and the bundle, then run it. The
agent does not need root or Administrator for TCP and UDP.

```sh
./vyuh-agent --config agent-bundle.toml          # Linux
vyuh-agent.exe --config agent-bundle.toml        # Windows
```

**6. Use the internal network** from the controller machine as if you were on it.

```sh
curl http://10.10.0.5/
ssh user@10.10.0.7
```

> [!WARNING]
> The bundle contains the agent's private key. Treat it as a secret and delete it
> from the remote host when the engagement ends. Never copy `ca.key` off the
> controller, because anyone who has it can create valid agents and operators.

## User manual

### Choosing a tunnel

| You want to | Use | Root on the controller? |
|---|---|---|
| Reach a whole subnet with any tool | TUN (`--auto-tun`) | yes |
| Point a browser or a proxy-aware tool at the network | SOCKS5 (`--auto-socks5`) | no |
| Reach one service on one port | Port forward (`--auto-forward`) | no |

The three `--auto-*` options can be combined. Each one opens **once**, on the first
agent that connects. If that agent drops and reconnects, restart the controller or
open the tunnel again from the TUI. With several agents, use the TUI so you can
choose the agent.

### SOCKS5

```sh
vyuh controller --config ./lab/controller.toml --auto-socks5 127.0.0.1:1080
curl --socks5-hostname 127.0.0.1:1080 http://10.10.0.5/
```

For tools without proxy support, use `proxychains` with the line
`socks5 127.0.0.1 1080` in its configuration. The proxy opened by `--auto-socks5`
has no password, so keep it on `127.0.0.1`.

### TUN routing

```sh
sudo vyuh controller --config ./lab/controller.toml \
    --auto-tun 10.10.0.0/16,172.16.5.0/24 --tun-name vyuh0
```

This creates the `vyuh0` interface and adds the kernel routes. Both are removed
when the tunnel closes. Instead of using `sudo`, you can grant the one capability
it needs:

```sh
sudo setcap cap_net_admin+ep "$(command -v vyuh)"
```

Ping works through the tunnel only if the agent is allowed to open raw sockets
(root or `CAP_NET_RAW` on Linux). TCP and UDP do not need that. The agent answers
TCP connections itself before dialing the target, so a SYN scan through a TUN
tunnel can show closed ports as open. Prefer full connections.

### Port forwards

The format is `LISTEN=TARGET`, and the option can be repeated.

```sh
vyuh controller --config ./lab/controller.toml \
    --auto-forward 127.0.0.1:8080=10.10.0.5:80 \
    --auto-forward 127.0.0.1:3390=10.10.0.9:3389
```

### Terminal dashboard

```sh
sudo vyuh tui --config ./lab/controller.toml
```

This starts a controller with the dashboard attached, so run it **instead of**
`vyuh controller`, not next to it. `sudo` is needed only for TUN tunnels.

| Key | Action |
|---|---|
| `1` to `7` | Overview, Agents, Tunnels, Routes, Topology, Monitor, Logs |
| `j` / `k` or arrow keys | Select an agent |
| `t` | Open a SOCKS5 tunnel through the selected agent |
| `T` | Type a network such as `10.10.0.0/16` and route it through the selected agent |
| `/` | Filter agents by hostname |
| `q` or `Esc` | Quit |

### Managing a running controller

`vyuh ctl` connects to the controller's operator port, which is `operator_listen`
in the configuration. A short alias saves typing:

```sh
alias vctl='vyuh ctl --connect 127.0.0.1:11701 --ca ./lab/ca.pem --cert ./lab/operator.pem --key ./lab/operator.key'

vctl agents                       # list agents
vctl tunnels                      # list open tunnels
vctl close tun-41d32765           # close a tunnel
vctl disconnect agent-f1109c15    # stop an agent; it does not reconnect
```

Several operators can connect to the same controller. To allow that from other
machines, start it with `--operator-listen 0.0.0.0:11701` and add
`--server-name localhost` or a name from the controller's certificate on the client.

### Running in the background

```sh
vyuh controller --config ./lab/controller.toml --daemon \
    --log-file vyuh.log --pid-file vyuh.pid
kill "$(cat vyuh.pid)"            # stop it
```

This works on Linux only. It does not start by itself after a reboot.

### Reverse listeners and agent chaining

Both are implemented and tested in the controller, but **neither has a `vyuh`
command, a TUI key or a desktop button yet**. For now they are reached from Rust:

- `Controller::open_listener_tunnel(agent, listen_on_agent, forward_to)` opens a
  port on the agent and forwards its connections back to `forward_to`.
- `Controller::open_agent_chain(via_agent, listen_on_agent)` opens a port on one
  agent that a second agent, unable to reach the controller itself, connects to.

Remote operators can request the same through `OperatorClient` with
`OperatorRequest::OpenListener` and `OpenChain`. Working examples are
[`e2e_listener_tls.rs`](crates/controller/tests/e2e_listener_tls.rs) and
[`e2e_chain_tls.rs`](crates/controller/tests/e2e_chain_tls.rs).

### Standalone proxies

These do **not** go through an agent. Traffic leaves from the machine they run on.

```sh
vyuh socks5     --listen 127.0.0.1:1080
vyuh http-proxy --listen 127.0.0.1:8080 --user alice --pass 'choose-a-password'
```

The HTTP proxy supports `CONNECT` only, which is what HTTPS clients use.

## Command reference

Every command accepts `--help`. Add `-v` or `-vv` for more logging.

| Command | Purpose | Main options |
|---|---|---|
| `vyuh gen-pki` | Create a CA, certificates and sample configuration | `--out <DIR>`, `--san <NAME>` (repeatable) |
| `vyuh gen-agent` | Create a one-file agent bundle | `--ca-cert`, `--ca-key`, `--controller <IP:PORT>`, `--server-name`, `--out` |
| `vyuh controller` | Run the controller | `--config`, `--auto-socks5`, `--auto-tun`, `--tun-name`, `--auto-forward`, `--operator-listen`, `--daemon`, `--log-file`, `--pid-file` |
| `vyuh agent` | Run an agent | `--config`, `--id`, `--once` |
| `vyuh ctl` | Manage a running controller | `--connect`, `--ca`, `--cert`, `--key`, `--server-name`, `--name`, then `agents`, `tunnels`, `disconnect <ID>` or `close <ID>` |
| `vyuh tui` | Run a controller with the dashboard | `--config`, `--monochrome` |
| `vyuh socks5` | Standalone SOCKS5 proxy | `--listen`, `--user`, `--pass` |
| `vyuh http-proxy` | Standalone HTTP CONNECT proxy | `--listen`, `--user`, `--pass` |
| `vyuh-agent` | Agent-only program | `--config`, `--once` |

Passing `--san` replaces the default names (`localhost` and `127.0.0.1`). Include
`--san localhost` as well, or set `--server-name` to match, because agents check
for `localhost` by default.

## Configuration files

`controller.toml`:

```toml
listen = "0.0.0.0:11601"             # agents connect here
operator_listen = "127.0.0.1:11701"  # optional; used by `vyuh ctl`
heartbeat_interval_secs = 15
max_agents = 256

[tls]
ca_cert = "/path/to/ca.pem"
cert = "/path/to/controller.pem"
key = "/path/to/controller.key"
```

`agent.toml`:

```toml
controller = "203.0.113.10:11601"    # IP address and port
server_name = "localhost"            # must match a name in the controller certificate
reconnect_base_secs = 2
reconnect_max_secs = 60

[tls]
ca_cert = "/path/to/ca.pem"
cert = "/path/to/agent.pem"
key = "/path/to/agent.key"
```

A `gen-agent` bundle is the same file with the certificates embedded under
`[tls_inline]` in place of `[tls]`.

## Desktop app

The desktop app has two builds:

- **Demo** (the default, and the ready-made
  [`VYUH_0.1.0_amd64.deb`](desktop/VYUH_0.1.0_amd64.deb)) shows sample agents and
  tunnels, marked with a DEMO badge. It cannot connect to real agents.
- **Live** runs a real controller inside the app.

To build the live version on Debian or Ubuntu, install Rust and a current Node.js
LTS release, then:

```sh
sudo apt install build-essential libwebkit2gtk-4.1-dev libgtk-3-dev \
    libayatana-appindicator3-dev librsvg2-dev
cd desktop
npm install
npm run tauri -- build --features live --bundles deb
```

The package is written to `desktop/src-tauri/target/release/bundle/deb/`. In the
app, open **Settings → Connect controller**, then enter the listen address and the
paths to `ca.pem`, `controller.pem` and `controller.key` from `gen-pki`. The app is
the controller, so stop any `vyuh controller` using the same port first.

To try the demo without building a package, run `npm run tauri dev`.

> [!NOTE]
> The desktop package and the command-line package are both named `vyuh`, so
> installing one `.deb` replaces the other. To have both, install the desktop
> `.deb` and use the command line from the `.tar.gz`.

More detail is in [`desktop/README.md`](desktop/README.md).

## Building agents for other platforms

The linkers are already set in [`.cargo/config.toml`](.cargo/config.toml).

**Windows x86_64, from Linux**

```sh
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
    cargo build --release --target x86_64-pc-windows-gnu -p vyuh-agent --bin vyuh-agent
# target/x86_64-pc-windows-gnu/release/vyuh-agent.exe
```

**Linux ARM64, from x86_64**

```sh
rustup target add aarch64-unknown-linux-gnu
sudo apt install gcc-aarch64-linux-gnu
cargo build --release --target aarch64-unknown-linux-gnu
```

**macOS** has not been built or tested. The agent is written to be portable, but it
has to be compiled on a Mac:

```sh
cargo build --release -p vyuh-agent --bin vyuh-agent
```

[`dist/PACKAGING.md`](dist/PACKAGING.md) explains how the packages are made.

## Architecture

```
   your tools ──► SOCKS5 / port forward / TUN
                          │
   vyuh ctl ──mTLS──► controller ◄──mTLS── agent ──► internal network
                     (vyuh, TUI,        (vyuh-agent)
                      desktop app)
```

Agents always connect out to the controller. All tunnels to an agent share that one
connection. For TUN tunnels the agent runs a small TCP/IP stack in user space, so
the remote host needs no routes, NAT rules or extra privileges.

The workspace has 15 crates:

| Crate | Role |
|---|---|
| `core` | Identifiers, versions, errors and agent metadata |
| `protocol` | Messages and wire format for agents and operators |
| `transport` | Mutual TLS, certificate generation, framed connections |
| `config` | Reading and checking the TOML files |
| `controller` | Agent registry, tunnels, operator server |
| `agent` | Agent runtime and the `vyuh-agent` program |
| `tunnel` | Stream multiplexing, agent-side egress, user-space TCP/IP |
| `socks5` | SOCKS5 server |
| `http_proxy` | HTTP CONNECT proxy |
| `tun` | Linux TUN device |
| `routing` | Linux routes over netlink, conflict detection |
| `monitoring` | Statistics and event types |
| `topology` | Network graph model |
| `tui` | Terminal dashboard |
| `cli` | The `vyuh` program |

## Security model

- **Both sides prove who they are.** Controller, agents and operators each need a
  certificate from your CA. Any other connection fails in the TLS handshake.
- **An agent cannot pose as another.** Its ID must match the name in its certificate.
- **Traffic between agent and controller is encrypted** with TLS 1.2 or 1.3.
- **The agent only connects where the operator tells it to.** It does no scanning.
- **Limits** apply to message size (16 MiB) and to the number of agents.
- **Nothing is hidden.** There is no obfuscation, packing, persistence, injection,
  credential access or security-tool evasion.

Still missing: certificate revocation, a permanent audit log, and removal of
sensitive values from logs. If an agent key leaks, create a new CA with `gen-pki` and
reissue the agents. All operators have the same rights.

## Troubleshooting

| Problem | What to check |
|---|---|
| Agent cannot connect | Is `listen` set to `0.0.0.0:11601` and not `127.0.0.1`? Is the port open in the firewall? |
| `is not a valid socket address` | Use an IP address and port, not a hostname |
| Certificate or handshake error | Agent and controller must use the same CA, and `server_name` must be in the controller certificate. Check that the clocks are right |
| `--auto-tun` refuses to start | Use `sudo` or `setcap`, and check that `/dev/net/tun` exists |
| TUN tunnel is open but a host does not answer | Can the agent host reach it? Does the route overlap your own network? |
| Tunnel is gone after the agent reconnected | `--auto-*` runs once. Restart the controller or reopen the tunnel in the TUI |
| `Address already in use` | Another controller, TUI or desktop app is using the port |
| Desktop app shows DEMO | It is the demo build. Build it with `--features live` |

## Known limits

- The controller's TUN feature is Linux and IPv4 only.
- Reverse listeners and chaining have no command-line or graphical control yet.
- The HTTP proxy cannot be opened through an agent from the command line. Use SOCKS5.
- Closing a reverse listener leaves its port open on the agent until the agent's
  session ends.
- The macOS agent and the Windows and macOS desktop apps have not been built.

## Development

```sh
cargo test --workspace -- --test-threads=1    # TUN tests are skipped without root
cargo bench -p vyuh-tunnel
cd desktop && npm install && npm test
```

| Document | Contents |
|---|---|
| [CHANGELOG.md](CHANGELOG.md) | What changed |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Design and crate structure |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | Wire protocol |
| [docs/TUNNELS.md](docs/TUNNELS.md) | Tunnel engine |
| [docs/SECURITY.md](docs/SECURITY.md) | Threat model |
| [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md) | Status by subsystem |
| [TEST_RESULTS.md](TEST_RESULTS.md) | Recorded test runs |

Some of these were written during earlier milestones and list features as pending
that now work. Where they disagree with this README, follow the README.

## License

[Apache License 2.0](LICENSE).
