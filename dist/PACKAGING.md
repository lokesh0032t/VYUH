# Vyuh packaging

Distributable packages for the `vyuh` controller/operator CLI and the standalone
`vyuh-agent`. Version 0.1.0. All artifacts live in this `dist/` directory;
`SHA256SUMS` holds their checksums.

## Artifacts

| File | Platform / arch | Contents |
|------|-----------------|----------|
| `vyuh_0.1.0_amd64.deb` | Debian/Ubuntu x86-64 | `/usr/bin/vyuh`, `/usr/bin/vyuh-agent` |
| `vyuh_0.1.0_arm64.deb` | Debian/Ubuntu aarch64 | `/usr/bin/vyuh`, `/usr/bin/vyuh-agent` |
| `vyuh-0.1.0-1.x86_64.rpm` | RHEL/Fedora x86-64 | `/usr/bin/vyuh`, `/usr/bin/vyuh-agent` |
| `vyuh-0.1.0-1.aarch64.rpm` | RHEL/Fedora aarch64 | `/usr/bin/vyuh`, `/usr/bin/vyuh-agent` |
| `vyuh-0.1.0-linux-x86_64.tar.gz` | any Linux x86-64 | `vyuh`, `vyuh-agent`, `LICENSE`, `README.md` |
| `vyuh-0.1.0-linux-aarch64.tar.gz` | any Linux aarch64 | `vyuh`, `vyuh-agent`, `LICENSE`, `README.md` |
| `vyuh-0.1.0-windows-x86_64.zip` | Windows x86-64 | `vyuh-agent.exe`, `README-windows.txt`, `LICENSE` |

Each Linux binary is a stripped, position-independent ELF for its target arch
(verified: amd64/x86_64 artifacts embed `ELF x86-64`, arm64/aarch64 artifacts
embed `ELF ARM aarch64`). The Windows zip ships the agent only — the controller
and TUI are Linux-oriented (TUN/netlink), while the agent is fully portable.

## How each artifact is built

All commands run from the workspace root. Release binaries are built first, per
target, then staged and packaged.

### Release binaries

```sh
# native x86-64
cargo build --release
strip target/release/vyuh target/release/vyuh-agent

# aarch64 (cross) — needs: rustup target add aarch64-unknown-linux-gnu
#                          apt-get install gcc-aarch64-linux-gnu
#   .cargo/config.toml sets linker = "aarch64-linux-gnu-gcc" for this target
cargo build --release --target aarch64-unknown-linux-gnu
aarch64-linux-gnu-strip target/aarch64-unknown-linux-gnu/release/{vyuh,vyuh-agent}

# Windows agent (cross) — needs: rustup target add x86_64-pc-windows-gnu
#                                apt-get install gcc-mingw-w64-x86-64
#   .cargo/config.toml sets linker = x86_64-w64-mingw32-gcc for this target
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
  cargo build --release --target x86_64-pc-windows-gnu --bin vyuh-agent
```

### Tarballs

Plain `tar czf` of the stripped binaries plus `LICENSE` and `README.md`.

### `.deb`

Built with `dpkg-deb --build` over a staged tree (`DEBIAN/control` with the
right `Architecture:` field + `usr/bin/{vyuh,vyuh-agent}` +
`usr/share/doc/vyuh/copyright`). The `Maintainer:` is the generic project
address `Vyuh contributors <noreply@vyuh.invalid>`.

### `.rpm`

Built with [`cargo-generate-rpm`] from `[package.metadata.generate-rpm]` in
`crates/cli/Cargo.toml`. Because that metadata names fixed asset paths,
per-arch RPMs are produced by first copying the correct-arch stripped binaries
into a staging dir (`target/pkgstage/`) and then invoking:

```sh
cargo generate-rpm -p crates/cli --arch x86_64    # or --arch aarch64
```

[`cargo-generate-rpm`]: https://crates.io/crates/cargo-generate-rpm

## Verifying

```sh
cd dist && sha256sum -c SHA256SUMS
dpkg-deb --contents vyuh_0.1.0_amd64.deb
rpm -qlp vyuh-0.1.0-1.x86_64.rpm      # on a system with rpm
unzip -l vyuh-0.1.0-windows-x86_64.zip
```

## macOS

**Not built here, by design.** The crypto stack (`ring`, pulled in by rustls)
compiles C and assembly that require the Apple SDK and Apple `clang` to target
macOS. A Linux CI box without an Apple toolchain (osxcross or a real macOS
host) cannot produce a macOS binary — `cargo build --target
{x86_64,aarch64}-apple-darwin` fails in `ring`'s build script, not in Vyuh code.

The agent source itself is portable and expected to build on macOS. To produce
macOS artifacts, build on a macOS host (or via osxcross) with:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin --bin vyuh-agent
cargo build --release --target x86_64-apple-darwin  --bin vyuh-agent
```

then package the resulting binaries into a `.tar.gz` the same way as the Linux
tarballs.
