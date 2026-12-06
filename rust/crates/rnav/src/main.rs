//! rnav, the Rust front end (rust/README.md).
//!
//! Commands on the native allow-list (handoff::NATIVE, plus RNAV_RS_NATIVE
//! for testing) run here; every other invocation is handed to the Go binary
//! `rnav-go` unchanged. Natively implemented so far, and switched off by
//! default: `files` (rust/SPIKE-files.md), `orient` and `focus`
//! (readcmd.rs, rust/SPIKE-step2-orient-focus.md), `plan`/`commit` edits
//! (edit/), `verify` and `changed` (verify.rs, changed.rs), and the front
//! (front.rs, install.rs): `help`, `--help`, the usage text, `version`,
//! `install`.
mod bstr;
#[allow(dead_code)] // build.rs's; the crate uses version_string (`__buildvcs`, tests)
mod buildvcs;
mod changed;
mod cmdspec;
mod edit;
mod extract;
mod files;
mod front;
mod fsx;
mod gitignore;
mod gocompat;
mod goexec;
mod golower_table;
mod gomatch;
mod gopath;
mod goregex;
mod handoff;
mod index;
mod install;
mod isprint_table;
mod loops;
mod readcmd;
mod refscmd;
mod signature;
mod structedit;
mod symbols;
mod symstore;
mod tabwriter;
mod trigram;
mod verify;
mod walk;
mod walkcache;

/// `rnav-rs-version:<tag>;` (build.rs): kept in the binary for the release
/// check (scripts/release-check), never printed (`rnav version` prints
/// front::VERSION). `#[used]` keeps it in the object file only: the MSVC
/// linker (/OPT:REF) still drops a section nothing references, so main()
/// references it too (black_box: the address is taken, never read).
#[used]
static RELEASE_STAMP: [u8; env!("RNAV_RELEASE_STAMP").len()] = {
    let s = env!("RNAV_RELEASE_STAMP").as_bytes();
    let mut b = [0u8; env!("RNAV_RELEASE_STAMP").len()];
    let mut i = 0;
    while i < s.len() {
        b[i] = s[i];
        i += 1;
    }
    b
};

fn main() {
    std::hint::black_box(&RELEASE_STAMP);
    // Raw argv: Go's os.Args are bytes, std::env::args() would panic on
    // non-UTF-8, and the hand-off must pass them through unchanged.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let raw: Vec<Vec<u8>> = args.iter().cloned().map(go_arg).collect();
    // Which allow-list name this invocation falls under (front.rs): `help`
    // covers the usage text, `help`, `<x> --help` and unknown commands.
    let env_list = std::env::var_os(handoff::NATIVE_ENV);
    let on = |c: &str| handoff::is_native(std::ffi::OsStr::new(c), env_list.as_deref());
    let from_rs = std::env::var_os("RNAV_FROM_RS").is_some_and(|v| v == "1");
    let key = front::native_key(&raw, from_rs, &on);
    if !on(&key) {
        handoff::hand_off(&args);
    }
    native_main(args, raw, &key);
}

/// argv as Go's os.Args: the raw bytes on Unix; on Windows the UTF-16
/// command line decoded to UTF-8, unpaired surrogates as U+FFFD.
fn go_arg(a: std::ffi::OsString) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        a.into_vec()
    }
    #[cfg(not(unix))]
    {
        a.to_string_lossy().into_owned().into_bytes()
    }
}

/// A path argument of a test hook, from its Go-style bytes.
fn os_path(b: &[u8]) -> std::path::PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::OsStr::from_bytes(b).into()
    }
    #[cfg(not(unix))]
    {
        String::from_utf8_lossy(b).into_owned().into()
    }
}

