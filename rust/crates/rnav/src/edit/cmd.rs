//! The edit commands (internal/dispatch: runPlan/runCommit's replace, drop,
//! insert and create; replace_batch.go; symedit.go; the shared commit tail).
//! Names follow the Go functions so the two read side by side.
//!
//! What runs natively: `plan replace`, `commit replace` (every form: blocks
//! on stdin or `--edits`, `<<<<<<< <path>` scopes, `--old/--new` with
//! @file/@-/@@, `--all`, `--in file:Symbol`, `--in file:lo-hi`), `commit
//! insert`, `plan/commit drop --in file:lo-hi` and `commit create`.
//!
//! What is handed to Go whole, before anything is read or written: any other
//! plan/commit subcommand (rename, set: other steps), `drop --match` (step
//! 4c), any commit with `--verify` (step 4b: see `verify_seam`), an argument
//! that is not UTF-8 where a path is expected, and a host where no big-stack
//! thread starts. After stdin was read, a walk that met a path that is not
//! UTF-8 still hands off (before any write), with stdin replayed to Go.

use super::bytes_util::contains;
use super::diff;
use super::plan::{self, BatchErr, Edit, Plan};
use super::txn;
use crate::gocompat::{atoi, decode_rune, quote, trim_space};
use crate::gopath::{self, OS};
use crate::tabwriter::TabWriter;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::sync::{Mutex, OnceLock};

// ------------------------------------------------------------ output, exit

static OUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static ERR: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// stdinArg: what stdin held once read (pipedStdin or @-).
static STDIN: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// The invocation, for a hand-off.
static ARGS: OnceLock<Vec<OsString>> = OnceLock::new();
/// Set once a file was written: from then on nothing may hand off (Go would
/// apply the edit a second time).
static WROTE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn out(b: &[u8]) {
    OUT.lock().unwrap().extend_from_slice(b);
}
fn err(b: &[u8]) {
    ERR.lock().unwrap().extend_from_slice(b);
}
macro_rules! eout { ($($t:tt)*) => { err(format!($($t)*).as_bytes()) } }

mod set; // plan/commit set (after eout!, which it uses)

/// os.Exit after the buffered output (Go writes as it goes; the bytes are
/// the same).
fn exit(code: i32) -> ! {
    if crate::walk::non_utf8_seen() && !WROTE.load(std::sync::atomic::Ordering::SeqCst) {
        hand_off(); // a lossy path may be in the output: Go prints it exactly
    }
    let o = std::mem::take(&mut *OUT.lock().unwrap());
    let e = std::mem::take(&mut *ERR.lock().unwrap());
    crate::write_out(std::io::stdout(), &o);
    crate::write_out(std::io::stderr(), &e);
    std::process::exit(code)
}

/// Hands the whole invocation to Go, discarding what this run printed. If
/// stdin was already read, Go gets the same bytes on its stdin.
fn hand_off() -> ! {
    let args = ARGS.get().cloned().unwrap_or_default();
    if let Some(data) = STDIN.lock().unwrap().take() {
        replay_stdin(&data);
    }
    crate::handoff::hand_off(&args)
}

/// Puts `data` on this process's stdin (fd 0 / STD_INPUT_HANDLE) as an
/// unlinked temp file, for the Go process the hand-off starts. Go reads a
/// regular file the way it reads a pipe that held the same bytes
/// (pipedStdin, @-).
fn replay_stdin(data: &[u8]) {
    use std::io::{Seek, SeekFrom, Write};
    let dir = std::env::temp_dir();
    let name = dir.join(format!(".rnav-stdin-{}-{}", std::process::id(), txn::hash_bytes(data)));
    let mut o = fs::OpenOptions::new();
    o.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x0400_0000); // FILE_FLAG_DELETE_ON_CLOSE
        o.share_mode(7);
    }
    let Ok(mut f) = o.open(&name) else { return };
    if f.write_all(data).and_then(|_| f.seek(SeekFrom::Start(0))).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        extern "C" {
            fn dup2(a: i32, b: i32) -> i32;
        }
        let _ = fs::remove_file(&name);
        unsafe {
            dup2(f.as_raw_fd(), 0);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn SetStdHandle(which: u32, h: *mut core::ffi::c_void) -> i32;
        }
        let h = f.into_raw_handle();
        unsafe {
            SetStdHandle(-10i32 as u32, h);
        }
    }
}

// ------------------------------------------------------------------ entry

type Arg = Vec<u8>;

/// `rnav plan …` / `rnav commit …`: runs the subcommands this step ports and
/// hands every other invocation to Go. Never returns.
pub fn run(args: Vec<OsString>) -> ! {
    let raw: Vec<Arg> = args.iter().cloned().map(crate::go_arg).collect();
    let _ = ARGS.set(args);
    let cmd = String::from_utf8_lossy(&raw[0]).into_owned();
    let rest: Vec<Arg> = raw[1..].to_vec();
    let sub = first_positional(&rest);
    let native = matches!(
        (cmd.as_str(), sub.as_slice()),
        ("plan", b"replace" | b"drop" | b"set") | ("commit", b"replace" | b"create" | b"insert" | b"drop" | b"set")
    );
    // drop --match is step 4c's; until it lands Go runs any drop naming it.
    if !native || (sub == b"drop" && rest.iter().any(|a| a == b"--match")) {
        hand_off();
    }
    if cmd == "commit" && verify_seam(&rest) {
        hand_off();
    }
    if !paths_utf8(&rest) {
        hand_off();
    }
    // The parsers recurse per nesting level (symbol targets, the "now:"
    // report): a big stack, as orient/focus and the index writer use.
    let h = std::thread::Builder::new().stack_size(crate::extract::PATCH_STACK).spawn(move || {
        match (cmd.as_str(), sub.as_slice()) {
            ("plan", b"replace") => run_plan_replace(&rest),
            ("plan", b"set") => set::run_set("plan", &rest, false),
            (_, b"set") => set::run_set("commit", &rest, true),
            ("plan", _) => run_plan_drop(&rest),
            (_, b"replace") => run_commit_replace(&rest),
            (_, b"create") => run_commit_create(&rest),
            (_, b"insert") => run_commit_insert(&rest),
            _ => run_commit_drop(&rest),
        }
        exit(0)
    });
    match h {
        Ok(h) => {
            let _ = h.join();
            exit(101) // the command panicked (its message is on stderr)
        }
        Err(_) => hand_off(),
    }
}

/// The seam for `--verify` (step 4b ports Go's runVerify as a library
/// call). Until then a commit carrying `--verify` or `--verify=…` (takeVerify's
/// spellings) is handed to Go whole, before anything is read or written.
/// When 4b lands: return false here, have `take_verify` return the mode, and
/// replace `run_verify` below with the library call.
fn verify_seam(args: &[Arg]) -> bool {
    args.iter().any(|a| a == b"--verify" || a.starts_with(b"--verify="))
}

/// runVerify with verify off (the only mode that reaches this port, see
/// `verify_seam`): nothing to run.
fn run_verify(_root: &str, _changed: &[String]) {}

/// Every argument this port uses as a path must be UTF-8 (paths are Strings
/// here); text values (--old/--new/--content/--edits) may be any bytes.
fn paths_utf8(args: &[Arg]) -> bool {
    let mut i = 0;
    while i < args.len() {
        if matches!(args[i].as_slice(), b"--old" | b"--new" | b"--content" | b"--edits") && i + 1 < args.len() {
            i += 2;
            continue;
        }
        if std::str::from_utf8(&args[i]).is_err() {
            return false;
        }
        i += 1;
    }
    true
}

