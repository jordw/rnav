//! rnav (README.md, DESIGN.md).
//!
//! All commands dispatch through `front::native_key` and `cmdspec::REGISTRY`.
mod argument;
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
mod ops;
mod pathrules;
mod query;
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
mod transform;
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
    // Raw argv: non-UTF-8 bytes are preserved rather than panicking.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let raw: Vec<Vec<u8>> = args.into_iter().map(arg_bytes).collect();
    let hooks = std::env::var_os("RNAV_HOOKS").is_some_and(|v| v == "1");
    let key = front::native_key(&raw, hooks);
    dispatch(raw, &key);
}

/// argv bytes: raw bytes on Unix; WTF-8 on Windows.
fn arg_bytes(a: std::ffi::OsString) -> Vec<u8> {
    bstr::os_bytes(&a).into_owned()
}

/// A path argument of a test hook, from its raw bytes.
fn os_path(b: &[u8]) -> std::path::PathBuf {
    bstr::os_from_bytes(b).into()
}

fn dispatch(raw: Vec<Vec<u8>>, key: &str) -> ! {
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

    extract::install_panic_hook();

    let code = match key {
        "plan" | "commit" => {
            if raw.get(1).is_some_and(|v| v == b"transform") {
                transform::run_transform(key == "commit", &raw[2..], &mut o)
            } else if raw.get(1).is_some_and(|v| v == b"argument") {
                argument::run(key == "commit", &raw[2..], &mut o)
            } else {
                edit::run(&raw, &mut o)
            }
        }
        "query" => query::run(&raw[1..], &mut o),
        "bare-query" => query::run(&raw, &mut o),
        "inspect" => transform::run_inspect(&raw[1..], &mut o),
        "batch" => batch::run(&raw[1..], &mut o),
        "files" => match files::run_files(raw[1..].to_vec(), &mut o) {
            Ok(()) => 0,
            Err(files::Exit(c)) => c,
        },
        "orient" | "focus" => {
            let which = if key == "orient" { "orient" } else { "focus" };
            readcmd::run(which, raw[1..].to_vec(), &mut o)
        }
        "verify" => match verify::run_verify_cmd(raw[1..].to_vec(), &mut o) {
            Ok(()) => 0,
            Err(files::Exit(c)) => c,
        },
        "changed" => match changed::run_changed(raw[1..].to_vec(), &mut o) {
            Ok(()) => 0,
            Err(files::Exit(c)) => c,
        },
        "refs" => refscmd::run(raw[1..].to_vec(), &mut o),
        "__symdump" if raw.len() == 3 => symbols::dump(&os_path(&raw[1]), &os_path(&raw[2])),
        "__setdump" if raw.len() == 3 => structedit::dump(&os_path(&raw[1]), &os_path(&raw[2])),
        "__build-index" if raw.len() == 3 => {
            i32::from(!index::build_full_from_walk(&os_path(&raw[1]), &os_path(&raw[2]), None))
        }
        "__refresh-index" if raw.len() == 1 => files::ensure_index_here(),
        "__refresh-index" if raw.len() == 2 && raw[1] == b"--short-names" => index::build_short_names(),
        "__buildvcs" if raw.len() == 2 => {
            o.stdout.extend_from_slice(buildvcs::version_string("", &os_path(&raw[1])).as_bytes());
            o.stdout.push(b'\n');
            0
        }
        other => {
            eprintln!("rnav: unknown command {other:?}");
            2
        }
    };
    write_out(std::io::stdout(), &o.stdout);
    write_out(std::io::stderr(), &o.stderr);
    std::process::exit(code);
}

/// Writes bytes to stdout/stderr. On a Windows console (which requires UTF-16),
/// invalid UTF-8 bytes are replaced with U+FFFD rather than failing the write.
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
