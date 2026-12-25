//! The edit commands: plan/commit replace, drop, insert and create, batch
//! replace, symbol edits and the shared commit tail.
//!
//! Handled here: `plan replace`, `commit replace` (every form: blocks
//! on stdin or `--edits`, `<<<<<<< <path>` scopes, `--old/--new` with
//! @file/@-/@@, `--all`, `--in file:Symbol`, `--in file:lo-hi`), `commit
//! insert`, `plan/commit drop --in file:lo-hi` and `commit create`, with
//! `--verify` / `--verify=all` / `--verify=related` (verify.rs's library:
//! `take_verify`, `warn_generated`, `run_verify`, on this module's buffers).
//!
//! `plan`/`commit rename` and `drop --match` (the ballots and votes)
//! are in `cmd/rename.rs`, `cmd/dropmatch.rs` and `cmd/vote.rs`; `set` in
//! `cmd/set.rs`.
//!
//! A host where no big-stack thread starts gets an error (exit 2) before
//! anything is read or written. Paths and path arguments are
//! `bstr`-encoded Strings (raw bytes, losslessly): `fs` is txn.rs's shim
//! over them, and `eout!` prints the raw bytes.

use super::diff;
use super::plan::{self, BatchErr, Edit, Plan};
use super::span_guard;
use super::txn;
use super::txn::fs;
use crate::files::{Exit, Out};
use crate::pathrules::{self, OS};
use crate::tabwriter::TabWriter;
use crate::textutil::{atoi, decode_rune, quote, trim_space};
use crate::verify;
use std::collections::BTreeMap;
use std::io::Read;

// ------------------------------------------------------------ command context

/// Formatted text holding `bstr`-encoded paths: their raw bytes go to stderr.
macro_rules! eout { ($ctx:expr, $($t:tt)*) => { $ctx.err(&crate::bstr::dec(&format!($($t)*))) } }

pub(super) type R<T> = Result<T, Exit>;

/// Per-invocation state for `plan`/`commit` commands (no process-global statics).
pub(super) struct Ctx<'a> {
    out: &'a mut Out,
    stdin: Option<Vec<u8>>,
    verify: verify::Mode,
}

impl<'a> Ctx<'a> {
    fn new(out: &'a mut Out) -> Self {
        Self { out, stdin: None, verify: verify::Mode::Off }
    }

    pub(super) fn out(&mut self, b: &[u8]) {
        self.out.stdout.extend_from_slice(b);
    }

    pub(super) fn err(&mut self, b: &[u8]) {
        self.out.stderr.extend_from_slice(b);
    }

    pub(super) fn take_verify(&mut self, args: &[Arg]) -> R<Vec<Arg>> {
        let (rest, mode) = verify::take_verify(args, self.out)?;
        self.verify = mode;
        Ok(rest)
    }

    pub(super) fn warn_generated(&mut self, root: &str, verb: &str, files: &[String]) {
        verify::warn_generated(root, verb, files, self.out);
    }

    pub(super) fn run_verify(&mut self, root: &str, changed: &[String]) -> R<()> {
        verify::run_verify(root, self.verify, changed, self.out)
    }

    /// Whether stdin carries input for an implicit read (a regular file always;
    /// a pipe only if a byte or EOF arrives within 300 ms; never a terminal),
    /// caching it in `self.stdin` if so.
    fn piped_stdin(&mut self) -> bool {
        let Some(f) = stdin_file() else { return false };
        match stdin_kind(&f) {
            None | Some(StdinKind::Char) => false,
            Some(StdinKind::Regular) => {
                let r = read_stdin_all();
                let ok = matches!(&r, Ok(d) if !d.is_empty());
                self.stdin = Some(r.unwrap_or_default());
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
                        self.stdin = Some([b, rest].concat());
                        true
                    }
                    Err(_) => false,
                }
            }
        }
    }

    /// `@path` loads a file, `@-` reads stdin (once), `@@x` is `@x`.
    pub(super) fn load_arg(&mut self, cmd: &str, flag: &str, v: &[u8]) -> R<Vec<u8>> {
        if let Some(rest) = v.strip_prefix(b"@@") {
            return Ok([b"@", rest].concat());
        }
        if v == b"@-" {
            if let Some(d) = self.stdin.clone() {
                return Ok(d);
            }
            match read_stdin_all() {
                Ok(d) => {
                    self.stdin = Some(d.clone());
                    return Ok(d);
                }
                Err(e) => {
                    eout!(self, "rnav {cmd}: {flag} @- could not read stdin: {e}\n");
                    return Err(Exit(2));
                }
            }
        }
        if let Some(p) = v.strip_prefix(b"@") {
            let path = os_path(p);
            let r = crate::fsx::open(&path).map_err(|e| ("open", e)).and_then(|mut f| {
                let mut d = Vec::new();
                f.read_to_end(&mut d).map(|_| d).map_err(|e| ("read", e))
            });
            match r {
                Ok(d) => return Ok(d),
                Err((op, e)) => {
                    self.err(
                        &[
                            gb(format!("rnav {cmd}: {flag} ")).as_slice(),
                            v,
                            b" could not be read: ",
                            op.as_bytes(),
                            b" ",
                            p,
                            gb(format!(": {}\n", txn::errno(&e))).as_slice(),
                            b"  (@path loads a file, @- reads stdin, @@",
                            p,
                            b" passes a literal ",
                            quote(v).as_bytes(),
                            b")\n",
                        ]
                        .concat(),
                    );
                    return Err(Exit(2));
                }
            }
        }
        Ok(v.to_vec())
    }
}

