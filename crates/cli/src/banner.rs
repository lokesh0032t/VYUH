//! The branded banner shown in `--help` and at startup.
//!
//! Branding requirement: the Sanskrit tagline appears on the line immediately
//! after the tool name `vyuh`.

pub const TOOL_NAME: &str = "vyuh";
pub const TAGLINE: &str = "यत्र मार्गः, तत्र व्यूहः।";

/// Multi-line banner used as clap's about text.
pub const BANNER: &str = "vyuh\n\
यत्र मार्गः, तत्र व्यूहः।\n\
\n\
A Rust network pivoting and tunneling framework for authorized security testing.";

/// Print the startup banner to stderr (so it does not pollute piped stdout).
pub fn print_startup() {
    eprintln!("{TOOL_NAME}");
    eprintln!("{TAGLINE}");
}
