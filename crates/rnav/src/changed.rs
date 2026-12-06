//! `rnav changed`: symbols added, removed and modified between two
//! revisions, or a revision and the working tree, from git subprocesses (run
//! as Go's os/exec runs them: subproc.rs) and the parsers crate.
//!
//! Strings are `bstr` strings: git's paths (`core.quotepath=off`, raw
//! bytes), symbol names and source lines stay byte for byte.

use crate::bstr;
use crate::files::{Exit, Out};
use crate::pathrules::{self, OS};
use crate::subproc;
use crate::tabwriter::TabWriter;
use crate::textcompat::{json_string, quote, trim_space};
use crate::verify::{check_flags, shell_addr, take_flag};
use std::collections::HashMap;

fn emit(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&bstr::dec(s));
}

/// Every `flag value` pair removed; the last value.
fn take_flag_value(args: Vec<String>, flag: &str) -> (Vec<String>, String) {
    let mut rest = Vec::new();
    let mut value = String::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            value = args[i + 1].clone();
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    (rest, value)
}

/// Runs git in dir: git -c core.quotepath=off, stdin a closed pipe;
/// on failure git's stderr, else the exec error.
fn git(dir: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut argv = vec!["git".to_string(), "-c".to_string(), "core.quotepath=off".to_string()];
    argv.extend(args.iter().map(|s| s.to_string()));
    let d = subproc::output(&subproc::Spec { argv: &argv, dir, env: None, raw_tail: None, stdin: Some(b"") });
    match d.err {
        None => Ok(d.stdout),
        Some(e) => {
            let msg = trim_space(&d.stderr);
            if !msg.is_empty() {
                Err(format!("git {}: {}", args[0], bstr::enc(msg)))
            } else {
                Err(format!("git {}: {}", args[0], e))
            }
        }
    }
}

fn git_top(dir: &str) -> Result<String, String> {
    let out = git(dir, &["rev-parse", "--show-toplevel"])?;
    Ok(OS.clean(&bstr::enc(trim_space(&out))))
}

struct Spec {
    base: String,
    head: String,
    base_label: String,
    title: String,
}

impl Spec {
    fn worktree(&self) -> bool {
        self.head.is_empty()
    }
    fn header(&self) -> String {
        if self.worktree() {
            format!("{} (working tree: includes uncommitted and untracked changes)", self.title)
        } else {
            self.title.clone()
        }
    }
}

fn q(s: &str) -> String {
    bstr::enc(quote(&bstr::dec(s)).as_bytes())
}

fn or_head(r: &str) -> String {
    if r.is_empty() {
        "HEAD".into()
    } else {
        r.to_string()
    }
}

