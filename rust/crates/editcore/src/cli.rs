//! Port of the `plan replace` / `commit replace` dispatch (internal/dispatch:
//! runPlanReplace, runCommitReplace, runReplaceBatch, batchEdits,
//! targetedBlocks, afterCommit and helpers), for the heredoc-block, --edits,
//! --old/--new and `--in file:lo-hi` forms.
//!
//! Not ported (exit 99, "unsupported"): `--in file:Symbol` targets and
//! anything that names symbols in its output (needs the 16 language
//! parsers), and --verify (needs the verify runner).

use crate::diff;
use crate::gostr::{self, atoi, quote};
use crate::plan::{self, BatchErr, Edit, Plan};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};

thread_local! {
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static ERR: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static STDIN: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

fn out(b: &[u8]) {
    OUT.with(|o| o.borrow_mut().extend_from_slice(b));
}
fn err(b: &[u8]) {
    ERR.with(|o| o.borrow_mut().extend_from_slice(b));
}
macro_rules! eout { ($($t:tt)*) => { err(format!($($t)*).as_bytes()) } }

pub fn flush() {
    OUT.with(|o| {
        let mut s = std::io::stdout().lock();
        let _ = s.write_all(&o.borrow());
        let _ = s.flush();
        o.borrow_mut().clear();
    });
    ERR.with(|o| {
        let mut s = std::io::stderr().lock();
        let _ = s.write_all(&o.borrow());
        let _ = s.flush();
        o.borrow_mut().clear();
    });
}

fn exit(code: i32) -> ! {
    flush();
    std::process::exit(code)
}

fn unsupported(what: &str) -> ! {
    OUT.with(|o| o.borrow_mut().clear());
    ERR.with(|o| o.borrow_mut().clear());
    eprintln!("rnav-replace: unsupported in the Rust spike: {what}");
    std::process::exit(99)
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

// ---- args (dispatch.go) ----------------------------------------------------

type Arg = Vec<u8>;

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
    let (rest, vals) = take_flag_values(args, flag);
    (rest, vals.last().cloned().unwrap_or_default())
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

fn check_flags(cmd: &str, args: &[Arg], values: &[&str], bools: &[&str]) {
    let isin = |a: &[u8], set: &[&str]| set.iter().any(|s| s.as_bytes() == a);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_slice();
        if a == b"--" {
            return;
        } else if isin(a, values) {
            i += 1;
        } else if isin(a, bools) || (a.starts_with(b"--verify=") && bools.contains(&"--verify")) {
        } else if a.len() > 1 && a[0] == b'-' {
            let known: Vec<&str> = values.iter().chain(bools.iter()).copied().collect();
            err(&cat(&[
                format!("rnav {cmd}: unknown flag ").as_bytes(),
                &quote(a),
                format!(" (accepts {})\n", known.join(", ")).as_bytes(),
            ]));
            exit(2);
        }
        i += 1;
    }
}

/// os.Getwd: $PWD when it names the current directory, else getcwd.
fn getwd() -> String {
    use std::os::unix::fs::MetadataExt;
    if let Ok(pwd) = std::env::var("PWD") {
        if pwd.starts_with('/') {
            if let (Ok(a), Ok(b)) = (fs::metadata("."), fs::metadata(&pwd)) {
                if a.dev() == b.dev() && a.ino() == b.ino() {
                    return pwd;
                }
            }
        }
    }
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|e| {
        eout!("rnav: getwd: {e}\n");
        exit(1)
    })
}

fn repo_root(dir: &str) -> String {
    let mut d = dir.to_string();
    loop {
        if fs::symlink_metadata(gostr::join(&[&d, ".git"])).is_ok() {
            return d;
        }
        let parent = gostr::dir(&d);
        if parent == d {
            return dir.to_string();
        }
        d = parent;
    }
}

