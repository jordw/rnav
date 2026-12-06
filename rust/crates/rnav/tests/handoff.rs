//! The hand-off (src/handoff.rs), end to end and on every platform: `rnav`
//! with a stand-in Go binary (examples/handoff_probe.rs, which reports the
//! argv bytes, stdin, env and cwd it got and exits with $PROBE_EXIT) must be
//! indistinguishable from running that binary directly.
//!
//! The Go-backed checks (heredoc `commit replace`, real exit codes, latency)
//! are in scripts/handoff-test, which needs the Go rnav.
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const EXE: &str = std::env::consts::EXE_SUFFIX;

/// Tests run in parallel threads. A child forked while another thread has a
/// freshly copied executable open for writing inherits that fd until its
/// exec, and exec'ing the copy then fails with ETXTBSY. Copies take this
/// lock exclusively, spawns shared.
static FORK: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn rnav_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rnav"))
}

/// The probe example, built by `cargo test` next to the binaries.
fn probe_bin() -> PathBuf {
    let p = rnav_bin().parent().unwrap().join("examples").join(format!("handoff_probe{EXE}"));
    assert!(p.is_file(), "{} not built (cargo test builds examples)", p.display());
    p
}

/// A scratch dir holding a copy of rnav and, when `with_go`, the probe as rnav-go.
struct Install {
    dir: PathBuf,
}