fn s(a: &[u8]) -> String {
    String::from_utf8_lossy(a).into_owned()
}

// ------------------------------------------------------------- arg helpers

fn take_flag_values(args: &[Arg], flag: &str) -> (Vec<Arg>, Vec<Arg>) {
    let (mut rest, mut vals) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag.as_bytes() && i + 1 < args.len() {
            vals.push(args[i + 1].clone());
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    (rest, vals)
}

fn take_flag_value(args: &[Arg], flag: &str) -> (Vec<Arg>, Arg) {
    let mut rest = Vec::new();
    let mut value = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag.as_bytes() && i + 1 < args.len() {
            value = args[i + 1].clone();
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    (rest, value)
}

fn take_flag(args: &[Arg], flag: &str) -> (Vec<Arg>, bool) {
    let present = args.iter().any(|a| a == flag.as_bytes());
    (args.iter().filter(|a| *a != flag.as_bytes()).cloned().collect(), present)
}

fn has_value_flag(args: &[Arg], flag: &str) -> bool {
    args.iter().any(|a| a == flag.as_bytes() || a.starts_with(format!("{flag}=").as_bytes()))
}

fn first_positional(args: &[Arg]) -> Arg {
    args.iter().find(|a| !a.starts_with(b"-")).cloned().unwrap_or_default()
}

/// flagSpecs for the commands ported here.
fn flag_spec(cmd: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match cmd {
        "plan replace" => (&["--in", "--old", "--new", "--edits"], &["--all"]),
        "plan drop" => (&["--in", "--match"], &[]),
        "commit replace" => (&["--in", "--old", "--new", "--edits"], &["--all", "--verify"]),
        "commit drop" => (&["--in", "--match"], &["--force", "--verify"]),
        "commit insert" => (&["--after", "--before", "--content"], &["--verify"]),
        _ => (&["--content"], &["--verify"]), // commit create
    }
}

/// checkCmdFlags / checkFlagsIn (dashArgs false).
fn check_cmd_flags(cmd: &str, args: &[Arg]) {
    let (values, bools) = flag_spec(cmd);
    let isin = |a: &[u8], set: &[&str]| set.iter().any(|s| s.as_bytes() == a);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_slice();
        if a == b"--" {
            return;
        } else if isin(a, values) {
            i += 1;
        } else if isin(a, bools) || (a.starts_with(b"--verify=") && isin(b"--verify", bools)) {
        } else if a.len() > 1 && a[0] == b'-' {
            let known: Vec<&str> = values.iter().chain(bools.iter()).copied().collect();
            eout!("rnav {cmd}: unknown flag {} (accepts {})\n", quote(a), known.join(", "));
            exit(2);
        }
        i += 1;
    }
}

/// takeVerify, verify off (a commit with --verify never gets here).
fn take_verify(args: &[Arg]) -> Vec<Arg> {
    args.to_vec()
}

/// mustWd: the repo root around the working directory.
fn must_wd(cmd: &str) -> String {
    match gopath::getwd() {
        Ok(p) => repo_root(&gopath::path_string(&p)),
        Err(e) => {
            eout!("rnav {cmd}: getwd: {}\n", txn::errno(&e));
            exit(1)
        }
    }
}

fn getwd(cmd: &str) -> String {
    match gopath::getwd() {
        Ok(p) => gopath::path_string(&p),
        Err(e) => {
            eout!("rnav {cmd}: getwd: {}\n", txn::errno(&e));
            exit(1)
        }
    }
}

/// repoRoot: the nearest ancestor holding a .git entry, else dir.
fn repo_root(dir: &str) -> String {
    let mut d = dir.to_string();
    loop {
        if fs::symlink_metadata(OS.join(&[&d, ".git"])).is_ok() {
            return d;
        }
        let parent = OS.dir(&d);
        if parent == d {
            return dir.to_string();
        }
        d = parent;
    }
}

/// cutAddr: split at the colon ending the file part, past a drive letter.
fn cut_addr(s: &str) -> (&str, &str, bool) {
    let b = s.as_bytes();
    let skip = if b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic() {
        2
    } else {
        0
    };
    match s[skip..].find(':') {
        None => (s, "", false),
        Some(i) => (&s[..skip + i], &s[skip + i + 1..], true),
    }
}

/// rebaseArg: a cwd-relative path (or address) made repo-relative.
fn rebase_arg(root: &str, arg: &str) -> String {
    if arg.is_empty() {
        return String::new();
    }
    let Ok(cwd) = gopath::getwd() else { return arg.to_string() };
    let cwd = gopath::path_string(&cwd);
    let rebase = |p: &str| -> Option<String> {
        let p = OS.from_user(p);
        let abs = if OS.is_abs(&p) { p.clone() } else { OS.join(&[&cwd, &p]) };
        fs::symlink_metadata(&abs).ok()?;
        let rel = OS.rpath_rel(root, &abs)?;
        if rel == ".." || rel.starts_with("../") {
            return None;
        }
        Some(rel)
    };
    if let Some(r) = rebase(arg) {
        return r;
    }
    let (file, rest, ok) = cut_addr(arg);
    if ok && !file.is_empty() {
        if let Some(r) = rebase(file) {
            return format!("{r}:{rest}");
        }
    }
    arg.to_string()
}

/// takeScope: every --in value, comma-split, trimmed, rebased, joined.
fn take_scope(root: &str, args: &[Arg]) -> (Vec<Arg>, String) {
    let (rest, vals) = take_flag_values(args, "--in");
    let mut scopes = Vec::new();
    for v in vals {
        for p in v.split(|&c| c == b',') {
            let p = trim_space(p);
            if !p.is_empty() {
                scopes.push(rebase_arg(root, &s(p)));
            }
        }
    }
    (rest, scopes.join(","))
}

fn in_note(scope: &[u8]) -> Vec<u8> {
    if scope.is_empty() {
        Vec::new()
    } else {
        [b" --in ".as_slice(), scope].concat()
    }
}

/// excerpt: the first line, elided past 60 bytes, quoted.
fn excerpt(v: &[u8]) -> Vec<u8> {
    let mut line = v.to_vec();
    if let Some(i) = v.iter().position(|&c| c == b'\n') {
        line = [&v[..i], " …".as_bytes()].concat();
    }
    if line.len() > 60 {
        line = [&line[..60], "…".as_bytes()].concat();
    }
    quote(&line).into_bytes()
}

// ------------------------------------------------------------------ stdin

/// A duplicate of stdin (fd 0 / the std input handle): reads share its
/// offset; None when stdin is closed.
fn stdin_file() -> Option<fs::File> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        std::io::stdin().as_fd().try_clone_to_owned().ok().map(fs::File::from)
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle;
        let h = std::io::stdin();
        let bh = h.as_handle();
        if std::os::windows::io::AsRawHandle::as_raw_handle(&bh).is_null() {
            return None;
        }
        bh.try_clone_to_owned().ok().map(fs::File::from)
    }
}

#[derive(PartialEq)]
enum StdinKind {
    Char,
    Regular,
    Other,
}

/// os.Stdin.Stat()'s mode, as pipedStdin reads it.
fn stdin_kind(f: &fs::File) -> Option<StdinKind> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let ft = f.metadata().ok()?.file_type();
        Some(if ft.is_char_device() {
            StdinKind::Char
        } else if ft.is_file() {
            StdinKind::Regular
        } else {
            StdinKind::Other
        })
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetFileType(h: *mut core::ffi::c_void) -> u32;
        }
        Some(match unsafe { GetFileType(f.as_raw_handle()) } {
            1 => StdinKind::Regular,
            2 => StdinKind::Char,
            _ => StdinKind::Other,
        })
    }
}