mod set; // plan/commit set (after eout!, which it uses)
         // plan/commit rename and drop --match: the ballot and the vote.
mod dropmatch;
mod rename;
mod vote;

// ------------------------------------------------------------------ entry

type Arg = Vec<u8>;

/// `rnav plan …` / `rnav commit …`.
pub fn run(raw: &[Vec<u8>], o: &mut Out) -> i32 {
    let cmd = String::from_utf8_lossy(&raw[0]).into_owned();
    let rest: Vec<Arg> = raw[1..].to_vec();
    let sub = first_positional(&rest);
    let mut ctx = Ctx::new(o);
    let res = match (cmd.as_str(), sub.as_slice()) {
        ("plan", b"replace") => run_plan_replace(&mut ctx, &rest),
        ("plan", b"set") => set::run_set(&mut ctx, "plan", &rest, false),
        (_, b"set") => set::run_set(&mut ctx, "commit", &rest, true),
        ("plan", b"drop") => run_plan_drop(&mut ctx, &rest),
        ("plan", _) => rename::run_plan(&mut ctx, &rest),
        (_, b"replace") => run_commit_replace(&mut ctx, &rest),
        (_, b"create") => run_commit_create(&mut ctx, &rest),
        (_, b"insert") => run_commit_insert(&mut ctx, &rest),
        (_, b"drop") => run_commit_drop(&mut ctx, &rest),
        _ => rename::run_commit(&mut ctx, &rest),
    };
    match res {
        Ok(()) => 0,
        Err(Exit(code)) => code,
    }
}

/// Formatted text holding `bstr`-encoded paths, as raw bytes.
fn gb(s: String) -> Vec<u8> {
    crate::bstr::dec(&s).into_owned()
}

/// An argument as a String: `bstr`-encoded (lossless).
fn s(a: &[u8]) -> String {
    crate::bstr::enc(a)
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
    args.iter().any(|a| a == flag.as_bytes() || a.starts_with(gb(format!("{flag}=")).as_slice()))
}

fn first_positional(args: &[Arg]) -> Arg {
    args.iter().find(|a| !a.starts_with(b"-")).cloned().unwrap_or_default()
}

/// The value and boolean flags of the commands handled here.
fn flag_spec(cmd: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match cmd {
        "plan replace" => (&["--in", "--old", "--new", "--edits"], &["--all"]),
        "plan drop" => (&["--in", "--match"], &[]),
        "commit replace" => (&["--in", "--old", "--new", "--edits"], &["--all", "--verify"]),
        "commit drop" => (&["--in", "--match"], &["--force", "--verify"]),
        "commit insert" => (&["--after", "--before", "--content"], &["--verify"]),
        "plan rename" => rename::PLAN_FLAGS,
        "commit rename" => rename::COMMIT_FLAGS,
        _ => (&["--content"], &["--verify"]), // commit create
    }
}

/// Rejects a flag `cmd` does not take (exit 2).
fn check_cmd_flags(ctx: &mut Ctx, cmd: &str, args: &[Arg]) -> R<()> {
    let (values, bools) = flag_spec(cmd);
    let isin = |a: &[u8], set: &[&str]| set.iter().any(|s| s.as_bytes() == a);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_slice();
        if a == b"--" {
            return Ok(());
        } else if isin(a, values) {
            i += 1;
        } else if isin(a, bools) || (a.starts_with(b"--verify=") && isin(b"--verify", bools)) {
        } else if a.len() > 1 && a[0] == b'-' {
            let known: Vec<&str> = values.iter().chain(bools.iter()).copied().collect();
            eout!(ctx, "rnav {cmd}: unknown flag {} (accepts {})\n", quote(a), known.join(", "));
            return Err(Exit(2));
        }
        i += 1;
    }
    Ok(())
}

/// The repo root around the working directory.
fn must_wd(ctx: &mut Ctx, cmd: &str) -> R<String> {
    match pathrules::getwd() {
        Ok(p) => Ok(repo_root(&pathrules::path_string(&p))),
        Err(e) => {
            eout!(ctx, "rnav {cmd}: getwd: {}\n", txn::errno(&e));
            Err(Exit(1))
        }
    }
}

fn getwd(ctx: &mut Ctx, cmd: &str) -> R<String> {
    match pathrules::getwd() {
        Ok(p) => Ok(pathrules::path_string(&p)),
        Err(e) => {
            eout!(ctx, "rnav {cmd}: getwd: {}\n", txn::errno(&e));
            Err(Exit(1))
        }
    }
}

/// The nearest ancestor holding a .git entry, else dir.
fn repo_root(dir: &str) -> String {
    let mut d = dir.to_string();
    loop {
        if fs::symlink_metadata(&OS.join(&[&d, ".git"])).is_ok() {
            return d;
        }
        let parent = OS.dir(&d);
        if parent == d {
            return dir.to_string();
        }
        d = parent;
    }
}

/// Splits at the colon ending the file part, past a drive letter.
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