impl Install {
    fn new(name: &str, with_go: bool) -> Install {
        let _copying = FORK.write().unwrap();
        let dir = std::env::temp_dir().join(format!("rnav-handoff-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(rnav_bin(), dir.join(format!("rnav{EXE}"))).unwrap();
        if with_go {
            std::fs::copy(probe_bin(), dir.join(format!("rnav-go{EXE}"))).unwrap();
        }
        Install { dir }
    }
    fn rnav(&self) -> PathBuf {
        self.dir.join(format!("rnav{EXE}"))
    }
    fn go(&self) -> PathBuf {
        self.dir.join(format!("rnav-go{EXE}"))
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Runs `bin args` with `stdin` (None: no stdin at all, i.e. /dev/null or NUL)
/// in `cwd`, with RNAV_GO removed so only the install dir is consulted.
fn run(bin: &Path, args: &[OsString], stdin: Option<&[u8]>, cwd: &Path, env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(bin);
    c.args(args).current_dir(cwd).env_remove("RNAV_GO").env_remove("RNAV_RS_NATIVE");
    // A scratch home: a command that runs natively (e.g. `install`) must never
    // write into the real ~/.claude or ~/.rnav. Tests that check env
    // pass-through set their own values after this.
    c.env("HOME", cwd).env("USERPROFILE", cwd).env("RNAV_HOME", cwd.join(".rnav-home"));
    for (k, v) in env {
        c.env(k, v);
    }
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    match stdin {
        None => {
            c.stdin(Stdio::null());
            let child = {
                let _spawning = FORK.read().unwrap();
                c.spawn().unwrap()
            };
            child.wait_with_output().unwrap()
        }
        Some(data) => {
            c.stdin(Stdio::piped());
            let mut child = {
                let _spawning = FORK.read().unwrap();
                c.spawn().unwrap()
            };
            let mut w = child.stdin.take().unwrap();
            let data = data.to_vec();
            // A writer thread: a large stdin must not deadlock against stdout.
            let t = std::thread::spawn(move || {
                let _ = w.write_all(&data);
            });
            let out = child.wait_with_output().unwrap();
            t.join().unwrap();
            out
        }
    }
}

/// rnav → probe and the probe run directly see and do exactly the same.
fn same(inst: &Install, args: &[OsString], stdin: Option<&[u8]>, env: &[(&str, &str)]) -> Output {
    let cwd = inst.dir.clone();
    let via = run(&inst.rnav(), args, stdin, &cwd, env);
    let direct = run(&inst.go(), args, stdin, &cwd, env);
    assert_eq!(
        String::from_utf8_lossy(&via.stdout),
        String::from_utf8_lossy(&direct.stdout),
        "stdout differs for args {args:?}"
    );
    assert_eq!(via.stderr, direct.stderr, "stderr differs");
    assert_eq!(via.status.code(), direct.status.code(), "exit code differs");
    via
}

fn os(s: &str) -> OsString {
    OsString::from(s)
}

/// An argv element that is not valid UTF-8 (Unix: a lone 0xff byte;
/// Windows: an unpaired surrogate).
fn not_utf8() -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![b'x', 0xff, b'y', 0xc3])
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&[0x78, 0xd800, 0x79])
    }
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn argv_passes_through_exactly() {
    let inst = Install::new("argv", true);
    let cases: Vec<Vec<OsString>> = vec![
        vec![],
        vec![os("files")],
        vec![os("files"), os("")],
        vec![os("commit"), os("replace"), os("--old"), os("a \"b\" 'c' \\d $e `f`"), os("--new"), os("tab\there")],
        vec![os("orient"), os("naïve"), os("日本"), os("--"), os("-x")],
        vec![os("files"), not_utf8()],
        vec![os("--help")],
        vec![os("a\nb"), os(" lead"), os("trail ")],
    ];
    for args in cases {
        let out = same(&inst, &args, None, &[]);
        let n = String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.starts_with("arg ")).count();
        assert_eq!(n, args.len());
    }
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn stdin_passes_through() {
    let inst = Install::new("stdin", true);
    let heredoc = b"<<<<<<< old\nfoo\n=======\nbar\n>>>>>>> new\n".to_vec();
    same(&inst, &[os("commit"), os("replace"), os("--in"), os("a.txt")], Some(&heredoc), &[]);
    let mut big: Vec<u8> = (0..=255u8).collect();
    big.extend(std::iter::repeat_n(b'z', 3 << 20)); // past any pipe buffer
    same(&inst, &[os("x")], Some(&big), &[]);
    same(&inst, &[os("x")], Some(b""), &[]); // piped, empty
    let out = same(&inst, &[os("x")], None, &[]); // no stdin
    assert!(String::from_utf8_lossy(&out.stdout).contains("stdin-tty false"));
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn exit_codes_pass_through() {
    let inst = Install::new("exit", true);
    for code in ["0", "1", "2", "3", "42", "255"] {
        let out = same(&inst, &[os("commit")], None, &[("PROBE_EXIT", code)]);
        assert_eq!(out.status.code(), Some(code.parse().unwrap()));
        assert_eq!(out.stderr, b"stderr-probe\n");
    }
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn env_and_cwd_pass_through() {
    let inst = Install::new("env", true);
    let sub = inst.dir.join("sub dir");
    std::fs::create_dir_all(&sub).unwrap();
    let env = [("RNAV_HOME", "/tmp/x y"), ("RNAV_VERIFY_CMD", "go vet ./... && echo 'ok'"), ("EMPTY", "")];
    let via = run(&inst.rnav(), &[os("x")], None, &sub, &env);
    let direct = run(&inst.go(), &[os("x")], None, &sub, &env);
    assert_eq!(String::from_utf8_lossy(&via.stdout), String::from_utf8_lossy(&direct.stdout));
    // The native switch is passed on too, untouched, for commands it does not cover.
    let env = [("RNAV_RS_NATIVE", "files")];
    let via = run(&inst.rnav(), &[os("orient"), os("x")], None, &sub, &env);
    let direct = run(&inst.go(), &[os("orient"), os("x")], None, &sub, &env);
    assert_eq!(String::from_utf8_lossy(&via.stdout), String::from_utf8_lossy(&direct.stdout));
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn go_binary_from_env_when_not_next_to_rnav() {
    let inst = Install::new("env-go", false);
    let probe = probe_bin();
    let out = run(
        &inst.rnav(),
        &[os("version")],
        None,
        &inst.dir,
        &[("RNAV_GO", probe.to_str().unwrap()), ("PROBE_EXIT", "3")],
    );
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stdout).contains(&format!("arg {}", hex(&arg_bytes("version")))));
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn next_to_rnav_wins_over_env() {
    let inst = Install::new("next-wins", true);
    let out =
        run(&inst.rnav(), &[os("x")], None, &inst.dir, &[("RNAV_GO", "/nonexistent/rnav-go"), ("PROBE_EXIT", "7")]);
    assert_eq!(out.status.code(), Some(7));
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn missing_go_binary_is_a_clear_error() {
    let inst = Install::new("missing", false);
    for env in [vec![], vec![("RNAV_GO", "/nonexistent/rnav-go")]] {
        let out = run(&inst.rnav(), &[os("files"), os("x")], None, &inst.dir, &env);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("cannot find the Go rnav binary"), "{err}");
        assert!(err.contains("RNAV_GO"), "{err}");
    }
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn rnav_as_its_own_go_binary_is_refused() {
    let inst = Install::new("self", false);
    {
        let _copying = FORK.write().unwrap();
        std::fs::copy(rnav_bin(), inst.go()).unwrap();
    }
    let out = run(&inst.rnav(), &[os("x")], None, &inst.dir, &[]);
    // A copy is a different file: it would run, find no rnav-go next to
    // itself... and must not loop. Both refusals end in exit 2.
    assert_eq!(out.status.code(), Some(2));
    let rnav = inst.rnav();
    let out = run(&rnav, &[os("x")], None, &inst.dir, &[("RNAV_GO", rnav.to_str().unwrap())]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("is this rnav binary itself"));
}

#[test]
#[ignore = "the cutover: every command is native, nothing is handed to Go (this file goes with Go)"]
fn native_switch_only_runs_listed_commands() {
    let inst = Install::new("native", true);
    // `install` is not on the switch (only `files` and a name no build
    // implements): handed over. (Every command is ported now, so there is no
    // unported one left to list.)
    let out = run(
        &inst.rnav(),
        &[os("install"), os("x")],
        None,
        &inst.dir,
        &[("RNAV_RS_NATIVE", "files,no-such-command"), ("PROBE_EXIT", "5")],
    );
    assert_eq!(out.status.code(), Some(5));
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// An argument as the probe reports it: UTF-8 bytes on Unix, UTF-16LE code
/// units on Windows (examples/handoff_probe.rs).
fn arg_bytes(s: &str) -> Vec<u8> {
    if cfg!(windows) {
        s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
    } else {
        s.as_bytes().to_vec()
    }
}