/// io.ReadAll(os.Stdin), with Go's error text.
fn read_stdin_all() -> Result<Vec<u8>, String> {
    let Some(mut f) = stdin_file() else {
        return Err(if cfg!(windows) {
            "invalid argument".into()
        } else {
            "read /dev/stdin: bad file descriptor".into()
        });
    };
    let mut v = Vec::new();
    f.read_to_end(&mut v).map_err(|e| txn::path_err("read", "/dev/stdin", &e))?;
    Ok(v)
}

/// pipedStdin: whether stdin carries input for an implicit read (a regular
/// file always; a pipe only if a byte or EOF arrives within 300 ms; never a
/// terminal), reading it into stdinArg if so.
fn piped_stdin() -> bool {
    let Some(f) = stdin_file() else { return false };
    match stdin_kind(&f) {
        None | Some(StdinKind::Char) => false,
        Some(StdinKind::Regular) => {
            let r = read_stdin_all();
            let ok = matches!(&r, Ok(d) if !d.is_empty());
            *STDIN.lock().unwrap() = Some(r.unwrap_or_default());
            ok
        }
        Some(StdinKind::Other) => {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut tf = f;
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 4096];
                let n = tf.read(&mut buf).unwrap_or(0);
                buf.truncate(n);
                let _ = tx.send((buf, tf));
            });
            match rx.recv_timeout(std::time::Duration::from_millis(300)) {
                Ok((b, mut tf)) => {
                    if b.is_empty() {
                        return false;
                    }
                    let mut rest = Vec::new();
                    let _ = tf.read_to_end(&mut rest);
                    *STDIN.lock().unwrap() = Some([b, rest].concat());
                    true
                }
                Err(_) => false,
            }
        }
    }
}

/// A path argument's bytes as an OS path (non-UTF-8 kept on Unix).
fn os_path(p: &[u8]) -> std::path::PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::OsStr::from_bytes(p).into()
    }
    #[cfg(not(unix))]
    {
        String::from_utf8_lossy(p).into_owned().into()
    }
}

/// loadArg: `@path` loads a file, `@-` reads stdin (once), `@@x` is `@x`.
fn load_arg(cmd: &str, flag: &str, v: &[u8]) -> Vec<u8> {
    if let Some(rest) = v.strip_prefix(b"@@") {
        return [b"@", rest].concat();
    }
    if v == b"@-" {
        if let Some(d) = STDIN.lock().unwrap().clone() {
            return d;
        }
        match read_stdin_all() {
            Ok(d) => {
                *STDIN.lock().unwrap() = Some(d.clone());
                return d;
            }
            Err(e) => {
                eout!("rnav {cmd}: {flag} @- could not read stdin: {e}\n");
                exit(2);
            }
        }
    }
    if let Some(p) = v.strip_prefix(b"@") {
        let path = os_path(p);
        let r = fs::File::open(&path).map_err(|e| ("open", e)).and_then(|mut f| {
            let mut d = Vec::new();
            f.read_to_end(&mut d).map(|_| d).map_err(|e| ("read", e))
        });
        match r {
            Ok(d) => return d,
            Err((op, e)) => {
                err(&[
                    format!("rnav {cmd}: {flag} ").as_bytes(),
                    v,
                    b" could not be read: ",
                    op.as_bytes(),
                    b" ",
                    p,
                    format!(": {}\n", txn::errno(&e)).as_bytes(),
                    b"  (@path loads a file, @- reads stdin, @@",
                    p,
                    b" passes a literal ",
                    quote(v).as_bytes(),
                    b")\n",
                ]
                .concat());
                exit(2);
            }
        }
    }
    v.to_vec()
}

// --------------------------------------------------------- addresses, lines

fn parse_range_target(s: &str) -> Option<(String, i64, i64)> {
    let i = s.rfind(':')?;
    let (a, b) = s[i + 1..].split_once('-')?;
    Some((s[..i].to_string(), atoi(a)?, atoi(b)?))
}

fn is_line_number(s: &str) -> bool {
    atoi(s).is_some_and(|n| n > 0)
}

fn is_line_range(s: &str) -> bool {
    match s.split_once('-') {
        Some((a, b)) => atoi(a).is_some() && atoi(b).is_some(),
        None => false,
    }
}

/// resolveFile: absolute against the repo root.
fn resolve_file(root: &str, file: &str) -> String {
    if OS.is_abs(file) {
        file.to_string()
    } else {
        OS.join(&[root, file])
    }
}

fn rel_path(path: &str, root: &str) -> String {
    plan::rel_path(path, root)
}

/// shellAddr: file:name as one shell word.
fn shell_addr(file: &str, name: &[u8]) -> Vec<u8> {
    let addr = [file.as_bytes(), b":", name].concat();
    let mut b = addr.as_slice();
    let mut plain = true;
    while !b.is_empty() {
        let (c, n) = decode_rune(b);
        let ok = matches!(c, Some(r) if r == '_' || r == '-' || r == '.' || r == '/' || r == ':' || r == '@' || r.is_ascii_alphanumeric());
        if !ok {
            plain = false;
            break;
        }
        b = &b[n..];
    }
    if plain {
        return addr;
    }
    let mut q = vec![b'\''];
    for &c in &addr {
        if c == b'\'' {
            q.extend_from_slice(b"'\\''");
        } else {
            q.push(c);
        }
    }
    q.push(b'\'');
    q
}

/// focusLines: lines lo..hi numbered (a CRLF file's \r dropped).
fn focus_lines(file: &str, lo: i64, hi: i64) {
    let data = match txn::read_file(file) {
        Ok(d) => d,
        Err((e, _)) => {
            eout!("rnav focus: {e}\n");
            exit(1);
        }
    };
    let lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    let lo = lo.max(1);
    let hi = hi.min(lines.len() as i64);
    let mut i = lo;
    while i <= hi {
        let l = lines[(i - 1) as usize];
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        out(&[format!("{i}\t").as_bytes(), l, b"\n"].concat());
        i += 1;
    }
}

// ----------------------------------------------------- generated warnings

const GENERATED_NAMES: &[(&str, &str)] = &[
    ("Gemfile.lock", "lock file — change via bundle"),
    ("package-lock.json", "lock file — change via npm"),
    ("npm-shrinkwrap.json", "lock file — change via npm"),
    ("yarn.lock", "lock file — change via yarn"),
    ("pnpm-lock.yaml", "lock file — change via pnpm"),
    ("bun.lockb", "lock file — change via bun"),
    ("go.sum", "checksum file — change via go mod"),
    ("Cargo.lock", "lock file — change via cargo"),
    ("poetry.lock", "lock file — change via poetry"),
    ("Pipfile.lock", "lock file — change via pipenv"),
    ("uv.lock", "lock file — change via uv"),
    ("composer.lock", "lock file — change via composer"),
    ("Podfile.lock", "lock file — change via pod"),
    ("Package.resolved", "lock file — change via swift package"),
    ("flake.lock", "lock file — change via nix flake"),
];

