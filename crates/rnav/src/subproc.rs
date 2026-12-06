//! Go's os/exec, as `verify` and `changed` use it: the same program found
//! the same way, started with the same argv[0], environment, working
//! directory and stdin, and its failure described in Go's words.
//!
//! - **Lookup**: exec.Command runs exec.LookPath on a bare name, in rnav's own
//!   process (its cwd and $PATH): on Unix the first executable file in $PATH
//!   (an empty element is "."), refused with ErrDot when the hit is relative;
//!   on Windows PATHEXT, and ".\name" only when $PATH has nothing.
//! - **argv[0]** is the name as given (`git`, not `/usr/bin/git`); on Unix
//!   via `arg0`. On Windows the command line Rust builds starts with the
//!   resolved path (Go's starts with the name); the parsed argv is otherwise
//!   the same.
//! - **Environment**: Go's `Env == nil` with a `Dir` sets PWD to the
//!   absolute Dir on Unix (exec.Cmd.environ); an explicit Env is passed as
//!   given (rnav appends to os.Environ(), and Go keeps the last of a
//!   duplicate, which `Command::env` also does).
//! - **stdin**: nil is the null device; a strings.Reader is a pipe that is
//!   closed once written.
//! - **CombinedOutput**: one pipe for stdout and stderr, so their order is
//!   the child's.
//! - **Errors**: `exit status N`, `signal: killed`, `exec: "git": executable
//!   file not found in $PATH`, `fork/exec <path>: <errno>`.

use crate::bstr;
use crate::pathrules::{self, OS};
use std::io::Read;
use std::process::{Command, Stdio};

/// An io::Error as Go's syscall.Errno text: on Unix the C library's message
/// with its first letter lowered, which is how Go's errno tables read
/// ("is a directory", "no such file or directory", "text file busy"); on
/// Windows the system's own message (pathrules::errno_text).
pub fn errno_text(e: &std::io::Error) -> String {
    if cfg!(windows) || e.raw_os_error().is_none() {
        return pathrules::errno_text(e);
    }
    let s = e.to_string();
    let mut t = match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    };
    if let Some(c) = t.get(..1) {
        let l = c.to_lowercase();
        t.replace_range(..1, &l);
    }
    t
}

/// One command as Go's exec.Cmd would be built.
pub struct Spec<'a> {
    /// argv; [0] is the program name as given. `bstr` strings.
    pub argv: &'a [String],
    /// Cmd.Dir (absolute, `bstr`).
    pub dir: &'a str,
    /// Some: Cmd.Env = os.Environ() + these (the PWD rule does not apply).
    /// None: Cmd.Env = nil.
    pub env: Option<&'a [(String, String)]>,
    /// Windows: Cmd.SysProcAttr.CmdLine for `cmd.exe` (verify's `run_cmd_exe`); the
    /// arguments after the program are this line, raw.
    pub raw_tail: Option<&'a str>,
    /// stdin: None is nil (the null device), Some is a strings.Reader.
    pub stdin: Option<&'a [u8]>,
}

/// What Run/Output/CombinedOutput returned: `err` is Go's err.Error().
pub struct Done {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub err: Option<String>,
}

/// exec.Output (stderr captured apart, as Go does into ExitError.Stderr).
pub fn output(spec: &Spec) -> Done {
    run(spec, false)
}

/// exec.CombinedOutput.
pub fn combined_output(spec: &Spec) -> (Vec<u8>, Option<String>) {
    let d = run(spec, true);
    (d.stdout, d.err)
}