fn cut_addr(s: &str) -> (String, String, bool) {
    let b = s.as_bytes();
    let mut skip = 0;
    if b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic() {
        skip = 2;
    }
    match s[skip..].find(':') {
        None => (s.to_string(), String::new(), false),
        Some(i) => (s[..skip + i].to_string(), s[skip + i + 1..].to_string(), true),
    }
}

fn rebase_arg(root: &str, cwd: &str, arg: &str) -> String {
    if arg.is_empty() {
        return arg.to_string();
    }
    let rebase = |p: &str| -> Option<String> {
        let abs = if gostr::is_abs(p) { p.to_string() } else { gostr::join(&[cwd, p]) };
        fs::symlink_metadata(&abs).ok()?;
        let rel = gostr::rel(root, &abs)?;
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
        if let Some(r) = rebase(&file) {
            return format!("{r}:{rest}");
        }
    }
    arg.to_string()
}

fn take_scope(root: &str, cwd: &str, args: &[Arg]) -> (Vec<Arg>, String) {
    let (rest, vals) = take_flag_values(args, "--in");
    let mut scopes = Vec::new();
    for v in vals {
        for s in v.split(|&c| c == b',') {
            // Non-UTF-8 scope paths are not supported (lossy here).
            let s = String::from_utf8_lossy(gostr::trim_space(s)).into_owned();
            if !s.is_empty() {
                scopes.push(rebase_arg(root, cwd, &s));
            }
        }
    }
    (rest, scopes.join(","))
}

fn in_note(scope: &str) -> String {
    if scope.is_empty() {
        String::new()
    } else {
        format!(" --in {scope}")
    }
}

fn excerpt(s: &[u8]) -> Vec<u8> {
    let mut line = s.to_vec();
    if let Some(i) = s.iter().position(|&c| c == b'\n') {
        line = cat(&[&s[..i], " …".as_bytes()]);
    }
    if line.len() > 60 {
        line = cat(&[&line[..60], "…".as_bytes()]);
    }
    quote(&line)
}

fn read_stdin_all() -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    std::io::stdin().lock().read_to_end(&mut v)?;
    Ok(v)
}

/// dispatch.pipedStdin.
fn piped_stdin() -> bool {
    use std::os::fd::AsFd;
    use std::os::unix::fs::FileTypeExt;
    let Ok(fd) = std::io::stdin().as_fd().try_clone_to_owned() else { return false };
    let Ok(md) = fs::File::from(fd).metadata() else { return false };
    let ft = md.file_type();
    if ft.is_char_device() {
        return false;
    }
    if ft.is_file() {
        let r = read_stdin_all();
        let ok = matches!(&r, Ok(d) if !d.is_empty());
        STDIN.with(|s| *s.borrow_mut() = Some(r.unwrap_or_default()));
        return ok;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 4096];
        let n = std::io::stdin().lock().read(&mut buf).unwrap_or(0);
        buf.truncate(n);
        let _ = tx.send(buf);
    });
    match rx.recv_timeout(std::time::Duration::from_millis(300)) {
        Ok(b) => {
            if b.is_empty() {
                return false;
            }
            let rest = read_stdin_all().unwrap_or_default();
            STDIN.with(|s| *s.borrow_mut() = Some(cat(&[&b, &rest])));
            true
        }
        Err(_) => false,
    }
}

