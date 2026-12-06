//! The single-file and literal planners: replace, parse_edits and
//! replace_batch, range_edit (drop and replace by lines), insert, adapt_eol,
//! unescape_candidates, scopes, read_source, and Plan::apply.
//!
//! Every planner hashes the bytes it planned from (one read per file, the
//! TOCTOU rule of commit 8ec2b4b); the transaction refuses if the file moved.

use super::bytes_util::{contains, index, replace_all};
use super::txn::{self, Transaction};
use crate::pathrules::{self, OS};
use crate::textcompat::{quote, trim_space};
use crate::walk;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub old: Vec<u8>,
    pub new: Vec<u8>,
    pub scope: Vec<u8>,
    pub drop_line: bool,
}

const MARK_OLD: &[u8] = b"<<<<<<<";
const MARK_SEP: &[u8] = b"=======";
const MARK_NEW: &[u8] = b">>>>>>>";

fn is_mark<'a>(line: &'a [u8], mark: &[u8]) -> Option<&'a [u8]> {
    if line == mark {
        return Some(b"");
    }
    if line.len() > mark.len() && line.starts_with(mark) && line[mark.len()] == b' ' {
        return Some(trim_space(&line[mark.len()..]));
    }
    None
}

fn excerpt_line(s: &[u8]) -> Vec<u8> {
    if s.len() > 60 {
        let mut v = s[..60].to_vec();
        v.extend_from_slice("…".as_bytes());
        v
    } else {
        s.to_vec()
    }
}

/// Parses the `<<<<<<< old` / `=======` / `>>>>>>> new` blocks of a batch
/// replace. Errors are the messages shown to the user.
pub fn parse_edits(s: &[u8]) -> Result<Vec<Edit>, Vec<u8>> {
    let norm = replace_all(s, b"\r\n", b"\n");
    let lines: Vec<&[u8]> = norm.split(|&c| c == b'\n').collect();
    let mut edits = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let Some(label) = is_mark(line, MARK_OLD) else {
            if !trim_space(line).is_empty() {
                let mut m = format!("edits: line {}: text outside a <<<<<<< … >>>>>>> block: ", i + 1).into_bytes();
                m.extend(quote(&excerpt_line(line)).into_bytes());
                return Err(m);
            }
            i += 1;
            continue;
        };
        let start = i + 1;
        let (mut sep, mut end): (Option<usize>, Option<usize>) = (None, None);
        let mut j = start;
        while j < lines.len() {
            if sep.is_none() && lines[j] == MARK_SEP {
                sep = Some(j);
                j += 1;
                continue;
            }
            if is_mark(lines[j], MARK_NEW).is_some() && sep.is_some() {
                end = Some(j);
                break;
            }
            if is_mark(lines[j], MARK_OLD).is_some() {
                break;
            }
            j += 1;
        }
        let (Some(sep), Some(end)) = (sep, end) else {
            return Err(format!(
                "edits: block opened at line {} is missing its ======= separator or >>>>>>> close",
                i + 1
            )
            .into_bytes());
        };
        let e = Edit {
            old: lines[start..sep].join(&b'\n'),
            new: lines[sep + 1..end].join(&b'\n'),
            drop_line: end == sep + 1,
            scope: if !label.is_empty() && label != b"old" { label.to_vec() } else { Vec::new() },
        };
        if e.old.is_empty() {
            return Err(
                format!("edits: block at line {} has an empty old section — nothing to find", i + 1).into_bytes()
            );
        }
        edits.push(e);
        i = end + 1;
    }
    if edits.is_empty() {
        return Err(b"edits: no <<<<<<< old / ======= / >>>>>>> new blocks found".to_vec());
    }
    Ok(edits)
}

#[derive(Clone, Debug, Default)]
pub struct Hunk {
    pub id: usize,
    pub file: String,
    pub offset: usize,
    pub len: usize,
    pub repl: Vec<u8>,
    pub file_hash: String,
    pub line: usize,
    pub text: Vec<u8>,
    pub close_gap: bool,
}