/// A cwd-relative path (or address) made repo-relative.
fn rebase_arg(root: &str, arg: &str) -> String {
    if arg.is_empty() {
        return String::new();
    }
    let Ok(cwd) = pathrules::getwd() else { return arg.to_string() };
    let cwd = pathrules::path_string(&cwd);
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

/// Every --in value, comma-split, trimmed, rebased, joined.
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

/// os.Stdin.Stat()'s mode, as `piped_stdin` reads it.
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

/// io.ReadAll(os.Stdin), with its error text.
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

/// A path argument's bytes as an OS path (bstr.rs's conversion).
fn os_path(p: &[u8]) -> std::path::PathBuf {
    crate::bstr::os_from_bytes(p).into()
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

/// A file argument made absolute against the repo root.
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

/// file:name as one shell word.
fn shell_addr(file: &str, name: &[u8]) -> Vec<u8> {
    let addr = [&crate::bstr::dec(file)[..], b":", name].concat();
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

/// Lines lo..hi numbered (a CRLF file's \r dropped).
fn focus_lines(ctx: &mut Ctx, file: &str, lo: i64, hi: i64) -> R<()> {
    let data = match txn::read_file(file) {
        Ok(d) => d,
        Err((e, _)) => {
            eout!(ctx, "rnav focus: {e}\n");
            return Err(Exit(1));
        }
    };
    let lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    let lo = lo.max(1);
    let hi = hi.min(lines.len() as i64);
    let mut i = lo;
    while i <= hi {
        let l = lines[(i - 1) as usize];
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        ctx.out(&[gb(format!("{i}\t")).as_slice(), l, b"\n"].concat());
        i += 1;
    }
    Ok(())
}

// ----------------------------------------------------- generated warnings

fn plan_files(pl: &Plan) -> Vec<String> {
    pl.hunks.iter().map(|h| h.file.clone()).collect()
}

// ------------------------------------------------------------- symbols

/// The fields of a parsed symbol the edit commands read.
#[derive(Clone)]
struct Sym {
    name: Vec<u8>,
    start_line: u32,
    end_line: u32,
    start_byte: u32,
    end_byte: u32,
}

/// A file's symbols, parsed (receivers are not resolved: no field read here
/// depends on them).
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

/// Whether strings.ToLower(filepath.Ext(path)) has a parser.
fn parseable(path: &str) -> bool {
    let base = OS.base(path);
    let Some(i) = base.rfind('.') else { return false };
    let ext = crate::textutil::to_lower(&base.as_bytes()[i..]);
    const EXTS: &[&[u8]] = &[
        b".go", b".py", b".pyi", b".js", b".jsx", b".mjs", b".cjs", b".ts", b".tsx", b".mts", b".cts", b".rs",
        b".java", b".rb", b".c", b".h", b".cpp", b".cc", b".hpp", b".cxx", b".hxx", b".hh", b".cs", b".kt", b".kts",
        b".swift", b".php", b".scala", b".sc", b".lua", b".zig", b".yml", b".yaml", b".erb",
    ];
    EXTS.contains(&ext.as_slice())
}

/// The symbol named `name` in `abs`: definitions over implementations,
/// then the largest span; symbols without a valid span skipped. None for
/// any error (the caller prints its own message).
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

/// " [Name]" of the innermost symbol around line in src.
fn src_symbol(file: &str, src: &[u8], line: usize) -> Vec<u8> {
    let hits: Vec<Sym> =
        parse(file, src).into_iter().filter(|s| s.start_line as usize <= line && line <= s.end_line as usize).collect();
    match innermost(&hits).first() {
        None => Vec::new(),
        Some(h) => [b" [".as_slice(), &h.name, b"]"].concat(),
    }
}

/// A resolved edit target.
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
            None if self.line > 0 => gb(format!("{}:{}", self.rel, self.line)),
            None => crate::bstr::dec(&self.rel).into_owned(),
        }
    }
}

/// Resolves an edit target: file, file:N or file:Symbol.
fn resolve_edit_addr(root: &str, addr: &str) -> Result<EditAddr, Vec<u8>> {
    let (file, rest, _) = cut_addr(addr);
    let abs = resolve_file(root, file);
    let mut a = EditAddr { rel: rel_path(&abs, root), file: abs, line: 0, sym: None };
    match fs::metadata(&a.file) {
        Ok(md) if !md.is_dir() => {}
        _ => return Err(gb(format!("{file} is not a file"))),
    }
    if rest.is_empty() {
        return Ok(a);
    }
    if is_line_number(rest) {
        a.line = atoi(rest).unwrap_or(0);
        return Ok(a);
    }
    // Make the repo's rnav dir (and its root.txt), as opening the symbol
    // store does.
    let _ = crate::files::home_rnav_dir(&crate::bstr::os(root));
    match get_symbol(&a.file, &crate::bstr::dec(rest)) {
        Some(sy) => {
            a.sym = Some(sy);
            Ok(a)
        }
        None => Err(gb(format!(
            "no symbol {} in {} (`rnav focus {}` outlines it)",
            quote(&crate::bstr::dec(rest)),
            a.rel,
            a.rel
        ))),
    }
}