/// generatedWhy.
fn generated_why(path: &str) -> String {
    let base = OS.base(path);
    if let Some((_, why)) = GENERATED_NAMES.iter().find(|(n, _)| *n == base) {
        return why.to_string();
    }
    for suf in [".pb.go", "_pb2.py", ".min.js", ".min.css", ".g.dart", ".generated.ts"] {
        if base.ends_with(suf) {
            return format!("generated code ({suf})");
        }
    }
    let Ok(mut f) = fs::File::open(path) else { return String::new() };
    let mut head = vec![0u8; 1024];
    let n = f.read(&mut head).unwrap_or(0); // one read call, as Go's f.Read
    head.truncate(n);
    if contains(&head, b"DO NOT EDIT") || contains(&head, b"@generated") {
        return "marked generated in its header".into();
    }
    String::new()
}

/// warnGenerated.
fn warn_generated(root: &str, verb: &str, files: &[String]) {
    let mut seen = std::collections::HashSet::new();
    for f in files {
        let abs = if OS.is_abs(f) { f.clone() } else { OS.join(&[root, f]) };
        if !seen.insert(abs.clone()) {
            continue;
        }
        let why = generated_why(&abs);
        if !why.is_empty() {
            eout!(
                "warning: {verb} {} — a generated file ({why}); regenerate it with its tool rather than editing by hand\n",
                rel_path(&abs, root)
            );
        }
    }
}

fn plan_files(pl: &Plan) -> Vec<String> {
    pl.hunks.iter().map(|h| h.file.clone()).collect()
}

// ------------------------------------------------------------- symbols

/// The fields of ondemand.SymbolInfo the edit commands read.
#[derive(Clone)]
struct Sym {
    name: Vec<u8>,
    start_line: u32,
    end_line: u32,
    start_byte: u32,
    end_byte: u32,
}

/// ondemand.Parse (+ resolveReceivers, which changes no field read here).
fn parse(file: &str, src: &[u8]) -> Vec<Sym> {
    crate::extract::parse_symbols(file, src)
        .into_iter()
        .map(|s| Sym {
            name: s.name,
            start_line: s.start_line,
            end_line: s.end_line,
            start_byte: s.start_byte,
            end_byte: s.end_byte,
        })
        .collect()
}

/// ondemand.Parseable: strings.ToLower(filepath.Ext(path)) has a parser.
fn parseable(path: &str) -> bool {
    let base = OS.base(path);
    let Some(i) = base.rfind('.') else { return false };
    let ext = crate::gocompat::to_lower(&base.as_bytes()[i..]);
    const EXTS: &[&[u8]] = &[
        b".go", b".py", b".pyi", b".js", b".jsx", b".mjs", b".cjs", b".ts", b".tsx", b".mts", b".cts", b".rs",
        b".java", b".rb", b".c", b".h", b".cpp", b".cc", b".hpp", b".cxx", b".hxx", b".hh", b".cs", b".kt", b".kts",
        b".swift", b".php", b".scala", b".sc", b".lua", b".zig", b".yml", b".yaml", b".erb",
    ];
    EXTS.contains(&ext.as_slice())
}

/// OnDemand.GetSymbol: definitions over implementations, then the largest
/// span; symbols without a valid span skipped. None for any error (the
/// caller prints its own message).
fn get_symbol(abs: &str, name: &[u8]) -> Option<Sym> {
    fs::metadata(abs).ok()?;
    if !parseable(abs) {
        return None;
    }
    let src = txn::read_file(abs).ok()?;
    let syms = crate::extract::parse_symbols(abs, &src);
    let is_def = |t: &str| matches!(t, "struct" | "class" | "enum" | "type" | "interface" | "variable");
    let span = |s: &parsers::SymbolInfo| s.end_line as i64 - s.start_line as i64;
    let mut best: Option<&parsers::SymbolInfo> = None;
    for s in syms.iter() {
        if s.name != name || !(s.end_line >= s.start_line && s.end_byte > s.start_byte) {
            continue;
        }
        best = match best {
            None => Some(s),
            Some(b) if is_def(s.typ) && !is_def(b.typ) => Some(s),
            Some(b) if is_def(s.typ) == is_def(b.typ) && span(s) > span(b) => Some(s),
            keep => keep,
        };
    }
    best.map(|s| Sym {
        name: s.name.clone(),
        start_line: s.start_line,
        end_line: s.end_line,
        start_byte: s.start_byte,
        end_byte: s.end_byte,
    })
}

/// innermost: drop each symbol that contains another in the list.
fn innermost(syms: &[Sym]) -> Vec<Sym> {
    let mut out = Vec::new();
    for (i, s) in syms.iter().enumerate() {
        let outer = syms.iter().enumerate().any(|(j, t)| {
            i != j
                && s.start_line <= t.start_line
                && t.end_line <= s.end_line
                && (s.start_line != t.start_line || s.end_line != t.end_line || i < j)
        });
        if !outer {
            out.push(s.clone());
        }
    }
    out
}

/// srcSymbol: " [Name]" of the innermost symbol around line in src.
fn src_symbol(file: &str, src: &[u8], line: usize) -> Vec<u8> {
    let hits: Vec<Sym> =
        parse(file, src).into_iter().filter(|s| s.start_line as usize <= line && line <= s.end_line as usize).collect();
    match innermost(&hits).first() {
        None => Vec::new(),
        Some(h) => [b" [".as_slice(), &h.name, b"]"].concat(),
    }
}

/// editAddr: a resolved edit target.
struct EditAddr {
    file: String,
    rel: String,
    line: i64,
    sym: Option<Sym>,
}

impl EditAddr {
    fn display(&self) -> Vec<u8> {
        match &self.sym {
            Some(s) => shell_addr(&self.rel, &s.name),
            None if self.line > 0 => format!("{}:{}", self.rel, self.line).into_bytes(),
            None => self.rel.clone().into_bytes(),
        }
    }
}

/// resolveEditAddr: file, file:N or file:Symbol.
fn resolve_edit_addr(root: &str, addr: &str) -> Result<EditAddr, Vec<u8>> {
    let (file, rest, _) = cut_addr(addr);
    let abs = resolve_file(root, file);
    let mut a = EditAddr { rel: rel_path(&abs, root), file: abs, line: 0, sym: None };
    match fs::metadata(&a.file) {
        Ok(md) if !md.is_dir() => {}
        _ => return Err(format!("{file} is not a file").into_bytes()),
    }
    if rest.is_empty() {
        return Ok(a);
    }
    if is_line_number(rest) {
        a.line = atoi(rest).unwrap_or(0);
        return Ok(a);
    }
    // NewOnDemand: makes the repo's rnav dir (and its root.txt) as Go does.
    let _ = crate::files::home_rnav_dir(std::path::Path::new(root));
    match get_symbol(&a.file, rest.as_bytes()) {
        Some(sy) => {
            a.sym = Some(sy);
            Ok(a)
        }
        None => Err(format!("no symbol {} in {} (`rnav focus {}` outlines it)", quote(rest.as_bytes()), a.rel, a.rel)
            .into_bytes()),
    }
}

/// symbolScope: is the scope file:Symbol? Resolve it (exit 1 if it fails).
fn symbol_scope(root: &str, scope: &str) -> Option<EditAddr> {
    let (file, rest, ok) = cut_addr(scope);
    if !ok || rest.is_empty() || scope.contains(',') || is_line_number(rest) || is_line_range(rest) {
        return None;
    }
    match fs::metadata(resolve_file(root, file)) {
        Ok(md) if !md.is_dir() => {}
        _ => return None,
    }
    match resolve_edit_addr(root, scope) {
        Ok(a) => Some(a),
        Err(e) => {
            err(&[b"rnav commit replace: ".as_slice(), &e, b"\n"].concat());
            exit(1);
        }
    }
}

// --------------------------------------------------------- after a commit

type Snapshot = BTreeMap<String, Vec<u8>>;