/// The revisions to compare, from `--since` and the positional argument.
fn parse_spec(top: &str, since: &str, args: &[String]) -> Result<Spec, String> {
    let mut pos = Vec::new();
    for a in args {
        if a.starts_with("--") {
            return Err(format!(
                "unknown flag {a} (usage: rnav changed [--since <rev> | <rev> | <a>..<b>] [--in <scope>] [--json])"
            ));
        }
        pos.push(a.clone());
    }
    if pos.len() > 1 || (!since.is_empty() && !pos.is_empty()) {
        return Err("give one of --since <rev>, <rev>, or <a>..<b>".into());
    }
    let verify = |rev: &str| -> Result<(), String> {
        git(top, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
            .map(|_| ())
            .map_err(|_| format!("unknown revision {}", q(rev)))
    };
    if !since.is_empty() {
        verify(since)?;
        return Ok(Spec {
            base: since.into(),
            head: String::new(),
            base_label: since.into(),
            title: format!("changed since {since}"),
        });
    }
    if pos.is_empty() {
        if verify("HEAD").is_err() {
            return Err("no commits yet (HEAD is unborn)".into());
        }
        return Ok(Spec {
            base: "HEAD".into(),
            head: String::new(),
            base_label: "HEAD".into(),
            title: "changed since HEAD".into(),
        });
    }
    let arg = &pos[0];
    if let Some((a, b)) = arg.split_once("...") {
        let (a, b) = (or_head(a), or_head(b));
        for r in [&a, &b] {
            verify(r)?;
        }
        let mb = git(top, &["merge-base", &a, &b]).map_err(|_| format!("no merge base for {a} and {b}"))?;
        let m = bstr::enc(trim_space(&mb));
        let label = short_rev(top, &m);
        return Ok(Spec { base: m, head: b.clone(), base_label: label, title: format!("changed {a}...{b}") });
    }
    if let Some((a, b)) = arg.split_once("..") {
        let (a, b) = (or_head(a), or_head(b));
        for r in [&a, &b] {
            verify(r)?;
        }
        return Ok(Spec {
            base: a.clone(),
            head: b.clone(),
            base_label: a.clone(),
            title: format!("changed {a}..{b}"),
        });
    }
    verify(arg)?;
    let mut title = format!("changed in {arg}");
    if let Ok(out) = git(top, &["log", "-1", "--format=%h %s", arg]) {
        title += &format!(" ({})", bstr::enc(trim_space(&out)));
    }
    let (mut base, mut label) = (format!("{arg}^"), format!("{arg}^"));
    if git(top, &["rev-parse", "--verify", "--quiet", &format!("{arg}^{{commit}}^1")]).is_err() {
        // A root commit: diff against the empty tree.
        let out = git(top, &["hash-object", "-t", "tree", "--stdin"])?;
        base = bstr::enc(trim_space(&out));
        label = "(root)".into();
    }
    Ok(Spec { base, head: arg.clone(), base_label: label, title })
}

fn short_rev(top: &str, rev: &str) -> String {
    match git(top, &["rev-parse", "--short", rev]) {
        Ok(out) => bstr::enc(trim_space(&out)),
        Err(_) => rev.to_string(),
    }
}

#[derive(Default)]
struct FileChange {
    status: String,
    path: String,
    old_path: String,
    added: i64,
    deleted: i64,
    binary: bool,
    untracked: bool,
    supported: bool,
    symbols: Vec<SymChange>,
}

impl FileChange {
    fn old_path(&self) -> &str {
        if self.old_path.is_empty() {
            &self.path
        } else {
            &self.old_path
        }
    }
}

#[derive(Clone, Default)]
struct SymChange {
    change: &'static str,
    kind: &'static str,
    name: String,
    short: String,
    line: i64,
    end_line: i64,
    old_line: i64,
    plus: i64,
    minus: i64,
    moved: String,
    unique: bool,
}

impl SymChange {
    fn key(&self) -> String {
        format!("{}\0{}", self.kind, self.name)
    }
    fn moved_note(&self) -> String {
        if self.moved.is_empty() {
            String::new()
        } else if self.change == "removed" {
            format!("  (moved to {})", self.moved)
        } else {
            format!("  (moved from {})", self.moved)
        }
    }
    fn addr(&self, file: &str) -> String {
        if self.unique {
            shell_addr(file, &self.short)
        } else {
            shell_addr(file, &format!("{}-{}", self.line, self.end_line))
        }
    }
    fn was(&self, spec: &Spec, old_file: &str) -> String {
        format!("was {}:{}:{}", spec.base_label, old_file, self.old_line)
    }
}

/// Trailing NULs trimmed, then split on NUL.
fn split_z(b: &[u8]) -> Vec<String> {
    let mut end = b.len();
    while end > 0 && b[end - 1] == 0 {
        end -= 1;
    }
    if end == 0 {
        return Vec::new();
    }
    b[..end].split(|&c| c == 0).map(bstr::enc).collect()
}

/// The changed files of `git diff --name-status -z` output.
fn parse_name_status(out: &[u8]) -> Vec<FileChange> {
    let toks = split_z(out);
    let mut files = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let st = bstr::dec(&toks[i]).into_owned();
        if st.is_empty() {
            i += 1;
            continue;
        }
        let first = bstr::enc(&st[..1]);
        if (st[0] == b'R' || st[0] == b'C') && i + 2 < toks.len() {
            files.push(FileChange {
                status: first,
                old_path: toks[i + 1].clone(),
                path: toks[i + 2].clone(),
                ..Default::default()
            });
            i += 3;
            continue;
        }
        if i + 1 >= toks.len() {
            break;
        }
        let s = if first == "T" { "M".to_string() } else { first };
        files.push(FileChange { status: s, path: toks[i + 1].clone(), ..Default::default() });
        i += 2;
    }
    files
}

