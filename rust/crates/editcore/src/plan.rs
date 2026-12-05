//! Port of the replace half of internal/plan: ParseEdits and ReplaceBatch
//! (batch.go), Replace, AdaptEOL, inScope/normScope, Apply (plan.go).

use crate::gostr::{self, contains, index, quote, trim_space};
use crate::txn::{self, Transaction};
use crate::walk;
use std::collections::HashMap;
use std::fs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub old: Vec<u8>,
    pub new: Vec<u8>,
    pub scope: String,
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

/// plan.ParseEdits. Errors are the Go error strings.
pub fn parse_edits(s: &[u8]) -> Result<Vec<Edit>, Vec<u8>> {
    let norm = gostr::replace_all(s, b"\r\n", b"\n");
    let lines: Vec<&[u8]> = norm.split(|&c| c == b'\n').collect();
    let mut edits = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let Some(label) = is_mark(line, MARK_OLD) else {
            if !trim_space(line).is_empty() {
                let mut m = format!("edits: line {}: text outside a <<<<<<< … >>>>>>> block: ", i + 1).into_bytes();
                m.extend(quote(&excerpt_line(line)));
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
            scope: if !label.is_empty() && label != b"old" {
                String::from_utf8_lossy(label).into_owned()
            } else {
                String::new()
            },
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
    pub diffs: HashMap<String, Vec<u8>>,
}

impl Plan {
    /// Plan.Apply with the empty mask (accept all).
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
}

pub enum BatchErr {
    NoMatch { index: usize, edit: Edit, scope: String },
    Other(String),
}

/// walk.IsBinary.
pub fn is_binary(data: &[u8]) -> bool {
    let d = if data.len() > 8000 { &data[..8000] } else { data };
    d.contains(&0)
}

/// codeindex.RepoFiles: every admitted file, absolute (root joined).
pub fn repo_files(root: &str) -> Vec<String> {
    let w = walk::Walker::new(std::path::Path::new(root), true);
    w.repo_files(walk::num_cpu()).into_iter().map(|r| gostr::join(&[root, &r])).collect()
}

/// plan.AdaptEOL.
pub fn adapt_eol(data: &[u8], old: &[u8], new: &[u8]) -> (Vec<u8>, Vec<u8>) {
    if !old.contains(&b'\n') || contains(old, b"\r\n") || contains(data, old) || !contains(data, b"\r\n") {
        return (old.to_vec(), new.to_vec());
    }
    let crlf = |b: &[u8]| gostr::replace_all(&gostr::replace_all(b, b"\r\n", b"\n"), b"\n", b"\r\n");
    (crlf(old), crlf(new))
}

pub fn line_at(data: &[u8], pos: usize) -> usize {
    1 + memchr::memchr_iter(b'\n', &data[..pos]).count()
}

fn line_text_at(data: &[u8], pos: usize) -> Vec<u8> {
    let start = data[..pos].iter().rposition(|&c| c == b'\n').map(|i| i + 1).unwrap_or(0);
    let end = match data[pos..].iter().position(|&c| c == b'\n') {
        Some(i) => pos + i,
        None => data.len(),
    };
    trim_space(&data[start..end]).to_vec()
}

/// plan.relTo / dispatch.relPath.
pub fn rel_path(path: &str, root: &str) -> String {
    gostr::rel(root, path).unwrap_or_else(|| path.to_string())
}

/// plan.normScope (memoised in Go; pure enough to recompute).
fn norm_scope(root: &str, scope: &str) -> String {
    let mut s = gostr::clean(scope);
    let abs;
    if !gostr::is_abs(&s) {
        abs = gostr::join(&[root, &s]);
    } else {
        abs = s.clone();
        if let Some(r) = gostr::rel(root, &s) {
            if !r.starts_with("..") {
                s = r;
            }
        }
    }
    if let Ok(md) = fs::symlink_metadata(&abs) {
        if md.file_type().is_symlink() {
            if let Ok(target) = fs::canonicalize(&abs) {
                let target = target.to_string_lossy().into_owned();
                let real_root = fs::canonicalize(root)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| root.to_string());
                if let Some(r) = gostr::rel(&real_root, &target) {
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

pub struct ScopeCache {
    root: String,
    memo: HashMap<String, String>,
}

impl ScopeCache {
    pub fn new(root: &str) -> Self {
        ScopeCache { root: root.into(), memo: HashMap::new() }
    }

    /// plan.inScope.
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
        let rel = gostr::rel(&root, file).unwrap_or_else(|| file.to_string());
        rel == scope
            || gostr::base(&rel) == scope
            || rel.ends_with(&format!("/{scope}"))
            || rel.starts_with(&format!("{scope}/"))
    }
}

fn edit_scope<'a>(e: &'a Edit, scope: &'a str) -> &'a str {
    if !e.scope.is_empty() {
        &e.scope
    } else {
        scope
    }
}

/// batch.go replaceAll: (out, count, first offset).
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

/// plan.ReplaceBatch. Results carry each edit's first file, line and the
/// content it was counted in.
pub fn replace_batch(root: &str, edits: &[Edit], scope: &str) -> Result<(Plan, Vec<EditResult>), BatchErr> {
    struct FileState {
        orig: Vec<u8>,
        cur: Vec<u8>,
        hash: String,
    }
    let mut sc = ScopeCache::new(root);
    let mut files: HashMap<String, FileState> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for path in repo_files(root) {
        let Ok(data) = fs::read(&path) else { continue };
        if is_binary(&data) {
            continue;
        }
        for e in edits {
            if !sc.in_scope(&path, edit_scope(e, scope)) {
                continue;
            }
            let (old, _) = adapt_eol(&data, &e.old, b"");
            if !contains(&data, &old) {
                continue;
            }
            let fh = txn::hash_bytes(&data); // the bytes the plan is built from
            order.push(path.clone());
            files.insert(path.clone(), FileState { cur: data.clone(), orig: data, hash: fh });
            break;
        }
    }
    order.sort();

    let mut results: Vec<EditResult> = Vec::with_capacity(edits.len());
    for (k, e) in edits.iter().enumerate() {
        let es = edit_scope(e, scope).to_string();
        let mut r = EditResult { count: 0, file: String::new(), line: 0 };
        for path in &order {
            if !sc.in_scope(path, &es) {
                continue;
            }
            let fs_ = files.get_mut(path).unwrap();
            let (old, repl) = adapt_eol(&fs_.cur, &e.old, &e.new);
            let Some((out, n, first)) = replace_every(&fs_.cur, &old, &repl, e.drop_line) else { continue };
            if r.count == 0 {
                r.file = path.clone();
                r.line = line_at(&fs_.cur, first);
            }
            r.count += n;
            fs_.cur = out;
        }
        if r.count == 0 {
            return Err(BatchErr::NoMatch { index: k, edit: e.clone(), scope: es });
        }
        results.push(r);
    }

    let mut pl = Plan::default();
    for path in &order {
        let fs_ = files.get(path).unwrap();
        if fs_.orig == fs_.cur {
            continue;
        }
        pl.hunks.push(Hunk {
            id: pl.hunks.len(),
            file: path.clone(),
            offset: 0,
            len: fs_.orig.len(),
            repl: fs_.cur.clone(),
            file_hash: fs_.hash.clone(),
            line: 1,
            ..Default::default()
        });
        pl.diffs.insert(path.clone(), crate::diff::unified_diff(&rel_path(path, root), &fs_.orig, &fs_.cur));
    }
    Ok((pl, results))
}

/// plan.Replace (the --old/--new literal form).
pub fn replace(root: &str, old: &[u8], new: &[u8], scope: &str) -> Result<Plan, String> {
    if old.is_empty() {
        return Err("replace: --old must be non-empty".into());
    }
    let mut sc = ScopeCache::new(root);
    let mut hunks = Vec::new();
    for path in repo_files(root) {
        if !sc.in_scope(&path, scope) {
            continue;
        }
        let Ok(data) = fs::read(&path) else { continue };
        if is_binary(&data) {
            continue;
        }
        let (ob, nb) = adapt_eol(&data, old, new);
        if !contains(&data, &ob) {
            continue;
        }
        let fh = txn::hash_bytes(&data); // the bytes the plan is built from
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
    hunks.sort_by(|a, b| a.file.cmp(&b.file).then(a.offset.cmp(&b.offset)));
    for (i, h) in hunks.iter_mut().enumerate() {
        h.id = i;
    }
    Ok(Plan { hunks, diffs: HashMap::new() })
}

/// plan.UnescapeCandidates.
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