fn snapshot(pl: &Plan) -> Snapshot {
    let mut m = Snapshot::new();
    for h in &pl.hunks {
        if m.contains_key(&h.file) {
            continue;
        }
        if let Ok(d) = fs::read(&h.file) {
            m.insert(h.file.clone(), d);
        }
    }
    m
}

/// changedFiles: snapshotted files whose content differs now, sorted.
fn changed_files(before: &Snapshot) -> Vec<String> {
    before.iter().filter(|(f, old)| fs::read(f).is_ok_and(|now| &now != *old)).map(|(f, _)| f.clone()).collect()
}

/// reportTouched: the fresh address of each symbol an edit landed in.
fn report_touched(root: &str, before: &Snapshot, changed: &[String]) {
    const PER_FILE: usize = 6;
    const TOTAL: usize = 12;
    let (mut shown, mut omitted) = (0usize, 0usize);
    for f in changed {
        let Ok(after) = fs::read(f) else { continue };
        let rel = rel_path(f, root);
        let syms = parse(f, &after);
        let spans = diff::changed_line_spans(&before[f], &after);
        if syms.is_empty() && !spans.is_empty() {
            eout!("  now: {rel}:{}-{}\n", spans[0].lo, spans[spans.len() - 1].hi);
            shown += 1;
            continue;
        }
        let mut lines: Vec<Vec<u8>> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for sp in &spans {
            let hits: Vec<Sym> = syms
                .iter()
                .filter(|s| (s.start_line as usize) <= sp.hi && sp.lo <= s.end_line as usize)
                .cloned()
                .collect();
            let hits = innermost(&hits);
            if hits.is_empty() {
                lines.push(format!("  now: {rel}:{}-{}", sp.lo, sp.hi).into_bytes());
                continue;
            }
            for h in hits {
                if !seen.insert((h.name.clone(), h.start_line)) {
                    continue;
                }
                lines.push(
                    [
                        b"  now: ".as_slice(),
                        &shell_addr(&rel, &h.name),
                        format!("  lines {}-{}", h.start_line, h.end_line).as_bytes(),
                    ]
                    .concat(),
                );
            }
        }
        for (i, l) in lines.iter().enumerate() {
            if i == PER_FILE || shown == TOTAL {
                omitted += lines.len() - i;
                break;
            }
            err(l);
            err(b"\n");
            shown += 1;
        }
    }
    if omitted > 0 {
        eout!("  … {omitted} more edited symbol(s) not listed\n");
    }
}

/// showChanges: the removed and added lines, capped.
fn show_changes(root: &str, before: &Snapshot, changed: &[String]) {
    const MAX_LINES: usize = 30;
    const MAX_RUN: usize = 4;
    let (mut printed, mut hidden) = (0usize, 0usize);
    let mut emit = |line: Vec<u8>| {
        if printed >= MAX_LINES {
            hidden += 1;
            return;
        }
        err(&line);
        err(b"\n");
        printed += 1;
    };
    for f in changed {
        let Ok(after) = fs::read(f) else { continue };
        let rel = rel_path(f, root);
        let Some(runs) = diff::changed_runs(&before[f], &after) else {
            emit(format!("  {rel}: large change (git diff {rel})").into_bytes());
            continue;
        };
        for r in runs {
            emit(format!("  {rel}:{}", r.at).into_bytes());
            if r.removed.is_empty() && r.added.len() > MAX_RUN {
                emit([b"    +", r.added[0].as_slice()].concat());
                emit(format!("    … {} more lines added", r.added.len() - 1).into_bytes());
            } else if r.added.is_empty() && r.removed.len() > MAX_RUN {
                emit([b"    -", r.removed[0].as_slice()].concat());
                emit(format!("    … {} more lines removed", r.removed.len() - 1).into_bytes());
            } else {
                for l in &r.removed {
                    emit([b"    -", l.as_slice()].concat());
                }
                for l in &r.added {
                    emit([b"    +", l.as_slice()].concat());
                }
            }
        }
    }
    if hidden > 0 {
        eout!("  … {hidden} more diff lines (git diff for the rest)\n");
    }
}

/// afterCommit (report=true: every commit ported here reports).
fn after_commit(root: &str, before: &Snapshot) {
    let changed = changed_files(before);
    report_touched(root, before, &changed);
    show_changes(root, before, &changed);
    warn_generated(root, "edited", &changed);
    run_verify(root, &changed);
}

fn apply_or_exit(pl: &Plan, moved: &str) -> usize {
    before_write();
    WROTE.store(true, std::sync::atomic::Ordering::SeqCst);
    match pl.apply() {
        Ok(n) => n,
        Err(e) => {
            eout!("rnav commit: splice failed ({moved}): {e}\n");
            exit(1);
        }
    }
}

/// Before anything is written: a walk that met a path that is not UTF-8
/// hands the command to Go (this port keeps paths as Strings).
fn before_write() {
    if crate::walk::non_utf8_seen() {
        hand_off();
    }
}

// --------------------------------------------------------------- replace

/// escapeHint.
fn escape_hint(root: &str, old: &[u8], scope: &[u8]) -> Vec<u8> {
    let cands = plan::unescape_candidates(old);
    if cands.is_empty() {
        return Vec::new();
    }
    for un in &cands {
        if let Ok(pl) = plan::replace(root, un, b"", scope) {
            if !pl.hunks.is_empty() {
                let first = un.split(|&c| c == b'\n').next().unwrap_or(b"");
                return [
                    format!("  hint: the old text has backslash escapes (\\\" \\$ \\n …), matched literally. With them undone it occurs {} time(s):\n    ", pl.hunks.len()).as_bytes(),
                    first,
                    b"\n  Pass text through a heredoc so nothing needs escaping: rnav commit replace --in <file> <<'EOF' with <<<<<<< old / ======= / >>>>>>> new blocks.\n",
                ]
                .concat();
            }
        }
    }
    "  hint: the old text contains backslashes, which are matched literally — if they were shell escaping, pass the text via a heredoc (--edits @-).\n".as_bytes().to_vec()
}

fn parse_edits_or_exit(cmd: &str, v: &[u8]) -> Vec<Edit> {
    match plan::parse_edits(v) {
        Ok(e) => e,
        Err(m) => {
            err(&[format!("rnav {cmd} replace: ").as_bytes(), &m, b"\n"].concat());
            err("  format: <<<<<<< old / <text> / ======= / <text> / >>>>>>> new, one block per edit\n".as_bytes());
            exit(2);
        }
    }
}

/// batchEdits.
fn batch_edits(cmd: &str, args: &[Arg], old_s: &[u8], new_s: &[u8]) -> Option<Vec<Edit>> {
    let (_, v) = take_flag_value(args, "--edits");
    let v = if !v.is_empty() {
        if !old_s.is_empty() || !new_s.is_empty() {
            eout!("rnav {cmd} replace: --edits carries its own old/new sections; drop --old/--new\n");
            exit(2);
        }
        load_arg(cmd, "--edits", &v)
    } else if old_s.is_empty() && new_s.is_empty() && piped_stdin() {
        load_arg(cmd, "--edits", b"@-")
    } else if old_s.is_empty() {
        eout!("rnav {cmd} replace: nothing to find — give --old <text>, a range (--in file:lo-hi), or edit blocks on stdin:\n  rnav {cmd} replace --in <file> <<'EOF'\n  <<<<<<< old\n  <text>\n  =======\n  <replacement>\n  >>>>>>> new\n  EOF\n");
        exit(2);
    } else {
        return None;
    };
    Some(parse_edits_or_exit(cmd, &v))
}