/// Is the scope file:Symbol? Resolve it (`Err(Exit(1))` if it fails).
fn symbol_scope(ctx: &mut Ctx, root: &str, scope: &str) -> R<Option<EditAddr>> {
    let (file, rest, ok) = cut_addr(scope);
    if !ok || rest.is_empty() || scope.contains(',') || is_line_number(rest) || is_line_range(rest) {
        return Ok(None);
    }
    match fs::metadata(&resolve_file(root, file)) {
        Ok(md) if !md.is_dir() => {}
        _ => return Ok(None),
    }
    match resolve_edit_addr(root, scope) {
        Ok(a) => Ok(Some(a)),
        Err(e) => {
            ctx.err(&[b"rnav commit replace: ".as_slice(), &e, b"\n"].concat());
            Err(Exit(1))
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

/// Snapshotted files whose content differs now, sorted.
fn changed_files(before: &Snapshot) -> Vec<String> {
    before.iter().filter(|(f, old)| fs::read(f).is_ok_and(|now| &now != *old)).map(|(f, _)| f.clone()).collect()
}

/// Reports the fresh address of each symbol an edit landed in.
fn report_touched(ctx: &mut Ctx, root: &str, before: &Snapshot, changed: &[String]) {
    const PER_FILE: usize = 6;
    const TOTAL: usize = 12;
    let (mut shown, mut omitted) = (0usize, 0usize);
    for f in changed {
        let Ok(after) = fs::read(f) else { continue };
        let rel = rel_path(f, root);
        let syms = parse(f, &after);
        let spans = diff::changed_line_spans(&before[f], &after);
        if syms.is_empty() && !spans.is_empty() {
            eout!(ctx, "  now: {rel}:{}-{}\n", spans[0].lo, spans[spans.len() - 1].hi);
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
                lines.push(gb(format!("  now: {rel}:{}-{}", sp.lo, sp.hi)));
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
                        gb(format!("  lines {}-{}", h.start_line, h.end_line)).as_slice(),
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
            ctx.err(l);
            ctx.err(b"\n");
            shown += 1;
        }
    }
    if omitted > 0 {
        eout!(ctx, "  … {omitted} more edited symbol(s) not listed\n");
    }
}

/// Shows the removed and added lines, capped.
fn show_changes(ctx: &mut Ctx, root: &str, before: &Snapshot, changed: &[String]) {
    const MAX_LINES: usize = 30;
    const MAX_RUN: usize = 4;
    let (mut printed, mut hidden) = (0usize, 0usize);
    let mut emit = |line: Vec<u8>| {
        if printed >= MAX_LINES {
            hidden += 1;
            return;
        }
        ctx.err(&line);
        ctx.err(b"\n");
        printed += 1;
    };
    for f in changed {
        let Ok(after) = fs::read(f) else { continue };
        let rel = rel_path(f, root);
        let Some(runs) = diff::changed_runs(&before[f], &after) else {
            emit(gb(format!("  {rel}: large change (git diff {rel})")));
            continue;
        };
        for r in runs {
            emit(gb(format!("  {rel}:{}", r.at)));
            if r.removed.is_empty() && r.added.len() > MAX_RUN {
                emit([b"    +", r.added[0].as_slice()].concat());
                emit(gb(format!("    … {} more lines added", r.added.len() - 1)));
            } else if r.added.is_empty() && r.removed.len() > MAX_RUN {
                emit([b"    -", r.removed[0].as_slice()].concat());
                emit(gb(format!("    … {} more lines removed", r.removed.len() - 1)));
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
        eout!(ctx, "  … {hidden} more diff lines (git diff for the rest)\n");
    }
}

/// The report after a commit: touched symbols, changed lines, generated
/// file warnings, verify.
fn after_commit(ctx: &mut Ctx, root: &str, before: &Snapshot) -> R<()> {
    let changed = changed_files(before);
    report_touched(ctx, root, before, &changed);
    show_changes(ctx, root, before, &changed);
    ctx.warn_generated(root, "edited", &changed);
    ctx.run_verify(root, &changed)
}

fn apply_or_err(ctx: &mut Ctx, pl: &Plan, moved: &str) -> R<usize> {
    match pl.apply() {
        Ok(n) => Ok(n),
        Err(e) => {
            eout!(ctx, "rnav commit: splice failed ({moved}): {e}\n");
            Err(Exit(1))
        }
    }
}

// --------------------------------------------------------------- replace

/// The hint for an old text holding backslashes: what it would match with
/// its escapes undone.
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
                    gb(format!("  hint: the old text has backslash escapes (\\\" \\$ \\n …), matched literally. With them undone it occurs {} time(s):\n    ", pl.hunks.len())).as_slice(),
                    first,
                    b"\n  Pass text through a heredoc so nothing needs escaping: rnav commit replace --in <file> <<'EOF' with <<<<<<< old / ======= / >>>>>>> new blocks.\n",
                ]
                .concat();
            }
        }
    }
    "  hint: the old text contains backslashes, which are matched literally — if they were shell escaping, pass the text via a heredoc (--edits @-).\n".as_bytes().to_vec()
}

fn parse_edits_or_err(ctx: &mut Ctx, cmd: &str, v: &[u8]) -> R<Vec<Edit>> {
    match plan::parse_edits(v) {
        Ok(e) => Ok(e),
        Err(m) => {
            ctx.err(&[gb(format!("rnav {cmd} replace: ")).as_slice(), &m, b"\n"].concat());
            ctx.err("  format: <<<<<<< old / <text> / ======= / <text> / >>>>>>> new, one block per edit\n".as_bytes());
            Err(Exit(2))
        }
    }
}

/// The edit blocks of `--edits` (or piped stdin); None when --old/--new
/// give the one edit.
fn batch_edits(ctx: &mut Ctx, cmd: &str, args: &[Arg], old_s: &[u8], new_s: &[u8]) -> R<Option<Vec<Edit>>> {
    let (_, v) = take_flag_value(args, "--edits");
    let v = if !v.is_empty() {
        if !old_s.is_empty() || !new_s.is_empty() {
            eout!(ctx, "rnav {cmd} replace: --edits carries its own old/new sections; drop --old/--new\n");
            return Err(Exit(2));
        }
        ctx.load_arg(cmd, "--edits", &v)?
    } else if old_s.is_empty() && new_s.is_empty() && ctx.piped_stdin() {
        ctx.load_arg(cmd, "--edits", b"@-")?
    } else if old_s.is_empty() {
        eout!(ctx, "rnav {cmd} replace: nothing to find — give --old <text>, a range (--in file:lo-hi), or edit blocks on stdin:\n  rnav {cmd} replace --in <file> <<'EOF'\n  <<<<<<< old\n  <text>\n  =======\n  <replacement>\n  >>>>>>> new\n  EOF\n");
        return Err(Exit(2));
    } else {
        return Ok(None);
    };
    Ok(Some(parse_edits_or_err(ctx, cmd, &v)?))
}