fn run(spec: &Spec, combined: bool) -> Done {
    let fail = |e: String| Done { stdout: Vec::new(), stderr: Vec::new(), err: Some(e) };
    let name = &spec.argv[0];
    let path = if OS.base(name) == *name {
        match look_path(name) {
            Ok(p) => p,
            Err(e) => return fail(e),
        }
    } else {
        name.clone()
    };
    // os.StartProcess checks Dir first.
    if let Err(e) = std::fs::metadata(bstr::os(spec.dir)) {
        return fail(format!("chdir {}: {}", spec.dir, errno_text(&e)));
    }
    let mut cmd = Command::new(bstr::os(&path));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.arg0(bstr::to_os(name));
    }
    match spec.raw_tail {
        #[cfg(windows)]
        Some(tail) => {
            use std::os::windows::process::CommandExt;
            cmd.raw_arg(tail);
        }
        #[cfg(not(windows))]
        Some(_) => unreachable!("cmd.exe lines only exist on Windows (platformArgv)"),
        None => {
            cmd.args(spec.argv[1..].iter().map(|a| bstr::to_os(a)));
        }
    }
    cmd.current_dir(bstr::os(spec.dir));
    match spec.env {
        Some(extra) => {
            for (k, v) in extra {
                cmd.env(bstr::to_os(k), bstr::to_os(v));
            }
        }
        None => {
            if cfg!(unix) {
                let pwd = pathrules::abs(spec.dir).unwrap_or_else(|| spec.dir.to_string());
                cmd.env("PWD", bstr::to_os(&pwd));
            }
        }
    }
    cmd.stdin(if spec.stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    let start_err = |e: std::io::Error| format!("fork/exec {}: {}", path, errno_text(&e));
    if combined {
        let (mut r, w) = match std::io::pipe() {
            Ok(p) => p,
            Err(e) => return fail(start_err(e)),
        };
        let w2 = match w.try_clone() {
            Ok(w2) => w2,
            Err(e) => return fail(start_err(e)),
        };
        cmd.stdout(w).stderr(w2);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return fail(start_err(e)),
        };
        drop(cmd); // closes this process's copies of the write ends
        if let Some(mut si) = child.stdin.take() {
            use std::io::Write;
            let _ = si.write_all(spec.stdin.unwrap_or_default());
        }
        let mut out = Vec::new();
        let _ = r.read_to_end(&mut out);
        let st = child.wait();
        return Done { stdout: out, stderr: Vec::new(), err: status_err(st) };
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return fail(start_err(e)),
    };
    if let (Some(mut si), Some(data)) = (child.stdin.take(), spec.stdin) {
        use std::io::Write;
        let _ = si.write_all(data);
    }
    match child.wait_with_output() {
        Ok(o) => Done { stdout: o.stdout, stderr: o.stderr, err: status_err(Ok(o.status)) },
        Err(e) => fail(e.to_string()),
    }
}

/// ProcessState.String() for a failed wait; None on success.
fn status_err(st: std::io::Result<std::process::ExitStatus>) -> Option<String> {
    let st = match st {
        Ok(s) => s,
        Err(e) => return Some(e.to_string()),
    };
    if st.success() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = st.signal() {
            let mut s = format!("signal: {}", signal_name(sig));
            if st.core_dumped() {
                s.push_str(" (core dumped)");
            }
            return Some(s);
        }
    }
    let code = st.code().unwrap_or(-1);
    Some(format!("exit status {}", if cfg!(windows) { code as u32 as i64 } else { code as i64 }))
}

/// syscall.Signal.String() (Linux and Darwin tables agree on these).
#[cfg(unix)]
fn signal_name(sig: i32) -> String {
    let s = match sig {
        1 => "hangup",
        2 => "interrupt",
        3 => "quit",
        4 => "illegal instruction",
        5 => "trace/breakpoint trap",
        6 => "aborted",
        8 => "floating point exception",
        9 => "killed",
        11 => "segmentation fault",
        13 => "broken pipe",
        14 => "alarm clock",
        15 => "terminated",
        _ => return format!("signal {sig}"),
    };
    s.to_string()
}

/// exec.LookPath, with exec.Error's text on failure.
pub fn look_path(file: &str) -> Result<String, String> {
    let err = |what: &str| format!("exec: {}: {}", crate::textcompat::quote(&bstr::dec(file)), what);
    #[cfg(unix)]
    {
        if file.contains('/') {
            return match find_executable(file) {
                Ok(()) => Ok(file.to_string()),
                Err(e) => Err(err(&e)),
            };
        }
        let path = std::env::var_os("PATH").map(|v| bstr::from_os(&v)).unwrap_or_default();
        for dir in split_list(&path) {
            let dir = if dir.is_empty() { ".".to_string() } else { dir };
            let p = OS.join(&[&dir, file]);
            if find_executable(&p).is_ok() {
                if !OS.is_abs(&p) {
                    return Err(err("cannot run executable found relative to current directory"));
                }
                return Ok(p);
            }
        }
        Err(err("executable file not found in $PATH"))
    }
    #[cfg(windows)]
    {
        let exts = path_ext();
        if file.contains([':', '\\', '/']) {
            return find_executable_win(file, &exts).ok_or_else(|| err("file does not exist"));
        }
        let mut dotf: Option<String> = None;
        if std::env::var_os("NoDefaultCurrentDirectoryInExePath").is_none() {
            if let Some(f) = find_executable_win(&OS.join(&[".", file]), &exts) {
                dotf = Some(f);
            }
        }
        let path = std::env::var("path").unwrap_or_default();
        for dir in split_list(&path) {
            if dir.is_empty() {
                continue;
            }
            if let Some(f) = find_executable_win(&OS.join(&[&dir, file]), &exts) {
                if !OS.is_abs(&f) {
                    return Err(err("cannot run executable found relative to current directory"));
                }
                return Ok(f);
            }
        }
        if dotf.is_some() {
            return Err(err("cannot run executable found relative to current directory"));
        }
        Err(err("executable file not found in %PATH%"))
    }
}

