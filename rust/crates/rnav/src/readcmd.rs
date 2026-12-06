//! Port of `rnav orient` and `rnav focus` (internal/dispatch/dispatch.go:
//! runOrient, resolveAddress, runFocus, focusTarget, focusOutline and the
//! helpers they call), on the ondemand port (symstore.rs) and the shared
//! index. Names follow the Go code so the two read side by side.
//!
//! Byte-identical to Go (stdout, stderr, exit code); rust/rsdiff/orient-focus*
//! and scripts/rs-ci-diff check it. What this port cannot carry, it hands to
//! Go whole (`handoff::hand_off`, the same argv): an argument or a path that
//! is not UTF-8, and a host where no big-stack thread can start.

use crate::files::{home_rnav_dir, Exit, Out};

/// filepath.Clean (gopath.rs, the build target's flavour).
fn clean(p: &str) -> String {
    crate::gopath::OS.clean(p)
}
use crate::gocompat::{atoi, quote, to_lower};
use crate::signature;
use crate::symstore::{self, Error, Store, SymbolInfo};
use crate::tabwriter::TabWriter;
use std::io::Write as _;
use std::path::{Path, PathBuf};

type R<T> = Result<T, Exit>;

fn die(o: &mut Out, msg: impl AsRef<[u8]>, code: i32) -> Exit {
    o.stderr.extend_from_slice(msg.as_ref());
    Exit(code)
}

/// Runs orient or focus (`which`) on a big-stack thread (the parsers recurse
/// per nesting level, as in the index writer: extract::PATCH_STACK) and
/// returns its output and exit code. None: hand the command to Go.
pub fn run(which: &'static str, args: Vec<Vec<u8>>) -> Option<(Out, i32)> {
    // Every argument must be a String in this port.
    let args: Vec<String> = args.into_iter().map(String::from_utf8).collect::<Result<_, _>>().ok()?;
    let h = std::thread::Builder::new().stack_size(crate::extract::PATCH_STACK).spawn(move || {
        let mut o = Out { stdout: Vec::new(), stderr: Vec::new() };
        let r = match which {
            "orient" => run_orient(&args, &mut o),
            _ => run_focus(&args, &mut o),
        };
        (o, r)
    });
    let (o, r) = h.ok()?.join().ok()?;
    let code = match r {
        Ok(()) => 0,
        Err(Exit(c)) if c < 0 => return None, // hand off
        Err(Exit(c)) => c,
    };
    if crate::walk::non_utf8_seen() {
        return None; // a path this port keeps lossy: Go prints it exactly
    }
    Some((o, code))
}

/// Exit code meaning "hand this command to Go" (never a real exit code).
const HAND_OFF: i32 = -1;

// ------------------------------------------------------------ arg helpers

/// checkFlagsIn(cmd, args, values, bools, false).
fn check_flags(cmd: &str, args: &[String], values: &[&str], bools: &[&str], o: &mut Out) -> R<()> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            return Ok(());
        } else if values.contains(&a) {
            i += 1;
        } else if bools.contains(&a) {
        } else if a.len() > 1 && a.as_bytes()[0] == b'-' {
            let known: Vec<&str> = values.iter().chain(bools.iter()).copied().collect();
            return Err(die(
                o,
                format!("rnav {cmd}: unknown flag {} (accepts {})\n", quote(a.as_bytes()), known.join(", ")),
                2,
            ));
        }
        i += 1;
    }
    Ok(())
}

/// takeFlagValues.
fn take_flag_values(args: &[String], flag: &str) -> (Vec<String>, Vec<String>) {
    let (mut rest, mut vals) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            vals.push(args[i + 1].clone());
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    (rest, vals)
}

/// os.Getwd: $PWD when it names the same directory as ".".
fn getwd() -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let dot = std::fs::metadata(".")?;
    if let Some(pwd) = std::env::var_os("PWD") {
        let p = PathBuf::from(&pwd);
        if p.is_absolute() {
            if let Ok(m) = std::fs::metadata(&p) {
                if m.dev() == dot.dev() && m.ino() == dot.ino() {
                    return p.into_os_string().into_string().map_err(|_| std::io::ErrorKind::InvalidData.into());
                }
            }
        }
    }
    std::env::current_dir()?.into_os_string().into_string().map_err(|_| std::io::ErrorKind::InvalidData.into())
}

/// repoRoot: the nearest ancestor holding a .git entry, else dir.
fn repo_root(dir: &str) -> String {
    let mut d = dir.to_string();
    loop {
        if std::fs::symlink_metadata(Path::new(&d).join(".git")).is_ok() {
            return d;
        }
        let parent = path_dir(&d);
        if parent == d {
            return dir.to_string();
        }
        d = parent;
    }
}

/// filepath.Dir.
fn path_dir(p: &str) -> String {
    match p.rfind('/') {
        Some(i) => clean(&p[..i + 1]),
        None => clean("."),
    }
}