/// Edit blocks for a symbol or range target with no
/// --old/--new; Some((file scope, edits)).
fn targeted_blocks(ctx: &mut Ctx, cmd: &str, args: &[Arg], root: &str, scope: &str) -> R<Option<(String, Vec<Edit>)>> {
    if has_value_flag(args, "--old") || has_value_flag(args, "--new") {
        return Ok(None);
    }
    let file = if let Some((f, _, _)) = parse_range_target(scope) {
        f
    } else if let Some(a) = symbol_scope(ctx, root, scope)? {
        a.rel
    } else {
        return Ok(None);
    };
    let (_, v) = take_flag_value(args, "--edits");
    let v = if !v.is_empty() {
        ctx.load_arg(cmd, "--edits", &v)?
    } else if ctx.piped_stdin() {
        ctx.load_arg(cmd, "--edits", b"@-")?
    } else {
        eout!(ctx, "rnav {cmd} replace: --in {scope} needs --new <text|@file> (its replacement; --new '' deletes it) or edit blocks on stdin — nothing written\n");
        return Err(Exit(2));
    };
    Ok(Some((file, parse_edits_or_err(ctx, cmd, &v)?)))
}

/// Plans (and, with `apply`, commits) a batch of replace edits.
fn run_replace_batch(
    ctx: &mut Ctx,
    cmd: &str,
    edits: &[Edit],
    scope: &str,
    root: &str,
    apply: bool,
    all: bool,
) -> R<()> {
    let (pl, res) = match plan::replace_batch(root, edits, &crate::bstr::dec(scope)) {
        Ok(x) => x,
        Err(BatchErr::NoMatch { index, edit, scope: bs }) => {
            ctx.err(
                &[
                    gb(format!("rnav {cmd} replace: edit {} of {}: no occurrences of ", index + 1, edits.len()))
                        .as_slice(),
                    &excerpt(&edit.old),
                    &in_note(&bs),
                    " — nothing written\n".as_bytes(),
                ]
                .concat(),
            );
            if index > 0 {
                ctx.err(b"  (edits apply in order: it is matched against the text the edits before it produced)\n");
            }
            ctx.err(&escape_hint(root, &edit.old, &bs));
            return Err(Exit(1));
        }
    };
    for (k, r) in res.iter().enumerate() {
        ctx.err(
            &[
                gb(format!("edit {}: {}\u{d7} {}:{}", k + 1, r.count, rel_path(&r.file, root), r.line)).as_slice(),
                &src_symbol(&r.file, &r.src, r.line),
                b"\n",
            ]
            .concat(),
        );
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
            eout!(ctx, "rnav commit replace: {msg} — nothing written\n");
            return Err(Exit(1));
        }
        eout!(ctx, "warning: {msg}; commit refuses without it\n");
    }
    if !apply {
        for h in &pl.hunks {
            ctx.out(&pl.diffs[&h.file]);
        }
        ctx.warn_generated(root, "plan touches", &plan_files(&pl));
        ctx.err(
            &[
                gb(format!("\nplan — {} edit(s) across {} file(s)", edits.len(), pl.hunks.len())).as_slice(),
                &in_note(&crate::bstr::dec(scope)),
                b", all matched. Apply: same command with `commit` in place of `plan` (add --verify)\n",
            ]
            .concat(),
        );
        return Ok(());
    }
    let before = snapshot(&pl);
    apply_or_err(ctx, &pl, "repo moved? re-plan")?;
    ctx.err(
        &[
            gb(format!("replaced: {} edit(s) across {} file(s)", edits.len(), pl.hunks.len())).as_slice(),
            &in_note(&crate::bstr::dec(scope)),
            b"\n",
        ]
        .concat(),
    );
    after_commit(ctx, root, &before)
}

/// --old/--new (loaded) and the rebased --in.
fn replace_flags(ctx: &mut Ctx, cmd: &str, args: &[Arg]) -> R<(Vec<u8>, Vec<u8>, String)> {
    let root = must_wd(ctx, cmd)?;
    let (args, scope) = take_scope(&root, args);
    let (args, o) = take_flag_value(&args, "--old");
    let (_, n) = take_flag_value(&args, "--new");
    let old = ctx.load_arg(cmd, "--old", &o)?;
    let new = ctx.load_arg(cmd, "--new", &n)?;
    Ok((old, new, scope))
}

/// The tabwriter rnav's tables use (minwidth 0, tabwidth 4, padding 2).
fn tabwrite(input: &[u8]) -> Vec<u8> {
    let mut tw = TabWriter::new();
    tw.write(input);
    tw.finish()
}

