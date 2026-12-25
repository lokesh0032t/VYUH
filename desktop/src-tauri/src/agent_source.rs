//! Locates what a standalone agent build needs on this machine: the Vyuh source
//! tree and the `cargo` executable.
//!
//! Neither can be assumed to come from the environment. An app started from the
//! desktop menu does not see variables exported in a shell profile, and `sudo`
//! strips them, so `VYUH_SRC_ROOT` and a `PATH` containing `~/.cargo/bin` are
//! often missing even though the operator set them. The GUI therefore passes an
//! explicit folder, and these lookups cover the usual locations otherwise.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Folders, relative to a home directory, that commonly hold a checkout.
const HOME_SUBDIRS: &[&str] = &[
    "", "Downloads", "Documents", "Desktop", "projects", "Projects", "src", "code", "git", "dev", "tools",
];
/// System-wide folders that commonly hold a checkout.
const SYSTEM_DIRS: &[&str] = &["/opt", "/usr/local/src", "/usr/src"];

/// The process state the lookups depend on, separated out so tests can set it.
pub struct SearchEnv {
    /// `VYUH_SRC_ROOT`, if this process can see it.
    pub src_root_var: Option<String>,
    /// `PATH`.
    pub path_var: Option<OsString>,
    /// `CARGO_HOME`.
    pub cargo_home: Option<PathBuf>,
    /// Home directories to look in, most relevant first.
    pub homes: Vec<PathBuf>,
    /// Directories whose ancestors may be the source tree.
    pub starts: Vec<PathBuf>,
    /// System-wide directories to scan.
    pub system_dirs: Vec<PathBuf>,
}

impl SearchEnv {
    pub fn from_process() -> Self {
        let mut homes = Vec::new();
        // Under sudo, HOME is root's; the checkout and toolchain are usually in
        // the home of the user who ran it.
        if let Ok(user) = std::env::var("SUDO_USER") {
            if !user.is_empty() && user != "root" && !user.contains('/') {
                homes.push(Path::new("/home").join(user));
            }
        }
        homes.extend(crate::tooling::home_dir());

        let mut starts = Vec::new();
        starts.extend(std::env::current_dir().ok());
        starts.extend(
            std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)),
        );
        // Where this app was compiled: correct whenever it was built locally.
        starts.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));

        SearchEnv {
            src_root_var: std::env::var("VYUH_SRC_ROOT").ok(),
            path_var: std::env::var_os("PATH"),
            cargo_home: std::env::var_os("CARGO_HOME").map(PathBuf::from),
            homes,
            starts,
            system_dirs: SYSTEM_DIRS.iter().map(PathBuf::from).collect(),
        }
    }

    /// Expand a leading `~`, tolerating the whitespace and quotes that get
    /// pasted along with a path.
    fn clean_path(&self, raw: &str) -> PathBuf {
        let s = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        match (s.strip_prefix('~'), self.homes.first()) {
            (Some(""), Some(home)) => home.clone(),
            (Some(rest), Some(home)) if rest.starts_with('/') => home.join(&rest[1..]),
            _ => PathBuf::from(s),
        }
    }
}

fn is_source_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file()
        && std::fs::read_to_string(dir.join("crates/agent/Cargo.toml"))
            .is_ok_and(|manifest| manifest.contains("\"vyuh-agent\""))
}

