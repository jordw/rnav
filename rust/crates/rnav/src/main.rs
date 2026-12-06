//! rnav, the Rust front end (rust/README.md).
//!
//! Commands on the native allow-list (handoff::NATIVE, plus RNAV_RS_NATIVE
//! for testing) run here; every other invocation is handed to the Go binary
//! `rnav-go` unchanged. Natively implemented so far, and switched off by
//! default: `files` (rust/SPIKE-files.md).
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
mod loops;
#[cfg(unix)]
mod symbols;
#[cfg(unix)]
mod tabwriter;
#[cfg(unix)]
mod trigram;
#[cfg(unix)]
mod walk;
#[cfg(unix)]
mod walkcache;

fn main() {
    // Raw argv: Go's os.Args are bytes, std::env::args() would panic on
    // non-UTF-8, and the hand-off must pass them through unchanged.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let native = args.first().is_some_and(|c| handoff::is_native(c, std::env::var_os(handoff::NATIVE_ENV).as_deref()));
    if !native {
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
        // Test hook for the symbol/loop differential (`tools/rsoracle`'s
        // format): every walked file's symbols and loops, from Rust.
        b"__symdump" if raw.len() == 3 => {
            use std::os::unix::ffi::OsStrExt;
            let p = |b: &[u8]| std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b));
            symbols::dump(&p(&raw[1]), &p(&raw[2]))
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
