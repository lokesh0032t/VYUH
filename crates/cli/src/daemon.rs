//! Daemonization for `vyuh controller --daemon` (Linux).
//!
//! Detaches the controller into the background with the classic double-fork so
//! it is not a session leader and cannot reacquire a controlling terminal,
//! redirects the standard streams to a configurable log file, and optionally
//! writes a PID file.
//!
//! This must run *before* the Tokio runtime is created: `fork(2)` only carries
//! the calling thread into the child, so forking after the runtime's worker
//! threads exist would leave a broken process. `main` calls [`daemonize`] while
//! still single-threaded.

#[cfg(target_os = "linux")]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Write};
    use std::os::unix::io::AsRawFd;
    use std::path::Path;

    fn last_err() -> io::Error {
        io::Error::last_os_error()
    }

    /// Open (create/append) the daemon log file.
    pub(super) fn open_log(path: &Path) -> io::Result<File> {
        OpenOptions::new().create(true).append(true).open(path)
    }

    /// Write the current process id to `path`, replacing any previous content.
    pub(super) fn write_pid_file(path: &Path) -> io::Result<()> {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)?;
        writeln!(f, "{}", std::process::id())?;
        f.flush()
    }

    /// Point stdin at `/dev/null` and stdout/stderr at the already-open log file.
    /// After this, ordinary `println!`/tracing output lands in the log.
    pub(super) fn redirect_standard_streams(log: &File) -> io::Result<()> {
        let devnull = OpenOptions::new().read(true).write(true).open("/dev/null")?;
        // SAFETY: dup2 onto the three standard descriptors; fds are valid.
        unsafe {
            if libc::dup2(devnull.as_raw_fd(), libc::STDIN_FILENO) == -1 {
                return Err(last_err());
            }
            if libc::dup2(log.as_raw_fd(), libc::STDOUT_FILENO) == -1 {
                return Err(last_err());
            }
            if libc::dup2(log.as_raw_fd(), libc::STDERR_FILENO) == -1 {
                return Err(last_err());
            }
        }
        Ok(())
    }

    /// Fork once, exiting the parent. Returns `true` in the surviving child.
    fn fork_child() -> io::Result<bool> {
        // SAFETY: called while the process is single-threaded (before the Tokio
        // runtime starts), so fork is safe.
        match unsafe { libc::fork() } {
            -1 => Err(last_err()),
            0 => Ok(true),
            _ => {
                // Parent: exit immediately without running destructors so the
                // launching shell returns and only the daemon remains.
                unsafe { libc::_exit(0) }
            }
        }
    }

    /// Double-fork into the background, redirect std streams to `log_file`, and
    /// optionally write `pid_file`. On success this returns only in the final
    /// detached daemon process; the intermediate processes have exited.
    pub fn daemonize(pid_file: Option<&Path>, log_file: &Path) -> io::Result<()> {
        // Open the log before forking so a bad path is reported on the terminal.
        let log = open_log(log_file)?;

        // First fork + new session, so the daemon has no controlling terminal.
        if !fork_child()? {
            unreachable!("parent exits in fork_child");
        }
        if unsafe { libc::setsid() } == -1 {
            return Err(last_err());
        }
        // Second fork so the daemon is not a session leader (can never acquire a
        // controlling terminal on open).
        if !fork_child()? {
            unreachable!("parent exits in fork_child");
        }

        redirect_standard_streams(&log)?;
        if let Some(pf) = pid_file {
            write_pid_file(pf)?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::Read;

        #[test]
        fn pid_file_contains_current_process_id() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("vyuh.pid");
            write_pid_file(&path).unwrap();
            let content = std::fs::read_to_string(&path).unwrap();
            let pid: u32 = content.trim().parse().expect("pid file holds a number");
            assert_eq!(pid, std::process::id());
        }

        #[test]
        fn open_log_appends() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("vyuh.log");
            {
                let mut f = open_log(&path).unwrap();
                f.write_all(b"first\n").unwrap();
            }
            {
                let mut f = open_log(&path).unwrap();
                f.write_all(b"second\n").unwrap();
            }
            let content = std::fs::read_to_string(&path).unwrap();
            assert_eq!(content, "first\nsecond\n", "log must append, not truncate");
        }

        /// Verify the redirect mechanism in a real forked child so the test
        /// harness's own stdout is never touched. The log file is opened in the
        /// parent (no allocation in the child), the child dup2's it onto the
        /// std streams and writes directly to fd 1 with `write(2)` — bypassing
        /// Rust's test-harness output capture, which intercepts `println!` at
        /// the macro level rather than at the file descriptor. The parent reads
        /// the file back.
        #[test]
        fn redirect_sends_stdout_to_log() {
            use std::os::unix::io::AsRawFd;
            let dir = tempfile::tempdir().unwrap();
            let log_path = dir.path().join("redirect.log");
            let log = open_log(&log_path).unwrap();
            const MSG: &[u8] = b"hello-from-daemon\n";

            match unsafe { libc::fork() } {
                -1 => panic!("fork failed: {}", last_err()),
                0 => {
                    // Child: redirect, then write to the raw stdout descriptor.
                    if redirect_standard_streams(&log).is_err() {
                        unsafe { libc::_exit(1) };
                    }
                    let n =
                        unsafe { libc::write(libc::STDOUT_FILENO, MSG.as_ptr().cast(), MSG.len()) };
                    unsafe { libc::_exit(if n == MSG.len() as isize { 0 } else { 2 }) };
                }
                child => {
                    // Parent: wait for the child and confirm it exited 0.
                    let mut status: libc::c_int = 0;
                    unsafe { libc::waitpid(child, &mut status, 0) };
                    let code = unsafe { libc::WEXITSTATUS(status) };
                    assert_eq!(code, 0, "child redirect/write failed with code {code}");
                    // Keep `log` open until after the child ran.
                    let _ = log.as_raw_fd();
                    let mut content = String::new();
                    File::open(&log_path)
                        .unwrap()
                        .read_to_string(&mut content)
                        .unwrap();
                    assert!(
                        content.contains("hello-from-daemon"),
                        "redirected stdout should land in the log; got {content:?}"
                    );
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub use imp::daemonize;

/// On non-Linux targets daemonization is unsupported.
#[cfg(not(target_os = "linux"))]
pub fn daemonize(
    _pid_file: Option<&std::path::Path>,
    _log_file: &std::path::Path,
) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "daemon mode (--daemon) is only supported on Linux",
    ))
}