/// The source root at `dir`, above it (a folder inside the repo was given), or
/// directly below it (an extracted archive often adds a folder level).
fn resolve_near(dir: &Path) -> Option<PathBuf> {
    if let Some(root) = dir.ancestors().find(|d| is_source_root(d)) {
        return Some(root.to_path_buf());
    }
    subdirs(dir).into_iter().find(|d| is_source_root(d))
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

/// Older checkouts compile, but ignore the embedded settings and so produce an
/// agent that cannot connect. Refuse them instead of handing over a dud.
fn check_supports_embedding(root: PathBuf) -> Result<PathBuf, String> {
    let supported = std::fs::read_to_string(root.join("crates/agent/build.rs"))
        .is_ok_and(|s| s.contains("VYUH_EMBED_CONTROLLER"));
    if supported {
        Ok(root)
    } else {
        Err(format!(
            "The Vyuh source in {} is too old to build a standalone agent. Update it to the latest main branch and try again.",
            root.display()
        ))
    }
}

/// Find the Vyuh source tree. A non-empty `explicit` folder (from the GUI) is
/// authoritative; otherwise `VYUH_SRC_ROOT`, then the usual locations are tried.
pub fn find_src_root(explicit: &str, env: &SearchEnv) -> Result<PathBuf, String> {
    if !explicit.trim().is_empty() {
        let dir = env.clean_path(explicit);
        return match resolve_near(&dir) {
            Some(root) => check_supports_embedding(root),
            None if !dir.is_dir() => Err(format!(
                "The Vyuh source folder {} does not exist or cannot be opened by this app.",
                dir.display()
            )),
            None => Err(format!(
                "{} is not the Vyuh source tree: it has no crates/agent/Cargo.toml. Choose the folder that contains Cargo.toml and crates/.",
                dir.display()
            )),
        };
    }

    let from_var = env.src_root_var.as_deref().filter(|v| !v.trim().is_empty()).map(|v| env.clean_path(v));
    if let Some(root) = from_var.as_deref().and_then(resolve_near) {
        return check_supports_embedding(root);
    }
    if let Some(root) = search(env) {
        return check_supports_embedding(root);
    }

    let var_state = match from_var {
        Some(dir) => format!("VYUH_SRC_ROOT is {}, which does not contain crates/agent.", dir.display()),
        None => "VYUH_SRC_ROOT is not visible to this app (variables set in a terminal do not reach apps started from the menu or with sudo).".to_string(),
    };
    Err(format!(
        "Could not find the Vyuh source tree. {var_state} Enter the repo folder in \"Vyuh source folder\"."
    ))
}

fn search(env: &SearchEnv) -> Option<PathBuf> {
    if let Some(root) =
        env.starts.iter().flat_map(|s| s.ancestors()).find(|d| is_source_root(d))
    {
        return Some(root.to_path_buf());
    }
    let home_dirs = env.homes.iter().flat_map(|h| HOME_SUBDIRS.iter().map(move |s| h.join(s)));
    home_dirs
        .chain(env.system_dirs.iter().cloned())
        .flat_map(|parent| subdirs(&parent))
        .filter(|d| {
            d.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("vyuh"))
        })
        .find_map(|d| resolve_near(&d))
}

/// A usable `cargo` and the environment it needs to find its toolchain.
#[derive(Debug, PartialEq)]
pub struct Cargo {
    pub bin: PathBuf,
    /// `PATH` with cargo's own directory first, so it can find `rustc`.
    pub path_var: OsString,
    /// Set when the toolchain belongs to a home other than the current one.
    pub rustup_home: Option<PathBuf>,
}