/// targetedBlocks: edit blocks for a symbol or range target with no
/// --old/--new; Some((file scope, edits)).
fn targeted_blocks(cmd: &str, args: &[Arg], root: &str, scope: &str) -> Option<(String, Vec<Edit>)> {
    if has_value_flag(args, "--old") || has_value_flag(args, "--new") {
        return None;
    }
    let file = if let Some((f, _, _)) = parse_range_target(scope) { f } else { symbol_scope(root, scope)?.rel };
    let (_, v) = take_flag_value(args, "--edits");
    let v = if !v.is_empty() {
        load_arg(cmd, "--edits", &v)
    } else if piped_stdin() {
        load_arg(cmd, "--edits", b"@-")
    } else {
        eout!("rnav {cmd} replace: --in {scope} needs --new <text|@file> (its replacement; --new '' deletes it) or edit blocks on stdin — nothing written\n");
        exit(2);
    };
    Some((file, parse_edits_or_exit(cmd, &v)))
}

/// runReplaceBatch.
fn run_replace_batch(cmd: &str, edits: &[Edit], scope: &str, root: &str, apply: bool, all: bool) {
    let (pl, res) = match plan::replace_batch(root, edits, scope.as_bytes()) {
        Ok(x) => x,
        Err(BatchErr::NoMatch { index, edit, scope: bs }) => {
            err(&[
                format!("rnav {cmd} replace: edit {} of {}: no occurrences of ", index + 1, edits.len()).as_bytes(),
                &excerpt(&edit.old),
                &in_note(&bs),
                " — nothing written\n".as_bytes(),
            ]
            .concat());
            if index > 0 {
                err(b"  (edits apply in order: it is matched against the text the edits before it produced)\n");
            }
            err(&escape_hint(root, &edit.old, &bs));
            exit(1);
        }
    };
    for (k, r) in res.iter().enumerate() {
        err(&[
            format!("edit {}: {}\u{d7} {}:{}", k + 1, r.count, rel_path(&r.file, root), r.line).as_bytes(),
            &src_symbol(&r.file, &r.src, r.line),
            b"\n",
        ]
        .concat());
    }
    let multi: Vec<String> = res
        .iter()
        .enumerate()
        .filter(|(_, r)| r.count > 1)
        .map(|(k, r)| format!("edit {} ({}\u{d7})", k + 1, r.count))
        .collect();
    if !multi.is_empty() && !all {
        let msg = format!(
            "{} matched more than one site. Widen its old text until it is unique, or pass --all to replace every match",
            multi.join(", ")
        );
        if apply {
            eout!("rnav commit replace: {msg} — nothing written\n");
            exit(1);
        }
        eout!("warning: {msg}; commit refuses without it\n");
    }
    if !apply {
        for h in &pl.hunks {
            out(&pl.diffs[&h.file]);
        }
        warn_generated(root, "plan touches", &plan_files(&pl));
        err(&[
            format!("\nplan — {} edit(s) across {} file(s)", edits.len(), pl.hunks.len()).as_bytes(),
            &in_note(scope.as_bytes()),
            b", all matched. Apply: same command with `commit` in place of `plan` (add --verify)\n",
        ]
        .concat());
        return;
    }
    let before = snapshot(&pl);
    apply_or_exit(&pl, "repo moved? re-plan");
    err(&[
        format!("replaced: {} edit(s) across {} file(s)", edits.len(), pl.hunks.len()).as_bytes(),
        &in_note(scope.as_bytes()),
        b"\n",
    ]
    .concat());
    after_commit(root, &before);
}

/// replaceFlags: --old/--new (loaded) and the rebased --in.
fn replace_flags(cmd: &str, args: &[Arg]) -> (Vec<u8>, Vec<u8>, String) {
    let (args, scope) = take_scope(&must_wd(cmd), args);
    let (args, o) = take_flag_value(&args, "--old");
    let (_, n) = take_flag_value(&args, "--new");
    (load_arg(cmd, "--old", &o), load_arg(cmd, "--new", &n), scope)
}

/// The tabwriter rnav's tables use (minwidth 0, tabwidth 4, padding 2).
fn tabwrite(input: &[u8]) -> Vec<u8> {
    let mut tw = TabWriter::new();
    tw.write(input);
    tw.finish()
}

fn run_plan_replace(args: &[Arg]) {
    check_cmd_flags("plan replace", args);
    let (old_s, new_s, scope) = replace_flags("plan", args);
    let root = must_wd("plan");
    if let Some((file, edits)) = targeted_blocks("plan", args, &root, &scope) {
        let (_, all) = take_flag(args, "--all");
        run_replace_batch("plan", &edits, &file, &root, false, all);
        return;
    }
    if let (Some((file, lo, hi)), true) = (parse_range_target(&scope), old_s.is_empty()) {
        let f = resolve_file(&root, &file);
        if let Err(e) = plan::range_edit(&f, lo, hi, &new_s, "replace") {
            eout!("rnav plan: {e}\n");
            exit(1);
        }
        out(format!("replace {scope} with {} new byte(s); current content:\n", new_s.len()).as_bytes());
        focus_lines(&f, lo, hi);
        warn_generated(&root, "plan touches", &[f]);
        eout!("\nplan replace {scope}. Apply:\n  rnav commit replace --in {scope} --new <…> --verify\n");
        return;
    }
    let (_, all) = take_flag(args, "--all");
    if let Some(edits) = batch_edits("plan", args, &old_s, &new_s) {
        run_replace_batch("plan", &edits, &scope, &root, false, all);
        return;
    }
    let pl = match plan::replace(&root, &old_s, &new_s, scope.as_bytes()) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav plan: {e}\n");
            exit(1);
        }
    };
    if pl.hunks.is_empty() {
        err(&[
            b"rnav plan replace: no occurrences of ".as_slice(),
            &excerpt(&old_s),
            &in_note(scope.as_bytes()),
            " — nothing to apply\n".as_bytes(),
        ]
        .concat());
        err(&escape_hint(&root, &old_s, scope.as_bytes()));
        exit(1);
    }
    let mut tw = Vec::new();
    for h in &pl.hunks {
        tw.extend_from_slice(format!("{}:{}\t", rel_path(&h.file, &root), h.line).as_bytes());
        tw.extend_from_slice(&h.text);
        tw.push(b'\n');
    }
    out(&tabwrite(&tw));
    warn_generated(&root, "plan touches", &plan_files(&pl));
    let mut all_flag = "";
    if pl.hunks.len() > 1 {
        all_flag = " --all";
        if !all {
            eout!(
                "\nwarning: the old text matches {} sites; commit refuses without --all (or widen --old until it is unique)\n",
                pl.hunks.len()
            );
        }
    }
    let note = s(&in_note(scope.as_bytes()));
    eout!(
        "\nplan — {} occurrence(s) of the old text{note} — apply with:\n  rnav commit replace --old <…> --new <…>{note}{all_flag} --verify\n",
        pl.hunks.len()
    );
}