/// filepath.SplitList (Windows: quoted elements may hold the separator).
fn split_list(path: &str) -> Vec<String> {
    if path.is_empty() {
        return Vec::new();
    }
    if !cfg!(windows) {
        return path.split(':').map(str::to_string).collect();
    }
    let mut list = Vec::new();
    let mut start = 0;
    let mut quo = false;
    let b = path.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => quo = !quo,
            b';' if !quo => {
                list.push(path[start..i].to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    list.push(path[start..].to_string());
    list.into_iter().map(|s| s.replace('"', "")).collect()
}

#[cfg(unix)]
fn find_executable(file: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let md = std::fs::metadata(bstr::os(file)).map_err(|e| format!("stat {}: {}", file, errno_text(&e)))?;
    if md.is_dir() {
        return Err("is a directory".into());
    }
    // unix.Eaccess(file, X_OK), falling back to the mode bits.
    match eaccess_x(file) {
        Some(true) => Ok(()),
        Some(false) => Err("permission denied".into()),
        None if md.permissions().mode() & 0o111 != 0 => Ok(()),
        None => Err("permission denied".into()),
    }
}

/// faccessat(AT_FDCWD, file, X_OK, AT_EACCESS); None when the call is not
/// available (Go then looks at the mode bits).
#[cfg(unix)]
fn eaccess_x(file: &str) -> Option<bool> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn faccessat(dirfd: i32, path: *const std::ffi::c_char, mode: i32, flags: i32) -> i32;
    }
    #[cfg(target_os = "linux")]
    const AT_FDCWD: i32 = -100;
    #[cfg(target_os = "linux")]
    const AT_EACCESS: i32 = 0x200;
    #[cfg(not(target_os = "linux"))]
    const AT_FDCWD: i32 = -2;
    #[cfg(not(target_os = "linux"))]
    const AT_EACCESS: i32 = 0x10;
    const X_OK: i32 = 1;
    let c = std::ffi::CString::new(bstr::os(file).as_os_str().as_bytes()).ok()?;
    let r = unsafe { faccessat(AT_FDCWD, c.as_ptr(), X_OK, AT_EACCESS) };
    if r == 0 {
        return Some(true);
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(38) | Some(1) if cfg!(target_os = "linux") => None, // ENOSYS, EPERM
        Some(78) | Some(1) if !cfg!(target_os = "linux") => None,
        _ => Some(false),
    }
}

/// PATHEXT as Go reads it: lower-cased, each with a leading dot.
#[cfg(windows)]
fn path_ext() -> Vec<String> {
    let x = std::env::var("PATHEXT").unwrap_or_default();
    let mut exts = Vec::new();
    for e in x.to_lowercase().split(';') {
        if e.is_empty() {
            continue;
        }
        exts.push(if e.starts_with('.') { e.to_string() } else { format!(".{e}") });
    }
    if exts.is_empty() {
        exts = [".com", ".exe", ".bat", ".cmd"].iter().map(|s| s.to_string()).collect();
    }
    exts
}

#[cfg(windows)]
fn find_executable_win(file: &str, exts: &[String]) -> Option<String> {
    let chk = |f: &str| std::fs::metadata(f).is_ok_and(|m| !m.is_dir());
    if exts.is_empty() {
        return chk(file).then(|| file.to_string());
    }
    let has_ext = file.rfind('.').is_some_and(|d| file.rfind([':', '\\', '/']).is_none_or(|s| d > s));
    if has_ext && chk(file) {
        return Some(file.to_string());
    }
    exts.iter().map(|e| format!("{file}{e}")).find(|f| chk(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_texts() {
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        let argv: Vec<String> = if cfg!(windows) {
            vec!["cmd".into(), "/c".into(), "exit 3".into()]
        } else {
            vec!["sh".into(), "-c".into(), "echo out; echo err >&2; exit 3".into()]
        };
        let (out, err) = combined_output(&Spec { argv: &argv, dir: &dir, env: None, raw_tail: None, stdin: None });
        assert_eq!(err.as_deref(), Some("exit status 3"));
        if cfg!(unix) {
            assert_eq!(out, b"out\nerr\n");
        }
        let argv = vec!["no-such-program-rnav".to_string()];
        let d = output(&Spec { argv: &argv, dir: &dir, env: None, raw_tail: None, stdin: None });
        assert!(d.err.unwrap().starts_with("exec: \"no-such-program-rnav\": executable file not found in "));
    }

    #[cfg(unix)]
    #[test]
    fn signal_and_pwd() {
        let argv = vec!["sh".to_string(), "-c".to_string(), "kill -9 $$".to_string()];
        let d = output(&Spec { argv: &argv, dir: "/", env: None, raw_tail: None, stdin: None });
        assert_eq!(d.err.as_deref(), Some("signal: killed"));
        let argv = vec!["sh".to_string(), "-c".to_string(), "printf %s \"$PWD:$0\"".to_string()];
        let d = output(&Spec { argv: &argv, dir: "/tmp", env: None, raw_tail: None, stdin: None });
        assert_eq!(d.stdout, b"/tmp:sh");
    }
}