fn load_arg(cmd: &str, flag: &str, v: &[u8]) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    if let Some(rest) = v.strip_prefix(b"@@") {
        return cat(&[b"@", rest]);
    }
    if v == b"@-" {
        if let Some(d) = STDIN.with(|s| s.borrow().clone()) {
            return d;
        }
        match read_stdin_all() {
            Ok(d) => {
                STDIN.with(|s| *s.borrow_mut() = Some(d.clone()));
                return d;
            }
            Err(e) => {
                eout!("rnav {cmd}: {flag} @- could not read stdin: {e}\n");
                exit(2);
            }
        }
    }
    if let Some(p) = v.strip_prefix(b"@") {
        match fs::read(std::ffi::OsStr::from_bytes(p)) {
            Ok(d) => return d,
            Err(e) => {
                let op = if e.kind() == std::io::ErrorKind::IsADirectory { "read" } else { "open" };
                let ps = String::from_utf8_lossy(p);
                err(&cat(&[
                    format!("rnav {cmd}: {flag} ").as_bytes(),
                    v,
                    format!(" could not be read: {}\n", crate::txn::go_path_err(op, &ps, &e)).as_bytes(),
                    b"  (@path loads a file, @- reads stdin, @@",
                    p,
                    b" passes a literal ",
                    &quote(v),
                    b")\n",
                ]));
                exit(2);
            }
        }
    }
    v.to_vec()
}

fn parse_range_target(s: &str) -> Option<(String, i64, i64)> {
    let i = s.rfind(':')?;
    let (a, b) = s[i + 1..].split_once('-')?;
    let lo = atoi(a)?;
    let hi = atoi(b)?;
    Some((s[..i].to_string(), lo, hi))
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

fn resolve_file(root: &str, file: &str) -> String {
    if gostr::is_abs(file) {
        file.to_string()
    } else {
        gostr::join(&[root, file])
    }
}

/// symbolScope's "is this a symbol target?" half. A real symbol target
/// needs the parsers: unsupported.
fn check_symbol_scope(root: &str, scope: &str) -> bool {
    let (file, rest, ok) = cut_addr(scope);
    if !ok || rest.is_empty() || scope.contains(',') || is_line_number(&rest) || is_line_range(&rest) {
        return false;
    }
    match fs::metadata(resolve_file(root, &file)) {
        Ok(md) if !md.is_dir() => unsupported("--in file:Symbol targets (needs the language parsers)"),
        _ => false,
    }
}

const PARSEABLE: &[&str] = &[
    ".go", ".py", ".pyi", ".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ".rs", ".java", ".rb", ".c",
    ".h", ".cpp", ".cc", ".hpp", ".cxx", ".hxx", ".hh", ".cs", ".kt", ".kts", ".swift", ".php", ".scala", ".sc",
    ".lua", ".zig", ".yml", ".yaml", ".erb",
];

/// ondemand.Parseable: a file whose report would name symbols.
fn parseable(path: &str) -> bool {
    let base = gostr::base(path);
    let ext = match base.rfind('.') {
        Some(i) => base[i..].to_lowercase(),
        None => return false,
    };
    PARSEABLE.contains(&ext.as_str())
}

fn need_no_symbols(file: &str) {
    if parseable(file) {
        unsupported("output that names symbols in a parseable file (needs the language parsers)");
    }
}

// ---- generated-file warnings (verify_effects.go) ---------------------------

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

fn generated_why(path: &str) -> String {
    let base = gostr::base(path);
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
    // One read call, like Go's f.Read.
    let n = f.read(&mut head).unwrap_or(0);
    head.truncate(n);
    if gostr::contains(&head, b"DO NOT EDIT") || gostr::contains(&head, b"@generated") {
        return "marked generated in its header".into();
    }
    String::new()
}

fn warn_generated(root: &str, verb: &str, files: &[String]) {
    let mut seen = std::collections::HashSet::new();
    for f in files {
        let abs = if gostr::is_abs(f) { f.clone() } else { gostr::join(&[root, f]) };
        if !seen.insert(abs.clone()) {
            continue;
        }
        let why = generated_why(&abs);
        if !why.is_empty() {
            eout!(
                "warning: {verb} {} — a generated file ({why}); regenerate it with its tool rather than editing by hand\n",
                plan::rel_path(&abs, root)
            );
        }
    }
}

fn plan_files(pl: &Plan) -> Vec<String> {
    pl.hunks.iter().map(|h| h.file.clone()).collect()
}

// ---- after a commit ---------------------------------------------------------

type Snapshot = BTreeMap<String, Vec<u8>>;

fn snapshot(pl: &Plan) -> Snapshot {
    let mut out = Snapshot::new();
    for h in &pl.hunks {
        if out.contains_key(&h.file) {
            continue;
        }
        if let Ok(d) = fs::read(&h.file) {
            out.insert(h.file.clone(), d);
        }
    }
    out
}

fn changed_files(before: &Snapshot) -> Vec<String> {
    let mut v: Vec<String> = before
        .iter()
        .filter(|(f, old)| fs::read(f).map(|now| &now != *old).unwrap_or(false))
        .map(|(f, _)| f.clone())
        .collect();
    v.sort();
    v
}

fn report_touched(root: &str, before: &Snapshot, changed: &[String]) {
    for f in changed {
        let Ok(after) = fs::read(f) else { continue };
        need_no_symbols(f);
        let rel = plan::rel_path(f, root);
        let spans = diff::changed_line_spans(&before[f], &after);
        if !spans.is_empty() {
            eout!("  now: {rel}:{}-{}\n", spans[0].lo, spans[spans.len() - 1].hi);
        }
    }
}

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
        let rel = plan::rel_path(f, root);
        let Some(runs) = diff::changed_runs(&before[f], &after) else {
            emit(format!("  {rel}: large change (git diff {rel})").into_bytes());
            continue;
        };
        for r in runs {
            emit(format!("  {rel}:{}", r.at).into_bytes());
            if r.removed.is_empty() && r.added.len() > MAX_RUN {
                emit(cat(&[b"    +", &r.added[0]]));
                emit(format!("    … {} more lines added", r.added.len() - 1).into_bytes());
            } else if r.added.is_empty() && r.removed.len() > MAX_RUN {
                emit(cat(&[b"    -", &r.removed[0]]));
                emit(format!("    … {} more lines removed", r.removed.len() - 1).into_bytes());
            } else {
                for l in &r.removed {
                    emit(cat(&[b"    -", l]));
                }
                for l in &r.added {
                    emit(cat(&[b"    +", l]));
                }
            }
        }
    }
    if hidden > 0 {
        eout!("  … {hidden} more diff lines (git diff for the rest)\n");
    }
}

