//! Port of internal/dispatch/files.go (`rnav files`) plus the pieces of
//! dispatch.go, search, codeindex.ContentFilter, plan.InScope and looptag it
//! calls. Structure and names follow the Go code so the two read side by side.

use crate::gocompat::{atoi, json_string, quote, shell_quote, to_lower, trim_space};
use crate::gopath::{self, OS};
use crate::goregex;
use crate::index;
use crate::oracle::{Loop, Oracle};
use crate::tabwriter::TabWriter;
use crate::walk::{self, Walker};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

const CAP: usize = 100;
const AUTO_CONTEXT_MAX_HITS: usize = 8;
const AUTO_CONTEXT_LINES: i64 = 3;

pub struct Out {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub struct Exit(pub i32);

fn die(o: &mut Out, msg: &str, code: i32) -> Exit {
    o.stderr.extend_from_slice(msg.as_bytes());
    Exit(code)
}

#[derive(Clone)]
pub struct LineMatch {
    pub path: String, // repo-relative
    pub line: i64,
    pub text: Vec<u8>,
}

// ------------------------------------------------------------ arg helpers

type Arg = Vec<u8>;

fn take_flag(args: Vec<Arg>, flag: &str) -> (Vec<Arg>, bool) {
    let mut present = false;
    let rest = args
        .into_iter()
        .filter(|a| {
            if a == flag.as_bytes() {
                present = true;
                false
            } else {
                true
            }
        })
        .collect();
    (rest, present)
}

fn take_flag_values(args: Vec<Arg>, flag: &str) -> (Vec<Arg>, Vec<Arg>) {
    let mut rest = Vec::new();
    let mut vals = Vec::new();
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

fn take_flag_value(args: Vec<Arg>, flag: &str) -> (Vec<Arg>, Arg) {
    let (rest, vals) = take_flag_values(args, flag);
    (rest, vals.last().cloned().unwrap_or_default())
}

/// checkCmdFlags("files", args).
fn check_flags(args: &[Arg], o: &mut Out) -> Result<(), Exit> {
    let values: [&[u8]; 2] = [b"--context", b"--in"];
    let bools: [&[u8]; 5] = [b"--ballot", b"--word", b"--regex", b"--json", b"--in-loop"];
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_slice();
        if a == b"--" {
            return Ok(());
        } else if values.contains(&a) {
            i += 1;
        } else if bools.contains(&a) {
        } else if a.len() > 1 && a[0] == b'-' {
            let msg = format!(
                "rnav files: unknown flag {} (accepts --context, --in, --ballot, --word, --regex, --json, --in-loop); to search for text that starts with '-', put it after --: rnav files -- ",
                quote(a),
            );
            o.stderr.extend_from_slice(msg.as_bytes());
            o.stderr.extend_from_slice(a);
            o.stderr.push(b'\n');
            return Err(Exit(2));
        }
        i += 1;
    }
    Ok(())
}

/// os.Getwd (gopath::getwd).
fn getwd() -> std::io::Result<PathBuf> {
    gopath::getwd()
}

/// dispatch.repoRoot: the nearest ancestor holding a .git entry (filepath.Dir
/// steps, so `C:\` and `\\host\share` end the walk as in Go).
fn repo_root(dir: &Path) -> PathBuf {
    let start = gopath::path_string(dir);
    let mut d = start.clone();
    loop {
        if std::fs::symlink_metadata(OS.join(&[&d, ".git"])).is_ok() {
            return PathBuf::from(d);
        }
        let parent = OS.dir(&d);
        if parent == d {
            return dir.to_path_buf();
        }
        d = parent;
    }
}

/// rpath.Rel (filepath.Rel in slash form). None where Go errs.
fn rel(root: &str, target: &str) -> Option<String> {
    OS.rpath_rel(root, target)
}

fn path_base(p: &str) -> &str {
    let p = p.trim_end_matches('/');
    if p.is_empty() {
        return "/";
    }
    match p.rfind('/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// cutAddr: the colon that ends an address's file part, stepping over a
/// drive letter (`C:\x.go:Sym`, `C:/x.go:Sym`) on every OS, as Go does.
fn cut_addr(s: &str) -> Option<(&str, &str)> {
    let b = s.as_bytes();
    let skip = if b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic() {
        2
    } else {
        0
    };
    let i = s[skip..].find(':')?;
    Some((&s[..skip + i], &s[skip + i + 1..]))
}

/// rebaseArgFrom(root, cwd, arg).
fn rebase_arg(root: &str, cwd: &str, arg: &str) -> String {
    let rebase = |p: &str| -> Option<String> {
        let p = OS.from_user(p);
        let abs = if OS.is_abs(&p) { p } else { OS.join(&[cwd, &p]) };
        std::fs::symlink_metadata(&abs).ok()?;
        let r = rel(root, &abs)?;
        if r == ".." || r.starts_with("../") {
            return None;
        }
        Some(r)
    };
    if arg.is_empty() {
        return arg.to_string();
    }
    if let Some(r) = rebase(arg) {
        return r;
    }
    if let Some((file, rest)) = cut_addr(arg) {
        if !file.is_empty() {
            if let Some(r) = rebase(file) {
                return format!("{}:{}", r, rest);
            }
        }
    }
    arg.to_string()
}

fn take_scope(root: &str, args: Vec<Arg>) -> (Vec<Arg>, Arg) {
    let (rest, vals) = take_flag_values(args, "--in");
    let cwd = getwd().map(|p| gopath::path_string(&p));
    let mut scopes: Vec<Arg> = Vec::new();
    for v in vals {
        for s in v.split(|&b| b == b',') {
            let s = trim_space(s);
            if !s.is_empty() {
                // TODO(spike): a non-UTF-8 scope is never rebased (Go would
                // rebase it if such a path existed).
                scopes.push(match (&cwd, std::str::from_utf8(s)) {
                    (Ok(c), Ok(st)) => rebase_arg(root, c, st).into_bytes(),
                    _ => s.to_vec(),
                });
            }
        }
    }
    (rest, scopes.join(&b','))
}

/// plan.normScope (without the cache).
fn norm_scope(root: &str, scope: &str) -> String {
    let mut s = OS.clean(&OS.from_user(scope));
    let abs = if !OS.is_abs(&s) {
        OS.join(&[root, &s])
    } else {
        if let Some(r) = rel(root, &s) {
            if !r.starts_with("..") {
                s = r;
            }
        }
        s.clone()
    };
    if gopath::lstat_kind(&abs).is_ok_and(|k| k == gopath::LKind::Symlink) {
        if let Some(target) = gopath::eval_symlinks(&abs) {
            let real_root = gopath::eval_symlinks(root).unwrap_or(root.to_string());
            if let Some(r) = rel(&real_root, &target) {
                if !r.starts_with("..") {
                    s = r;
                }
            }
        }
    }
    finish_norm_scope(OS.to_slash(&s))
}

fn finish_norm_scope(s: String) -> String {
    // Go: filepath.ToSlash(s); "." -> ""; TrimSuffix "/"
    if s == "." {
        return String::new();
    }
    s.trim_end_matches('/').to_string()
}

/// plan.InScope with a repo-relative file.
fn in_scope(rel: &str, root: &str, scope: &str, cache: &mut HashMap<String, String>) -> bool {
    if scope.is_empty() {
        return true;
    }
    if scope.contains(',') {
        return scope.split(',').any(|s| in_scope(rel, root, s, cache));
    }
    let sc = cache.entry(scope.to_string()).or_insert_with(|| norm_scope(root, scope)).clone();
    if sc.is_empty() {
        return true;
    }
    rel == sc || path_base(rel) == sc || rel.ends_with(&format!("/{}", sc)) || rel.starts_with(&format!("{}/", sc))
}

// --------------------------------------------------------------- rnav dir

/// ondemand.NormalizeRoot: Abs, then EvalSymlinks (Go's, not realpath:
/// macOS keeps the spelling, Windows gets no `\\?\` prefix), else Clean(abs).
fn normalize_root(root: &Path) -> PathBuf {
    let r = gopath::path_string(root);
    let r = if r.is_empty() { ".".to_string() } else { r };
    let abs = gopath::abs(&r).unwrap_or(r);
    PathBuf::from(gopath::eval_symlinks(&abs).map(|p| OS.clean(&p)).unwrap_or_else(|| OS.clean(&abs)))
}

/// ondemand.HomeRnavDir.
pub fn home_rnav_dir(repo_root: &Path) -> PathBuf {
    use sha2::Digest;
    #[cfg(unix)]
    if repo_root.to_str().is_none() {
        return home_rnav_dir_bytes(repo_root);
    }
    let r = gopath::path_string(repo_root);
    let mut abs = gopath::abs(&r).unwrap_or(r);
    if let Some(res) = gopath::eval_symlinks(&abs) {
        abs = res;
    }
    let base = match std::env::var_os("RNAV_HOME").filter(|v| !v.is_empty()) {
        Some(b) => gopath::path_string(Path::new(&b)),
        None => match gopath::user_home_dir() {
            Some(h) => OS.join(&[&h, ".rnav"]),
            None => return repo_rnav_dir(&abs),
        },
    };
    let h = sha2::Sha256::digest(abs.as_bytes());
    let hexs: String = h.iter().map(|b| format!("{:02x}", b)).collect();
    let key = format!("{}_{}", &hexs[..12], OS.base(&abs));
    let dir = PathBuf::from(OS.join(&[&base, "repos", &key]));
    if !writable_dir(&dir) {
        return repo_rnav_dir(&abs);
    }
    let crumb = dir.join("root.txt");
    if std::fs::metadata(&crumb).is_err() {
        let mut b = abs.as_bytes().to_vec();
        b.push(b'\n');
        if let Ok(mut f) = crate::fsx::create_private(&crumb, true) {
            let _ = f.write_all(&b);
        }
    }
    dir
}

/// HomeRnavDir for a root that is not UTF-8 (Unix): the key hashes the raw
/// bytes, as Go's string does. realpath stands in for EvalSymlinks (the
/// same on Linux; such a root is rare, and its writes go to Go anyway).
#[cfg(unix)]
fn home_rnav_dir_bytes(repo_root: &Path) -> PathBuf {
    use sha2::Digest;
    use std::os::unix::ffi::OsStrExt;
    crate::walk::note_non_utf8();
    let abs = std::fs::canonicalize(repo_root).unwrap_or(repo_root.to_path_buf());
    let base = match std::env::var_os("RNAV_HOME").filter(|v| !v.is_empty()) {
        Some(b) => PathBuf::from(b),
        None => match std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            Some(h) => PathBuf::from(h).join(".rnav"),
            None => return abs.join(".rnav"),
        },
    };
    let h = sha2::Sha256::digest(abs.as_os_str().as_bytes());
    let hexs: String = h.iter().map(|b| format!("{:02x}", b)).collect();
    let mut key = format!("{}_", &hexs[..12]).into_bytes();
    key.extend_from_slice(abs.file_name().map(|n| n.as_bytes()).unwrap_or(b"/"));
    let dir = base.join("repos").join(std::ffi::OsStr::from_bytes(&key));
    if !writable_dir(&dir) {
        let d = abs.join(".rnav");
        let _ = crate::fsx::mkdir_all_private(&d);
        return d;
    }
    let crumb = dir.join("root.txt");
    if std::fs::metadata(&crumb).is_err() {
        let mut b = abs.as_os_str().as_bytes().to_vec();
        b.push(b'\n');
        if let Ok(mut f) = crate::fsx::create_private(&crumb, true) {
            let _ = f.write_all(&b);
        }
    }
    dir
}

fn repo_rnav_dir(abs: &str) -> PathBuf {
    let d = PathBuf::from(OS.join(&[abs, ".rnav"]));
    let _ = crate::fsx::mkdir_all_private(&d);
    d
}

fn writable_dir(dir: &Path) -> bool {
    if crate::fsx::mkdir_all_private(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

// ----------------------------------------------------------------- search

fn is_glob(p: &[u8]) -> bool {
    p.windows(2).any(|w| w == b"**" || w == b"*/")
}

/// search.MatchGlob.
fn match_glob(pattern: &[u8], rel: &str) -> bool {
    let base = path_base(rel).as_bytes();
    let rel = rel.as_bytes();
    let g = |p: &[u8], n: &[u8]| crate::gomatch::match_bytes(p, n).unwrap_or(false);
    if let Some(i) = pattern.windows(3).rposition(|w| w == b"**/") {
        let tail = &pattern[i + 3..];
        return g(tail, base) || g(tail, rel);
    }
    g(pattern, rel) || g(pattern, base)
}

/// bytes.Split(data, "\n") line iterator with 1-based numbers.
fn lines_of(data: &[u8]) -> impl Iterator<Item = (i64, &[u8])> {
    data.split(|&b| b == b'\n').enumerate().map(|(i, l)| (i as i64 + 1, l))
}

fn trim_right_cr(mut l: &[u8]) -> &[u8] {
    while let [rest @ .., b'\r'] = l {
        l = rest;
    }
    l
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || memchr_find(hay, needle).is_some()
}

fn memchr_find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    // regex's memmem would be faster; std has no substring search on bytes.
    let first = needle[0];
    let last_start = hay.len() - needle.len();
    let mut i = 0;
    while i <= last_start {
        {
            let k = hay[i..=last_start].iter().position(|&b| b == first)?;
            let s = i + k;
            if &hay[s..s + needle.len()] == needle {
                return Some(s);
            }
            i = s + 1;
        }
    }
    None
}

/// codeindex.ContentFilter: None = read everything.
type PathFilter<'a> = Box<dyn Fn(&str) -> bool + 'a>;

fn content_filter<'a>(rnav_dir: &Path, root: &'a Path, pattern: &[u8]) -> Option<PathFilter<'a>> {
    let tris = index::query_trigrams(&to_lower(pattern));
    if tris.is_empty() {
        return None;
    }
    let cands = index::query(rnav_dir, &tris)?;
    let files = index::load_file_table(rnav_dir)?;
    let cand: HashSet<String> = cands.into_iter().collect();
    let indexed: HashMap<String, (i64, i64)> = files.into_iter().map(|f| (f.path, (f.mtime, f.size))).collect();
    Some(Box::new(move |rel: &str| {
        if cand.contains(rel) {
            return true;
        }
        let Some(&(mt, sz)) = indexed.get(rel) else { return true };
        match std::fs::metadata(root.join(rel)) {
            Err(_) => true,
            Ok(md) => index::mtime_nanos(&md) != mt || md.len() as i64 != sz,
        }
    }))
}

/// search.Fulltext.
fn fulltext(root: &Path, rnav_dir: &Path, pattern: &[u8]) -> Vec<LineMatch> {
    let pred = content_filter(rnav_dir, root, pattern);
    let mut out = Vec::new();
    let finder = (!pattern.is_empty())
        .then(|| regex::bytes::Regex::new(&regex::escape(&String::from_utf8_lossy(pattern))).ok())
        .flatten();
    let has = |d: &[u8]| -> bool {
        match &finder {
            // A literal regex is a memmem search; only valid for UTF-8 patterns.
            Some(f) if std::str::from_utf8(pattern).is_ok() => f.is_match(d),
            _ => contains(d, pattern),
        }
    };
    Walker::new(root).each(|rel| {
        if let Some(p) = &pred {
            if !p(&rel) {
                return;
            }
        }
        let Ok(data) = std::fs::read(root.join(&rel)) else { return };
        if !has(&data) || walk::is_binary(&data) {
            return;
        }
        for (n, line) in lines_of(&data) {
            if has(line) {
                out.push(LineMatch { path: rel.clone(), line: n, text: trim_right_cr(line).to_vec() });
            }
        }
    });
    out
}

/// search.Regex.
fn regex_search(root: &Path, re: &regex::bytes::Regex, go_src: &str) -> Vec<LineMatch> {
    let whole = goregex::compile(&format!("(?m){}", go_src)).ok();
    let mut out = Vec::new();
    Walker::new(root).each(|rel| {
        let Ok(data) = std::fs::read(root.join(&rel)) else { return };
        if let Some(w) = &whole {
            if !w.is_match(&goregex::go_lossy(&data)) {
                return;
            }
        }
        if walk::is_binary(&data) {
            return;
        }
        for (n, line) in lines_of(&data) {
            let line = trim_right_cr(line);
            if re.is_match(&goregex::go_lossy(line)) {
                out.push(LineMatch { path: rel.clone(), line: n, text: line.to_vec() });
            }
        }
    });
    out
}

fn is_word_byte(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric()
}

/// dispatch.wordOnly.
fn word_only(lines: Vec<LineMatch>, pattern: &[u8]) -> Vec<LineMatch> {
    if pattern.is_empty() {
        return lines;
    }
    let bl = is_word_byte(pattern[0]);
    let br = is_word_byte(pattern[pattern.len() - 1]);
    lines
        .into_iter()
        .filter(|l| {
            let t = &l.text;
            let mut i = 0usize;
            while t.len() >= pattern.len() && i <= t.len() - pattern.len() {
                let Some(j) = memchr_find(&t[i..], pattern) else { break };
                let at = i + j;
                let end = at + pattern.len();
                let ok_l = !bl || at == 0 || !is_word_byte(t[at - 1]);
                let ok_r = !br || end == t.len() || !is_word_byte(t[end]);
                if ok_l && ok_r {
                    return true;
                }
                i = at + 1;
            }
            false
        })
        .collect()
}

/// searchLines.
fn search_lines(
    root: &Path,
    rnav_dir: &Path,
    patterns: &[Arg],
    regex: bool,
    word: bool,
    o: &mut Out,
) -> Result<(Vec<LineMatch>, String), Exit> {
    let mut mode = String::from("fulltext");
    let mut all = Vec::new();
    if regex {
        mode = "regex".into();
        for p in patterns {
            let p = if word { [&b"\\b(?:"[..], p, b")\\b"].concat() } else { p.clone() };
            let re = match goregex::compile_bytes(&p) {
                Ok(r) => r,
                Err(e) => {
                    o.stderr.extend_from_slice(b"rnav files: --regex: ");
                    o.stderr.extend_from_slice(&e);
                    o.stderr.push(b'\n');
                    return Err(Exit(2));
                }
            };
            let p = String::from_utf8(p).unwrap(); // compile_bytes accepted it
            all.extend(regex_search(root, &re, &p));
        }
    } else {
        for p in patterns {
            let mut lines = fulltext(root, rnav_dir, p);
            if word {
                lines = word_only(lines, p);
            }
            all.extend(lines);
        }
    }
    if word {
        mode.push_str(", word-bounded");
    }
    if patterns.len() > 1 {
        mode.push_str(", any of");
    }
    // Go sorts its absolute OS paths: on Windows `\\` orders after digits,
    // `:`…`@` and capitals, where `/` orders before them.
    all.sort_by(|a, b| gopath::os_path_cmp(&a.path, &b.path).then(a.line.cmp(&b.line)));
    all.dedup_by(|b, a| a.path == b.path && a.line == b.line);
    Ok((all, mode))
}

// ------------------------------------------------------------- loop tags

struct LoopHit {
    kind: String,
    line: i64,
    depth: i64,
}

impl LoopHit {
    fn tag(h: &Option<LoopHit>) -> String {
        match h {
            Some(h) if h.depth > 0 => {
                let mut s = format!("in loop: {} L{}", h.kind, h.line);
                if h.depth > 1 {
                    s.push_str(&format!(", {} deep", h.depth));
                }
                format!(" [{}]", s)
            }
            _ => String::new(),
        }
    }
}

fn match_columns(patterns: &[Arg], regex: bool, word: bool) -> Vec<regex::bytes::Regex> {
    let mut res = Vec::new();
    for p in patterns {
        // Go: regexp.Compile rejects invalid UTF-8, so such a pattern has no columns.
        let Ok(p) = std::str::from_utf8(p) else { continue };
        let mut e = if regex { p.to_string() } else { goregex::quote_meta(p) };
        if word {
            e = format!("\\b(?:{})\\b", e);
        }
        if let Ok(r) = goregex::compile(&e) {
            res.push(r);
        }
    }
    res
}

fn loop_at(or: &Oracle, rel: &str, line: i64, text: &[u8], cols: &[regex::bytes::Regex]) -> Option<LoopHit> {
    let fi = or.get(rel);
    if fi.loops.is_empty() {
        return None;
    }
    let mut cs = Vec::new();
    let hay = goregex::go_lossy(text);
    for re in cols {
        for m in re.find_iter(&hay) {
            let start =
                if hay.len() == text.len() { m.start() } else { goregex::lossy_offset_to_orig(text, m.start()) };
            cs.push(start as i64 + 1);
        }
    }
    fi.loop_at(line, &cs).map(|(l, d): (&Loop, i64)| LoopHit { kind: l.kind.clone(), line: l.line, depth: d })
}

// ------------------------------------------------------------- the command

static REGEX_SYNTAX: &str = r"\\[|()bswd]|\.\*|\.\+|^\^|\$$|\[[^\]]+\]|\([^)]*\|[^)]*\)";

fn regex_hint(root: &Path, patterns: &[Arg]) -> Vec<u8> {
    let rs = regex::bytes::Regex::new(REGEX_SYNTAX).unwrap();
    let mut b = Vec::new();
    for p in patterns {
        if !rs.is_match(&goregex::go_lossy(p)) {
            continue;
        }
        let re = go_replacer(p);
        let n: i64 = match goregex::compile_bytes(&re) {
            Ok(rx) => regex_search(root, &rx, std::str::from_utf8(&re).unwrap()).len() as i64,
            Err(_) => -1,
        };
        b.extend_from_slice(
            format!("  note: files matches literally, and {} looks like a regex.", quote(p)).as_bytes(),
        );
        if n > 0 {
            b.extend_from_slice(format!(" As a regex it matches {} line(s): rnav files --regex ", n).as_bytes());
            b.extend_from_slice(&shell_quote(&re));
            b.push(b'\n');
        } else if n == 0 {
            b.extend_from_slice(b" As a regex it matches nothing either.\n");
        } else {
            b.extend_from_slice(b" Use --regex for a pattern.\n");
        }
        if p.windows(2).any(|w| w == b"\\|") {
            b.extend_from_slice(b"  for alternatives, pass each as its own pattern: rnav files ");
            let parts: Vec<Vec<u8>> = split_bytes(p, b"\\|").into_iter().map(shell_quote).collect();
            b.extend_from_slice(&parts.join(&b' '));
            b.push(b'\n');
        }
    }
    b
}

/// strings.NewReplacer(`\|`, `|`, `\(`, `(`, `\)`, `)`).Replace: one
/// left-to-right pass, no rescanning of replaced text.
fn split_bytes<'a>(s: &'a [u8], sep: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i + sep.len() <= s.len() {
        if &s[i..i + sep.len()] == sep {
            out.push(&s[start..i]);
            i += sep.len();
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&s[start..]);
    out
}

fn go_replacer(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() && matches!(b[i + 1], b'|' | b'(' | b')') {
            out.push(b[i + 1]);
            i += 2;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

pub fn run_files(args: Vec<Arg>, o: &mut Out) -> Result<(), Exit> {
    check_flags(&args, o)?;
    let cwd = match getwd() {
        Ok(c) => c,
        Err(e) => return Err(die(o, &format!("rnav files: {}\n", e), 1)),
    };
    let root = repo_root(&cwd);
    let root_s = root.to_string_lossy().into_owned();
    let (args, scope) = take_scope(&root_s, args);
    let (args, ballot) = take_flag(args, "--ballot");
    let (args, word) = take_flag(args, "--word");
    let (args, regex) = take_flag(args, "--regex");
    let (args, as_json) = take_flag(args, "--json");
    let (args, in_loop) = take_flag(args, "--in-loop");
    let (mut args, context_str) = take_flag_value(args, "--context");

    let mut context_n: i64 = 0;
    if !context_str.is_empty() {
        match std::str::from_utf8(&context_str).ok().and_then(atoi) {
            Some(n) if n >= 0 => context_n = n,
            _ => {
                return Err(die(
                    o,
                    &format!("rnav files: --context wants a non-negative line count, got {}\n", quote(&context_str)),
                    2,
                ));
            }
        }
    }
    if args.first().is_some_and(|a| a == b"--") {
        args.remove(0);
    }
    if args.is_empty() {
        return Err(die(o, "rnav files: needs a pattern (fulltext, or a path glob)\n", 2));
    }
    let patterns = args;
    let mut scope_cache = HashMap::new();

    // A path glob is slash-form; on Windows `internal\\**\\*.go` means the same.
    let glob_pat = OS.from_user(&String::from_utf8_lossy(&patterns[0])).into_bytes();
    let glob_pat = if OS.windows { glob_pat } else { patterns[0].clone() };
    if patterns.len() == 1 && !regex && is_glob(&glob_pat) {
        let pattern = &glob_pat;
        let mut matches: Vec<String> =
            Walker::new(&root).collect().into_iter().filter(|r| match_glob(pattern, r)).collect();
        if !scope.is_empty() {
            matches.retain(|m| in_scope(m, &root_s, &String::from_utf8_lossy(&scope), &mut scope_cache));
        }
        matches.sort_by(|a, b| gopath::os_path_cmp(a, b));
        if as_json {
            let mut j = Vec::new();
            j.extend_from_slice(b"{\"files\":[");
            for (i, m) in matches.iter().enumerate() {
                if i > 0 {
                    j.push(b',');
                }
                json_string(&mut j, m.as_bytes());
            }
            j.extend_from_slice(b"],\"mode\":\"glob\",\"pattern\":");
            json_string(&mut j, pattern);
            j.extend_from_slice(b",\"schema\":1}\n");
            o.stdout.extend_from_slice(&j);
            return Ok(());
        }
        let mut tw = TabWriter::new();
        for (i, m) in matches.iter().enumerate() {
            if ballot {
                tw.write(format!("[{}] {}\n", i, m).as_bytes());
            } else {
                tw.write(format!("{}\n", m).as_bytes());
            }
        }
        o.stdout.extend_from_slice(&tw.finish());
        o.stderr.extend_from_slice(format!("\n{} files (glob: {})\n", matches.len(), quote(pattern)).as_bytes());
        return Ok(());
    }

    // Fulltext.
    let rnav_dir = home_rnav_dir(&normalize_root(&root));
    index::ensure_fresh(&root, &rnav_dir);
    let (mut lines, mode) = search_lines(&root, &rnav_dir, &patterns, regex, word, o)?;
    let mut mode = mode.into_bytes();
    if !scope.is_empty() {
        let sc = String::from_utf8_lossy(&scope).into_owned();
        lines.retain(|l| in_scope(&l.path, &root_s, &sc, &mut scope_cache));
        mode.extend_from_slice(b", in ");
        mode.extend_from_slice(&scope);
    }
    let label: Vec<Vec<u8>> = patterns.iter().map(|p| shell_quote(p)).collect();
    let label = label.join(&b" | "[..]);

    let oracle = Oracle::from_env();
    let cols = match_columns(&patterns, regex, word);
    let mut loop_at_v: Vec<Option<LoopHit>> = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if in_loop || i < CAP || as_json {
            loop_at_v.push(loop_at(&oracle, &l.path, l.line, &l.text, &cols));
        } else {
            loop_at_v.push(None);
        }
    }
    let n_all = lines.len();
    if in_loop {
        let mut kl = Vec::new();
        let mut ka = Vec::new();
        for (l, a) in lines.into_iter().zip(loop_at_v) {
            if a.as_ref().is_some_and(|h| h.depth > 0) {
                kl.push(l);
                ka.push(a);
            }
        }
        lines = kl;
        loop_at_v = ka;
        mode.extend_from_slice(b", in loops");
    }
    if context_str.is_empty() && !as_json && !ballot && !lines.is_empty() && lines.len() <= AUTO_CONTEXT_MAX_HITS {
        context_n = AUTO_CONTEXT_LINES;
    }
    if context_n > 0 && !as_json {
        return files_context(&root, &oracle, &lines, context_n, &label, &mode, o);
    }

    let nfiles = {
        let s: HashSet<&str> = lines.iter().map(|l| l.path.as_str()).collect();
        s.len()
    };
    if as_json {
        let mut j = Vec::with_capacity(lines.len() * 96);
        j.extend_from_slice(format!("{{\"files\":{},\"matches\":[", nfiles).as_bytes());
        for (i, l) in lines.iter().enumerate() {
            if i > 0 {
                j.push(b',');
            }
            j.extend_from_slice(b"{\"file\":");
            json_string(&mut j, l.path.as_bytes());
            j.extend_from_slice(format!(",\"line\":{}", l.line).as_bytes());
            let fi = oracle.get(&l.path);
            if let Some(s) = fi.enclosing(l.line as u32) {
                if !s.name.is_empty() {
                    j.extend_from_slice(b",\"symbol\":");
                    json_string(&mut j, &s.name);
                }
            }
            if let Some(h) = &loop_at_v[i] {
                j.extend_from_slice(b",\"loop\":{");
                let mut first = true;
                if !h.kind.is_empty() {
                    j.extend_from_slice(b"\"kind\":");
                    json_string(&mut j, h.kind.as_bytes());
                    first = false;
                }
                if h.line != 0 {
                    if !first {
                        j.push(b',');
                    }
                    j.extend_from_slice(format!("\"line\":{}", h.line).as_bytes());
                    first = false;
                }
                if h.depth != 0 {
                    if !first {
                        j.push(b',');
                    }
                    j.extend_from_slice(format!("\"depth\":{}", h.depth).as_bytes());
                }
                j.push(b'}');
            }
            j.extend_from_slice(b",\"text\":");
            json_string(&mut j, &l.text);
            j.push(b'}');
        }
        j.extend_from_slice(b"],\"mode\":");
        json_string(&mut j, &mode);
        j.extend_from_slice(b",\"patterns\":[");
        for (i, p) in patterns.iter().enumerate() {
            if i > 0 {
                j.push(b',');
            }
            json_string(&mut j, p);
        }
        j.extend_from_slice(b"],\"schema\":1}\n");
        o.stdout.extend_from_slice(&j);
        return Ok(());
    }

    let mut tw = TabWriter::new();
    for (i, l) in lines.iter().enumerate() {
        if i >= CAP {
            break;
        }
        let fi = oracle.get(&l.path);
        let sym = match fi.enclosing(l.line as u32) {
            Some(s) => {
                let mut v = b" [".to_vec();
                v.extend_from_slice(&s.name);
                v.push(b']');
                v
            }
            None => Vec::new(),
        };
        let mut row = Vec::new();
        if ballot {
            row.extend_from_slice(format!("[{}] ", i).as_bytes());
        }
        row.extend_from_slice(format!("{}:{}", l.path, l.line).as_bytes());
        row.extend_from_slice(&sym);
        row.extend_from_slice(LoopHit::tag(&loop_at_v[i]).as_bytes());
        row.push(b'\t');
        row.extend_from_slice(trim_space(&l.text));
        row.push(b'\n');
        tw.write(&row);
    }
    o.stdout.extend_from_slice(&tw.finish());
    let more = if lines.len() > CAP {
        format!(" (showing first {} — narrow the pattern for the rest)", CAP)
    } else {
        String::new()
    };
    o.stderr.extend_from_slice(format!("\n{} matches in {} files (", lines.len(), nfiles).as_bytes());
    o.stderr.extend_from_slice(&mode);
    o.stderr.extend_from_slice(b": ");
    o.stderr.extend_from_slice(&label);
    o.stderr.extend_from_slice(format!("){}\n", more).as_bytes());
    if in_loop && n_all > lines.len() {
        o.stderr.extend_from_slice(
            format!("  {} more match(es) outside loops hidden by --in-loop\n", n_all - lines.len()).as_bytes(),
        );
    }
    if n_all == 0 && !regex {
        let h = regex_hint(&root, &patterns);
        o.stderr.extend_from_slice(&h);
    }
    Ok(())
}

fn split_lines_go(data: &[u8]) -> Vec<&[u8]> {
    data.split(|&b| b == b'\n').collect()
}

/// dispatch.filesContext.
fn files_context(
    root: &Path,
    oracle: &Oracle,
    lines: &[LineMatch],
    n: i64,
    label: &[u8],
    mode: &[u8],
    o: &mut Out,
) -> Result<(), Exit> {
    const REGION_CAP: usize = 20;
    let mut by_file: HashMap<&str, Vec<i64>> = HashMap::new();
    let mut order: Vec<&str> = Vec::new();
    for l in lines {
        if !by_file.contains_key(l.path.as_str()) {
            order.push(&l.path);
        }
        by_file.entry(&l.path).or_default().push(l.line);
    }
    let (mut shown, mut suppressed) = (0usize, 0usize);
    for path in &order {
        let mut hits = by_file[path].clone();
        hits.sort();
        let data = std::fs::read(root.join(path));
        let nl = match &data {
            Ok(d) => split_lines_go(d).len() as i64,
            Err(_) => 0,
        };
        // mergeWindows
        let mut wins: Vec<(i64, i64)> = Vec::new();
        for &h in &hits {
            let lo = (h - n).max(1);
            let hi = h + n;
            if let Some(last) = wins.last_mut() {
                if lo <= last.1 + 1 {
                    if hi > last.1 {
                        last.1 = hi;
                    }
                    continue;
                }
            }
            wins.push((lo, hi));
        }
        for (lo, whi) in wins {
            if shown >= REGION_CAP {
                suppressed += 1;
                continue;
            }
            shown += 1;
            let mut hi = whi;
            if nl > 0 && hi > nl {
                hi = nl;
            }
            // spanSymbols
            let fi = oracle.get(path);
            let mut syms: Vec<&crate::oracle::Symbol> = fi.symbols.iter().collect();
            syms.sort_by_key(|s| s.start);
            let mut names: Vec<&[u8]> = Vec::new();
            let mut seen: HashSet<&[u8]> = HashSet::new();
            for s in syms {
                if s.start as i64 > hi || (s.end as i64) < lo || seen.contains(&s.name[..]) {
                    continue;
                }
                seen.insert(&s.name);
                names.push(&s.name);
            }
            o.stdout.extend_from_slice(format!("\n{}:{}-{}", path, lo, hi).as_bytes());
            if !names.is_empty() {
                o.stdout.extend_from_slice(b"  [");
                o.stdout.extend_from_slice(&names.join(&b", "[..]));
                o.stdout.push(b']');
            }
            o.stdout.push(b'\n');
            // focusLines
            let d = match &data {
                Ok(d) => d,
                Err(e) => {
                    let msg = format!(
                        "rnav focus: open {}: {}\n",
                        OS.rpath_abs(&gopath::path_string(root), path),
                        go_errno(e)
                    );
                    return Err(die(o, &msg, 1));
                }
            };
            let ls = split_lines_go(d);
            let lo2 = lo.max(1);
            let hi2 = hi.min(ls.len() as i64);
            let mut i = lo2;
            while i <= hi2 {
                let mut t = ls[(i - 1) as usize];
                if let [rest @ .., b'\r'] = t {
                    t = rest;
                }
                o.stdout.extend_from_slice(format!("{}\t", i).as_bytes());
                o.stdout.extend_from_slice(t);
                o.stdout.push(b'\n');
                i += 1;
            }
        }
    }
    let more = if suppressed > 0 {
        format!(" — {} more region(s) suppressed, narrow the pattern", suppressed)
    } else {
        String::new()
    };
    o.stderr.extend_from_slice(
        format!("\n{} regions (±{} lines), {} matches in {} files (", shown, n, lines.len(), order.len()).as_bytes(),
    );
    o.stderr.extend_from_slice(mode);
    o.stderr.extend_from_slice(format!(": {}){}\n", quote(label), more).as_bytes());
    Ok(())
}

fn go_errno(e: &std::io::Error) -> String {
    gopath::errno_text(e)
}

/// `__ensure-index` (Go's dispatch.EnsureIndex): build or refresh the index
/// of the repo around the cwd, exactly as `files` does before it searches,
/// printing nothing. Exit 0 when Rust wrote (or nothing needed writing), 3
/// when the write went to `rnav-go __ensure-index` (index::NeedGo), 1 when
/// the cwd is gone.
pub fn ensure_index_here() -> i32 {
    let Ok(cwd) = getwd() else { return 1 };
    let root = repo_root(&cwd);
    let rnav_dir = home_rnav_dir(&normalize_root(&root));
    if index::trusted(&rnav_dir) && !index::staleness_pub(&root, &rnav_dir) {
        return 0;
    }
    match index::ensure_fresh_native(&root, &rnav_dir) {
        Ok(()) => 0,
        Err(_) => {
            index::ensure_fresh_go();
            3
        }
    }
}