/// strconv.Atoi as numstat uses it (errors ignored: 0, or the saturated
/// value out of range).
fn atoi(s: &str) -> i64 {
    let b = s.as_bytes();
    let (neg, digits) = match b.first() {
        Some(b'+') => (false, &b[1..]),
        Some(b'-') => (true, &b[1..]),
        _ => (false, b),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return 0;
    }
    let mut v: i64 = 0;
    for &c in digits {
        match v.checked_mul(10).and_then(|v| v.checked_add((c - b'0') as i64)) {
            Some(n) => v = n,
            None => return if neg { i64::MIN } else { i64::MAX },
        }
    }
    if neg {
        -v
    } else {
        v
    }
}

/// `git diff --numstat -z` output, keyed by the new path.
fn parse_numstat(out: &[u8]) -> HashMap<String, (i64, i64, bool)> {
    let toks = split_z(out);
    let mut m = HashMap::new();
    let mut i = 0;
    while i < toks.len() {
        let parts: Vec<&str> = toks[i].splitn(3, '\t').collect();
        if parts.len() != 3 {
            i += 1;
            continue;
        }
        let e = (atoi(parts[0]), atoi(parts[1]), parts[0] == "-");
        let mut path = parts[2].to_string();
        if path.is_empty() && i + 2 < toks.len() {
            path = toks[i + 2].clone();
            i += 2;
        }
        m.insert(path, e);
        i += 1;
    }
    m
}

fn count_lines(b: &[u8]) -> i64 {
    if b.is_empty() {
        return 0;
    }
    let mut n = memchr::memchr_iter(b'\n', b).count() as i64;
    if b[b.len() - 1] != b'\n' {
        n += 1;
    }
    n
}

/// Reads a file; errors carry Go's os.ReadFile error text.
fn read_file(p: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut f = crate::fsx::open(bstr::os(p)).map_err(|e| format!("open {p}: {}", subproc::errno_text(&e)))?;
    let mut v = Vec::new();
    f.read_to_end(&mut v).map_err(|e| format!("read {p}: {}", subproc::errno_text(&e)))?;
    Ok(v)
}

fn parseable(p: &str) -> bool {
    parsers::types::lang_for_path(p).is_some()
}

fn file_scoped(p: &str) -> bool {
    matches!(parsers::types::lang_for_path(p), Some(parsers::types::Lang::Yaml | parsers::types::Lang::ERB))
}

/// The changed files between the revisions, with line counts and symbol changes.
fn collect_changes(top: &str, spec: &Spec) -> Result<Vec<FileChange>, String> {
    let diff = ["diff", "--no-ext-diff", "--no-color", "-M", "-z"];
    let mut revs = vec![spec.base.as_str()];
    if !spec.worktree() {
        revs.push(&spec.head);
    }
    let run = |what: &str| {
        let mut a: Vec<&str> = diff.to_vec();
        a.push(what);
        a.extend(revs.iter().copied());
        a.push("--");
        git(top, &a)
    };
    let mut files = parse_name_status(&run("--name-status")?);
    let numstat = parse_numstat(&run("--numstat")?);
    for f in &mut files {
        if let Some(&(a, d, b)) = numstat.get(&f.path) {
            (f.added, f.deleted, f.binary) = (a, d, b);
        }
    }
    if spec.worktree() {
        let out = git(top, &["ls-files", "--others", "--exclude-standard", "-z"])?;
        for p in split_z(&out) {
            let mut f = FileChange { status: "A".into(), path: p.clone(), untracked: true, ..Default::default() };
            if let Ok(src) = crate::fsx::read(bstr::os(&OS.join(&[top, &p]))) {
                if memchr::memchr(0, &src).is_some() {
                    f.binary = true;
                } else {
                    f.added = count_lines(&src);
                }
            }
            files.push(f);
        }
        files.sort_by(|a, b| bstr::cmp(&a.path, &b.path)); // stable, as sort.SliceStable
    }
    for f in &mut files {
        f.supported = parseable(&f.path) || (!f.old_path.is_empty() && parseable(&f.old_path));
        if f.binary || !f.supported {
            continue;
        }
        let mut old_src = None;
        let mut new_src = None;
        if f.status != "A" {
            old_src = Some(git(top, &["cat-file", "blob", &format!("{}:{}", spec.base, f.old_path())])?);
        }
        if f.status != "D" {
            new_src = Some(if spec.worktree() {
                read_file(&OS.join(&[top, &f.path]))?
            } else {
                git(top, &["cat-file", "blob", &format!("{}:{}", spec.head, f.path)])?
            });
        }
        f.symbols = diff_symbols(f.old_path(), old_src.as_deref(), &f.path, new_src.as_deref());
    }
    link_moves(&mut files);
    Ok(files)
}