fn run_plan_replace(ctx: &mut Ctx, args: &[Arg]) -> R<()> {
    check_cmd_flags(ctx, "plan replace", args)?;
    let (old_s, new_s, scope) = replace_flags(ctx, "plan", args)?;
    let root = must_wd(ctx, "plan")?;
    if let Some((file, edits)) = targeted_blocks(ctx, "plan", args, &root, &scope)? {
        let (_, all) = take_flag(args, "--all");
        return run_replace_batch(ctx, "plan", &edits, &file, &root, false, all);
    }
    if let (Some((file, lo, hi)), true) = (parse_range_target(&scope), old_s.is_empty()) {
        let f = resolve_file(&root, &file);
        if let Err(e) = plan::range_edit(&f, lo, hi, &new_s, "replace") {
            eout!(ctx, "rnav plan: {e}\n");
            return Err(Exit(1));
        }
        ctx.out(gb(format!("replace {scope} with {} new byte(s); current content:\n", new_s.len())).as_slice());
        focus_lines(ctx, &f, lo, hi)?;
        ctx.warn_generated(&root, "plan touches", &[f]);
        eout!(ctx, "\nplan replace {scope}. Apply:\n  rnav commit replace --in {scope} --new <…> --verify\n");
        return Ok(());
    }
    let (_, all) = take_flag(args, "--all");
    if let Some(edits) = batch_edits(ctx, "plan", args, &old_s, &new_s)? {
        return run_replace_batch(ctx, "plan", &edits, &scope, &root, false, all);
    }
    let pl = match plan::replace(&root, &old_s, &new_s, &crate::bstr::dec(&scope)) {
        Ok(p) => p,
        Err(e) => {
            eout!(ctx, "rnav plan: {e}\n");
            return Err(Exit(1));
        }
    };
    if pl.hunks.is_empty() {
        ctx.err(
            &[
                b"rnav plan replace: no occurrences of ".as_slice(),
                &excerpt(&old_s),
                &in_note(&crate::bstr::dec(&scope)),
                " — nothing to apply\n".as_bytes(),
            ]
            .concat(),
        );
        ctx.err(&escape_hint(&root, &old_s, &crate::bstr::dec(&scope)));
        return Err(Exit(1));
    }
    let mut tw = Vec::new();
    for h in &pl.hunks {
        tw.extend_from_slice(gb(format!("{}:{}\t", rel_path(&h.file, &root), h.line)).as_slice());
        tw.extend_from_slice(&h.text);
        tw.push(b'\n');
    }
    ctx.out(&tabwrite(&tw));
    ctx.warn_generated(&root, "plan touches", &plan_files(&pl));
    let mut all_flag = "";
    if pl.hunks.len() > 1 {
        all_flag = " --all";
        if !all {
            eout!(
                ctx,
                "\nwarning: the old text matches {} sites; commit refuses without --all (or widen --old until it is unique)\n",
                pl.hunks.len()
            );
        }
    }
    let note = s(&in_note(&crate::bstr::dec(&scope)));
    eout!(
        ctx,
        "\nplan — {} occurrence(s) of the old text{note} — apply with:\n  rnav commit replace --old <…> --new <…>{note}{all_flag} --verify\n",
        pl.hunks.len()
    );
    Ok(())
}

fn run_commit_replace(ctx: &mut Ctx, args: &[Arg]) -> R<()> {
    check_cmd_flags(ctx, "commit replace", args)?;
    let args = &ctx.take_verify(args)?;
    let (old_s, new_s, scope) = replace_flags(ctx, "commit", args)?;
    let root = must_wd(ctx, "commit")?;
    if let Some((file, edits)) = targeted_blocks(ctx, "commit", args, &root, &scope)? {
        let (_, all) = take_flag(args, "--all");
        return run_replace_batch(ctx, "commit", &edits, &file, &root, true, all);
    }
    if let Some(a) = symbol_scope(ctx, &root, &scope)? {
        let (_, all) = take_flag(args, "--all");
        return commit_symbol_replace(ctx, &root, &a, &old_s, &new_s, all);
    }
    if let (Some((file, lo, hi)), true) = (parse_range_target(&scope), old_s.is_empty()) {
        let pl = match plan::range_edit(&resolve_file(&root, &file), lo, hi, &new_s, "replace") {
            Ok(p) => p,
            Err(e) => {
                eout!(ctx, "rnav commit: {e}\n");
                return Err(Exit(1));
            }
        };
        let before = snapshot(&pl);
        apply_or_err(ctx, &pl, "repo moved? re-plan")?;
        eout!(ctx, "replaced {scope} ({} line(s))\n", hi - lo + 1);
        return after_commit(ctx, &root, &before);
    }
    let (_, all) = take_flag(args, "--all");
    if let Some(edits) = batch_edits(ctx, "commit", args, &old_s, &new_s)? {
        return run_replace_batch(ctx, "commit", &edits, &scope, &root, true, all);
    }
    let pl = match plan::replace(&root, &old_s, &new_s, &crate::bstr::dec(&scope)) {
        Ok(p) => p,
        Err(e) => {
            eout!(ctx, "rnav commit: {e}\n");
            return Err(Exit(1));
        }
    };
    if pl.hunks.is_empty() {
        ctx.err(
            &[
                b"rnav commit replace: no occurrences of ".as_slice(),
                &excerpt(&old_s),
                &in_note(&crate::bstr::dec(&scope)),
                " — nothing changed\n".as_bytes(),
            ]
            .concat(),
        );
        ctx.err(&escape_hint(&root, &old_s, &crate::bstr::dec(&scope)));
        return Err(Exit(1));
    }
    if pl.hunks.len() > 1 && !all {
        eout!(ctx, "rnav commit replace: the old text matches {} sites — nothing written. Widen --old until it is unique, narrow --in, or pass --all to replace every one:\n", pl.hunks.len());
        for (i, h) in pl.hunks.iter().enumerate() {
            if i == 10 {
                eout!(ctx, "  … {} more\n", pl.hunks.len() - i);
                break;
            }
            ctx.err(&[gb(format!("  {}:{}  ", rel_path(&h.file, &root), h.line)).as_slice(), &h.text, b"\n"].concat());
        }
        return Err(Exit(1));
    }
    let before = snapshot(&pl);
    let n = apply_or_err(ctx, &pl, "repo moved? re-plan")?;
    ctx.err(
        &[gb(format!("replaced {n} occurrence(s)")).as_slice(), &in_note(&crate::bstr::dec(&scope)), b"\n"].concat(),
    );
    after_commit(ctx, &root, &before)
}