fn run_commit_replace(args: &[Arg]) {
    check_cmd_flags("commit replace", args);
    let args = &take_verify(args);
    let (old_s, new_s, scope) = replace_flags("commit", args);
    let root = must_wd("commit");
    if let Some((file, edits)) = targeted_blocks("commit", args, &root, &scope) {
        let (_, all) = take_flag(args, "--all");
        run_replace_batch("commit", &edits, &file, &root, true, all);
        return;
    }
    if let Some(a) = symbol_scope(&root, &scope) {
        let (_, all) = take_flag(args, "--all");
        commit_symbol_replace(&root, &a, &old_s, &new_s, all);
        return;
    }
    if let (Some((file, lo, hi)), true) = (parse_range_target(&scope), old_s.is_empty()) {
        let pl = match plan::range_edit(&resolve_file(&root, &file), lo, hi, &new_s, "replace") {
            Ok(p) => p,
            Err(e) => {
                eout!("rnav commit: {e}\n");
                exit(1);
            }
        };
        let before = snapshot(&pl);
        apply_or_exit(&pl, "repo moved? re-plan");
        eout!("replaced {scope} ({} line(s))\n", hi - lo + 1);
        after_commit(&root, &before);
        return;
    }
    let (_, all) = take_flag(args, "--all");
    if let Some(edits) = batch_edits("commit", args, &old_s, &new_s) {
        run_replace_batch("commit", &edits, &scope, &root, true, all);
        return;
    }
    let pl = match plan::replace(&root, &old_s, &new_s, scope.as_bytes()) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav commit: {e}\n");
            exit(1);
        }
    };
    if pl.hunks.is_empty() {
        err(&[
            b"rnav commit replace: no occurrences of ".as_slice(),
            &excerpt(&old_s),
            &in_note(scope.as_bytes()),
            " — nothing changed\n".as_bytes(),
        ]
        .concat());
        err(&escape_hint(&root, &old_s, scope.as_bytes()));
        exit(1);
    }
    if pl.hunks.len() > 1 && !all {
        eout!("rnav commit replace: the old text matches {} sites — nothing written. Widen --old until it is unique, narrow --in, or pass --all to replace every one:\n", pl.hunks.len());
        for (i, h) in pl.hunks.iter().enumerate() {
            if i == 10 {
                eout!("  … {} more\n", pl.hunks.len() - i);
                break;
            }
            err(&[format!("  {}:{}  ", rel_path(&h.file, &root), h.line).as_bytes(), &h.text, b"\n"].concat());
        }
        exit(1);
    }
    let before = snapshot(&pl);
    let n = apply_or_exit(&pl, "repo moved? re-plan");
    err(&[format!("replaced {n} occurrence(s)").as_bytes(), &in_note(scope.as_bytes()), b"\n"].concat());
    after_commit(&root, &before);
}

/// commitSymbolReplace: the symbol's lines (no --old), or a literal that
/// must match once inside it.
fn commit_symbol_replace(root: &str, a: &EditAddr, old_s: &[u8], new_s: &[u8], all: bool) {
    let sym = a.sym.as_ref().unwrap();
    if old_s.is_empty() {
        let mut start = sym.start_line as i64;
        if starts_with_leading_line(new_s) {
            let data = match txn::read_file(&a.file) {
                Ok(d) => d,
                Err((e, _)) => {
                    eout!("rnav commit: {e}\n");
                    exit(1);
                }
            };
            start = leading_start(&split_lines(&data), start);
        }
        let pl = match plan::range_edit(&a.file, start, sym.end_line as i64, new_s, "replace") {
            Ok(p) => p,
            Err(e) => {
                eout!("rnav commit: {e}\n");
                exit(1);
            }
        };
        let before = snapshot(&pl);
        apply_or_exit(&pl, "repo moved? re-plan");
        err(&[b"replaced ".as_slice(), &a.display(), format!(" (was lines {start}-{})\n", sym.end_line).as_bytes()]
            .concat());
        after_commit(root, &before);
        return;
    }
    let mut pl = match plan::replace(root, old_s, new_s, a.rel.as_bytes()) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav commit: {e}\n");
            exit(1);
        }
    };
    // Go keeps hunks by byte span alone (a scope that also matched another
    // file keeps that file's hunks inside the same span).
    let kept: Vec<plan::Hunk> = pl
        .hunks
        .drain(..)
        .filter(|h| h.offset >= sym.start_byte as usize && h.offset + h.len <= sym.end_byte as usize)
        .enumerate()
        .map(|(i, mut h)| {
            h.id = i;
            h
        })
        .collect();
    pl.hunks = kept;
    if pl.hunks.is_empty() {
        err(&[
            b"rnav commit replace: no occurrences of ".as_slice(),
            &excerpt(old_s),
            b" in ",
            &a.display(),
            " — nothing changed\n".as_bytes(),
        ]
        .concat());
        exit(1);
    }
    if pl.hunks.len() > 1 && !all {
        err(&[
            format!("rnav commit replace: the old text matches {} sites in ", pl.hunks.len()).as_bytes(),
            &a.display(),
            " — nothing written. Widen --old, or pass --all:\n".as_bytes(),
        ]
        .concat());
        for h in &pl.hunks {
            err(&[format!("  {}:{}  ", a.rel, h.line).as_bytes(), &h.text, b"\n"].concat());
        }
        exit(1);
    }
    let before = snapshot(&pl);
    let n = apply_or_exit(&pl, "repo moved? re-plan");
    err(&[format!("replaced {n} occurrence(s) in ").as_bytes(), &a.display(), b"\n"].concat());
    after_commit(root, &before);
}

// ---------------------------------------------------------------- insert

/// commentLine: `^\s*(//|/\*|\*|--|;|@|#\[|#!\[|#)` (RE2's \s: [\t\n\f\r ]).
fn comment_line(l: &[u8]) -> bool {
    let t = skip_re2_space(l);
    t.starts_with(b"//")
        || t.starts_with(b"/*")
        || t.starts_with(b"--")
        || matches!(t.first(), Some(b'*' | b';' | b'@' | b'#'))
}

