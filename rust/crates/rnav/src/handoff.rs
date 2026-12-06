//! The hand-off to the Go binary (rust/README.md, "How the migration works").
//!
//! `rnav` is this binary. Commands it has ported run natively; every other
//! invocation is handed to the Go binary, `rnav-go`, with its argv bytes,
//! stdin, environment, working directory and exit code passed through
//! exactly. On Unix the hand-off is an `exec` (the Go process *becomes* this
//! one: same pid, same file descriptors, nothing in between). On Windows,
//! which has no exec, the Go binary is spawned with inherited stdin, stdout
//! and stderr and its exit code is returned.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The Go binary's file name, next to this executable.
#[cfg(windows)]
pub const GO_BINARY: &str = "rnav-go.exe";
#[cfg(not(windows))]
pub const GO_BINARY: &str = "rnav-go";

/// Environment variable naming the Go binary when it is not next to `rnav`.
pub const GO_ENV: &str = "RNAV_GO";

/// Commands this binary runs natively by default: every command (the
/// cutover; each had zero diffs against Go on the differential corpora and
/// matches the goldens, rust/README.md). The hidden test hooks stay off.
pub const NATIVE: &[&str] =
    &["files", "orient", "focus", "plan", "commit", "verify", "changed", "refs", "help", "version", "install"];

/// Test switch: RNAV_RS_NATIVE=files,… also runs the listed commands natively.
/// Names this build cannot run natively are ignored.
pub const NATIVE_ENV: &str = "RNAV_RS_NATIVE";

/// The commands this build has a native implementation of (whether or not
/// they are switched on).
pub fn implemented() -> &'static [&'static str] {
    &[
        "files",
        "orient",
        "focus",
        "plan",
        "commit",
        "verify",
        "changed",
        "refs",
        "help",
        "version",
        "install",
        "__build-index",
        "__ensure-index",
        "__symdump",
        "__buildvcs",
        "__setdump",
    ]
}

/// Whether `cmd` (argv[1], raw bytes) runs natively in this process.
pub fn is_native(cmd: &OsStr, env_list: Option<&OsStr>) -> bool {
    let Some(cmd) = cmd.to_str() else { return false };
    if !implemented().contains(&cmd) {
        return false;
    }
    if NATIVE.contains(&cmd) {
        return true;
    }
    match env_list.and_then(|v| v.to_str()) {
        Some(list) => list.split(',').map(str::trim).any(|c| c == cmd),
        None => false,
    }
}

/// Where the Go binary is: `rnav-go` next to this executable (symlinks
/// resolved), else $RNAV_GO. An error names every place it looked.
pub fn find_go() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().ok();
    let exe_real = exe.as_ref().and_then(|e| std::fs::canonicalize(e).ok());
    let mut looked = Vec::new();
    if let Some(dir) = exe_real.as_ref().or(exe.as_ref()).and_then(|e| e.parent()) {
        let cand = dir.join(GO_BINARY);
        if cand.is_file() {
            return not_self(cand, exe_real.as_deref());
        }
        looked.push(cand.display().to_string());
    }
    match std::env::var_os(GO_ENV) {
        Some(v) if !v.is_empty() => {
            let cand = PathBuf::from(v);
            if cand.is_file() {
                return not_self(cand, exe_real.as_deref());
            }
            looked.push(format!("${GO_ENV}={}", cand.display()));
        }
        _ => looked.push(format!("${GO_ENV} (not set)")),
    }
    Err(format!(
        "rnav: cannot find the Go rnav binary ({GO_BINARY}); looked at {}. \
         Install {GO_BINARY} next to rnav, or set {GO_ENV} to its path.",
        looked.join(", ")
    ))
}

/// Refuses a "Go binary" that is this very executable (a copy named rnav-go
/// pointing back at the front end would exec itself forever).
fn not_self(cand: PathBuf, exe_real: Option<&Path>) -> Result<PathBuf, String> {
    if let (Some(exe), Ok(c)) = (exe_real, std::fs::canonicalize(&cand)) {
        if c == exe {
            return Err(format!(
                "rnav: {} is this rnav binary itself, not the Go rnav; install the Go binary as {GO_BINARY}",
                cand.display()
            ));
        }
    }
    Ok(cand)
}

/// Hands the whole invocation to the Go binary and never returns. `args` is
/// argv without argv[0]. Exit 2 with a message when the Go binary is missing
/// or cannot be started.
pub fn hand_off(args: &[OsString]) -> ! {
    let go = match find_go() {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };
    let mut cmd = Command::new(&go);
    cmd.args(args);
    run(cmd, &go)
}

#[cfg(unix)]
fn run(mut cmd: Command, go: &Path) -> ! {
    use std::os::unix::process::CommandExt;
    // exec only returns on failure. stdin/stdout/stderr, env, cwd and the
    // process itself carry over unchanged; the exit code is Go's own.
    let err = cmd.exec();
    eprintln!("rnav: cannot run the Go rnav binary {}: {err}", go.display());
    std::process::exit(2);
}

#[cfg(windows)]
fn run(mut cmd: Command, go: &Path) -> ! {
    // No exec on Windows: the child inherits stdin/stdout/stderr (the same
    // console or pipe handles, so nothing is copied through this process),
    // env and cwd. Ctrl-C reaches every process on the console; ignore it here
    // so the child decides how to end and its exit code is the one returned.
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(handler: *const core::ffi::c_void, add: i32) -> i32;
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("rnav: cannot run the Go rnav binary {}: {err}", go.display());
            std::process::exit(2);
        }
    };
    // Only after the spawn: a child inherits the ignore-Ctrl-C attribute.
    unsafe {
        SetConsoleCtrlHandler(core::ptr::null(), 1);
    }
    match child.wait() {
        // Windows exit codes are 32-bit; code() is always Some here.
        Ok(st) => std::process::exit(st.code().unwrap_or(1)),
        Err(err) => {
            eprintln!("rnav: waiting for the Go rnav binary {}: {err}", go.display());
            std::process::exit(2);
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn run(mut cmd: Command, go: &Path) -> ! {
    match cmd.status() {
        Ok(st) => std::process::exit(st.code().unwrap_or(1)),
        Err(err) => {
            eprintln!("rnav: cannot run the Go rnav binary {}: {err}", go.display());
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_native_by_default() {
        for c in NATIVE {
            assert!(implemented().contains(c), "{c} on NATIVE but not implemented");
            assert!(is_native(OsStr::new(c), None), "{c}");
        }
        assert!(!is_native(OsStr::new("__symdump"), None), "hooks stay off by default");
    }

    #[test]
    fn env_switch_only_enables_implemented_commands() {
        let on = Some(OsStr::new("__symdump, __buildvcs"));
        assert!(is_native(OsStr::new("__symdump"), on));
        assert!(is_native(OsStr::new("__buildvcs"), on));
        assert!(!is_native(OsStr::new("__setdump"), on));
        assert!(!is_native(OsStr::new("__symdum"), Some(OsStr::new("__symdump"))));
        assert!(!is_native(OsStr::new("no-such-command"), Some(OsStr::new("no-such-command"))));
    }
}