/// mustWd. Err(HAND_OFF) for a cwd that is not UTF-8.
fn must_wd(cmd: &str, o: &mut Out) -> R<(String, String)> {
    match getwd() {
        Ok(c) => Ok((repo_root(&c), c)),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(Exit(HAND_OFF)),
        Err(e) => Err(die(o, format!("rnav {cmd}: getwd: {}\n", symstore::errno_text(&e)), 1)),
    }
}

/// filepath.Rel, with Go's errors as None.
pub fn rel(basepath: &str, targpath: &str) -> Option<String> {
    let mut base = clean(basepath);
    let targ = clean(targpath);
    if targ == base {
        return Some(".".into());
    }
    if base == "." {
        base = String::new();
    }
    let base_slashed = base.starts_with('/');
    let targ_slashed = targ.starts_with('/');
    if base_slashed != targ_slashed {
        return None;
    }
    let (b, t) = (base.as_bytes(), targ.as_bytes());
    let (bl, tl) = (b.len(), t.len());
    let (mut b0, mut bi, mut t0, mut ti) = (0, 0, 0, 0);
    loop {
        while bi < bl && b[bi] != b'/' {
            bi += 1;
        }
        while ti < tl && t[ti] != b'/' {
            ti += 1;
        }
        if t[t0..ti] != b[b0..bi] {
            break;
        }
        if bi < bl {
            bi += 1;
        }
        if ti < tl {
            ti += 1;
        }
        b0 = bi;
        t0 = ti;
    }
    if &base[b0..bi] == ".." {
        return None;
    }
    if b0 != bl {
        let seps = base[b0..bl].matches('/').count();
        let mut s = String::from("..");
        for _ in 0..seps {
            s.push_str("/..");
        }
        if t0 != tl {
            s.push('/');
            s.push_str(&targ[t0..]);
        }
        return Some(s);
    }
    Some(targ[t0..].to_string())
}

/// relPath: path relative to root, or path itself.
fn rel_path(path: &str, root: &str) -> String {
    rel(root, path).unwrap_or_else(|| path.to_string())
}

/// cutAddr: split at the colon ending the file part, stepping over a
/// drive letter.
fn cut_addr(s: &str) -> (&str, &str, bool) {
    let b = s.as_bytes();
    let skip = if b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic() {
        2
    } else {
        0
    };
    match s[skip..].find(':') {
        Some(i) => (&s[..skip + i], &s[skip + i + 1..], true),
        None => (s, "", false),
    }
}