fn native_main(args: Vec<std::ffi::OsString>, raw: Vec<Vec<u8>>, key: &str) -> ! {
    let mut o = files::Out { stdout: Vec::new(), stderr: Vec::new() };
    // The front (front.rs, install.rs): no index, no parsers.
    let front = match key {
        "help" => Some(front::run_help_key(&raw, &mut o)),
        "version" => Some(front::run_version(&mut o)),
        "install" => Some(match install::run_install(raw[1..].to_vec(), &mut o) {
            Ok(()) => 0,
            Err(files::Exit(c)) => c,
        }),
        _ => None,
    };
    if let Some(code) = front {
        write_out(std::io::stdout(), &o.stdout);
        write_out(std::io::stderr(), &o.stderr);
        std::process::exit(code);
    }
    // plan/commit: the edit commands (edit/cmd.rs) hand what they do not
    // port to Go themselves.
    if args[0] == "plan" || args[0] == "commit" {
        edit::run(args);
    }
    extract::install_panic_hook();
    let code = match raw[0].as_slice() {
        b"files" => {
            // On a big stack: hit files are parsed for their symbols, and
            // the parsers recurse per nesting level (extract.rs).
            let args = raw[1..].to_vec();
            let run = move || {
                let mut o = files::Out { stdout: Vec::new(), stderr: Vec::new() };
                let c = match files::run_files(args, &mut o) {
                    Ok(()) => 0,
                    Err(files::Exit(c)) => c,
                };
                (o, c)
            };
            let (out, c) = match std::thread::Builder::new().stack_size(extract::PATCH_STACK).spawn(run) {
                Ok(h) => h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
                Err(_) => {
                    eprintln!("rnav: cannot start the files thread");
                    std::process::exit(2);
                }
            };
            o = out;
            c
        }
        // orient and focus (readcmd.rs); None: a case this port hands to Go.
        b"orient" | b"focus" => {
            let which = if raw[0] == b"orient" { "orient" } else { "focus" };
            match readcmd::run(which, raw[1..].to_vec()) {
                Some((out, code)) => {
                    o = out;
                    code
                }
                None => handoff::hand_off(&args),
            }
        }
        // verify and changed (verify.rs, changed.rs; rust/SPIKE-step4-verify-changed.md).
        b"verify" => match verify::run_verify_cmd(raw[1..].to_vec(), &mut o) {
            Ok(()) => 0,
            Err(files::Exit(c)) => c,
        },
        b"changed" => {
            let args = raw[1..].to_vec();
            // On a big stack: the parsers recurse per nesting level.
            let h = std::thread::Builder::new().stack_size(extract::PATCH_STACK).spawn(move || {
                let mut o = files::Out { stdout: Vec::new(), stderr: Vec::new() };
                let r = changed::run_changed(args, &mut o);
                (o, r)
            });
            match h.ok().and_then(|h| h.join().ok()) {
                Some((out, r)) => {
                    o = out;
                    match r {
                        Ok(()) => 0,
                        Err(files::Exit(c)) => c,
                    }
                }
                None => handoff::hand_off(&raw_os(&raw)),
            }
        }
        // refs (refscmd.rs); None: a case this port hands to Go.
        b"refs" => match refscmd::run(raw[1..].to_vec()) {
            Some((out, code)) => {
                o = out;
                code
            }
            None => handoff::hand_off(&raw_os(&raw)),
        },
        // Test hook for the symbol/loop differential (`tools/rsoracle`'s
        // format): every walked file's symbols and loops, from Rust.
        b"__symdump" if raw.len() == 3 => symbols::dump(&os_path(&raw[1]), &os_path(&raw[2])),
        // Test hook for the structedit differential (tools/setdump's framing).
        b"__setdump" if raw.len() == 3 => structedit::dump(&os_path(&raw[1]), &os_path(&raw[2])),
        // Test hook for scripts/rsdiff-index: a full trigram-only build into a
        // scratch dir, as Go's tools/rsoracle -index (no symbols).
        b"__build-index" if raw.len() == 3 => {
            match index::build_full_from_walk(&os_path(&raw[1]), &os_path(&raw[2]), None) {
                Ok(true) => 0,
                _ => 1,
            }
        }
        // Go's hidden `__ensure-index` (dispatch.EnsureIndex), natively: build
        // or refresh the index of the repo around the cwd, print nothing.
        // Exit 3 when the write had to go to Go (scripts check the Rust
        // writer ran).
        b"__ensure-index" if raw.len() == 1 => files::ensure_index_here(),
        // Test hook for scripts/rs-version-check: what `rnav version` would
        // say for a dev build of the checkout at <dir> (buildvcs.rs).
        b"__buildvcs" if raw.len() == 2 => {
            o.stdout.extend_from_slice(buildvcs::version_string("", &os_path(&raw[1])).as_bytes());
            o.stdout.push(b'\n');
            0
        }
        other => {
            eprintln!("rnav: no native {:?}", String::from_utf8_lossy(other));
            2
        }
    };
    write_out(std::io::stdout(), &o.stdout);
    write_out(std::io::stderr(), &o.stderr);
    std::process::exit(code);
}

/// argv back as OsStrings, for a hand-off after the native path declined.
fn raw_os(raw: &[Vec<u8>]) -> Vec<std::ffi::OsString> {
    raw.iter()
        .map(|a| {
            #[cfg(unix)]
            {
                <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(a.clone())
            }
            #[cfg(not(unix))]
            {
                std::ffi::OsString::from(String::from_utf8_lossy(a).into_owned())
            }
        })
        .collect()
}

/// Writes one stream's bytes as Go's os.File does. A Windows console takes
/// UTF-16 only: Go decodes rune by rune (each byte of an invalid sequence one
/// U+FFFD), where Rust's console writer would refuse the bytes outright.
fn write_out<W: std::io::Write + std::io::IsTerminal>(w: W, data: &[u8]) {
    let mut w = w;
    if cfg!(windows) && w.is_terminal() && std::str::from_utf8(data).is_err() {
        let mut s = String::with_capacity(data.len());
        let mut b = data;
        while !b.is_empty() {
            let (c, n) = gocompat::decode_rune(b);
            s.push(c.unwrap_or('\u{FFFD}'));
            b = &b[n..];
        }
        let _ = w.write_all(s.as_bytes());
        return;
    }
    let _ = w.write_all(data);
}