#[derive(Default)]
pub struct Plan {
    pub hunks: Vec<Hunk>,
    /// Unified diff per changed file (replace_batch), keyed by absolute path.
    pub diffs: HashMap<String, Vec<u8>>,
}

impl Plan {
    /// Applies every hunk (accept all): the hash-guarded splice.
    pub fn apply(&self) -> Result<usize, String> {
        let mut tx = Transaction::new();
        let mut n = 0;
        for h in &self.hunks {
            if h.close_gap {
                tx.add_delete(&h.file, h.offset as u32, (h.offset + h.len) as u32, &h.file_hash);
            } else {
                tx.add(&h.file, h.offset as u32, (h.offset + h.len) as u32, &h.repl, &h.file_hash);
            }
            n += 1;
        }
        if n == 0 {
            return Ok(0);
        }
        tx.commit()?;
        Ok(n)
    }
}

pub struct EditResult {
    pub count: usize,
    pub file: String,
    pub line: usize,
    /// The file's content as this edit saw it (after the batch's earlier edits).
    pub src: Vec<u8>,
}

pub enum BatchErr {
    NoMatch { index: usize, edit: Edit, scope: Vec<u8> },
}

/// Every admitted file as an absolute OS path
/// (filepath.Join(root, rel)), in walk order.
pub fn repo_files(root: &str) -> Vec<String> {
    walk::Walker::new(&crate::bstr::os(root)).collect().into_iter().map(|r| OS.rpath_abs(root, &r)).collect()
}

/// Reads a file; a failure other than a missing file is
/// retried once under the commit lock (Windows refuses an open while a
/// concurrent commit renames over the file).
pub fn read_source(path: &str) -> Result<Vec<u8>, String> {
    match txn::read_file(path) {
        Ok(d) => Ok(d),
        Err((e, true)) => Err(e),
        Err(_) => txn::read_locked(path, |p| txn::read_file(p).map_err(|(e, _)| e)),
    }
}

/// `old` and `new` with CRLF line breaks when `old` spans lines with LF
/// breaks, is not in `data` as is, and `data` has CRLF breaks; else
/// unchanged.
pub fn adapt_eol(data: &[u8], old: &[u8], new: &[u8]) -> (Vec<u8>, Vec<u8>) {
    if !old.contains(&b'\n') || contains(old, b"\r\n") || contains(data, old) || !contains(data, b"\r\n") {
        return (old.to_vec(), new.to_vec());
    }
    let crlf = |b: &[u8]| replace_all(&replace_all(b, b"\r\n", b"\n"), b"\n", b"\r\n");
    (crlf(old), crlf(new))
}

pub fn line_at(data: &[u8], pos: usize) -> usize {
    1 + memchr::memchr_iter(b'\n', &data[..pos]).count()
}

/// The trimmed line holding pos.
pub fn line_text_at(data: &[u8], pos: usize) -> Vec<u8> {
    let start = memchr::memrchr(b'\n', &data[..pos]).map(|i| i + 1).unwrap_or(0);
    let end = match memchr::memchr(b'\n', &data[pos..]) {
        Some(i) => pos + i,
        None => data.len(),
    };
    trim_space(&data[start..end]).to_vec()
}

/// The number of lines; a trailing newline ends the last line.
pub(crate) fn line_count(data: &[u8]) -> usize {
    let n = memchr::memchr_iter(b'\n', data).count();
    n + usize::from(!data.is_empty() && data[data.len() - 1] != b'\n')
}

/// `path` relative to `root`, else the path itself.
pub fn rel_path(path: &str, root: &str) -> String {
    OS.rpath_rel(root, path).unwrap_or_else(|| path.to_string())
}