/// Links a symbol removed from one file and added to another (one of each
/// per key) as a move.
fn link_moves(files: &mut [FileChange]) {
    let mut added: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    let mut removed: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (fi, f) in files.iter().enumerate() {
        for (si, s) in f.symbols.iter().enumerate() {
            match s.change {
                "added" => added.entry(s.key()).or_default().push((fi, si)),
                "removed" => removed.entry(s.key()).or_default().push((fi, si)),
                _ => {}
            }
        }
    }
    for (k, rs) in &removed {
        let Some(as_) = added.get(k) else { continue };
        if rs.len() != 1 || as_.len() != 1 || rs[0].0 == as_[0].0 {
            continue;
        }
        let (r, a) = (rs[0], as_[0]);
        files[r.0].symbols[r.1].moved = files[a.0].path.clone();
        files[a.0].symbols[a.1].moved = files[r.0].old_path().to_string();
    }
}

struct SymRec {
    typ: &'static str,
    name: String,
    start: i64,
    end: i64,
    qual: String,
    key: String,
    own: Vec<Vec<u8>>,
}

/// A file's symbols with their qualified keys and own lines (nested symbols'
/// lines cut out, trailing blanks trimmed).
fn symbol_recs(path: &str, src: Option<&[u8]>) -> Vec<SymRec> {
    let Some(src) = src else { return Vec::new() };
    let syms = crate::extract::parse_symbols(path, src);
    let lines: Vec<&[u8]> = src.split(|&c| c == b'\n').collect();
    let scoped = file_scoped(path);
    let mut recs = Vec::with_capacity(syms.len());
    for (i, s) in syms.iter().enumerate() {
        let (lo, mut hi) = (s.start_line as i64, s.end_line as i64);
        if lo < 1 || hi < lo {
            continue;
        }
        if hi > lines.len() as i64 {
            hi = lines.len() as i64;
        }
        let mut cut = vec![false; (hi - lo + 1).max(0) as usize];
        for (j, c) in syms.iter().enumerate() {
            if j == i {
                continue;
            }
            let (cl, ch) = (c.start_line as i64, c.end_line as i64);
            if cl < lo || ch > hi || (cl == lo && ch == hi) || cl < 1 {
                continue;
            }
            for k in cl..=ch {
                cut[(k - lo) as usize] = true;
            }
        }
        let mut own = Vec::new();
        for k in lo..=hi {
            if cut[(k - lo) as usize] {
                continue;
            }
            let mut l = lines[(k - 1) as usize];
            while let [rest @ .., b' ' | b'\t' | b'\r'] = l {
                l = rest;
            }
            if !l.is_empty() {
                own.push(l.to_vec());
            }
        }
        let qual = if scoped { bstr::enc(&s.name) } else { qualified_name(&syms, i) };
        recs.push(SymRec {
            typ: s.typ,
            name: bstr::enc(&s.name),
            start: lo,
            end: s.end_line as i64,
            key: format!("{}\0{}", s.typ, qual),
            qual,
            own,
        });
    }
    recs
}