fn after_commit(root: &str, before: &Snapshot) {
    let changed = changed_files(before);
    report_touched(root, before, &changed);
    show_changes(root, before, &changed);
    warn_generated(root, "edited", &changed);
    // runVerify with verify off: nothing.
}

// ---- the replace commands ---------------------------------------------------

fn escape_hint(root: &str, old: &[u8], scope: &str) -> Vec<u8> {
    let cands = plan::unescape_candidates(old);
    if cands.is_empty() {
        return Vec::new();
    }
    for un in &cands {
        if let Ok(pl) = plan::replace(root, un, b"", scope) {
            if !pl.hunks.is_empty() {
                let first = un.split(|&c| c == b'\n').next().unwrap_or(b"");
                return cat(&[
                    format!("  hint: the old text has backslash escapes (\\\" \\$ \\n …), matched literally. With them undone it occurs {} time(s):\n    ", pl.hunks.len()).as_bytes(),
                    first,
                    b"\n  Pass text through a heredoc so nothing needs escaping: rnav commit replace --in <file> <<'EOF' with <<<<<<< old / ======= / >>>>>>> new blocks.\n",
                ]);
            }
        }
    }
    b"  hint: the old text contains backslashes, which are matched literally \xe2\x80\x94 if they were shell escaping, pass the text via a heredoc (--edits @-).\n".to_vec()
}

fn parse_edits_or_exit(cmd: &str, v: &[u8]) -> Vec<Edit> {
    match plan::parse_edits(v) {
        Ok(e) => e,
        Err(m) => {
            err(&cat(&[format!("rnav {cmd} replace: ").as_bytes(), &m, b"\n"]));
            err("  format: <<<<<<< old / <text> / ======= / <text> / >>>>>>> new, one block per edit\n".as_bytes());
            exit(2);
        }
    }
}

