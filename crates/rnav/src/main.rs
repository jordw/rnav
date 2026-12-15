//! rnav (README.md, DESIGN.md).
//!
//! `files` (files.rs), `orient` and `focus` (readcmd.rs), `refs`
//! (refscmd.rs), the `plan`/`commit` edits (edit/), `verify` and `changed`
//! (verify.rs, changed.rs), and the front (front.rs, install.rs): `help`,
//! `--help`, the usage text, `version`, `install`; plus hidden `__` hooks the
//! golden harnesses use.
mod batch;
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
mod globmatch;
mod index;
mod install;
mod loops;
mod pathrules;
mod readcmd;
mod refscmd;
mod regexutil;
mod selection;
mod signature;
#[cfg(test)]
mod signatures_cases;
mod structedit;
mod subproc;
mod symbols;
mod symstore;
mod tabwriter;
mod textutil;
mod trigram;
mod verify;
mod walk;
mod walkcache;
// Tests of the index/walk side.
#[cfg(test)]
mod langs_cases;
#[cfg(test)]
mod tmp_cases;
#[cfg(test)]
mod walk_cases;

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
    // Raw argv: os.Args are bytes, std::env::args() would panic on non-UTF-8.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let raw: Vec<Vec<u8>> = args.iter().cloned().map(arg_bytes).collect();
    if matches!(raw.first().map(Vec::as_slice), Some(b"plan" | b"commit" | b"help"))
        && raw.get(1).is_some_and(|v| v == b"argument")
        && ((raw[0] == b"help" && raw.len() == 2) || raw.get(2).is_some_and(|v| v == b"--help"))
    {
        println!("{}", batch::argument::HELP);
        return;
    }
    if (raw.first().is_some_and(|v| v == b"help")
        && raw.get(1).is_some_and(|v| matches!(v.as_slice(), b"inspect" | b"transform")))
        || (raw.first().is_some_and(|v| v == b"inspect") && raw.get(1).is_some_and(|v| v == b"--help"))
        || (matches!(raw.first().map(Vec::as_slice), Some(b"plan" | b"commit"))
            && raw.get(1).is_some_and(|v| v == b"transform")
            && raw.get(2).is_some_and(|v| v == b"--help"))
    {
        println!("{}", batch::transform::HELP);
        return;
    }
    if raw.first().is_some_and(|v| v == b"inspect")
        || (matches!(raw.first().map(Vec::as_slice), Some(b"plan" | b"commit"))
            && raw.get(1).is_some_and(|v| v == b"transform"))
    {
        extract::install_panic_hook();
        std::process::exit(batch::transform::run(&raw));
    }
    // The SDK protocol has its own versioned JSON envelope.
    if raw.first().is_some_and(|a| a == b"batch") {
        if raw.len() == 2 && raw[1] == b"--json" {
            extract::install_panic_hook();
            std::process::exit(batch::run());
        }
        eprintln!("usage: rnav batch --json < request.json (see docs/batch.md)");
        std::process::exit(if raw.len() == 2 && raw[1] == b"--help" { 0 } else { 2 });
    }
    // Which entry this invocation falls under (front.rs): `help` covers the
    // usage text, `help`, `<x> --help` and unknown commands.
    let hooks = std::env::var_os("RNAV_HOOKS").is_some_and(|v| v == "1");
    if raw.len() == 2 && raw[0] == b"help" && raw[1] == b"query" {
        println!("{}", batch::transform::query::HELP);
        return;
    }
    if batch::transform::query::accepts(&raw) {
        extract::install_panic_hook();
        std::process::exit(batch::transform::query::run(&raw));
    }
    let key = front::native_key(&raw, hooks);
    native_main(args, raw, &key);
}

/// argv as Go's os.Args: the raw bytes on Unix; on Windows the UTF-16
/// command line decoded to WTF-8 (syscall.UTF16ToString: an unpaired
/// surrogate kept as its 3-byte form), which is Rust's OsStr encoding there.
fn arg_bytes(a: std::ffi::OsString) -> Vec<u8> {
    bstr::os_bytes(&a).into_owned()
}

/// A path argument of a test hook, from its raw bytes.
fn os_path(b: &[u8]) -> std::path::PathBuf {
    bstr::os_from_bytes(b).into()
}

/// The command's worker thread could not start, or panicked (Rust's message
/// is already on stderr): exit 2, nothing on stdout.
fn unsupported(raw: &[Vec<u8>]) -> ! {
    eprintln!("rnav {}: internal error", String::from_utf8_lossy(&raw[0]));
    std::process::exit(2)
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
    // plan/commit: the edit commands (edit/cmd.rs) exit by themselves.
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
        // orient and focus (readcmd.rs); None: the thread could not run.
        b"orient" | b"focus" => {
            let which = if raw[0] == b"orient" { "orient" } else { "focus" };
            match readcmd::run(which, raw[1..].to_vec()) {
                Some((out, code)) => {
                    o = out;
                    code
                }
                None => unsupported(&raw),
            }
        }
        // verify and changed (verify.rs, changed.rs; docs/design/commands.md).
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
                None => unsupported(&raw),
            }
        }
        // refs (refscmd.rs); None: the thread could not run.
        b"refs" => match refscmd::run(raw[1..].to_vec()) {
            Some((out, code)) => {
                o = out;
                code
            }
            None => unsupported(&raw),
        },
        // Test hook for the symbol/loop differential: every walked file's
        // symbols and loops.
        b"__symdump" if raw.len() == 3 => symbols::dump(&os_path(&raw[1]), &os_path(&raw[2])),
        // Test hook for the structedit differential.
        b"__setdump" if raw.len() == 3 => structedit::dump(&os_path(&raw[1]), &os_path(&raw[2])),
        // Test hook for scripts/rsdiff-index: a full trigram-only build into a
        // scratch dir (no symbols).
        b"__build-index" if raw.len() == 3 => {
            match index::build_full_from_walk(&os_path(&raw[1]), &os_path(&raw[2]), None) {
                Ok(true) => 0,
                _ => 1,
            }
        }
        // The hidden `__refresh-index`: build or refresh the index of the repo
        // around the cwd, print nothing (scripts/rs-writer-ticks).
        b"__refresh-index" if raw.len() == 1 => files::ensure_index_here(),
        b"__refresh-index" if raw.len() == 2 && raw[1] == b"--short-names" => index::build_short_names(),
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

/// Writes one stream's bytes as Go's os.File does. A Windows console takes
/// UTF-16 only: Go decodes rune by rune (each byte of an invalid sequence one
/// U+FFFD), where Rust's console writer would refuse the bytes outright.
fn write_out<W: std::io::Write + std::io::IsTerminal>(w: W, data: &[u8]) {
    let mut w = w;
    if cfg!(windows) && w.is_terminal() && std::str::from_utf8(data).is_err() {
        let mut s = String::with_capacity(data.len());
        let mut b = data;
        while !b.is_empty() {
            let (c, n) = textutil::decode_rune(b);
            s.push(c.unwrap_or('\u{FFFD}'));
            b = &b[n..];
        }
        let _ = w.write_all(s.as_bytes());
        return;
    }
    let _ = w.write_all(data);
}