/// A symbol's name qualified by its parents (or its receiver).
fn qualified_name(syms: &[parsers::SymbolInfo], i: usize) -> String {
    let mut names = vec![bstr::enc(&syms[i].name)];
    let mut cur = syms[i].parent_index;
    let mut depth = 0;
    while cur >= 0 && (cur as usize) < syms.len() && cur as usize != i && depth < 16 {
        names.insert(0, bstr::enc(&syms[cur as usize].name));
        cur = syms[cur as usize].parent_index;
        depth += 1;
    }
    if names.len() == 1 && !syms[i].receiver.is_empty() {
        names.insert(0, bstr::enc(&syms[i].receiver));
    }
    names.join(".")
}

/// The symbol changes between two versions of a file: added, then
/// modified, then removed.
fn diff_symbols(old_path: &str, old_src: Option<&[u8]>, new_path: &str, new_src: Option<&[u8]>) -> Vec<SymChange> {
    let olds = symbol_recs(old_path, old_src);
    let news = symbol_recs(new_path, new_src);
    let mut by_key: HashMap<&str, std::collections::VecDeque<usize>> = HashMap::new();
    for (i, r) in olds.iter().enumerate() {
        by_key.entry(&r.key).or_default().push_back(i);
    }
    let mut name_count: HashMap<&str, usize> = HashMap::new();
    for r in &news {
        *name_count.entry(&r.name).or_default() += 1;
    }
    let mut used = vec![false; olds.len()];
    let (mut added, mut modified, mut removed) = (Vec::new(), Vec::new(), Vec::new());
    for r in &news {
        let mut sc = SymChange {
            kind: r.typ,
            name: r.qual.clone(),
            short: r.name.clone(),
            line: r.start,
            end_line: r.end,
            unique: name_count[r.name.as_str()] == 1,
            ..Default::default()
        };
        if let Some(q) = by_key.get_mut(r.key.as_str()).filter(|q| !q.is_empty()) {
            let oi = q.pop_front().unwrap();
            used[oi] = true;
            let o = &olds[oi];
            sc.old_line = o.start;
            if o.own != r.own {
                sc.change = "modified";
                (sc.plus, sc.minus) = line_diff(&o.own, &r.own);
                modified.push(sc);
            }
            continue;
        }
        sc.change = "added";
        added.push(sc);
    }
    for (i, o) in olds.iter().enumerate() {
        if used[i] {
            continue;
        }
        removed.push(SymChange {
            change: "removed",
            kind: o.typ,
            name: o.qual.clone(),
            short: o.name.clone(),
            old_line: o.start,
            ..Default::default()
        });
    }
    added.extend(modified);
    added.extend(removed);
    added
}