/// Refuses a symbol-addressed splice when the symbol's indexed span leaves a
/// bracket open: the parser likely cut it short, and splicing by that span
/// would corrupt the file. A line range (`file:a-b`) is the unguarded way to
/// name the real region.
fn guard_symbol_span(ctx: &mut Ctx, a: &EditAddr, data: &[u8], verb: &str) -> R<()> {
    let Some(sym) = a.sym.as_ref() else { return Ok(()) };
    let (lo, hi) = (sym.start_byte as usize, sym.end_byte as usize);
    if lo > hi || hi > data.len() || !span_guard::leaves_bracket_open(&data[lo..hi]) {
        return Ok(());
    }
    ctx.err(
        &[
            b"rnav commit: ".as_slice(),
            &a.display(),
            gb(format!(
                " — the indexed span (lines {}-{}) ends with a bracket still open, so the parser likely cut it short; \
             refusing to {verb} it by symbol. Name the lines instead: {}:{}-<last line>\n",
                sym.start_line, sym.end_line, a.rel, sym.start_line
            ))
            .as_slice(),
        ]
        .concat(),
    );
    Err(Exit(1))
}

/// Replaces the symbol's lines (no --old), or a literal that
/// must match once inside it.
fn commit_symbol_replace(ctx: &mut Ctx, root: &str, a: &EditAddr, old_s: &[u8], new_s: &[u8], all: bool) -> R<()> {
    let sym = a.sym.as_ref().unwrap();
    if old_s.is_empty() {
        let mut start = sym.start_line as i64;
        let data = match txn::read_file(&a.file) {
            Ok(d) => d,
            Err((e, _)) => {
                eout!(ctx, "rnav commit: {e}\n");
                return Err(Exit(1));
            }
        };
        guard_symbol_span(ctx, a, &data, "replace")?;
        if starts_with_leading_line(new_s) {
            start = leading_start(&split_lines(&data), start);
        }
        let pl = match plan::range_edit(&a.file, start, sym.end_line as i64, new_s, "replace") {
            Ok(p) => p,
            Err(e) => {
                eout!(ctx, "rnav commit: {e}\n");
                return Err(Exit(1));
            }
        };
        let before = snapshot(&pl);
        apply_or_err(ctx, &pl, "repo moved? re-plan")?;
        ctx.err(
            &[b"replaced ".as_slice(), &a.display(), gb(format!(" (was lines {start}-{})\n", sym.end_line)).as_slice()]
                .concat(),
        );
        return after_commit(ctx, root, &before);
    }
    let mut pl = match plan::replace(root, old_s, new_s, &crate::bstr::dec(&a.rel)) {
        Ok(p) => p,
        Err(e) => {
            eout!(ctx, "rnav commit: {e}\n");
            return Err(Exit(1));
        }
    };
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
        ctx.err(
            &[
                b"rnav commit replace: no occurrences of ".as_slice(),
                &excerpt(old_s),
                b" in ",
                &a.display(),
                " — nothing changed\n".as_bytes(),
            ]
            .concat(),
        );
        return Err(Exit(1));
    }
    if pl.hunks.len() > 1 && !all {
        ctx.err(
            &[
                gb(format!("rnav commit replace: the old text matches {} sites in ", pl.hunks.len())).as_slice(),
                &a.display(),
                " — nothing written. Widen --old, or pass --all:\n".as_bytes(),
            ]
            .concat(),
        );
        for h in &pl.hunks {
            ctx.err(&[gb(format!("  {}:{}  ", a.rel, h.line)).as_slice(), &h.text, b"\n"].concat());
        }
        return Err(Exit(1));
    }
    let before = snapshot(&pl);
    let n = apply_or_err(ctx, &pl, "repo moved? re-plan")?;
    ctx.err(&[gb(format!("replaced {n} occurrence(s) in ")).as_slice(), &a.display(), b"\n"].concat());
    after_commit(ctx, root, &before)
}

// ---------------------------------------------------------------- insert

/// `^\s*(//|/\*|\*|--|;|@|#\[|#!\[|#)` (RE2's \s: [\t\n\f\r ]).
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

/// Lines keeping their "\n" (no empty last element).
fn split_lines(data: &[u8]) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = data.split_inclusive(|&c| c == b'\n').collect();
    if data.is_empty() {
        v.clear();
    }
    v
}

/// Whether the first non-blank line of `text` is a comment (not a
/// preprocessor line).
fn starts_with_leading_line(text: &[u8]) -> bool {
    for l in text.split(|&c| c == b'\n') {
        if trim_space(l).is_empty() {
            continue;
        }
        return comment_line(l) && !preproc(l);
    }
    false
}

/// Up from a symbol's first line over its doc comment and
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

/// The insertion's byte offset and the text (content plus separating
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

