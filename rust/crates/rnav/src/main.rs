//! rnav, the Rust front end (rust/README.md).
//!
//! Commands on the native allow-list (handoff::NATIVE, plus RNAV_RS_NATIVE
//! for testing) run here; every other invocation is handed to the Go binary
//! `rnav-go` unchanged. Natively implemented so far, and switched off by
//! default: `files` (rust/SPIKE-files.md), `orient` and `focus`
//! (readcmd.rs, rust/SPIKE-step2-orient-focus.md).
#[cfg(unix)]
mod extract;
#[cfg(unix)]
mod files;
#[cfg(unix)]
mod gitignore;
#[cfg(unix)]
mod gocompat;
#[cfg(unix)]
mod golower_table;
#[cfg(unix)]
mod gomatch;
#[cfg(unix)]
mod goregex;
mod handoff;
#[cfg(unix)]
mod index;
#[cfg(unix)]
mod oracle;
#[cfg(unix)]
mod readcmd;
#[cfg(unix)]
mod signature;
#[cfg(unix)]
mod symstore;
#[cfg(unix)]
mod tabwriter;
#[cfg(unix)]
mod trigram;
#[cfg(unix)]
mod walk;

fn main() {
    // Raw argv: Go's os.Args are bytes, std::env::args() would panic on
    // non-UTF-8, and the hand-off must pass them through unchanged.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let native = args.first().is_some_and(|c| handoff::is_native(c, std::env::var_os(handoff::NATIVE_ENV).as_deref()));
    // `rnav <command> --help` is Go's help printer whatever the command.
    let help = args.len() == 2 && (args[1] == "--help" || args[1] == "-h");
    if !native || help {
        handoff::hand_off(&args);
    }
    #[cfg(unix)]
    native_main(args);
    #[cfg(not(unix))]
    unreachable!("no native commands on this platform");
}

#[cfg(unix)]
fn native_main(args: Vec<std::ffi::OsString>) -> ! {
    use std::io::Write;
    use std::os::unix::ffi::OsStringExt;
    let raw: Vec<Vec<u8>> = args.into_iter().map(|a| a.into_vec()).collect();
    extract::install_panic_hook();
    let mut o = files::Out { stdout: Vec::new(), stderr: Vec::new() };
    let code = match raw[0].as_slice() {
        b"files" => match files::run_files(raw[1..].to_vec(), &mut o) {
            Ok(()) => 0,
            Err(files::Exit(c)) => c,
        },
        // orient and focus (readcmd.rs); None: a case this port hands to Go.
        b"orient" | b"focus" => {
            let which = if raw[0] == b"orient" { "orient" } else { "focus" };
            match readcmd::run(which, raw[1..].to_vec()) {
                Some((out, code)) => {
                    o = out;
                    code
                }
                None => {
                    handoff::hand_off(&raw.iter().map(|a| std::ffi::OsString::from_vec(a.clone())).collect::<Vec<_>>())
                }
            }
        }
        // Test hook for scripts/rsdiff-index: a full trigram-only build into a
        // scratch dir, as Go's tools/rsoracle -index (no symbols).
        b"__build-index" if raw.len() == 3 => {
            use std::os::unix::ffi::OsStrExt;
            let p = |b: &[u8]| std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b));
            match index::build_full_from_walk(&p(&raw[1]), &p(&raw[2]), None) {
                Ok(true) => 0,
                _ => 1,
            }
        }
        // Go's hidden `__ensure-index` (dispatch.EnsureIndex), natively: build
        // or refresh the index of the repo around the cwd, print nothing.
        // Exit 3 when the write had to go to Go (scripts check the Rust
        // writer ran).
        b"__ensure-index" if raw.len() == 1 => files::ensure_index_here(),
        other => {
            eprintln!("rnav: no native {:?}", String::from_utf8_lossy(other));
            2
        }
    };
    let _ = std::io::stdout().lock().write_all(&o.stdout);
    let _ = std::io::stderr().lock().write_all(&o.stderr);
    std::process::exit(code);
}