/// rebaseArgFrom.
fn rebase_arg_from(root: &str, cwd: &str, arg: &str) -> String {
    let rebase = |p: &str| -> Option<String> {
        let abs = if p.starts_with('/') { p.to_string() } else { clean(&format!("{cwd}/{p}")) };
        std::fs::symlink_metadata(&abs).ok()?;
        let r = rel(root, &abs)?;
        if r == ".." || r.starts_with("../") {
            return None;
        }
        Some(r)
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

/// rebaseArg (os.Getwd each time, as Go).
fn rebase_arg(root: &str, arg: &str) -> String {
    if arg.is_empty() {
        return String::new();
    }
    match getwd() {
        Ok(cwd) => rebase_arg_from(root, &cwd, arg),
        Err(_) => arg.to_string(),
    }
}

fn chdir_root(cmd: &str, root: &str, o: &mut Out) -> R<()> {
    std::env::set_current_dir(root)
        .map_err(|e| die(o, format!("rnav {cmd}: {}\n", symstore::path_error("chdir", root, &e)), 1))
}

/// plan.normScope.
fn norm_scope(root: &str, scope: &str) -> String {
    let mut s = clean(scope);
    let abs = if !s.starts_with('/') {
        clean(&format!("{root}/{s}"))
    } else {
        if let Some(r) = rel(root, &s) {
            if !r.starts_with("..") {
                s = r;
            }
        }
        // abs is the scope as given (cleaned), whichever form s took.
        clean(scope)
    };
    if let Ok(md) = std::fs::symlink_metadata(&abs) {
        if md.file_type().is_symlink() {
            if let Ok(target) = std::fs::canonicalize(&abs) {
                let real_root =
                    std::fs::canonicalize(root).map(|p| p.to_string_lossy().into_owned()).unwrap_or(root.to_string());
                if let Some(r) = rel(&real_root, &target.to_string_lossy()) {
                    if !r.starts_with("..") {
                        s = r;
                    }
                }
            }
        }
    }
    if s == "." {
        s = String::new();
    }
    s
}

/// plan.InScope.
fn in_scope(file: &str, root: &str, scope: &str) -> bool {
    if scope.is_empty() {
        return true;
    }
    if scope.contains(',') {
        return scope.split(',').any(|s| in_scope(file, root, s));
    }
    let scope = norm_scope(root, scope);
    if scope.is_empty() {
        return true;
    }
    let r = rel(root, file).unwrap_or_else(|| file.to_string());
    r == scope || path_base(&r) == scope || r.ends_with(&format!("/{scope}")) || r.starts_with(&format!("{scope}/"))
}

/// path.Base.
fn path_base(p: &str) -> &str {
    if p.is_empty() {
        return ".";
    }
    let p = p.trim_end_matches('/');
    if p.is_empty() {
        return "/";
    }
    match p.rfind('/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// search.MatchGlob.
fn match_glob(pattern: &str, r: &str) -> bool {
    let base = path_base(r);
    let g = |p: &str, n: &str| crate::gomatch::matches(p, n).unwrap_or(false);
    if let Some(i) = pattern.rfind("**/") {
        let tail = &pattern[i + 3..];
        return g(tail, base) || g(tail, r);
    }
    g(pattern, r) || g(pattern, base)
}

/// displayName: Receiver.Name, or Name.
fn display_name(s: &SymbolInfo) -> Vec<u8> {
    if s.receiver.is_empty() {
        return s.name.clone();
    }
    [&s.receiver[..], b".", &s.name[..]].concat()
}

/// shellAddr: file:name as one shell word.
fn shell_addr(file: &str, name: &[u8]) -> Vec<u8> {
    let addr = [file.as_bytes(), b":", name].concat();
    let plain = addr.iter().all(|&c| {
        c == b'_' || c == b'-' || c == b'.' || c == b'/' || c == b':' || c == b'@' || c.is_ascii_alphanumeric()
    });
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

/// ondemand.NormalizeRoot.
fn normalize_root(root: &str) -> String {
    match std::fs::canonicalize(root) {
        Ok(p) => match p.into_os_string().into_string() {
            Ok(s) => s,
            Err(_) => {
                crate::walk::note_non_utf8();
                clean(root)
            }
        },
        Err(_) => clean(root),
    }
}

/// NewOnDemand(root) + ensureIndex(od, root).
fn open_store(root: &str) -> Store {
    let od_root = normalize_root(root);
    let rnav_dir = home_rnav_dir(Path::new(&od_root));
    crate::index::ensure_fresh(Path::new(root), &rnav_dir);
    Store::new(od_root, rnav_dir)
}

// ----------------------------------------------------------------- orient

const ORIENT_VALUES: &[&str] = &["--grep", "--glob", "--in", "--lang", "--kind"];
const ORIENT_BOOLS: &[&str] = &["--address", "--ballot"];

/// isTestish.
fn is_testish(s: &SymbolInfo) -> bool {
    let n = &s.name;
    if n.starts_with(b"Test") || n.starts_with(b"Benchmark") || n.starts_with(b"Example") || n.starts_with(b"test") {
        return true;
    }
    let base = to_lower(path_base_file(&s.file).as_bytes());
    symstore::contains(&base, b"_test.")
        || symstore::contains(&base, b".test.")
        || base.starts_with(b"test_")
        || s.file.contains("/test/")
        || s.file.contains("/tests/")
}

/// filepath.Base.
fn path_base_file(p: &str) -> &str {
    path_base(p)
}

pub fn run_orient(args: &[String], o: &mut Out) -> R<()> {
    check_flags("orient", args, ORIENT_VALUES, ORIENT_BOOLS, o)?;
    let (mut address, mut ballot) = (false, false);
    let mut pos = String::new();
    let (mut grep, mut kind, mut lang, mut glob) = (String::new(), String::new(), String::new(), String::new());
    let mut scope_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--address" => address = true,
            "--ballot" => ballot = true,
            "--grep" | "--kind" | "--lang" | "--glob" | "--in" => {
                if i + 1 >= args.len() {
                    return Err(die(o, format!("rnav orient: {a} needs a value\n"), 2));
                }
                let v = args[i + 1].clone();
                match a {
                    "--in" => {
                        scope_args.push(a.to_string());
                        scope_args.push(v);
                    }
                    "--grep" => grep = v,
                    "--kind" => kind = v,
                    "--lang" => lang = v,
                    _ => glob = v,
                }
                i += 1;
            }
            _ if a.starts_with('-') => {
                return Err(die(
                    o,
                    format!(
                        "rnav orient: unknown flag {} (accepts --grep <re>, --kind <k>, --lang <id>, --glob <pat>, --in <scope>, --address, --ballot)\n",
                        quote(a.as_bytes())
                    ),
                    2,
                ));
            }
            _ if pos.is_empty() => pos = a.to_string(),
            _ => {}
        }
        i += 1;
    }
    let name_re = if grep.is_empty() {
        None
    } else {
        match crate::goregex::compile(&grep) {
            Ok(r) => Some(r),
            Err(e) => return Err(die(o, format!("rnav orient: --grep: {e}\n"), 2)),
        }
    };
    let filtered =
        name_re.is_some() || !kind.is_empty() || !lang.is_empty() || !glob.is_empty() || !scope_args.is_empty();

    let (root, _) = must_wd("orient", o)?;
    // takeScope: repeatable --in, each a comma list, rebased.
    let (_, vals) = take_flag_values(&scope_args, "--in");
    let mut scopes = Vec::new();
    for v in vals {
        for s in v.split(',') {
            let s = std::str::from_utf8(crate::gocompat::trim_space(s.as_bytes())).unwrap_or(s);
            if !s.is_empty() {
                scopes.push(rebase_arg(&root, s));
            }
        }
    }
    let scope = scopes.join(",");
    if address {
        pos = rebase_arg(&root, &pos);
    }
    chdir_root("orient", &root, o)?;
    let od = open_store(&root);

    if address {
        if pos.is_empty() {
            return Err(die(o, "rnav orient --address: needs a target (symbol | file:symbol)\n", 2));
        }
        return resolve_address(&od, &root, &pos, o);
    }

    let mut syms = if !pos.is_empty() && filtered {
        od.search_symbols(pos.as_bytes(), i32::MAX as usize)
    } else if !pos.is_empty() {
        od.search_symbols(pos.as_bytes(), 50)
    } else {
        od.all_symbols()
    };
    if filtered {
        syms.retain(|s| {
            let r = rel_path(&s.file, &root);
            if let Some(re) = &name_re {
                if !re.is_match(&crate::goregex::go_lossy(&s.name)) {
                    return false;
                }
            }
            if !kind.is_empty() && !symstore::equal_fold(s.typ.as_bytes(), kind.as_bytes()) {
                return false;
            }
            if !lang.is_empty() && !symstore::lang_is(&s.file, lang.as_bytes()) {
                return false;
            }
            if !glob.is_empty() && !match_glob(&glob, &r) {
                return false;
            }
            if !scope.is_empty() && !in_scope(&s.file, &root, &scope) {
                return false;
            }
            true
        });
    }
    let pb = pos.as_bytes();
    syms.sort_by(|a, b| {
        use std::cmp::Ordering;
        if !pb.is_empty() {
            let (ea, eb) = (a.name == pb, b.name == pb);
            if ea != eb {
                return if ea { Ordering::Less } else { Ordering::Greater };
            }
            let (ta, tb) = (is_testish(a), is_testish(b));
            if ta != tb {
                return if ta { Ordering::Greater } else { Ordering::Less };
            }
            // uint32 spans, as Go subtracts them.
            let sa = a.end_line.wrapping_sub(a.start_line);
            let sb = b.end_line.wrapping_sub(b.start_line);
            if sa != sb {
                return sb.cmp(&sa);
            }
        }
        a.file.as_bytes().cmp(b.file.as_bytes()).then(a.start_line.cmp(&b.start_line))
    });
    let mut tw = TabWriter::new();
    for (i, s) in syms.iter().enumerate() {
        let mut line = Vec::new();
        if ballot {
            let _ = write!(line, "[{i}]\t");
        }
        line.extend_from_slice(s.typ.as_bytes());
        line.push(b'\t');
        line.extend_from_slice(&display_name(s));
        let _ = writeln!(line, "\t{}:{}", rel_path(&s.file, &root), s.start_line);
        tw.write(&line);
    }
    o.stdout.extend_from_slice(&tw.finish());
    let _ = write!(o.stderr, "\n{} symbols\n", syms.len());
    Ok(())
}

/// resolveAddress.
fn resolve_address(od: &Store, root: &str, target: &str, o: &mut Out) -> R<()> {
    use std::collections::HashMap;
    let all = od.all_symbols();
    let mut name_count: HashMap<&[u8], usize> = HashMap::new();
    let mut qual_count: HashMap<Vec<u8>, usize> = HashMap::new();
    for s in &all {
        *name_count.entry(&s.name).or_default() += 1;
        if !s.receiver.is_empty() {
            *qual_count.entry(display_name(s)).or_default() += 1;
        }
    }
    let (want_file, want_name) = match target.rfind(':') {
        Some(i) => (&target[..i], &target[i + 1..]),
        None => ("", target),
    };
    let matches: Vec<&SymbolInfo> = all
        .iter()
        .filter(|s| s.name == want_name.as_bytes() && (want_file.is_empty() || s.file.ends_with(want_file)))
        .collect();
    if matches.is_empty() {
        return Err(die(o, format!("rnav orient --address: no symbol {}\n", quote(target.as_bytes())), 1));
    }
    for s in &matches {
        if name_count.get(&s.name[..]) == Some(&1) {
            o.stdout.extend_from_slice(&s.name);
        } else if !s.receiver.is_empty() && qual_count.get(&display_name(s)) == Some(&1) {
            o.stdout.extend_from_slice(&display_name(s));
        } else {
            o.stdout.extend_from_slice(rel_path(&s.file, root).as_bytes());
            o.stdout.push(b':');
            o.stdout.extend_from_slice(&s.name);
        }
        o.stdout.push(b'\n');
    }
    if matches.len() > 1 {
        let _ = write!(
            o.stderr,
            "\n{} symbols named {} — handles above disambiguate\n",
            matches.len(),
            quote(want_name.as_bytes())
        );
    }
    Ok(())
}

// ------------------------------------------------------------------ focus

const OUTLINE_FLOOR: i64 = 100;

pub fn run_focus(args: &[String], o: &mut Out) -> R<()> {
    check_flags("focus", args, &["--pad"], &[], o)?;
    let (args, pads) = take_flag_values(args, "--pad");
    let pad_str = pads.last().cloned().unwrap_or_default();
    let mut pad: i64 = 0;
    if !pad_str.is_empty() {
        match atoi(&pad_str) {
            Some(n) if n >= 0 => pad = n,
            _ => {
                return Err(die(
                    o,
                    format!("rnav focus: --pad wants a non-negative line count, got {}\n", quote(pad_str.as_bytes())),
                    2,
                ))
            }
        }
    }
    let mut targets = Vec::new();
    for a in &args {
        if a.starts_with('-') {
            return Err(die(o, format!("rnav focus: unknown flag {} (focus takes one or more targets: file | file:symbol | file:a-b | file:Sym1-Sym2 | symbol | container:member, plus --pad N)\n", quote(a.as_bytes())), 2));
        }
        targets.push(a.clone());
    }
    if targets.is_empty() {
        return Err(die(
            o,
            "rnav focus: needs a target (file | file:symbol | file:a-b | file:Sym1-Sym2 | symbol | container:member)\n",
            2,
        ));
    }
    let (root, _) = must_wd("focus", o)?;
    for t in targets.iter_mut() {
        *t = rebase_arg(&root, t);
    }
    chdir_root("focus", &root, o)?;
    let od = open_store(&root);
    let mut failed = 0;
    for (i, t) in targets.iter().enumerate() {
        if i > 0 {
            o.stdout.push(b'\n');
        }
        if !focus_target(&od, &root, t, pad, o)? {
            failed += 1;
        }
    }
    if failed > 0 {
        if targets.len() > 1 {
            let _ = writeln!(o.stderr, "rnav focus: {} of {} targets failed to resolve", failed, targets.len());
        }
        return Err(Exit(1));
    }
    Ok(())
}

fn is_regular_or_other(p: &str) -> Option<bool> {
    // os.Stat: Some(is_dir) when it exists.
    std::fs::metadata(p).ok().map(|m| m.is_dir())
}

/// strconv.Atoi(s) succeeds (isLineRange's halves).
fn atoi_ok(s: &str) -> bool {
    atoi(s).is_some()
}

fn is_line_number(s: &str) -> bool {
    atoi(s).is_some_and(|n| n > 0)
}

fn is_line_range(s: &str) -> bool {
    match s.split_once('-') {
        Some((a, b)) => atoi_ok(a) && atoi_ok(b),
        None => false,
    }
}

/// parseLineRange (already validated).
fn parse_line_range(s: &str) -> (i64, i64) {
    let (a, b) = s.split_once('-').unwrap_or((s, ""));
    (atoi(a).unwrap_or(0), atoi(b).unwrap_or(0))
}

/// padSpan.
fn pad_span(lo: i64, hi: i64, n: i64) -> (i64, i64) {
    let lo = lo.wrapping_sub(n).max(1);
    (lo, hi.wrapping_add(n))
}

fn ambiguity_ballot(err: &Error, root: &str) -> Option<Vec<u8>> {
    let Error::Ambiguous { name, candidates } = err else { return None };
    let mut b = format!("rnav focus: {} has {} definitions — pick one:\n", quote(name), candidates.len()).into_bytes();
    for c in candidates {
        b.extend_from_slice(format!("  rnav focus {}:", rel_path(&c.file, root)).as_bytes());
        b.extend_from_slice(&c.name);
        let _ = writeln!(b, "    # {}, line {}", c.typ, c.start_line);
    }
    Some(b)
}

/// focusTarget: Ok(false) when the target did not resolve; Err for Go's
/// os.Exit inside a target (a file read failing mid-render).
fn focus_target(od: &Store, root: &str, target: &str, pad: i64, o: &mut Out) -> R<bool> {
    let (file, rest, has_colon) = cut_addr(target);
    if !has_colon {
        if is_regular_or_other(target) == Some(false) {
            focus_outline(od, target, o)?;
            return Ok(true);
        }
        return match od.resolve_symbol(target.as_bytes()) {
            Ok(sym) => {
                print_symbol(&sym, root, pad, o)?;
                Ok(true)
            }
            Err(e) => {
                match ambiguity_ballot(&e, root) {
                    Some(b) => o.stderr.extend_from_slice(&b),
                    None => {
                        o.stderr.extend_from_slice(b"rnav focus: ");
                        o.stderr.extend_from_slice(&e.text(&od.root));
                        o.stderr.push(b'\n');
                    }
                }
                Ok(false)
            }
        };
    }
    if is_line_number(rest) {
        let n = atoi(rest).unwrap();
        if let Some(s) = enclosing_symbol(od, file, n) {
            if (s.end_line as i64) - (s.start_line as i64) < 120 {
                print_symbol(&s, root, pad, o)?;
                return Ok(true);
            }
        }
        let t = format!("{}:{}-{}", file, n.wrapping_sub(10).max(1), n.wrapping_add(10));
        return focus_target(od, root, &t, pad, o);
    }
    if is_line_range(rest) {
        let (lo, hi) = parse_line_range(rest);
        let (lo, hi) = pad_span(lo, hi, pad);
        let _ = writeln!(o.stdout, "{file}:{lo}-{hi}");
        focus_lines(file, lo, hi, o)?;
        focus_range_hint(od, root, file, lo, o);
        return Ok(true);
    }
    if is_regular_or_other(file) != Some(false) {
        // Container:member.
        let parent = match od.resolve_symbol(file.as_bytes()) {
            Ok(p) => p,
            Err(e) => {
                match ambiguity_ballot(&e, root) {
                    Some(b) => o.stderr.extend_from_slice(&b),
                    None => {
                        let _ =
                            writeln!(o.stderr, "rnav focus: {} is neither a file nor a symbol", quote(file.as_bytes()));
                    }
                }
                return Ok(false);
            }
        };
        return match member_symbol(od, &parent, rest.as_bytes()) {
            Some(s) => {
                print_symbol(&s, root, pad, o)?;
                Ok(true)
            }
            None => {
                let pr = rel_path(&parent.file, root);
                o.stderr.extend_from_slice(
                    format!("rnav focus: no {} inside {} ", quote(rest.as_bytes()), parent.typ).as_bytes(),
                );
                o.stderr.extend_from_slice(&display_name(&parent));
                let _ = writeln!(
                    o.stderr,
                    " ({}:{}-{}) — `rnav focus {}` outlines it",
                    pr, parent.start_line, parent.end_line, pr
                );
                Ok(false)
            }
        };
    }
    let gerr = match od.get_symbol(file, rest.as_bytes()) {
        Ok(s) => {
            print_symbol(&s, root, pad, o)?;
            return Ok(true);
        }
        Err(e) => e,
    };
    if let Some((a, b)) = rest.split_once('-') {
        if let (Ok(s1), Ok(s2)) = (od.get_symbol(file, a.as_bytes()), od.get_symbol(file, b.as_bytes())) {
            let (s1, s2) = if s1.start_line > s2.start_line { (s2, s1) } else { (s1, s2) };
            let (lo, hi) = pad_span(s1.start_line as i64, s2.end_line as i64, pad);
            let _ = write!(o.stdout, "{}:{}-{}  {} ", rel_path(&s1.file, root), lo, hi, s1.typ);
            o.stdout.extend_from_slice(&display_name(&s1));
            let _ = write!(o.stdout, " … {} ", s2.typ);
            o.stdout.extend_from_slice(&display_name(&s2));
            o.stdout.push(b'\n');
            focus_lines(&s1.file, lo, hi, o)?;
            return Ok(true);
        }
    }
    if symstore::file_scoped(file) {
        let m = path_symbols(od, file, rest);
        match m.len() {
            0 => {}
            1 => {
                print_symbol(&m[0], root, pad, o)?;
                return Ok(true);
            }
            n => {
                let _ = writeln!(
                    o.stderr,
                    "rnav focus: {} matches {} addresses in {} — pick one:",
                    quote(rest.as_bytes()),
                    n,
                    file
                );
                for c in &m {
                    o.stderr.extend_from_slice(b"  rnav focus ");
                    o.stderr.extend_from_slice(&shell_addr(&rel_path(&c.file, root), &c.name));
                    let _ = writeln!(o.stderr, "    # {}, line {}", c.typ, c.start_line);
                }
                return Ok(false);
            }
        }
    }
    o.stderr.extend_from_slice(b"rnav focus: ");
    o.stderr.extend_from_slice(&gerr.text(&od.root));
    o.stderr.push(b'\n');
    Ok(false)
}

/// enclosingSymbol: the smallest symbol of file around line.
fn enclosing_symbol(od: &Store, file: &str, line: i64) -> Option<SymbolInfo> {
    let syms = od.symbols_by_file(file).ok()?;
    let mut best: Option<&SymbolInfo> = None;
    for s in syms.iter() {
        if s.start_line as i64 <= line && line <= s.end_line as i64 {
            let sp = s.end_line.wrapping_sub(s.start_line);
            if best.is_none_or(|b| sp < b.end_line.wrapping_sub(b.start_line)) {
                best = Some(s);
            }
        }
    }
    best.cloned()
}

/// memberSymbol.
fn member_symbol(od: &Store, parent: &SymbolInfo, member: &[u8]) -> Option<SymbolInfo> {
    let mut best: Option<SymbolInfo> = None;
    let better = |s: &SymbolInfo, best: &mut Option<SymbolInfo>| {
        let sp = s.end_line.wrapping_sub(s.start_line);
        if best.as_ref().is_none_or(|b| sp < b.end_line.wrapping_sub(b.start_line)) {
            *best = Some(s.clone());
        }
    };
    if let Ok(syms) = od.symbols_by_file(&parent.file) {
        for s in syms.iter() {
            if s.name != member {
                continue;
            }
            if s.receiver == parent.name || (s.start_line >= parent.start_line && s.end_line <= parent.end_line) {
                better(s, &mut best);
            }
        }
    }
    if best.is_some() {
        return best;
    }
    for s in od.search_symbols(member, 50) {
        if s.name == member && s.receiver == parent.name {
            better(&s, &mut best);
        }
    }
    best
}

/// pathSymbols: a partial address inside a file-scoped outline.
fn path_symbols(od: &Store, file: &str, want: &str) -> Vec<SymbolInfo> {
    let Ok(syms) = od.symbols_by_file(file) else { return Vec::new() };
    if want.is_empty() {
        return Vec::new();
    }
    let want = unquote_labels(want);
    let w = want.as_bytes();
    let (mut exact, mut suffix) = (Vec::new(), Vec::new());
    let bracketed = [b"[", w, b"]"].concat();
    for s in syms.iter() {
        let name = &s.name;
        if name.as_slice() == w {
            exact.push(s.clone());
        } else if name.ends_with(&bracketed) {
            suffix.push(s.clone());
        } else if name.ends_with(w) && name.len() > w.len() {
            let b = name[name.len() - w.len() - 1];
            if b == b'.' || b == b':' || w[0] == b'[' {
                suffix.push(s.clone());
            }
        }
    }
    if !exact.is_empty() {
        exact
    } else {
        suffix
    }
}

/// unquoteLabels: ["label"] and ['label'] become [label].
fn unquote_labels(mut s: &str) -> String {
    let mut b = String::new();
    loop {
        let Some(i) = s.find('[') else {
            b.push_str(s);
            return b;
        };
        let by = s.as_bytes();
        if i + 2 >= s.len() || (by[i + 1] != b'"' && by[i + 1] != b'\'') {
            b.push_str(s);
            return b;
        }
        let q = by[i + 1] as char;
        let close = format!("{q}]");
        let Some(j) = s[i + 2..].find(&close) else {
            b.push_str(s);
            return b;
        };
        b.push_str(&s[..i + 1]);
        b.push_str(&s[i + 2..i + 2 + j]);
        b.push(']');
        s = &s[i + 2 + j + 2..];
    }
}

/// printSymbol.
fn print_symbol(s: &SymbolInfo, root: &str, pad: i64, o: &mut Out) -> R<()> {
    let r = rel_path(&s.file, root);
    if pad > 0 {
        let (lo, hi) = pad_span(s.start_line as i64, s.end_line as i64, pad);
        let _ = write!(o.stdout, "{r}:{lo}-{hi}  {} ", s.typ);
        o.stdout.extend_from_slice(&display_name(s));
        let _ = writeln!(o.stdout, " (±{pad} lines)");
        return focus_lines(&s.file, lo, hi, o);
    }
    let _ = write!(o.stdout, "{r}:{}-{}  {} ", s.start_line, s.end_line, s.typ);
    o.stdout.extend_from_slice(&display_name(s));
    o.stdout.push(b'\n');
    let body = read_line_range(&s.file, s.start_line as i64, s.end_line as i64);
    // display only: CRLF files
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        if body[i] == b'\r' && body.get(i + 1) == Some(&b'\n') {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(body[i]);
            i += 1;
        }
    }
    if out.last() == Some(&b'\r') {
        out.pop();
    }
    o.stdout.extend_from_slice(&out);
    o.stdout.push(b'\n');
    Ok(())
}

/// readLineRange: lines lo..hi joined, "" on any failure.
fn read_line_range(file: &str, lo: i64, hi: i64) -> Vec<u8> {
    let Ok(data) = std::fs::read(file) else { return Vec::new() };
    let lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    let lo = lo.max(1);
    let hi = hi.min(lines.len() as i64);
    if lo > hi {
        return Vec::new();
    }
    lines[(lo - 1) as usize..hi as usize].join(&b'\n')
}

/// focusLines: numbered lines lo..hi (clamped), CR dropped; a read error
/// exits 1 at once, as Go's os.Exit.
fn focus_lines(file: &str, lo: i64, hi: i64, o: &mut Out) -> R<()> {
    let data = match symstore::read_file(file) {
        Ok(d) => d,
        Err(e) => return Err(die(o, format!("rnav focus: {e}\n"), 1)),
    };
    let lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    let lo = lo.max(1);
    let hi = hi.min(lines.len() as i64);
    let mut i = lo;
    while i <= hi {
        let l = lines[(i - 1) as usize];
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        let _ = write!(o.stdout, "{i}\t");
        o.stdout.extend_from_slice(l);
        o.stdout.push(b'\n');
        i += 1;
    }
    Ok(())
}

/// focusRangeHint.
fn focus_range_hint(od: &Store, root: &str, file: &str, lo: i64, o: &mut Out) {
    let Some(sym) = enclosing_symbol(od, file, lo) else { return };
    let _ = write!(o.stderr, "hint: these lines are inside {} ", sym.typ);
    o.stderr.extend_from_slice(&sym.name);
    o.stderr.extend_from_slice(" — address as ".as_bytes());
    o.stderr.extend_from_slice(&shell_addr(&rel_path(&sym.file, root), &sym.name));
    o.stderr.extend_from_slice(b" to survive edits (line numbers drift)\n");
}

/// lineCount: real lines (a trailing newline adds none); None if unreadable
/// or empty.
fn line_count(file: &str) -> Option<i64> {
    let data = std::fs::read(file).ok()?;
    if data.is_empty() {
        return None;
    }
    let mut n = data.iter().filter(|&&c| c == b'\n').count() as i64;
    if data.last() != Some(&b'\n') {
        n += 1;
    }
    Some(n)
}

/// focusOutline.
fn focus_outline(od: &Store, file: &str, o: &mut Out) -> R<()> {
    let syms = match od.symbols_by_file(file) {
        Ok(s) => s,
        Err(e) => return Err(die(o, format!("rnav focus: {e}\n"), 1)),
    };
    if let Some(n) = line_count(file) {
        if syms.is_empty() || n <= OUTLINE_FLOOR {
            focus_lines(file, 1, n, o)?;
            let why =
                if syms.is_empty() { "no symbols indexed".to_string() } else { format!("{} symbols", syms.len()) };
            let _ = write!(o.stderr, "\n{file} — {n} lines, {why}; showed source\n");
            if symstore::file_scoped(file) && !syms.is_empty() {
                o.stderr.extend_from_slice(b"addresses (rnav focus ");
                o.stderr.extend_from_slice(&shell_addr(file, b"<name>"));
                o.stderr.extend_from_slice(b"):\n");
                let mut tw = TabWriter::new();
                for s in syms.iter() {
                    let mut l = format!("  {}\t{}\t", s.start_line, s.typ).into_bytes();
                    l.extend_from_slice(&s.name);
                    l.push(b'\n');
                    tw.write(&l);
                }
                o.stderr.extend_from_slice(&tw.finish());
            }
            return Ok(());
        }
    }
    let scoped = symstore::file_scoped(file);
    // ExtractSignatureCtx reads the file per symbol; one read serves all.
    let src = if scoped { None } else { syms.first().map(|s| std::fs::read(&s.file)) };
    let mut tw = TabWriter::new();
    for s in syms.iter() {
        let mut l = format!("{}\t{}\t", s.start_line, s.typ).into_bytes();
        if scoped {
            l.extend_from_slice(&s.name);
        } else {
            let sig = match &src {
                Some(Ok(data)) if (s.end_byte as usize) <= data.len() => {
                    signature::from_source(&s.file, s.typ, &s.name, s.start_byte, s.end_byte, data)
                }
                _ => [s.typ.as_bytes(), b" ", &s.name[..]].concat(),
            };
            l.extend_from_slice(signature::one_line(&sig));
        }
        l.push(b'\n');
        tw.write(&l);
    }
    o.stdout.extend_from_slice(&tw.finish());
    let _ = write!(o.stderr, "\n{file} — {} symbols\n", syms.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_like_go() {
        assert_eq!(rel("/a/b", "/a/b/c/d").as_deref(), Some("c/d"));
        assert_eq!(rel("/a/b", "/a/x").as_deref(), Some("../x"));
        assert_eq!(rel("/a/b", "/a/b").as_deref(), Some("."));
        assert_eq!(rel("/a/b/c", "/").as_deref(), Some("../../.."));
        assert_eq!(rel("/", "/x").as_deref(), Some("x"));
        assert_eq!(rel("/a", "x"), None);
    }

    #[test]
    fn addresses() {
        assert_eq!(cut_addr("a.go:F"), ("a.go", "F", true));
        assert_eq!(cut_addr("C:/x.go:F"), ("C:/x.go", "F", true));
        assert_eq!(cut_addr("x"), ("x", "", false));
        assert!(is_line_range("+1-+3"));
        assert!(!is_line_range("1-"));
        assert!(is_line_number("+5"));
        assert!(!is_line_number("0"));
        assert_eq!(unquote_labels("steps[\"Verify x\"].a['b']"), "steps[Verify x].a[b]");
        assert_eq!(shell_addr("a.yml", b"x y"), b"'a.yml:x y'");
        assert_eq!(shell_addr("a.go", b"F"), b"a.go:F");
    }
}