/// Find `cargo` on `PATH`, in `CARGO_HOME`, or in a rustup install in a home.
pub fn find_cargo(env: &SearchEnv) -> Result<Cargo, String> {
    let exe = format!("cargo{}", std::env::consts::EXE_SUFFIX);
    let path_dirs: Vec<PathBuf> =
        env.path_var.as_ref().map(|p| std::env::split_paths(p).collect()).unwrap_or_default();

    let on_path = path_dirs.iter().map(|d| (d.clone(), None));
    let in_cargo_home = env.cargo_home.iter().map(|d| (d.join("bin"), None));
    let in_homes = env.homes.iter().map(|h| (h.join(".cargo/bin"), Some(h.join(".rustup"))));
    let (dir, rustup_home) = on_path
        .chain(in_cargo_home)
        .chain(in_homes)
        .find(|(dir, _)| dir.join(&exe).is_file())
        .ok_or_else(|| {
            "Rust is not installed for this user: cargo was not found on PATH or in ~/.cargo/bin. Install it from https://rustup.rs and try again.".to_string()
        })?;

    let path_var = std::env::join_paths(std::iter::once(dir.clone()).chain(path_dirs))
        .map_err(|e| format!("building PATH for cargo: {e}"))?;
    Ok(Cargo { bin: dir.join(exe), path_var, rustup_home: rustup_home.filter(|d| d.is_dir()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("vyuh-src-{tag}-{}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn make_repo(dir: &Path, embeds: bool) {
        fs::create_dir_all(dir.join("crates/agent/src")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(dir.join("crates/agent/Cargo.toml"), "[package]\nname = \"vyuh-agent\"\n").unwrap();
        if embeds {
            fs::write(dir.join("crates/agent/build.rs"), "// VYUH_EMBED_CONTROLLER\n").unwrap();
        }
    }

    fn env(home: &Path) -> SearchEnv {
        SearchEnv {
            src_root_var: None,
            path_var: None,
            cargo_home: None,
            homes: vec![home.to_path_buf()],
            starts: vec![],
            system_dirs: vec![],
        }
    }

    #[test]
    fn explicit_folder_accepts_root_inner_outer_tilde_and_quotes() {
        let t = Tmp::new("explicit");
        let repo = t.0.join("outer/work");
        make_repo(&repo, true);
        let e = env(&t.0);
        let inner = repo.join("crates/agent");
        for given in [
            repo.to_str().unwrap().to_string(),
            inner.to_str().unwrap().to_string(),
            t.0.join("outer").to_str().unwrap().to_string(),
            "~/outer/work/".to_string(),
            format!(" \"{}\" ", repo.display()),
        ] {
            assert_eq!(find_src_root(&given, &e).unwrap(), repo, "given {given:?}");
        }
    }

    #[test]
    fn wrong_explicit_folder_is_an_error_even_if_another_would_be_found() {
        let t = Tmp::new("wrong");
        make_repo(&t.0.join("vyuh"), true);
        fs::create_dir_all(t.0.join("other")).unwrap();
        let e = env(&t.0);
        assert!(find_src_root("~/other", &e).unwrap_err().contains("is not the Vyuh source tree"));
        assert!(find_src_root("~/missing", &e).unwrap_err().contains("does not exist"));
    }

    #[test]
    fn variable_is_used_and_a_bad_one_is_named_in_the_error() {
        let t = Tmp::new("var");
        make_repo(&t.0.join("work"), true);
        let mut e = env(&t.0);
        assert!(find_src_root("", &e).unwrap_err().contains("not visible to this app"));
        e.src_root_var = Some("~/nowhere".into());
        let err = find_src_root("", &e).unwrap_err();
        assert!(err.contains(&t.0.join("nowhere").display().to_string()), "{err}");
        e.src_root_var = Some("~/work".into());
        assert_eq!(find_src_root("", &e).unwrap(), t.0.join("work"));
    }

    #[test]
    fn finds_a_checkout_in_a_usual_place_without_any_variable() {
        let t = Tmp::new("scan");
        // GitHub's zip of main extracts as VYUH-main/VYUH-main.
        let repo = t.0.join("Downloads/VYUH-main/VYUH-main");
        make_repo(&repo, true);
        assert_eq!(find_src_root("", &env(&t.0)).unwrap(), repo);
    }

    #[test]
    fn refuses_a_checkout_that_cannot_embed_settings() {
        let t = Tmp::new("old");
        make_repo(&t.0.join("vyuh"), false);
        assert!(find_src_root("", &env(&t.0)).unwrap_err().contains("too old"));
    }

    #[test]
    fn finds_cargo_outside_path_and_puts_it_first() {
        let t = Tmp::new("cargo");
        let bin = t.0.join(".cargo/bin");
        let mut e = env(&t.0);
        e.path_var = Some("/nonexistent-bin".into());
        assert!(find_cargo(&e).unwrap_err().contains("rustup.rs"));

        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(t.0.join(".rustup")).unwrap();
        fs::write(bin.join(format!("cargo{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
        let cargo = find_cargo(&e).unwrap();
        assert!(cargo.bin.starts_with(&bin));
        assert_eq!(std::env::split_paths(&cargo.path_var).next(), Some(bin));
        assert_eq!(cargo.rustup_home, Some(t.0.join(".rustup")));
    }
}
