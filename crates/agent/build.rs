//! Build script for `vyuh-agent`.
//!
//! The standalone agent can be built with its controller address and TLS
//! material baked in at compile time via `VYUH_EMBED_*` environment variables
//! (read by `option_env!` in `src/bin/vyuh-agent.rs`). Cargo does not track
//! `option_env!` inputs for rebuild invalidation on its own, so declare them
//! here: changing any of them forces the agent to recompile, guaranteeing the
//! produced binary always carries the certs the operator just generated.

fn main() {
    for var in [
        "VYUH_EMBED_CONTROLLER",
        "VYUH_EMBED_SERVER_NAME",
        "VYUH_EMBED_CA",
        "VYUH_EMBED_CERT",
        "VYUH_EMBED_KEY",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }
}
