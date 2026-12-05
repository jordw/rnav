//! Test stand-in for the Go binary (tests/handoff.rs copies it next to `rnav`
//! as `rnav-go`): reports exactly what it was handed, as hex, so the test
//! can compare bytes. Output on stdout, one `key value` line each:
//!
//!   arg <hex>            each argv element after argv[0] (Unix: raw bytes;
//!                        Windows: UTF-16 code units, little-endian)
//!   stdin <hex>          everything read from stdin ("-" when it could not be read)
//!   stdin-tty <bool>     whether stdin is a terminal
//!   cwd <hex>            current directory
//!   env <hex-key>=<hex-value>   every environment variable, sorted
//!
//! It also writes `stderr-probe` on stderr, and exits with the code in
//! $PROBE_EXIT (default 0).
use std::ffi::OsStr;
use std::io::{IsTerminal, Read, Write};

fn hex(b: &[u8]) -> String {
    if b.is_empty() {
        return "-".into();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(unix)]
fn bytes(s: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    s.as_bytes().to_vec()
}

#[cfg(windows)]
fn bytes(s: &OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().flat_map(|u| u.to_le_bytes()).collect()
}

fn main() {
    let mut out = String::new();
    for a in std::env::args_os().skip(1) {
        out += &format!("arg {}\n", hex(&bytes(&a)));
    }
    let tty = std::io::stdin().is_terminal();
    let mut input = Vec::new();
    let stdin = if tty {
        "-".to_string()
    } else {
        match std::io::stdin().read_to_end(&mut input) {
            Ok(_) => hex(&input),
            Err(_) => "-".into(),
        }
    };
    out += &format!("stdin {stdin}\nstdin-tty {tty}\n");
    let cwd = std::env::current_dir().unwrap();
    out += &format!("cwd {}\n", hex(&bytes(cwd.as_os_str())));
    let mut env: Vec<String> =
        std::env::vars_os().map(|(k, v)| format!("env {}={}\n", hex(&bytes(&k)), hex(&bytes(&v)))).collect();
    env.sort();
    out += &env.concat();
    std::io::stdout().write_all(out.as_bytes()).unwrap();
    eprintln!("stderr-probe");
    let code = std::env::var("PROBE_EXIT").ok().and_then(|c| c.parse().ok()).unwrap_or(0);
    std::process::exit(code);
}