/// dispatch.batchEdits.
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

/// dispatch.targetedBlocks: Some((file, edits)) for a range/symbol target
/// with edit blocks.
fn targeted_blocks(cmd: &str, args: &[Arg], root: &str, scope: &str) -> Option<(String, Vec<Edit>)> {
    if has_value_flag(args, "--old") || has_value_flag(args, "--new") {
        return None;
    }
    let file = if let Some((f, _, _)) = parse_range_target(scope) {
        f
    } else {
        check_symbol_scope(root, scope);
        return None;
    };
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

fn run_replace_batch(cmd: &str, edits: &[Edit], scope: &str, root: &str, apply: bool, all: bool) {
    let (pl, res) = match plan::replace_batch(root, edits, scope) {
        Ok(x) => x,
        Err(BatchErr::NoMatch { index, edit, scope: bs }) => {
            err(&cat(&[
                format!("rnav {cmd} replace: edit {} of {}: no occurrences of ", index + 1, edits.len()).as_bytes(),
                &excerpt(&edit.old),
                format!("{} — nothing written\n", in_note(&bs)).as_bytes(),
            ]));
            if index > 0 {
                err(b"  (edits apply in order: it is matched against the text the edits before it produced)\n");
            }
            err(&escape_hint(root, &edit.old, &bs));
            exit(1);
        }
        Err(BatchErr::Other(e)) => {
            eout!("rnav {cmd}: {e}\n");
            exit(1);
        }
    };
    for (k, r) in res.iter().enumerate() {
        need_no_symbols(&r.file);
        eout!("edit {}: {}× {}:{}\n", k + 1, r.count, plan::rel_path(&r.file, root), r.line);
    }
    let multi: Vec<String> = res
        .iter()
        .enumerate()
        .filter(|(_, r)| r.count > 1)
        .map(|(k, r)| format!("edit {} ({}×)", k + 1, r.count))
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
        eout!(
            "\nplan — {} edit(s) across {} file(s){}, all matched. Apply: same command with `commit` in place of `plan` (add --verify)\n",
            edits.len(),
            pl.hunks.len(),
            in_note(scope)
        );
        return;
    }
    let before = snapshot(&pl);
    if let Err(e) = pl.apply() {
        eout!("rnav commit: splice failed (repo moved? re-plan): {e}\n");
        exit(1);
    }
    eout!("replaced: {} edit(s) across {} file(s){}\n", edits.len(), pl.hunks.len(), in_note(scope));
    after_commit(root, &before);
}

fn replace_flags(cmd: &str, root: &str, cwd: &str, args: &[Arg]) -> (Vec<u8>, Vec<u8>, String) {
    let (args, scope) = take_scope(root, cwd, args);
    let (args, o) = take_flag_value(&args, "--old");
    let (_, n) = take_flag_value(&args, "--new");
    let o = load_arg(cmd, "--old", &o);
    let n = load_arg(cmd, "--new", &n);
    (o, n, scope)
}

/// plan.rangeEdit for "replace".
fn replace_range(file: &str, lo: i64, hi: i64, new: &[u8]) -> Result<Plan, String> {
    if lo < 1 || hi < lo {
        return Err(format!("replace: invalid line range {lo}-{hi}"));
    }
    let data = fs::read(file).map_err(|e| crate::txn::go_path_err("open", file, &e))?;
    let Some((start, end)) = range_span(&data, lo as usize, hi as usize) else {
        let n = data.iter().filter(|&&c| c == b'\n').count()
            + usize::from(!data.is_empty() && *data.last().unwrap() != b'\n');
        return Err(format!("replace: line range {lo}-{hi} is out of bounds ({} has {n} line(s))", gostr::base(file)));
    };
    let mut repl = new.to_vec();
    if !repl.is_empty() && end > 0 && data[end - 1] == b'\n' && !repl.ends_with(b"\n") {
        repl.push(b'\n');
    }
    let fh = crate::txn::hash_bytes(&data); // the bytes the span came from
    let text = {
        let s = start;
        let e = data[s..].iter().position(|&c| c == b'\n').map(|i| s + i).unwrap_or(data.len());
        gostr::trim_space(&data[s..e]).to_vec()
    };
    Ok(Plan {
        hunks: vec![plan::Hunk {
            id: 0,
            file: file.to_string(),
            offset: start,
            len: end - start,
            repl,
            file_hash: fh,
            line: lo as usize,
            text,
            close_gap: false,
        }],
        diffs: Default::default(),
    })
}