/// Lines added and removed going from a to b (LCS).
fn line_diff(a: &[Vec<u8>], b: &[Vec<u8>]) -> (i64, i64) {
    let (mut a, mut b) = (a, b);
    while !a.is_empty() && !b.is_empty() && a[0] == b[0] {
        a = &a[1..];
        b = &b[1..];
    }
    while !a.is_empty() && !b.is_empty() && a[a.len() - 1] == b[b.len() - 1] {
        a = &a[..a.len() - 1];
        b = &b[..b.len() - 1];
    }
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n * m > 4_000_000 {
        return (m as i64, n as i64);
    }
    let mut prev = vec![0usize; m + 1];
    let mut cur = vec![0usize; m + 1];
    for i in 1..=n {
        for j in 1..=m {
            cur[j] = if a[i - 1] == b[j - 1] {
                prev[j - 1] + 1
            } else if prev[j] >= cur[j - 1] {
                prev[j]
            } else {
                cur[j - 1]
            };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let lcs = prev[m];
    ((m - lcs) as i64, (n - lcs) as i64)
}

fn summary(files: &[FileChange]) -> String {
    let (mut a, mut r, mut m) = (0, 0, 0);
    for f in files {
        for s in &f.symbols {
            match s.change {
                "added" => a += 1,
                "removed" => r += 1,
                "modified" => m += 1,
                _ => {}
            }
        }
    }
    format!("{} files changed; symbols: {a} added, {r} removed, {m} modified", files.len())
}

fn in_note(scope: &str) -> String {
    if scope.is_empty() {
        String::new()
    } else {
        format!(" --in {scope}")
    }
}

/// One file's JSON line, fields in a fixed order, empty ones omitted.
fn write_json(out: &mut Vec<u8>, f: &FileChange, spec: &Spec) {
    let s = |out: &mut Vec<u8>, v: &str| json_string(out, &bstr::dec(v));
    out.extend_from_slice(b"{\"schema\":1,\"status\":");
    s(out, &f.status);
    out.extend_from_slice(b",\"file\":");
    s(out, &f.path);
    if !f.old_path.is_empty() && f.old_path != f.path {
        out.extend_from_slice(b",\"old_file\":");
        s(out, &f.old_path);
    }
    out.extend_from_slice(format!(",\"lines_added\":{},\"lines_deleted\":{}", f.added, f.deleted).as_bytes());
    if f.binary {
        out.extend_from_slice(b",\"binary\":true");
    }
    if f.untracked {
        out.extend_from_slice(b",\"untracked\":true");
    }
    out.extend_from_slice(format!(",\"symbols_supported\":{},\"symbols\":[", f.supported).as_bytes());
    for (i, sym) in f.symbols.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"change\":");
        s(out, sym.change);
        out.extend_from_slice(b",\"kind\":");
        s(out, sym.kind);
        out.extend_from_slice(b",\"name\":");
        s(out, &sym.name);
        let (address, line, was) = if sym.change == "removed" {
            let w = sym.was(spec, f.old_path());
            (String::new(), 0, w.strip_prefix("was ").unwrap_or(&w).to_string())
        } else {
            (sym.addr(&f.path), sym.line, String::new())
        };
        if !address.is_empty() {
            out.extend_from_slice(b",\"address\":");
            s(out, &address);
        }
        if line != 0 {
            out.extend_from_slice(format!(",\"line\":{line}").as_bytes());
        }
        if sym.old_line != 0 {
            out.extend_from_slice(format!(",\"old_line\":{}", sym.old_line).as_bytes());
        }
        if !was.is_empty() {
            out.extend_from_slice(b",\"was\":");
            s(out, &was);
        }
        if !sym.moved.is_empty() {
            out.extend_from_slice(b",\"moved\":");
            s(out, &sym.moved);
        }
        if sym.change == "modified" {
            if sym.plus != 0 {
                out.extend_from_slice(format!(",\"lines_added\":{}", sym.plus).as_bytes());
            }
            if sym.minus != 0 {
                out.extend_from_slice(format!(",\"lines_deleted\":{}", sym.minus).as_bytes());
            }
        }
        out.push(b'}');
    }
    out.extend_from_slice(b"]}\n");
}