/// A scope as a slash path relative to the root ("" for the root itself),
/// a symlink scope resolved to its target.
fn norm_scope(root: &str, scope: &str) -> String {
    let mut s = OS.clean(&OS.from_user(scope));
    let abs = if !OS.is_abs(&s) {
        OS.join(&[root, &s])
    } else {
        let a = s.clone();
        if let Some(r) = OS.rpath_rel(root, &s) {
            if !r.starts_with("..") {
                s = r;
            }
        }
        a
    };
    if pathrules::lstat_kind(&abs).is_ok_and(|k| k == pathrules::LKind::Symlink) {
        if let Some(target) = pathrules::eval_symlinks(&abs) {
            let real_root = pathrules::eval_symlinks(root).unwrap_or_else(|| root.to_string());
            if let Some(r) = OS.rpath_rel(&real_root, &target) {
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

/// Scope matching, each scope normalized once per command.
pub struct ScopeCache {
    root: String,
    memo: HashMap<String, String>,
}

impl ScopeCache {
    pub fn new(root: &str) -> Self {
        ScopeCache { root: root.into(), memo: HashMap::new() }
    }

    pub fn in_scope(&mut self, file: &str, scope: &str) -> bool {
        if scope.is_empty() {
            return true;
        }
        if scope.contains(',') {
            return scope.split(',').any(|s| self.in_scope(file, s));
        }
        let root = self.root.clone();
        let scope = self.memo.entry(scope.to_string()).or_insert_with(|| norm_scope(&root, scope)).clone();
        if scope.is_empty() {
            return true;
        }
        let rel = OS.rpath_rel(&root, file).unwrap_or_else(|| file.to_string());
        rel == scope
            || base_slash(&rel) == scope
            || rel.ends_with(&format!("/{scope}"))
            || rel.starts_with(&format!("{scope}/"))
    }
}

/// path.Base (slash paths).
fn base_slash(p: &str) -> &str {
    if p.is_empty() {
        return ".";
    }
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        return "/";
    }
    match t.rfind('/') {
        Some(i) => &t[i + 1..],
        None => t,
    }
}

/// A scope given as bytes, `bstr`-encoded like the walk's paths.
fn scope_str(s: &[u8]) -> String {
    crate::bstr::enc(s)
}

fn edit_scope<'a>(e: &'a Edit, scope: &'a [u8]) -> &'a [u8] {
    if !e.scope.is_empty() {
        &e.scope
    } else {
        scope
    }
}

/// Replaces every occurrence: (out, count, first offset); None when nothing matched.
fn replace_every(data: &[u8], old: &[u8], repl: &[u8], drop_line: bool) -> Option<(Vec<u8>, usize, usize)> {
    let mut out = Vec::new();
    let (mut n, mut first, mut off) = (0usize, usize::MAX, 0usize);
    while let Some(i) = index(&data[off..], old) {
        let pos = off + i;
        let mut end = pos + old.len();
        if first == usize::MAX {
            first = pos;
        }
        out.extend_from_slice(&data[off..pos]);
        out.extend_from_slice(repl);
        if drop_line
            && repl.is_empty()
            && (pos == 0 || data[pos - 1] == b'\n')
            && end < data.len()
            && data[end] == b'\n'
        {
            end += 1;
        }
        off = end;
        n += 1;
    }
    if n == 0 {
        return None;
    }
    out.extend_from_slice(&data[off..]);
    Some((out, n, first))
}

/// The edits in order, in memory, over every file in
/// scope; one whole-file hunk per changed file. All or nothing.
pub fn replace_batch(root: &str, edits: &[Edit], scope: &[u8]) -> Result<(Plan, Vec<EditResult>), BatchErr> {
    struct FileState {
        orig: Vec<u8>,
        cur: Vec<u8>,
        hash: String,
    }
    let mut sc = ScopeCache::new(root);
    let mut files: HashMap<String, FileState> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for path in repo_files(root) {
        let Ok(data) = read_source(&path) else { continue };
        if walk::is_binary(&data) {
            continue;
        }
        for e in edits {
            if !sc.in_scope(&path, &scope_str(edit_scope(e, scope))) {
                continue;
            }
            let (old, _) = adapt_eol(&data, &e.old, b"");
            if !contains(&data, &old) {
                continue;
            }
            let fh = txn::hash_bytes(&data);
            order.push(path.clone());
            files.insert(path.clone(), FileState { cur: data.clone(), orig: data, hash: fh });
            break;
        }
    }
    order.sort_by(|a, b| crate::bstr::cmp(a, b));

    let mut results: Vec<EditResult> = Vec::with_capacity(edits.len());
    for (k, e) in edits.iter().enumerate() {
        let es = edit_scope(e, scope).to_vec();
        let ess = scope_str(&es);
        let mut r = EditResult { count: 0, file: String::new(), line: 0, src: Vec::new() };
        for path in &order {
            if !sc.in_scope(path, &ess) {
                continue;
            }
            let st = files.get_mut(path).unwrap();
            let (old, repl) = adapt_eol(&st.cur, &e.old, &e.new);
            let Some((out, n, first)) = replace_every(&st.cur, &old, &repl, e.drop_line) else { continue };
            if r.count == 0 {
                r.file = path.clone();
                r.line = line_at(&st.cur, first);
                r.src = st.cur.clone();
            }
            r.count += n;
            st.cur = out;
        }
        if r.count == 0 {
            return Err(BatchErr::NoMatch { index: k, edit: e.clone(), scope: es });
        }
        results.push(r);
    }

    let mut pl = Plan::default();
    for path in &order {
        let st = &files[path];
        if st.orig == st.cur {
            continue;
        }
        pl.hunks.push(Hunk {
            id: pl.hunks.len(),
            file: path.clone(),
            offset: 0,
            len: st.orig.len(),
            repl: st.cur.clone(),
            file_hash: st.hash.clone(),
            line: 1,
            ..Default::default()
        });
        pl.diffs.insert(path.clone(), super::diff::unified_diff(&rel_path(path, root), &st.orig, &st.cur));
    }
    Ok((pl, results))
}

/// Every occurrence of old within scope.
pub fn replace(root: &str, old: &[u8], new: &[u8], scope: &[u8]) -> Result<Plan, String> {
    if old.is_empty() {
        return Err("replace: --old must be non-empty".into());
    }
    let scope = scope_str(scope);
    let mut sc = ScopeCache::new(root);
    let mut hunks = Vec::new();
    for path in repo_files(root) {
        if !sc.in_scope(&path, &scope) {
            continue;
        }
        let Ok(data) = read_source(&path) else { continue };
        if walk::is_binary(&data) {
            continue;
        }
        let (ob, nb) = adapt_eol(&data, old, new);
        if !contains(&data, &ob) {
            continue;
        }
        let fh = txn::hash_bytes(&data);
        let mut off = 0;
        while off + ob.len() <= data.len() {
            let Some(i) = index(&data[off..], &ob) else { break };
            let pos = off + i;
            hunks.push(Hunk {
                file: path.clone(),
                offset: pos,
                len: ob.len(),
                repl: nb.clone(),
                file_hash: fh.clone(),
                line: line_at(&data, pos),
                text: line_text_at(&data, pos),
                ..Default::default()
            });
            off = pos + ob.len();
        }
    }
    hunks.sort_by(|a, b| crate::bstr::cmp(&a.file, &b.file).then(a.offset.cmp(&b.offset)));
    for (i, h) in hunks.iter_mut().enumerate() {
        h.id = i;
    }
    Ok(Plan { hunks, diffs: HashMap::new() })
}

/// [start, end) of whole lines lo..hi; None when lo is past the end.
pub(crate) fn range_span(data: &[u8], lo: i64, hi: i64) -> Option<(usize, usize)> {
    let (mut start, mut end): (i64, i64) = (-1, -1);
    if lo == 1 {
        start = 0;
    }
    let mut nl: i64 = 0;
    for i in memchr::memchr_iter(b'\n', data) {
        nl += 1;
        if nl == lo - 1 {
            start = i as i64 + 1;
        }
        if nl == hi {
            end = i as i64 + 1;
        }
    }
    if start == -1 || start as usize >= data.len() {
        return None;
    }
    if end == -1 {
        end = data.len() as i64;
    }
    Some((start as usize, end as usize))
}

/// Drops (intent "drop") or replaces ("replace") lines lo..hi.
pub fn range_edit(file: &str, lo: i64, hi: i64, repl: &[u8], intent: &str) -> Result<Plan, String> {
    if lo < 1 || hi < lo {
        return Err(format!("{intent}: invalid line range {lo}-{hi}"));
    }
    let data = read_source(file)?;
    let Some((start, end)) = range_span(&data, lo, hi) else {
        return Err(format!(
            "{intent}: line range {lo}-{hi} is out of bounds ({} has {} line(s))",
            OS.base(file),
            line_count(&data)
        ));
    };
    let mut repl = repl.to_vec();
    if intent == "replace" && !repl.is_empty() && end > 0 && data[end - 1] == b'\n' && !repl.ends_with(b"\n") {
        repl.push(b'\n');
    }
    let fh = txn::hash_bytes(&data);
    Ok(Plan {
        hunks: vec![Hunk {
            id: 0,
            file: file.to_string(),
            offset: start,
            len: end - start,
            repl,
            file_hash: fh,
            line: lo as usize,
            text: line_text_at(&data, start),
            close_gap: intent == "drop",
        }],
        diffs: HashMap::new(),
    })
}

/// Text spliced in at byte offset off (a zero-length hunk).
pub fn insert(file: &str, off: usize, text: &[u8]) -> Result<Plan, String> {
    let data = read_source(file)?;
    if off > data.len() {
        return Err(format!("insert: offset {off} is outside {} ({} bytes)", OS.base(file), data.len()));
    }
    let fh = txn::hash_bytes(&data);
    Ok(Plan {
        hunks: vec![Hunk {
            id: 0,
            file: file.to_string(),
            offset: off,
            len: 0,
            repl: text.to_vec(),
            file_hash: fh,
            line: line_at(&data, off),
            text: line_text_at(&data, off),
            close_gap: false,
        }],
        diffs: HashMap::new(),
    })
}

/// Readings of `s` with backslash escapes undone: one per subset of the
/// escape kinds present, distinct and unlike `s`; with more than four kinds,
/// only the all-unescaped one.
pub fn unescape_candidates(s: &[u8]) -> Vec<Vec<u8>> {
    let mut kinds: Vec<u8> = Vec::new();
    for &c in b"\"'$`\\nt" {
        if contains(s, &[b'\\', c]) {
            kinds.push(c);
        }
    }
    if kinds.is_empty() || kinds.len() > 4 {
        if kinds.len() > 4 {
            return vec![unescape(s, &kinds)];
        }
        return Vec::new();
    }
    let mut seen: Vec<Vec<u8>> = vec![s.to_vec()];
    let mut out = Vec::new();
    let mut mask: u32 = (1 << kinds.len()) - 1;
    while mask > 0 {
        let sub: Vec<u8> = kinds.iter().enumerate().filter(|(b, _)| mask & (1 << b) != 0).map(|(_, &c)| c).collect();
        let u = unescape(s, &sub);
        if !seen.contains(&u) {
            seen.push(u.clone());
            out.push(u);
        }
        mask -= 1;
    }
    out
}

fn unescape(s: &[u8], kinds: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'\\' && i + 1 < s.len() && kinds.contains(&s[i + 1]) {
            match s[i + 1] {
                b'n' => b.push(b'\n'),
                b't' => b.push(b'\t'),
                c => b.push(c),
            }
            i += 2;
            continue;
        }
        b.push(s[i]);
        i += 1;
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_edits_blocks() {
        let e =
            parse_edits(b"<<<<<<< old\na\n=======\nb\n>>>>>>> new\n\n<<<<<<< x.go\nc\n=======\n>>>>>>> new\n").unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].old.as_slice(), e[0].new.as_slice(), e[0].drop_line), (&b"a"[..], &b"b"[..], false));
        assert_eq!((e[1].scope.as_slice(), e[1].drop_line), (&b"x.go"[..], true));
        assert!(parse_edits(b"junk\n").is_err());
        assert!(parse_edits(b"").is_err());
    }

    #[test]
    fn spans_and_drop_line() {
        assert_eq!(range_span(b"a\nb\nc\n", 2, 2), Some((2, 4)));
        assert_eq!(range_span(b"a\nb\nc", 3, 9), Some((4, 5)));
        assert_eq!(range_span(b"a\n", 2, 2), None);
        assert_eq!(replace_every(b"x\ny\nx\n", b"x", b"", true).unwrap(), (b"y\n".to_vec(), 2, 0));
        assert_eq!(base_slash("a/b/"), "b");
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod cases;
