//! rnav-rs: Rust-port spike of rnav. Only `files` is ported (rust/SPIKE-files.md).
mod files;
mod gitignore;
mod gocompat;
mod gomatch;
mod goregex;
mod index;
mod oracle;
mod tabwriter;
mod trigram;
mod walk;

use std::io::Write;

fn main() {
    use std::os::unix::ffi::OsStringExt;
    // Go's os.Args are raw bytes; std::env::args() would panic on non-UTF-8.
    let raw: Vec<Vec<u8>> = std::env::args_os().skip(1).map(|a| a.into_vec()).collect();
    let args: Vec<String> = raw.iter().map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    if args.is_empty() {
        eprintln!("rnav-rs: usage: rnav-rs files <pattern> … (only `files` is ported)");
        std::process::exit(2);
    }
    let mut o = files::Out { stdout: Vec::new(), stderr: Vec::new() };
    let code = match args[0].as_str() {
        "files" => match files::run_files(raw[1..].to_vec(), &mut o) {
            Ok(()) => 0,
            Err(files::Exit(c)) => c,
        },
        // Test hook for scripts/rsdiff-index: a full trigram-only build.
        "__build-index" if args.len() == 3 => {
            if index::build_full_from_walk(std::path::Path::new(&args[1]), std::path::Path::new(&args[2])) { 0 } else { 1 }
        }
        other => {
            eprintln!("rnav-rs: {:?} is not ported (only `files`)", other);
            2
        }
    };
    let _ = std::io::stdout().lock().write_all(&o.stdout);
    let _ = std::io::stderr().lock().write_all(&o.stderr);
    std::process::exit(code);
}
