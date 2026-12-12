//! `rnav files`: literal and regex fulltext search, path globs, `--in`
//! scopes, the index's content filter and loop tags, plus the path helpers
//! it shares with orient/focus.

use crate::index;
use crate::pathrules::{self, OS};
use crate::regexcompat;
use crate::symbols::{self, Cache};
use crate::tabwriter::TabWriter;
use crate::textcompat::{atoi, json_string, quote, shell_quote, to_lower, trim_space};
use crate::walk::{self, Walker};
use crate::walkcache;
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

/// `msg` is built from `bstr`-encoded paths and plain text: its raw bytes go
/// out.
fn die(o: &mut Out, msg: &str, code: i32) -> Exit {
    crate::bstr::put(&mut o.stderr, msg);
    Exit(code)
}

#[derive(Clone)]
pub struct LineMatch {
    pub path: String, // repo-relative, bstr-encoded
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

/// Rejects flags `files` does not take.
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

// ------------------------------------------------------- path helpers
//
// Shared by files and orient/focus (readcmd.rs), on pathrules.rs, so both
// commands treat paths as Go's path/filepath does on the build target
// (Windows: backslashes, drive letters, case-insensitive Rel).

/// os.Getwd (pathrules::getwd).
pub(crate) fn getwd() -> std::io::Result<PathBuf> {
    pathrules::getwd()
}

/// The repo root: the nearest ancestor holding a .git entry (filepath.Dir
/// steps, so `C:\` and `\\host\share` end the walk), else dir.
pub(crate) fn repo_root(dir: &Path) -> PathBuf {
    crate::bstr::os(&repo_root_str(&pathrules::path_string(dir)))
}

/// repo_root on a path string.
pub(crate) fn repo_root_str(dir: &str) -> String {
    let mut d = dir.to_string();
    loop {
        if std::fs::symlink_metadata(crate::bstr::os(&OS.join(&[&d, ".git"]))).is_ok() {
            return d;
        }
        let parent = OS.dir(&d);
        if parent == d {
            return dir.to_string();
        }
        d = parent;
    }
}

/// filepath.Rel in slash form. None where Go's filepath.Rel errs.
pub(crate) fn rel(root: &str, target: &str) -> Option<String> {
    OS.rpath_rel(root, target)
}

/// path relative to root (`rel`), or path itself.
pub(crate) fn rel_path(path: &str, root: &str) -> String {
    rel(root, path).unwrap_or_else(|| path.to_string())
}

/// path.Base (slash paths).
pub(crate) fn path_base(p: &str) -> &str {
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

/// The colon that ends an address's file part, stepping over a drive letter
/// (`C:\x.go:Sym`, `C:/x.go:Sym`) on every OS.
pub(crate) fn cut_addr(s: &str) -> Option<(&str, &str)> {
    let b = s.as_bytes();
    let skip = if b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic() {
        2
    } else {
        0
    };
    let i = s[skip..].find(':')?;
    Some((&s[..skip + i], &s[skip + i + 1..]))
}

/// Rebases arg from cwd onto root: a path (or `path:rest` address)
/// typed relative to cwd, as a slash path relative to root; else arg.
pub(crate) fn rebase_arg_from(root: &str, cwd: &str, arg: &str) -> String {
    let rebase = |p: &str| -> Option<String> {
        let p = OS.from_user(p);
        let abs = if OS.is_abs(&p) { p } else { OS.join(&[cwd, &p]) };
        std::fs::symlink_metadata(crate::bstr::os(&abs)).ok()?;
        let r = rel(root, &abs)?;
        if r == ".." || r.starts_with("../") {
            return None;
        }
        Some(r)
    };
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
    let cwd = getwd().map(|p| pathrules::path_string(&p));
    let mut scopes: Vec<Arg> = Vec::new();
    for v in vals {
        for s in v.split(|&b| b == b',') {
            let s = trim_space(s);
            if !s.is_empty() {
                scopes.push(match &cwd {
                    Ok(c) => crate::bstr::dec(&rebase_arg_from(root, c, &crate::bstr::enc(s))).into_owned(),
                    Err(_) => s.to_vec(),
                });
            }
        }
    }
    (rest, scopes.join(&b','))
}

/// plan.normScope (the cache is `scope_norms`).
pub(crate) fn norm_scope(root: &str, scope: &str) -> String {
    let mut s = OS.clean(&OS.from_user(scope));
    // abs is the scope as given (cleaned), whichever form s takes.
    let abs = if !OS.is_abs(&s) {
        OS.join(&[root, &s])
    } else {
        let abs = s.clone();
        if let Some(r) = rel(root, &s) {
            if !r.starts_with("..") {
                s = r;
            }
        }
        abs
    };
    if pathrules::lstat_kind(&abs).is_ok_and(|k| k == pathrules::LKind::Symlink) {
        if let Some(target) = pathrules::eval_symlinks(&abs) {
            let real_root = pathrules::eval_symlinks(root).unwrap_or(root.to_string());
            if let Some(r) = rel(&real_root, &target) {
                if !r.starts_with("..") {
                    s = r;
                }
            }
        }
    }
    if s == "." {
        s = String::new();
    }
    OS.to_slash(&s)
}

/// Whether a repo-relative slash path is inside an `--in` scope; `norm` holds
/// every part of the scope normalized (`scope_norms`), so the test is pure
/// and shareable.
pub(crate) fn in_scope(rel: &str, scope: &str, norm: &HashMap<String, String>) -> bool {
    if scope.is_empty() {
        return true;
    }
    if scope.contains(',') {
        return scope.split(',').any(|s| in_scope(rel, s, norm));
    }
    let sc = &norm[scope];
    if sc.is_empty() {
        return true;
    }
    rel == sc || path_base(rel) == sc || rel.ends_with(&format!("/{}", sc)) || rel.starts_with(&format!("{}/", sc))
}

/// plan.normScope of every part of a (comma-list) scope.
pub(crate) fn scope_norms(root: &str, scope: &str) -> HashMap<String, String> {
    scope.split(',').filter(|s| !s.is_empty()).map(|s| (s.to_string(), norm_scope(root, s))).collect()
}

// --------------------------------------------------------------- rnav dir

/// The normalized repo root: Abs, then EvalSymlinks (Go's, not realpath:
/// macOS keeps the spelling, Windows gets no `\\?\` prefix), else Clean(abs).
pub(crate) fn normalize_root(root: &Path) -> PathBuf {
    let r = pathrules::path_string(root);
    let r = if r.is_empty() { ".".to_string() } else { r };
    let abs = pathrules::abs(&r).unwrap_or(r);
    crate::bstr::os(&pathrules::eval_symlinks(&abs).map(|p| OS.clean(&p)).unwrap_or_else(|| OS.clean(&abs)))
}

/// The repo's index dir: `$RNAV_HOME/repos/<key>` (or `~/.rnav/repos/<key>`),
/// recording the root in root.txt; the repo's own when there is no home or
/// it is not writable.
pub fn home_rnav_dir(repo_root: &Path) -> PathBuf {
    let abs = home_abs(repo_root);
    let Some(dir) = home_key_dir(&abs) else { return repo_rnav_dir(&abs) };
    if !writable_dir(&dir) {
        return repo_rnav_dir(&abs);
    }
    let crumb = dir.join("root.txt");
    if std::fs::metadata(&crumb).is_err() {
        let mut b = crate::bstr::dec(&abs).into_owned();
        b.push(b'\n');
        if let Ok(mut f) = crate::fsx::create_private(&crumb, true) {
            let _ = f.write_all(&b);
        }
    }
    dir
}

/// home_rnav_dir's root: Abs, then EvalSymlinks when it resolves.
fn home_abs(repo_root: &Path) -> String {
    let r = pathrules::path_string(repo_root);
    let abs = pathrules::abs(&r).unwrap_or(r);
    pathrules::eval_symlinks(&abs).unwrap_or(abs)
}

/// home_rnav_dir's `$RNAV_HOME/repos/<key>` (or `<home>/.rnav/repos/<key>`)
/// for the resolved root `abs`; None without a home.
fn home_key_dir(abs: &str) -> Option<PathBuf> {
    use sha2::Digest;
    let base = match std::env::var_os("RNAV_HOME").filter(|v| !v.is_empty()) {
        Some(b) => pathrules::path_string(Path::new(&b)),
        None => OS.join(&[&pathrules::user_home_dir()?, ".rnav"]),
    };
    let h = sha2::Sha256::digest(crate::bstr::dec(abs));
    let hexs: String = h.iter().map(|b| format!("{:02x}", b)).collect();
    let key = format!("{}_{}", &hexs[..12], OS.base(abs));
    Some(crate::bstr::os(&OS.join(&[&base, "repos", &key])))
}

/// The index dir home_rnav_dir would use, if it already exists, found without
/// creating or writing anything (a glob query never touches the index).
fn existing_rnav_dir(root: &Path) -> Option<PathBuf> {
    let n = normalize_root(root);
    let abs = home_abs(&n);
    if let Some(d) = home_key_dir(&abs).filter(|d| d.is_dir()) {
        return Some(d);
    }
    Some(crate::bstr::os(&OS.join(&[&abs, ".rnav"]))).filter(|d| d.is_dir())
}

fn repo_rnav_dir(abs: &str) -> PathBuf {
    let d = crate::bstr::os(&OS.join(&[abs, ".rnav"]));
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

/// Whether a path glob matches rel.
pub(crate) fn match_glob(pattern: &[u8], rel: &str) -> bool {
    let base = &*crate::bstr::dec(path_base(rel));
    let rel = &*crate::bstr::dec(rel);
    let g = |p: &[u8], n: &[u8]| crate::globmatch::match_bytes(p, n).unwrap_or(false);
    // The common **/*.ext form only needs the basename.
    if let Some(tail) = pattern.strip_prefix(b"**/").filter(|tail| !tail.contains(&b'/')) {
        return g(tail, base);
    }
    if !pattern.split(|&b| b == b'/').any(|part| part == b"**") {
        return g(pattern, rel) || g(pattern, base);
    }
    // Retry the most recent ** with one more component on mismatch.
    let mut parts = pattern.split(|&b| b == b'/').peekable();
    let mut names = rel.split(|&b| b == b'/').peekable();
    let mut retry = None;
    while let Some(&name) = names.peek() {
        match parts.peek().copied() {
            Some(b"**") => {
                parts.next();
                retry = Some((parts.clone(), names.clone()));
            }
            Some(part) if g(part, name) => {
                parts.next();
                names.next();
            }
            _ => {
                let Some((suffix, remaining)) = &mut retry else { return false };
                remaining.next();
                parts = suffix.clone();
                names = remaining.clone();
            }
        }
    }
    parts.all(|part| part == b"**")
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

/// The files a query searches: what the walk would admit now, from the
/// walk cache (walkcache.rs; index-driven search), or None to walk.
pub(crate) type FileSet = Option<Vec<walkcache::Admitted>>;

/// The walk cache's answer, filtered by path (`keep`) before any file is
/// stat'd. No cache without an index dir, or with RNAV_RS_WALK=1 (tests,
/// benchmarks: the walk-based search).
pub(crate) fn file_set(root: &Path, rnav_dir: Option<&Path>, keep: &(dyn Fn(&str) -> bool + Sync)) -> FileSet {
    if std::env::var_os("RNAV_RS_WALK").is_some_and(|v| v == "1") {
        return None;
    }
    walkcache::admitted(root, rnav_dir?, keep)
}

/// Grep `rels` (in no order) on a few threads; `hits` returns a file's
/// matching lines.
fn grep_files(root: &Path, rels: &[&str], hits: &(dyn Fn(&str, &[u8]) -> Vec<LineMatch> + Sync)) -> Vec<LineMatch> {
    walkcache::par_map(rels, |rel| match crate::fsx::read(crate::bstr::join(root, rel)) {
        Ok(data) => hits(rel, &data),
        Err(_) => Vec::new(),
    })
    .into_iter()
    .flatten()
    .collect()
}

/// One file of a fulltext search: the lines containing the pattern.
fn fulltext_hits(rel: &str, data: &[u8], has: &(dyn Fn(&[u8]) -> bool + Sync)) -> Vec<LineMatch> {
    let mut out = Vec::new();
    if !has(data) || walk::is_binary(data) {
        return out;
    }
    for (n, line) in lines_of(data) {
        if has(line) {
            out.push(LineMatch { path: rel.to_string(), line: n, text: trim_right_cr(line).to_vec() });
        }
    }
    out
}

/// Fulltext search over `set` (or a walk), reading only what `keep` passes
/// and the index's content filter admits: a trigram candidate, a file the index
/// does not list, or one whose stat differs from the index's (or cannot be
/// taken). A pattern with no trigram, or no usable index, reads every file.
fn fulltext(
    root: &Path,
    rnav_dir: &Path,
    pattern: &[u8],
    set: &FileSet,
    keep: &(dyn Fn(&str) -> bool + Sync),
) -> Vec<LineMatch> {
    let tris = index::query_trigrams(&to_lower(pattern));
    index::with_content_filter(rnav_dir, &tris, |pred| {
        walkcache::mark("content filter loaded");
        let finder = (!pattern.is_empty())
            .then(|| regex::bytes::Regex::new(&regex::escape(&String::from_utf8_lossy(pattern))).ok())
            .flatten();
        let utf8 = std::str::from_utf8(pattern).is_ok();
        let has = |d: &[u8]| -> bool {
            match &finder {
                // A literal regex is a memmem search; only valid for UTF-8 patterns.
                Some(f) if utf8 => f.is_match(d),
                _ => contains(d, pattern),
            }
        };
        // None: read it whatever its stat; Some(entry): compare the stat.
        let lookup = |rel: &str| -> Option<(i64, i64)> {
            let m = pred?;
            match m.get(&*crate::bstr::dec(rel)) {
                Some(&(mt, sz, false)) => Some((mt, sz)),
                _ => None,
            }
        };
        if let Some(set) = set {
            let rels: Vec<&str> = set
                .iter()
                .filter(|a| keep(&a.rel) && lookup(&a.rel).is_none_or(|(mt, sz)| mt != a.mtime || sz != a.size as i64))
                .map(|a| a.rel.as_str())
                .collect();
            return grep_files(root, &rels, &|rel, data| fulltext_hits(rel, data, &has));
        }
        let mut out = Vec::new();
        Walker::new(root).each(|rel| {
            if !keep(&rel) {
                return;
            }
            if let Some((mt, sz)) = lookup(&rel) {
                if let Ok(md) = std::fs::metadata(crate::bstr::join(root, &rel)) {
                    if index::mtime_nanos(&md) == mt && md.len() as i64 == sz {
                        return;
                    }
                }
            }
            let Ok(data) = crate::fsx::read(crate::bstr::join(root, &rel)) else { return };
            out.extend(fulltext_hits(&rel, &data, &has));
        });
        out
    })
}

/// One file of a regex search, with the `(?m)` whole-file precheck.
fn regex_hits(rel: &str, data: &[u8], re: &regex::bytes::Regex, whole: Option<&regex::bytes::Regex>) -> Vec<LineMatch> {
    let mut out = Vec::new();
    if let Some(w) = whole {
        if !w.is_match(&regexcompat::go_lossy(data)) {
            return out;
        }
    }
    if walk::is_binary(data) {
        return out;
    }
    for (n, line) in lines_of(data) {
        let line = trim_right_cr(line);
        if re.is_match(&regexcompat::go_lossy(line)) {
            out.push(LineMatch { path: rel.to_string(), line: n, text: line.to_vec() });
        }
    }
    out
}

/// Regex search over `set` (or a walk): every file is read (no trigram
/// pruning for a regex).
fn regex_search(
    root: &Path,
    re: &regex::bytes::Regex,
    go_src: &str,
    set: &FileSet,
    keep: &(dyn Fn(&str) -> bool + Sync),
) -> Vec<LineMatch> {
    let whole = regexcompat::compile(&format!("(?m){}", go_src)).ok();
    if let Some(set) = set {
        let rels: Vec<&str> = set.iter().filter(|a| keep(&a.rel)).map(|a| a.rel.as_str()).collect();
        return grep_files(root, &rels, &|rel, data| regex_hits(rel, data, re, whole.as_ref()));
    }
    let mut out = Vec::new();
    Walker::new(root).each(|rel| {
        if !keep(&rel) {
            return;
        }
        let Ok(data) = crate::fsx::read(crate::bstr::join(root, &rel)) else { return };
        out.extend(regex_hits(&rel, &data, re, whole.as_ref()));
    });
    out
}

fn is_word_byte(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric()
}

/// `--word`: the hits where the pattern stands as a whole word.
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

/// The search behind `files`: the hits of every pattern, sorted and deduped,
/// and the mode text.
#[allow(clippy::too_many_arguments)] // the search inputs, the output, and the index-driven file set
fn search_lines(
    root: &Path,
    rnav_dir: &Path,
    patterns: &[Arg],
    regex: bool,
    word: bool,
    set: &FileSet,
    keep: &(dyn Fn(&str) -> bool + Sync),
    o: &mut Out,
) -> Result<(Vec<LineMatch>, String), Exit> {
    let mut mode = String::from("fulltext");
    let mut all = Vec::new();
    if regex {
        mode = "regex".into();
        for p in patterns {
            let p = if word { [&b"\\b(?:"[..], p, b")\\b"].concat() } else { p.clone() };
            let re = match regexcompat::compile_bytes(&p) {
                Ok(r) => r,
                Err(e) => {
                    o.stderr.extend_from_slice(b"rnav files: --regex: ");
                    o.stderr.extend_from_slice(&e);
                    o.stderr.push(b'\n');
                    return Err(Exit(2));
                }
            };
            let p = String::from_utf8(p).unwrap(); // compile_bytes accepted it
            all.extend(regex_search(root, &re, &p, set, keep));
        }
    } else {
        for p in patterns {
            let mut lines = fulltext(root, rnav_dir, p, set, keep);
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
    // Hits sort by their absolute OS paths: on Windows `\\` orders after digits,
    // `:`…`@` and capitals, where `/` orders before them.
    all.sort_by(|a, b| pathrules::os_path_cmp(&a.path, &b.path).then(a.line.cmp(&b.line)));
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
        // Go's regexp.Compile rejects invalid UTF-8, so such a pattern has no columns.
        let Ok(p) = std::str::from_utf8(p) else { continue };
        let mut e = if regex { p.to_string() } else { regexcompat::quote_meta(p) };
        if word {
            e = format!("\\b(?:{})\\b", e);
        }
        if let Ok(r) = regexcompat::compile(&e) {
            res.push(r);
        }
    }
    res
}

fn loop_at(cache: &Cache, rel: &str, line: i64, text: &[u8], cols: &[regex::bytes::Regex]) -> Option<LoopHit> {
    let lps = cache.loops(rel);
    if lps.is_empty() {
        return None;
    }
    let mut cs = Vec::new();
    let hay = regexcompat::go_lossy(text);
    for re in cols {
        for m in re.find_iter(&hay) {
            let start =
                if hay.len() == text.len() { m.start() } else { regexcompat::lossy_offset_to_orig(text, m.start()) };
            cs.push(start as i64 + 1);
        }
    }
    crate::loops::at(&lps, line, &cs).map(|(l, d)| LoopHit { kind: l.kind.clone(), line: l.line, depth: d })
}

// ------------------------------------------------------------- the command

static REGEX_SYNTAX: &str = r"\\[|()bswd]|\.\*|\.\+|^\^|\$$|\[[^\]]+\]|\([^)]*\|[^)]*\)";

fn regex_hint(root: &Path, patterns: &[Arg], set: &FileSet) -> Vec<u8> {
    let rs = regex::bytes::Regex::new(REGEX_SYNTAX).unwrap();
    let mut b = Vec::new();
    for p in patterns {
        if !rs.is_match(&regexcompat::go_lossy(p)) {
            continue;
        }
        let re = go_replacer(p);
        let n: i64 = match regexcompat::compile_bytes(&re) {
            Ok(rx) => regex_search(root, &rx, std::str::from_utf8(&re).unwrap(), set, &|_| true).len() as i64,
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
    let root_s = pathrules::path_string(&root);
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
    let scope_s = crate::bstr::enc(&scope);
    let norms = scope_norms(&root_s, &scope_s);
    let keep = |rel: &str| in_scope(rel, &scope_s, &norms);

    // A path glob is slash-form; on Windows `internal\\**\\*.go` means the same.
    let glob_pat = crate::bstr::dec(&OS.from_user(&crate::bstr::enc(&patterns[0]))).into_owned();
    if patterns.len() == 1 && !regex && is_glob(&glob_pat) {
        let pattern = &glob_pat;
        let glob_keep = |r: &str| match_glob(pattern, r) && keep(r);
        let mut matches: Vec<String> = match file_set(&root, existing_rnav_dir(&root).as_deref(), &glob_keep) {
            Some(set) => set.into_iter().map(|a| a.rel).collect(),
            None => Walker::new(&root).collect().into_iter().filter(|r| glob_keep(r)).collect(),
        };
        matches.sort_by(|a, b| pathrules::os_path_cmp(a, b));
        if as_json {
            let mut j = Vec::new();
            j.extend_from_slice(b"{\"files\":[");
            for (i, m) in matches.iter().enumerate() {
                if i > 0 {
                    j.push(b',');
                }
                json_string(&mut j, &crate::bstr::dec(m));
            }
            j.extend_from_slice(b"],\"mode\":\"glob\",\"pattern\":");
            json_string(&mut j, pattern);
            j.extend_from_slice(b",\"schema\":1}\n");
            o.stdout.extend_from_slice(&j);
            return Ok(());
        }
        let mut tw = TabWriter::new();
        for (i, m) in matches.iter().enumerate() {
            let mut row = Vec::new();
            if ballot {
                row.extend_from_slice(format!("[{}] ", i).as_bytes());
            }
            crate::bstr::put(&mut row, m);
            row.push(b'\n');
            tw.write(&row);
        }
        o.stdout.extend_from_slice(&tw.finish());
        o.stderr.extend_from_slice(format!("\n{} files (glob: {})\n", matches.len(), quote(pattern)).as_bytes());
        return Ok(());
    }

    // Fulltext.
    let rnav_dir = home_rnav_dir(&normalize_root(&root));
    walkcache::mark("start");
    index::ensure_fresh(&root, &rnav_dir);
    walkcache::mark("index fresh");
    // Index-driven: the files the walk would admit now (walkcache.rs),
    // read only where the index or their stat says they may match.
    let set = file_set(&root, Some(&rnav_dir), &keep);
    let (mut lines, mode) = search_lines(&root, &rnav_dir, &patterns, regex, word, &set, &keep, o)?;
    walkcache::mark("searched");
    let mut mode = mode.into_bytes();
    if !scope.is_empty() {
        lines.retain(|l| keep(&l.path));
        mode.extend_from_slice(b", in ");
        mode.extend_from_slice(&scope);
    }
    let label: Vec<Vec<u8>> = patterns.iter().map(|p| shell_quote(p)).collect();
    let label = label.join(&b" | "[..]);

    let cache = Cache::new(&root);
    let cols = match_columns(&patterns, regex, word);
    let mut loop_at_v: Vec<Option<LoopHit>> = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if in_loop || i < CAP || as_json {
            loop_at_v.push(loop_at(&cache, &l.path, l.line, &l.text, &cols));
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
        return files_context(&root, &cache, &lines, context_n, &label, &mode, o);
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
            json_string(&mut j, &crate::bstr::dec(&l.path));
            j.extend_from_slice(format!(",\"line\":{}", l.line).as_bytes());
            let syms = cache.symbols(&l.path);
            if let Some(s) = symbols::enclosing(&syms, l.line) {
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
        let syms = cache.symbols(&l.path);
        let sym = match symbols::enclosing(&syms, l.line) {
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
        crate::bstr::put(&mut row, &l.path);
        row.extend_from_slice(format!(":{}", l.line).as_bytes());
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
        // The hint's regex runs over the whole repo, whatever the scope.
        let h = if scope.is_empty() {
            regex_hint(&root, &patterns, &set)
        } else {
            regex_hint(&root, &patterns, &file_set(&root, Some(&rnav_dir), &|_| true))
        };
        o.stderr.extend_from_slice(&h);
    }
    Ok(())
}

fn split_lines_go(data: &[u8]) -> Vec<&[u8]> {
    data.split(|&b| b == b'\n').collect()
}

/// `--context`: each file's hits as merged windows of n lines around them,
/// with the symbols they span (at most REGION_CAP regions).
fn files_context(
    root: &Path,
    cache: &Cache,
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
        let data = crate::fsx::read(crate::bstr::join(root, path));
        let nl = match &data {
            Ok(d) => split_lines_go(d).len() as i64,
            Err(_) => 0,
        };
        // Merge overlapping or adjacent windows.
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
            // The symbols the window spans.
            let all = cache.symbols(path);
            let mut syms: Vec<&symbols::Symbol> = all.iter().collect();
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
            o.stdout.push(b'\n');
            crate::bstr::put(&mut o.stdout, path);
            o.stdout.extend_from_slice(format!(":{}-{}", lo, hi).as_bytes());
            if !names.is_empty() {
                o.stdout.extend_from_slice(b"  [");
                o.stdout.extend_from_slice(&names.join(&b", "[..]));
                o.stdout.push(b']');
            }
            o.stdout.push(b'\n');
            // The window's lines.
            let d = match &data {
                Ok(d) => d,
                Err(e) => {
                    let msg = format!(
                        "rnav focus: open {}: {}\n",
                        OS.rpath_abs(&pathrules::path_string(root), path),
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
    pathrules::errno_text(e)
}

/// `__refresh-index`: build or refresh the index
/// of the repo around the cwd, exactly as `files` does before it searches,
/// printing nothing. Exit 0 when it wrote (or nothing needed writing), 3
/// when the write could not start (index::WriteBlocked), 1 when the cwd is gone.
pub fn ensure_index_here() -> i32 {
    let Ok(cwd) = getwd() else { return 1 };
    let root = repo_root(&cwd);
    let rnav_dir = home_rnav_dir(&normalize_root(&root));
    if index::trusted(&rnav_dir) && !index::staleness_pub(&root, &rnav_dir) {
        return 0;
    }
    match index::ensure_fresh_native(&root, &rnav_dir) {
        Ok(()) => 0,
        Err(_) => 3,
    }
}

#[cfg(test)]
mod cases {
    use super::*;

    fn lm(text: &str) -> LineMatch {
        LineMatch { path: "f".into(), line: 1, text: text.into() }
    }

    #[test]
    fn word_only_cases() {
        for (pattern, text, keep) in [
            ("->D", "x->D = 1;", true),
            ("->D", "x->Data = 1;", false),
            ("->D", "x->Data; y->D;", true),
            ("takeFlag", "args, ok := takeFlag(args, f)", true),
            ("takeFlag", "args, v := takeFlagValue(args, f)", false),
            ("NB", "#define NB 32", true),
            ("NB", "#define NBANDS 32", false),
            ("NB", "xNB", false),
        ] {
            assert_eq!(word_only(vec![lm(text)], pattern.as_bytes()).len() == 1, keep, "{pattern:?} {text:?}");
        }
    }

    /// The 1-based columns a hit's loop
    /// lookup uses (loop_at adds the 1).
    #[test]
    fn match_columns_cases() {
        let cols = |pats: &[&str], regex: bool, line: &str| -> Vec<usize> {
            let pats: Vec<Arg> = pats.iter().map(|p| p.as_bytes().to_vec()).collect();
            match_columns(&pats, regex, false)
                .iter()
                .flat_map(|re| re.find_iter(line.as_bytes()).map(|m| m.start() + 1).collect::<Vec<_>>())
                .collect()
        };
        assert_eq!(cols(&[".comments"], false, "  photos.each { |p| p.comments }"), vec![22]);
        assert_eq!(cols(&[r"\.where\("], true, "A.where(x).where(y)"), vec![2, 11]);
    }

    /// What files' "looks like a regex" hint fires on.
    #[test]
    fn regex_syntax_cases() {
        let rs = regex::bytes::Regex::new(REGEX_SYNTAX).unwrap();
        for (p, want) in [
            (r"a\|b", true),
            ("foo.*bar", true),
            ("^def ", true),
            ("end$", true),
            ("[abc]x", true),
            ("(get|set)Value", true),
            ("a || b", false),
            ("obj.method(", false),
            ("->Data", false),
            ("x[0]", true),
        ] {
            assert_eq!(rs.is_match(p.as_bytes()), want, "{p:?}");
        }
    }

    #[test]
    fn rebase_arg_from_cases() {
        let d = std::env::temp_dir().join(format!("rnav-rebase-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("internal").join("plan")).unwrap();
        std::fs::write(d.join("internal").join("plan").join("plan.go"), b"").unwrap();
        std::fs::write(d.join("README.md"), b"").unwrap();
        // filepath.EvalSymlinks (fs::canonicalize gives
        // \\?\ paths on Windows, which no rnav code path ever sees).
        let root = crate::pathrules::eval_symlinks(d.to_str().unwrap()).unwrap();
        let sub = OS.join(&[&root, "internal"]);
        let abs = OS.join(&[&root, "internal", "plan", "plan.go"]);
        let abs_sym = format!("{abs}:Sym");
        let mut cases = vec![
            (root.as_str(), "internal/plan/plan.go:Sym", "internal/plan/plan.go:Sym"),
            (sub.as_str(), "plan/plan.go:Sym", "internal/plan/plan.go:Sym"),
            (sub.as_str(), "plan", "internal/plan"),
            (sub.as_str(), "../README.md:3-9", "README.md:3-9"),
            (root.as_str(), abs_sym.as_str(), "internal/plan/plan.go:Sym"),
            (root.as_str(), abs.as_str(), "internal/plan/plan.go"),
            (sub.as_str(), "Symbol", "Symbol"),
            (root.as_str(), "Class:method", "Class:method"),
        ];
        if cfg!(windows) {
            cases.push((sub.as_str(), r"plan\plan.go:Sym", "internal/plan/plan.go:Sym"));
            cases.push((root.as_str(), r"internal\plan", "internal/plan"));
        }
        for (cwd, arg, want) in cases {
            assert_eq!(rebase_arg_from(&root, cwd, arg), want, "cwd {cwd} arg {arg:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
#[path = "search_cases.rs"]
mod search_cases;