/// `rnav changed`.
pub fn run_changed(args: Vec<Vec<u8>>, o: &mut Out) -> Result<(), Exit> {
    let args: Vec<String> = args.iter().map(|a| bstr::enc(a)).collect();
    check_flags("changed", &args, &["--since", "--in"], &["--json"], o)?;
    let (args, as_json) = take_flag(args, "--json");
    let (args, since) = take_flag_value(args, "--since");
    let (args, scope) = take_flag_value(args, "--in");

    let cwd = match pathrules::getwd() {
        Ok(p) => bstr::from_os(p.as_os_str()),
        Err(e) => {
            emit(&mut o.stderr, &format!("rnav changed: getwd: {}\n", subproc::errno_text(&e)));
            return Err(Exit(1));
        }
    };
    let top = match git_top(&cwd) {
        Ok(t) => t,
        Err(e) => {
            emit(&mut o.stderr, &format!("rnav changed: not a git repository: {e}\n"));
            return Err(Exit(1));
        }
    };
    let spec = match parse_spec(&top, &since, &args) {
        Ok(s) => s,
        Err(e) => {
            emit(&mut o.stderr, &format!("rnav changed: {e}\n"));
            return Err(Exit(2));
        }
    };
    let mut files = match collect_changes(&top, &spec) {
        Ok(f) => f,
        Err(e) => {
            emit(&mut o.stderr, &format!("rnav changed: {e}\n"));
            return Err(Exit(1));
        }
    };

    if !scope.is_empty() {
        let base = pathrules::eval_symlinks(&cwd).unwrap_or_else(|| cwd.clone());
        let abs = if OS.is_abs(&scope) { OS.clean(&scope) } else { OS.clean(&OS.join(&[&base, &scope])) };
        let inside = |p: &str| {
            if p.is_empty() {
                return false;
            }
            match OS.rpath_rel(&abs, &OS.join(&[&top, p])) {
                Some(r) => r != ".." && !r.starts_with("../"),
                None => false,
            }
        };
        files.retain(|f| inside(&f.path) || inside(&f.old_path));
    }

    if as_json {
        for f in &files {
            write_json(&mut o.stdout, f, &spec);
        }
        emit(&mut o.stderr, &format!("{}{}\n{}\n", spec.header(), in_note(&scope), summary(&files)));
        return Ok(());
    }

    emit(&mut o.stdout, &format!("{}{}\n", spec.header(), in_note(&scope)));
    if files.is_empty() {
        emit(&mut o.stdout, "no changes\n");
        return Ok(());
    }
    let mut tw = TabWriter::new();
    for f in &files {
        tw.write(b"\n");
        let mut name = f.path.clone();
        if !f.old_path.is_empty() && f.old_path != f.path {
            name = format!("{} -> {name}", f.old_path);
        }
        let stat = if f.binary { "binary".to_string() } else { format!("+{}/-{}", f.added, f.deleted) };
        let note = if f.untracked {
            "  (untracked)"
        } else if !f.binary && !f.supported {
            "  (no symbol support)"
        } else if !f.binary && f.symbols.is_empty() {
            "  (no symbol changes)"
        } else {
            ""
        };
        tw.write(&bstr::dec(&format!("{} {name}  {stat}{note}\n", f.status)));
        for s in &f.symbols {
            let line = match s.change {
                "added" => format!("  + {}\t{}\t\t{}{}\n", s.kind, s.name, s.addr(&f.path), s.moved_note()),
                "modified" => format!("  ~ {}\t{}\t+{}/-{}\t{}\n", s.kind, s.name, s.plus, s.minus, s.addr(&f.path)),
                _ => format!("  - {}\t{}\t\t{}{}\n", s.kind, s.name, s.was(&spec, f.old_path()), s.moved_note()),
            };
            tw.write(&bstr::dec(&line));
        }
    }
    o.stdout.extend(tw.finish());
    emit(&mut o.stderr, &format!("\n{}\n", summary(&files)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_status_and_numstat() {
        let ns = b"M\0a.go\0R087\0old.go\0new.go\0T\0t.sh\0D\0gone.py\0";
        let f = parse_name_status(ns);
        let got: Vec<(&str, &str, &str)> =
            f.iter().map(|f| (f.status.as_str(), f.old_path.as_str(), f.path.as_str())).collect();
        assert_eq!(got, vec![("M", "", "a.go"), ("R", "old.go", "new.go"), ("M", "", "t.sh"), ("D", "", "gone.py")]);
        let m = parse_numstat(b"1\t2\ta.go\x003\t0\t\x00old.go\x00new.go\x00-\t-\tbin\x00");
        assert_eq!(m["a.go"], (1, 2, false));
        assert_eq!(m["new.go"], (3, 0, false));
        assert_eq!(m["bin"], (0, 0, true));
    }

    #[test]
    fn line_diff_matches_lcs() {
        let v = |s: &[&str]| s.iter().map(|x| x.as_bytes().to_vec()).collect::<Vec<_>>();
        assert_eq!(line_diff(&v(&["a", "b", "c"]), &v(&["a", "x", "c", "d"])), (2, 1));
        assert_eq!(line_diff(&v(&["a"]), &v(&[])), (0, 1));
        assert_eq!(count_lines(b"a\nb"), 2);
        assert_eq!(count_lines(b"a\n"), 1);
    }
}

#[cfg(test)]
mod cases {
    use super::*;

    #[test]
    fn line_diff_counts() {
        let v = |s: &[&str]| s.iter().map(|x| x.as_bytes().to_vec()).collect::<Vec<_>>();
        assert_eq!(line_diff(&v(&["a", "b", "c", "d"]), &v(&["a", "x", "c", "d", "e"])), (2, 1));
    }
}