fn skip_re2_space(l: &[u8]) -> &[u8] {
    let n = l.iter().take_while(|c| matches!(c, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')).count();
    &l[n..]
}

/// preproc: `^\s*#\s*(include|define|…|line)\b`.
fn preproc(l: &[u8]) -> bool {
    let t = skip_re2_space(l);
    let Some(t) = t.strip_prefix(b"#") else { return false };
    let t = skip_re2_space(t);
    const KW: &[&[u8]] = &[
        b"include", b"define", b"undef", b"if", b"ifdef", b"ifndef", b"elif", b"else", b"endif", b"pragma", b"import",
        b"error", b"line",
    ];
    KW.iter().any(|k| t.starts_with(k) && !t.get(k.len()).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_'))
}

/// splitLines: lines keeping their "\n" (no empty last element).
fn split_lines(data: &[u8]) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = data.split_inclusive(|&c| c == b'\n').collect();
    if data.is_empty() {
        v.clear();
    }
    v
}

/// startsWithLeadingLine.
fn starts_with_leading_line(text: &[u8]) -> bool {
    for l in text.split(|&c| c == b'\n') {
        if trim_space(l).is_empty() {
            continue;
        }
        return comment_line(l) && !preproc(l);
    }
    false
}

/// leadingStart: up from a symbol's first line over its doc comment and
/// attributes.
fn leading_start(lines: &[&[u8]], start: i64) -> i64 {
    let mut l = start;
    while l > 1 {
        let Some(prev) = lines.get((l - 2) as usize) else { break };
        if !comment_line(prev) || preproc(prev) {
            break;
        }
        l -= 1;
    }
    l
}

/// insertPoint: the byte offset and the text (content plus separating
/// newlines).
fn insert_point(data: &[u8], a: &EditAddr, after: bool, content: &[u8]) -> (usize, Vec<u8>) {
    let mut content = content.to_vec();
    if !content.ends_with(b"\n") {
        content.push(b'\n');
    }
    let lines = split_lines(data);
    let line_start = |n: i64| -> usize {
        let mut off = 0;
        let mut i = 0i64;
        while i < n - 1 && (i as usize) < lines.len() {
            off += lines[i as usize].len();
            i += 1;
        }
        off
    };
    let terminated = data.is_empty() || data[data.len() - 1] == b'\n';
    let cat = |a: &[u8], b: &[u8]| [a, b].concat();
    if let Some(sym) = &a.sym {
        if after {
            let off = line_start(sym.end_line as i64 + 1);
            if off == data.len() && !terminated {
                return (off, cat(b"\n\n", &content));
            }
            return (off, cat(b"\n", &content));
        }
        return (line_start(leading_start(&lines, sym.start_line as i64)), cat(&content, b"\n"));
    }
    if a.line > 0 && after {
        let off = line_start(a.line + 1);
        if off == data.len() && !terminated {
            return (off, cat(b"\n", &content));
        }
        return (off, content);
    }
    if a.line > 0 {
        return (line_start(a.line), content);
    }
    if after {
        let mut sep = Vec::new();
        if !terminated {
            sep.push(b'\n');
        }
        if !data.is_empty() && !trim_space(lines[lines.len() - 1]).is_empty() {
            sep.push(b'\n');
        }
        return (data.len(), cat(&sep, &content));
    }
    (0, content)
}

fn run_commit_insert(args: &[Arg]) {
    check_cmd_flags("commit insert", args);
    let args = take_verify(args);
    let (args, after) = take_flag_value(&args, "--after");
    let (args, before_addr) = take_flag_value(&args, "--before");
    let (_, content) = take_flag_value(&args, "--content");
    let content = load_arg("commit", "--content", &content);
    if after.is_empty() == before_addr.is_empty() {
        err(b"rnav commit insert: give exactly one of --after <addr> or --before <addr> (file, file:N or file:Symbol)\n");
        exit(2);
    }
    if content.is_empty() {
        err(b"rnav commit insert: --content is empty\n");
        exit(2);
    }
    let (addr, is_after) = if after.is_empty() { (before_addr, false) } else { (after, true) };
    let root = must_wd("commit");
    let a = match resolve_edit_addr(&root, &rebase_arg(&root, &s(&addr))) {
        Ok(a) => a,
        Err(e) => {
            err(&[b"rnav commit insert: ".as_slice(), &e, b"\n"].concat());
            exit(1);
        }
    };
    let data = match txn::read_file(&a.file) {
        Ok(d) => d,
        Err((e, _)) => {
            eout!("rnav commit insert: {e}\n");
            exit(1);
        }
    };
    let (off, text) = insert_point(&data, &a, is_after, &content);
    let pl = match plan::insert(&a.file, off, &text) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav commit insert: {e}\n");
            exit(1);
        }
    };
    let snap = snapshot(&pl);
    apply_or_exit(&pl, "repo moved? re-plan");
    let trimmed = {
        let mut t = content.as_slice();
        while let Some(x) = t.strip_suffix(b"\n") {
            t = x;
        }
        t
    };
    let n = memchr::memchr_iter(b'\n', trimmed).count() + 1;
    err(&[
        format!("inserted {n} line(s) {} ", if is_after { "after" } else { "before" }).as_bytes(),
        &a.display(),
        b"\n",
    ]
    .concat());
    after_commit(&root, &snap);
}

// ------------------------------------------------------------ drop, create

fn run_plan_drop(args: &[Arg]) {
    check_cmd_flags("plan drop", args);
    let root = must_wd("plan");
    let (args, _match) = take_flag_value(args, "--match"); // "" here: --match goes to Go
    let (_, scope) = take_scope(&root, &args);
    let Some((file, lo, hi)) = parse_range_target(&scope) else {
        err(b"rnav plan drop: needs --in <file:lo-hi> or --match <text>\n");
        exit(2);
    };
    let f = resolve_file(&root, &file);
    if let Err(e) = plan::range_edit(&f, lo, hi, b"", "drop") {
        eout!("rnav plan: {e}\n");
        exit(1);
    }
    out(format!("drop {scope} — {} line(s) to remove:\n", hi - lo + 1).as_bytes());
    focus_lines(&f, lo, hi);
    warn_generated(&root, "plan touches", &[f]);
    eout!("\nplan drop {scope}. Apply:\n  rnav commit drop --in {scope} --verify\n");
}

fn run_commit_drop(args: &[Arg]) {
    check_cmd_flags("commit drop", args);
    let args = take_verify(args);
    let (args, _force) = take_flag(&args, "--force");
    let root = must_wd("commit");
    let (args, _match) = take_flag_value(&args, "--match"); // "" here: --match goes to Go
    let (_, scope) = take_scope(&root, &args);
    let Some((file, lo, hi)) = parse_range_target(&scope) else {
        err(b"rnav commit drop: needs --in <file:lo-hi> or --match <text>\n");
        exit(2);
    };
    let pl = match plan::range_edit(&resolve_file(&root, &file), lo, hi, b"", "drop") {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav commit: {e}\n");
            exit(1);
        }
    };
    let before = snapshot(&pl);
    apply_or_exit(&pl, "repo moved? re-plan");
    eout!("dropped {scope} ({} line(s))\n", hi - lo + 1);
    after_commit(&root, &before);
}

fn run_commit_create(args: &[Arg]) {
    check_cmd_flags("commit create", args);
    let args = take_verify(args);
    let (args, content) = take_flag_value(&args, "--content");
    if args.len() < 2 {
        err(b"rnav commit: usage: commit create <path> --content <text|@file>\n");
        exit(2);
    }
    let path = s(&args[1]);
    let root = must_wd("commit");
    let abs = if OS.is_abs(&path) { path.clone() } else { OS.join(&[&getwd("commit"), &path]) };
    let body = load_arg("commit", "--content", &content);
    before_write();
    WROTE.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Err(e) = txn::write_file(&abs, &body) {
        eout!("rnav commit: {e}\n");
        exit(1);
    }
    eout!("created {path} ({} bytes)\n", body.len());
    run_verify(&root, &[abs]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leading_lines() {
        assert!(comment_line(b"  // doc\n"));
        assert!(comment_line(b"#[derive(Debug)]"));
        assert!(comment_line(b"@Override"));
        assert!(!comment_line(b"func f() {}"));
        assert!(preproc(b"#include <x>"));
        assert!(preproc(b"# if X"));
        assert!(!preproc(b"#ifx"));
        assert!(!preproc(b"# comment"));
        let lines = split_lines(b"#include <a>\n// doc\n/// more\nfn f() {}\n");
        assert_eq!(leading_start(&lines, 4), 2);
        assert!(starts_with_leading_line(b"\n  // new doc\nfn g() {}"));
        assert!(!starts_with_leading_line(b"#define X 1\n"));
    }

    #[test]
    fn addresses() {
        assert_eq!(cut_addr("C:\\x\\y.go:Sym"), ("C:\\x\\y.go", "Sym", true));
        assert_eq!(cut_addr("a.go:10-20"), ("a.go", "10-20", true));
        assert_eq!(parse_range_target("a.go:3-5"), Some(("a.go".into(), 3, 5)));
        assert_eq!(parse_range_target("a.go:x-5"), None);
        assert_eq!(shell_addr("a.go", b"F"), b"a.go:F");
        assert_eq!(shell_addr("a.yml", b"jobs[it's]"), b"'a.yml:jobs[it'\\''s]'");
        assert_eq!(excerpt(b"ab\ncd"), "\"ab …\"".as_bytes());
    }
}