fn range_span(data: &[u8], lo: usize, hi: usize) -> Option<(usize, usize)> {
    let (mut start, mut end): (isize, isize) = (-1, -1);
    if lo == 1 {
        start = 0;
    }
    let mut nl = 0usize;
    for (i, &c) in data.iter().enumerate() {
        if c != b'\n' {
            continue;
        }
        nl += 1;
        if nl == lo - 1 {
            start = i as isize + 1;
        }
        if nl == hi {
            end = i as isize + 1;
        }
    }
    if start == -1 || start as usize >= data.len() {
        return None;
    }
    if end == -1 {
        end = data.len() as isize;
    }
    Some((start as usize, end as usize))
}

fn focus_lines(file: &str, lo: i64, hi: i64) {
    let data = match fs::read(file) {
        Ok(d) => d,
        Err(e) => {
            eout!("rnav focus: {}\n", crate::txn::go_path_err("open", file, &e));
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
        out(&cat(&[format!("{i}\t").as_bytes(), l, b"\n"]));
        i += 1;
    }
}

fn run_plan_replace(args: &[Arg]) {
    check_flags("plan replace", args, &["--in", "--old", "--new", "--edits"], &["--all"]);
    let cwd = getwd();
    let root = repo_root(&cwd);
    let (old_s, new_s, scope) = replace_flags("plan", &root, &cwd, args);
    if let Some((file, edits)) = targeted_blocks("plan", args, &root, &scope) {
        let (_, all) = take_flag(args, "--all");
        run_replace_batch("plan", &edits, &file, &root, false, all);
        return;
    }
    if let (Some((file, lo, hi)), true) = (parse_range_target(&scope), old_s.is_empty()) {
        let f = resolve_file(&root, &file);
        if let Err(e) = replace_range(&f, lo, hi, &new_s) {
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
    let pl = match plan::replace(&root, &old_s, &new_s, &scope) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav plan: {e}\n");
            exit(1);
        }
    };
    if pl.hunks.is_empty() {
        err(&cat(&[
            b"rnav plan replace: no occurrences of ",
            &excerpt(&old_s),
            format!("{} — nothing to apply\n", in_note(&scope)).as_bytes(),
        ]));
        err(&escape_hint(&root, &old_s, &scope));
        exit(1);
    }
    let mut tw = Vec::new();
    for h in &pl.hunks {
        tw.extend_from_slice(format!("{}:{}\t", plan::rel_path(&h.file, &root), h.line).as_bytes());
        tw.extend_from_slice(&h.text);
        tw.push(b'\n');
    }
    out(&crate::tabwriter::tabwrite(&tw));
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
    eout!(
        "\nplan — {} occurrence(s) of the old text{} — apply with:\n  rnav commit replace --old <…> --new <…>{}{} --verify\n",
        pl.hunks.len(),
        in_note(&scope),
        in_note(&scope),
        all_flag
    );
}

fn take_verify(args: &[Arg]) -> (Vec<Arg>, bool) {
    let mut on = false;
    let mut rest = Vec::new();
    for a in args {
        match a.as_slice() {
            b"--verify" | b"--verify=all" | b"--verify=related" => on = true,
            _ if a.starts_with(b"--verify=") => {
                err(&cat(&[b"rnav: unknown ", a, b" (want --verify or --verify=related)\n"]));
                exit(2);
            }
            _ => rest.push(a.clone()),
        }
    }
    (rest, on)
}

fn run_commit_replace(args: &[Arg]) {
    check_flags("commit replace", args, &["--in", "--old", "--new", "--edits"], &["--all", "--verify"]);
    let (args, verify) = take_verify(args);
    if verify {
        unsupported("--verify (the verify runner is not ported)");
    }
    let args = &args;
    let cwd = getwd();
    let root = repo_root(&cwd);
    let (old_s, new_s, scope) = replace_flags("commit", &root, &cwd, args);
    if let Some((file, edits)) = targeted_blocks("commit", args, &root, &scope) {
        let (_, all) = take_flag(args, "--all");
        run_replace_batch("commit", &edits, &file, &root, true, all);
        return;
    }
    check_symbol_scope(&root, &scope);
    if let (Some((file, lo, hi)), true) = (parse_range_target(&scope), old_s.is_empty()) {
        let pl = match replace_range(&resolve_file(&root, &file), lo, hi, &new_s) {
            Ok(p) => p,
            Err(e) => {
                eout!("rnav commit: {e}\n");
                exit(1);
            }
        };
        let before = snapshot(&pl);
        if let Err(e) = pl.apply() {
            eout!("rnav commit: splice failed (repo moved? re-plan): {e}\n");
            exit(1);
        }
        eout!("replaced {scope} ({} line(s))\n", hi - lo + 1);
        after_commit(&root, &before);
        return;
    }
    let (_, all) = take_flag(args, "--all");
    if let Some(edits) = batch_edits("commit", args, &old_s, &new_s) {
        run_replace_batch("commit", &edits, &scope, &root, true, all);
        return;
    }
    let pl = match plan::replace(&root, &old_s, &new_s, &scope) {
        Ok(p) => p,
        Err(e) => {
            eout!("rnav commit: {e}\n");
            exit(1);
        }
    };
    if pl.hunks.is_empty() {
        err(&cat(&[
            b"rnav commit replace: no occurrences of ",
            &excerpt(&old_s),
            format!("{} — nothing changed\n", in_note(&scope)).as_bytes(),
        ]));
        err(&escape_hint(&root, &old_s, &scope));
        exit(1);
    }
    if pl.hunks.len() > 1 && !all {
        eout!("rnav commit replace: the old text matches {} sites — nothing written. Widen --old until it is unique, narrow --in, or pass --all to replace every one:\n", pl.hunks.len());
        for (i, h) in pl.hunks.iter().enumerate() {
            if i == 10 {
                eout!("  … {} more\n", pl.hunks.len() - i);
                break;
            }
            err(&cat(&[format!("  {}:{}  ", plan::rel_path(&h.file, &root), h.line).as_bytes(), &h.text, b"\n"]));
        }
        exit(1);
    }
    let before = snapshot(&pl);
    let n = match pl.apply() {
        Ok(n) => n,
        Err(e) => {
            eout!("rnav commit: splice failed (repo moved? re-plan): {e}\n");
            exit(1);
        }
    };
    eout!("replaced {n} occurrence(s){}\n", in_note(&scope));
    after_commit(&root, &before);
}

/// Entry: args as rnav's (`plan replace …` / `commit replace …`).
pub fn main(args: Vec<Vec<u8>>) -> i32 {
    if args.is_empty() {
        unsupported("no command");
    }
    let rest = &args[1..];
    if first_positional(rest) != b"replace" {
        unsupported("anything but `plan replace` / `commit replace`");
    }
    match args[0].as_slice() {
        b"plan" => run_plan_replace(rest),
        b"commit" => run_commit_replace(rest),
        _ => unsupported("anything but `plan replace` / `commit replace`"),
    }
    flush();
    0
}