fn run_commit_insert(ctx: &mut Ctx, args: &[Arg]) -> R<()> {
    check_cmd_flags(ctx, "commit insert", args)?;
    let args = ctx.take_verify(args)?;
    let (args, after) = take_flag_value(&args, "--after");
    let (args, before_addr) = take_flag_value(&args, "--before");
    let (_, content) = take_flag_value(&args, "--content");
    let content = ctx.load_arg("commit", "--content", &content)?;
    if after.is_empty() == before_addr.is_empty() {
        ctx.err(b"rnav commit insert: give exactly one of --after <addr> or --before <addr> (file, file:N or file:Symbol)\n");
        return Err(Exit(2));
    }
    if content.is_empty() {
        ctx.err(b"rnav commit insert: --content is empty\n");
        return Err(Exit(2));
    }
    let (addr, is_after) = if after.is_empty() { (before_addr, false) } else { (after, true) };
    let root = must_wd(ctx, "commit")?;
    let a = match resolve_edit_addr(&root, &rebase_arg(&root, &s(&addr))) {
        Ok(a) => a,
        Err(e) => {
            ctx.err(&[b"rnav commit insert: ".as_slice(), &e, b"\n"].concat());
            return Err(Exit(1));
        }
    };
    let data = match txn::read_file(&a.file) {
        Ok(d) => d,
        Err((e, _)) => {
            eout!(ctx, "rnav commit insert: {e}\n");
            return Err(Exit(1));
        }
    };
    guard_symbol_span(ctx, &a, &data, "insert next to")?;
    let (off, text) = insert_point(&data, &a, is_after, &content);
    let pl = match plan::insert(&a.file, off, &text) {
        Ok(p) => p,
        Err(e) => {
            eout!(ctx, "rnav commit insert: {e}\n");
            return Err(Exit(1));
        }
    };
    let snap = snapshot(&pl);
    apply_or_err(ctx, &pl, "repo moved? re-plan")?;
    let trimmed = {
        let mut t = content.as_slice();
        while let Some(x) = t.strip_suffix(b"\n") {
            t = x;
        }
        t
    };
    let n = memchr::memchr_iter(b'\n', trimmed).count() + 1;
    ctx.err(
        &[
            gb(format!("inserted {n} line(s) {} ", if is_after { "after" } else { "before" })).as_slice(),
            &a.display(),
            b"\n",
        ]
        .concat(),
    );
    after_commit(ctx, &root, &snap)
}

// ------------------------------------------------------------ drop, create

fn run_plan_drop(ctx: &mut Ctx, args: &[Arg]) -> R<()> {
    check_cmd_flags(ctx, "plan drop", args)?;
    let root = must_wd(ctx, "plan")?;
    let (args, m) = take_flag_value(args, "--match");
    let (_, scope) = take_scope(&root, &args);
    if !m.is_empty() {
        return dropmatch::run_plan(ctx, &root, &m, &scope);
    }
    let Some((file, lo, hi)) = parse_range_target(&scope) else {
        ctx.err(b"rnav plan drop: needs --in <file:lo-hi> or --match <text>\n");
        return Err(Exit(2));
    };
    let f = resolve_file(&root, &file);
    if let Err(e) = plan::range_edit(&f, lo, hi, b"", "drop") {
        eout!(ctx, "rnav plan: {e}\n");
        return Err(Exit(1));
    }
    ctx.out(gb(format!("drop {scope} — {} line(s) to remove:\n", hi - lo + 1)).as_slice());
    focus_lines(ctx, &f, lo, hi)?;
    ctx.warn_generated(&root, "plan touches", &[f]);
    eout!(ctx, "\nplan drop {scope}. Apply:\n  rnav commit drop --in {scope} --verify\n");
    Ok(())
}

fn run_commit_drop(ctx: &mut Ctx, args: &[Arg]) -> R<()> {
    check_cmd_flags(ctx, "commit drop", args)?;
    let args = ctx.take_verify(args)?;
    let (args, force) = take_flag(&args, "--force");
    let root = must_wd(ctx, "commit")?;
    let (args, m) = take_flag_value(&args, "--match");
    let (args, scope) = take_scope(&root, &args);
    if !m.is_empty() {
        return dropmatch::run_commit(ctx, &root, &m, &scope, &args, force);
    }
    let Some((file, lo, hi)) = parse_range_target(&scope) else {
        ctx.err(b"rnav commit drop: needs --in <file:lo-hi> or --match <text>\n");
        return Err(Exit(2));
    };
    let pl = match plan::range_edit(&resolve_file(&root, &file), lo, hi, b"", "drop") {
        Ok(p) => p,
        Err(e) => {
            eout!(ctx, "rnav commit: {e}\n");
            return Err(Exit(1));
        }
    };
    let before = snapshot(&pl);
    apply_or_err(ctx, &pl, "repo moved? re-plan")?;
    eout!(ctx, "dropped {scope} ({} line(s))\n", hi - lo + 1);
    after_commit(ctx, &root, &before)
}

fn run_commit_create(ctx: &mut Ctx, args: &[Arg]) -> R<()> {
    check_cmd_flags(ctx, "commit create", args)?;
    let args = ctx.take_verify(args)?;
    let (args, content) = take_flag_value(&args, "--content");
    if args.len() < 2 {
        ctx.err(b"rnav commit: usage: commit create <path> --content <text|@file>\n");
        return Err(Exit(2));
    }
    let path = s(&args[1]);
    let root = must_wd(ctx, "commit")?;
    let abs = if OS.is_abs(&path) { path.clone() } else { OS.join(&[&getwd(ctx, "commit")?, &path]) };
    let body = ctx.load_arg("commit", "--content", &content)?;
    if let Err(e) = txn::create_file(&abs, &body) {
        eout!(ctx, "rnav commit: {e}\n");
        return Err(Exit(1));
    }
    eout!(ctx, "created {path} ({} bytes)\n", body.len());
    ctx.run_verify(&root, &[abs])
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

#[cfg(test)]
#[path = "cmd_tests.rs"]
mod cases;
