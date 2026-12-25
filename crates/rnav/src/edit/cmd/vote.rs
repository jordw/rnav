//! The voted edits' shared half (docs/design/edits.md): the planners
//! (rename, substring rename, drop --match with its statement extension, the
//! round filter, code-first ordering, the fingerprint, apply under a mask),
//! the plan cache and the ballot helpers (render, mask check, doubtful tail,
//! plan record).
//!
//! The mask rules, the vote (`accepted`) and the fingerprint's preimage are
//! the leanto-generated, proved core (spec/RnavCore/Mask.lean,
//! Fingerprint.lean). Occurrences come from the classifier crate (`refs`)
//! through refscmd.rs's `find` (the walk cache or a walk, narrowed by the
//! index's content filter) or, for substrings, a walk (`find_substring`
//! reads every walked file).
//!
//! TOCTOU: an occurrence's offset comes from the scan's reading of a file;
//! the planner reads the file again (`plan::read_source`), hashes those bytes
//! (the commit's guard) and keeps the occurrence only if that reading still
//! holds the text at the offset (`holds_at`).

use super::*;
use crate::refscmd::{self, Hit};
use refs::Class;
use rnav_core::rnav_core::{self as core, FpHunk, MaskError};
use rnav_core::rt::{Array, Nat};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A planned hunk with the fields a ballot reads.
#[derive(Clone, Debug)]
pub(super) struct VHunk {
    pub id: usize,
    pub file: String,
    pub offset: usize,
    pub len: usize,
    pub repl: Vec<u8>,
    pub file_hash: String,
    pub line: usize,
    pub text: Vec<u8>,
    pub class: &'static str,
    pub suspect: bool,
    pub close_gap: bool,
}

/// A plan for a ballot: the hunks and Total (before round filtering).
pub(super) struct VPlan {
    pub hunks: Vec<VHunk>,
    pub total: usize,
}

fn class_label(c: Class) -> &'static str {
    c.as_str()
}

/// Ballot order of the classes: code, comment, then string.
fn class_rank(label: &str) -> u8 {
    match label {
        "code" => 0,
        "comment" => 1,
        _ => 2,
    }
}

/// Sorts by (class, file, offset), stable.
fn sort_code_first(hunks: &mut [VHunk]) {
    hunks.sort_by(|a, b| {
        class_rank(a.class)
            .cmp(&class_rank(b.class))
            .then_with(|| crate::bstr::cmp(&a.file, &b.file))
            .then(a.offset.cmp(&b.offset))
    });
}

fn number(hunks: &mut [VHunk]) {
    for (i, h) in hunks.iter_mut().enumerate() {
        h.id = i;
    }
}

/// Whether `data` holds `s` at `off`.
fn holds_at(data: &[u8], off: usize, s: &[u8]) -> bool {
    off.checked_add(s.len()).is_some_and(|end| end <= data.len()) && &data[off..off + s.len()] == s
}

/// The line holding [off, off+n) with the occurrence in «».
fn marked_line(data: &[u8], off: usize, n: usize) -> Vec<u8> {
    if off + n > data.len() {
        return Vec::new();
    }
    let ls = memchr::memrchr(b'\n', &data[..off]).map_or(0, |i| i + 1);
    let le = memchr::memchr(b'\n', &data[off + n..]).map_or(data.len(), |i| off + n + i);
    let line = [&data[ls..off], "«".as_bytes(), &data[off..off + n], "»".as_bytes(), &data[off + n..le]].concat();
    trim_space(&line).to_vec()
}

/// One read per file, hashed; a failed read is remembered.
#[derive(Default)]
struct FileCache(HashMap<String, Option<Loaded>>);

/// A file's bytes and their hash.
type Loaded = (Arc<Vec<u8>>, String);

impl FileCache {
    fn load(&mut self, path: &str) -> Option<Loaded> {
        self.0
            .entry(path.to_string())
            .or_insert_with(|| {
                plan::read_source(path).ok().map(|d| {
                    let h = txn::hash_bytes(&d);
                    (Arc::new(d), h)
                })
            })
            .clone()
    }
}

/// A `keep` for refscmd::find: the walked file's path is in `scope`.
fn scope_keep<'a>(root: &'a str, scope: &'a str) -> impl Fn(&str) -> bool + Sync + 'a {
    let sc = Mutex::new(plan::ScopeCache::new(root));
    move |rel: &str| scope.is_empty() || sc.lock().unwrap().in_scope(&OS.join(&[root, &OS.from_slash(rel)]), scope)
}

/// Plans a rename (substring false: the word-bounded occurrences, then the
/// round filter).
pub(super) fn rename(
    root: &str,
    old: &[u8],
    new: &[u8],
    scope: &str,
    round: &str,
    substring: bool,
) -> Result<VPlan, String> {
    if substring {
        return rename_substring(root, old, new, scope);
    }
    // The per-repo rnav dir (made here), then the content-filtered walk.
    let rnav_dir = crate::files::home_rnav_dir(&crate::bstr::os(root));
    root_listable(root)?;
    let keep = scope_keep(root, scope);
    let hits = refscmd::find(root, &rnav_dir, old, &keep);
    let mut fc = FileCache::default();
    let mut hunks = Vec::new();
    for h in hits {
        let Some((data, fh)) = fc.load(&h.abs) else { continue };
        if !holds_at(&data, h.occ.byte, old) {
            continue;
        }
        hunks.push(VHunk {
            id: 0,
            offset: h.occ.byte,
            len: old.len(),
            repl: new.to_vec(),
            file_hash: fh,
            line: h.occ.line,
            text: marked_line(&data, h.occ.byte, old.len()),
            class: class_label(h.occ.class),
            suspect: h.occ.suspect,
            close_gap: false,
            file: h.abs,
        });
    }
    let total = hunks.len();
    let mut hunks = filter_round(hunks, root, round);
    sort_code_first(&mut hunks);
    number(&mut hunks);
    Ok(VPlan { hunks, total })
}

/// The walk's one error: the root itself cannot be listed (os.ReadDir).
fn root_listable(root: &str) -> Result<(), String> {
    match std::fs::read_dir(crate::bstr::os(root)) {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("open {root}: {}", e)),
    }
}

/// Lexical clean of a slash path.
fn clean_slash(s: &str) -> String {
    let abs = s.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in s.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|x| *x != "..") {
                    parts.pop();
                } else if !abs {
                    parts.push("..");
                }
            }
            x => parts.push(x),
        }
    }
    if abs {
        format!("/{}", parts.join("/"))
    } else if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

fn slash_dir(p: &str) -> String {
    let i = p.rfind('/').map_or(0, |i| i + 1);
    clean_slash(&p[..i])
}

fn dir_of(file: &str, root: &str) -> String {
    slash_dir(&OS.rpath_rel(root, file).unwrap_or_else(|| file.to_string()))
}

fn first_seg(dir: &str) -> &str {
    dir.split('/').next().unwrap_or(dir)
}

/// The round filter: tight (the modal dir), wide (its top segment), else all.
fn filter_round(hunks: Vec<VHunk>, root: &str, round: &str) -> Vec<VHunk> {
    if (round != "tight" && round != "wide") || hunks.is_empty() {
        return hunks;
    }
    let dirs: Vec<String> = hunks.iter().map(|h| dir_of(&h.file, root)).collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for d in &dirs {
        *count.entry(d.as_str()).or_default() += 1;
    }
    // The most hunks; the smallest dir among ties.
    let center = count
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.as_bytes().cmp(a.0.as_bytes())))
        .map(|(d, _)| d.to_string())
        .unwrap_or_default();
    let top = first_seg(&center).to_string();
    hunks
        .into_iter()
        .zip(dirs)
        .filter(|(_, d)| if round == "tight" { *d == center } else { first_seg(d) == top })
        .map(|(h, _)| h)
        .collect()
}

/// Upper-case a byte string; invalid UTF-8 becomes U+FFFD.
fn to_upper(s: &[u8]) -> Vec<u8> {
    if s.is_ascii() {
        return s.to_ascii_uppercase();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    let mut buf = [0u8; 4];
    while i < s.len() {
        let (r, w) = decode_rune(&s[i..]);
        i += w;
        match r {
            None => out.extend_from_slice("\u{FFFD}".as_bytes()),
            Some(c) => {
                for uc in c.to_uppercase() {
                    out.extend_from_slice(uc.encode_utf8(&mut buf).as_bytes());
                }
            }
        }
    }
    out
}

/// The case variants: lower, Title (the first *byte* upper-cased, the rest
/// kept) and UPPER, deduplicated by old.
fn case_variants(old: &[u8], new: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let lo = crate::textutil::to_lower(old);
    let ln = crate::textutil::to_lower(new);
    let title = |s: &[u8]| -> Vec<u8> {
        if s.is_empty() {
            return Vec::new();
        }
        [to_upper(&s[..1]), s[1..].to_vec()].concat()
    };
    let cands = [(lo.clone(), ln.clone()), (title(&lo), title(&ln)), (to_upper(old), to_upper(new))];
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for (o, n) in cands {
        if o.is_empty() || out.iter().any(|(x, _)| *x == o) {
            continue;
        }
        out.push((o, n));
    }
    out
}

/// The raw occurrences of each pattern over one walk: every walked file, read
/// unless binary, scanned for raw occurrences, classified; each pattern's
/// hits ordered class, path, line (then byte, the scan's order).
pub(super) fn find_substring(root: &str, pats: &[Vec<u8>]) -> Vec<Vec<Hit>> {
    let root_p = crate::bstr::os(root);
    let rels = crate::walk::Walker::new(&root_p).collect();
    let per_file: Vec<Vec<Vec<Hit>>> = refscmd::par_big(&rels, |rel| {
        let abs = OS.join(&[root, &OS.from_slash(rel)]);
        let mut v: Vec<Vec<Hit>> = pats.iter().map(|_| Vec::new()).collect();
        let Ok(data) = crate::fsx::read(crate::bstr::os(&abs)) else { return v };
        if crate::walk::is_binary(&data) {
            return v;
        }
        let lg = refs::lang_for_base(refscmd::slash_base(rel).as_bytes());
        let data = Arc::new(data);
        for (k, p) in pats.iter().enumerate() {
            for o in refs::scan_file_substring(lg, &data, p) {
                v[k].push(Hit { abs: abs.clone(), rel: rel.clone(), data: data.clone(), occ: o });
            }
        }
        v
    });
    let mut out: Vec<Vec<Hit>> = pats.iter().map(|_| Vec::new()).collect();
    for f in per_file {
        for (k, hs) in f.into_iter().enumerate() {
            out[k].extend(hs);
        }
    }
    for hs in &mut out {
        hs.sort_by(|a, b| {
            a.occ
                .class
                .cmp(&b.occ.class)
                .then_with(|| crate::bstr::cmp(&a.abs, &b.abs))
                .then(a.occ.line.cmp(&b.occ.line))
                .then(a.occ.byte.cmp(&b.occ.byte))
        });
    }
    out
}

/// Plans a substring rename: each case variant's raw occurrences; a position is
/// claimed by the first variant that finds it.
fn rename_substring(root: &str, old: &[u8], new: &[u8], scope: &str) -> Result<VPlan, String> {
    root_listable(root)?;
    let variants = case_variants(old, new);
    let pats: Vec<Vec<u8>> = variants.iter().map(|v| v.0.clone()).collect();
    let found = find_substring(root, &pats);
    let mut sc = plan::ScopeCache::new(root);
    let mut fc = FileCache::default();
    let mut seen: std::collections::HashSet<(String, usize)> = std::collections::HashSet::new();
    let mut hunks = Vec::new();
    for ((vo, vn), hits) in variants.iter().zip(found) {
        for h in hits {
            if !sc.in_scope(&h.abs, scope) {
                continue;
            }
            if !seen.insert((h.abs.clone(), h.occ.byte)) {
                continue;
            }
            let Some((data, fh)) = fc.load(&h.abs) else { continue };
            if !holds_at(&data, h.occ.byte, vo) {
                continue;
            }
            hunks.push(VHunk {
                id: 0,
                offset: h.occ.byte,
                len: vo.len(),
                repl: vn.clone(),
                file_hash: fh,
                line: h.occ.line,
                text: marked_line(&data, h.occ.byte, vo.len()),
                class: class_label(h.occ.class),
                suspect: h.occ.suspect,
                close_gap: false,
                file: h.abs,
            });
        }
    }
    sort_code_first(&mut hunks);
    number(&mut hunks);
    let total = hunks.len();
    Ok(VPlan { hunks, total })
}

// ------------------------------------------------------------- drop --match

/// The most lines a dropped statement extends over.
const MAX_STATEMENT_LINES: usize = 120;

/// A file's line starts: starts[0] = 0, starts[k] = just past the k-th '\n'.
/// `range_span` / `line_at` answer from it in O(log n), with the answers of
/// `plan::range_span` (drop --match asks twice per occurrence).
struct Lines {
    starts: Vec<usize>,
    len: usize,
}

impl Lines {
    fn new(data: &[u8]) -> Self {
        let mut starts = vec![0];
        starts.extend(memchr::memchr_iter(b'\n', data).map(|i| i + 1));
        Lines { starts, len: data.len() }
    }

    fn newlines(&self) -> usize {
        self.starts.len() - 1
    }

    /// The byte span of lines lo..=hi (1-based), None when lo is past the end.
    fn range_span(&self, lo: usize, hi: usize) -> Option<(usize, usize)> {
        let start = if lo == 1 {
            Some(0)
        } else if lo >= 2 && lo - 1 <= self.newlines() {
            Some(self.starts[lo - 1])
        } else {
            None
        };
        let start = start.filter(|&s| s < self.len)?;
        let end = if hi >= 1 && hi <= self.newlines() { self.starts[hi] } else { self.len };
        Some((start, end))
    }

    /// 1 + the newlines before pos.
    fn line_at(&self, pos: usize) -> usize {
        self.starts.partition_point(|&s| s <= pos)
    }
}

/// The last line of the statement opening on line lo.
fn extend_statement(data: &[u8], lines: &Lines, lo: usize) -> usize {
    let Some((start, _)) = lines.range_span(lo, lo) else { return lo };
    let mut s = parsers::lexkit::Scanner::new(&data[start..]);
    let (mut depth, mut top) = (0i64, 0usize);
    while !s.eof() {
        if crate::signature::cfamily_strings(&mut s) {
            continue;
        }
        match s.peek() {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'\n' => {
                if depth <= 0 {
                    return lines.line_at(start + s.pos);
                }
                top += 1;
                if top >= MAX_STATEMENT_LINES {
                    return lo;
                }
            }
            _ => {}
        }
        s.next();
    }
    if depth <= 0 {
        plan::line_count(data)
    } else {
        lo
    }
}

/// Plans a drop --match: each occurrence's statement, overlapping spans
/// merged.
pub(super) fn drop_match(root: &str, m: &[u8], scope: &str) -> Result<VPlan, String> {
    if m.is_empty() {
        return Err("drop: --match must be non-empty".into());
    }
    root_listable(root)?;
    let occ = find_substring(root, &[m.to_vec()]).pop().unwrap_or_default();
    struct Span {
        start: usize,
        end: usize,
        lo: usize,
        hi: usize,
        class: &'static str,
        text: Vec<u8>,
    }
    let mut sc = plan::ScopeCache::new(root);
    let mut by_file: BTreeMap<String, Vec<Span>> = BTreeMap::new();
    let mut contents: HashMap<String, (Vec<u8>, Lines)> = HashMap::new();
    for o in occ {
        if !sc.in_scope(&o.abs, scope) {
            continue;
        }
        if !contents.contains_key(&o.abs) {
            // A failed read is not remembered (it is retried per occurrence).
            let Ok(d) = plan::read_source(&o.abs) else { continue };
            let l = Lines::new(&d);
            contents.insert(o.abs.clone(), (d, l));
        }
        let (data, lines) = &contents[&o.abs];
        let lo = o.occ.line;
        let hi = extend_statement(data, lines, lo);
        let Some((start, end)) = lines.range_span(lo, hi) else { continue };
        if !holds_at(data, o.occ.byte, m) {
            continue;
        }
        by_file.entry(o.abs).or_default().push(Span {
            start,
            end,
            lo,
            hi,
            class: class_label(o.occ.class),
            text: o.occ.text,
        });
    }
    let mut hunks = Vec::new();
    for (path, mut spans) in by_file {
        // Equal starts are one line's occurrences: identical spans but for
        // the class, and the merge keeps the best class, so any sort by
        // start (stable or not) merges to the same regions.
        spans.sort_by_key(|s| s.start);
        let mut merged: Vec<Span> = Vec::new();
        for sp in spans {
            if let Some(last) = merged.last_mut() {
                if sp.start < last.end {
                    if sp.end > last.end {
                        last.end = sp.end;
                        last.hi = sp.hi;
                    }
                    if class_rank(sp.class) < class_rank(last.class) {
                        last.class = sp.class;
                    }
                    continue;
                }
            }
            merged.push(sp);
        }
        let fh = txn::hash_bytes(&contents[&path].0);
        for sp in merged {
            let text = if sp.hi > sp.lo {
                [sp.text.as_slice(), format!(" … (+{} lines)", sp.hi - sp.lo).as_bytes()].concat()
            } else {
                sp.text
            };
            hunks.push(VHunk {
                id: 0,
                file: path.clone(),
                offset: sp.start,
                len: sp.end - sp.start,
                repl: Vec::new(),
                file_hash: fh.clone(),
                line: sp.lo,
                text,
                class: sp.class,
                suspect: false,
                close_gap: true,
            });
        }
    }
    sort_code_first(&mut hunks);
    number(&mut hunks);
    let total = hunks.len();
    Ok(VPlan { hunks, total })
}

// ------------------------------------------------- fingerprint, mask, apply

impl VPlan {
    /// Bind the generated hunk encoding to the source snapshots in ballot order.
    pub fn fingerprint(&self) -> String {
        if self.hunks.is_empty() {
            return String::new();
        }
        let fp: Vec<FpHunk> = self
            .hunks
            .iter()
            .map(|h| FpHunk {
                file: Array::from(crate::bstr::dec(&h.file).into_owned()),
                offset: Nat::from(h.offset as u64),
                len: Nat::from(h.len as u64),
                repl: Array::from(h.repl.clone()),
            })
            .collect();
        let pre = core::preimage(&Array::from(fp));
        use sha2::Digest;
        let mut digest = sha2::Sha256::new();
        digest.update(b"rnav-ballot-v2\0");
        digest.update(&*pre);
        for h in &self.hunks {
            digest.update(h.file_hash.as_bytes());
        }
        txn::hex(&digest.finalize())
    }

    /// Applies the hunks the mask accepts through the hash-guarded
    /// transaction.
    pub fn apply(&self, mask: &[u8]) -> Result<usize, String> {
        let m = Array::from(mask.to_vec());
        let mut tx = txn::Transaction::new();
        let mut n = 0;
        for h in &self.hunks {
            if !core::accepted(&m, &Nat::from(h.id as u64)) {
                continue;
            }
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

    pub fn files(&self) -> Vec<String> {
        self.hunks.iter().map(|h| h.file.clone()).collect()
    }

    /// The current bytes of each file the plan touches.
    pub fn snapshot(&self) -> Snapshot {
        let mut m = Snapshot::new();
        for h in &self.hunks {
            if m.contains_key(&h.file) {
                continue;
            }
            if let Ok(d) = crate::fsx::read(crate::bstr::os(&h.file)) {
                m.insert(h.file.clone(), d);
            }
        }
        m
    }
}

/// strconv.QuoteRune (%q of a rune).
fn quote_rune(c: char) -> String {
    match c {
        '\'' => "'\\''".into(),
        '"' => "'\"'".into(),
        _ => {
            let mut b = [0u8; 4];
            let q = quote(c.encode_utf8(&mut b).as_bytes());
            format!("'{}'", &q[1..q.len() - 1])
        }
    }
}

/// "" when the mask may be applied (`check_mask`, the generated rules), else
/// why not.
fn mask_problem(mask: &[u8], pl: &VPlan) -> Option<String> {
    let classes: Vec<String> = pl.hunks.iter().map(|h| h.class.to_string()).collect();
    let res = core::check_mask(&Array::from(mask.to_vec()), &Array::from(classes))?;
    Some(match res {
        MaskError::BadChar { pos } => {
            let i = pos.to_usize().unwrap_or(0);
            let c = decode_rune(&mask[i..]).0.unwrap_or('\u{FFFD}');
            format!(
                "mask {} has {} at position {i} — a mask is one of 0, 1 or ? per candidate. Nothing applied.",
                quote(mask),
                quote_rune(c)
            )
        }
        MaskError::TooLong { votes, cands } => format!(
            "mask has {votes} votes but the ballot has {cands} candidates — it was voted on a different ballot. Nothing applied; re-run plan and re-vote."
        ),
        MaskError::ShortOfCode { votes, n_code } => format!(
            "mask has {votes} votes but there are {n_code} code candidates — vote every code candidate (0 to skip one); only the comment/string tail may be left off. Nothing applied."
        ),
    })
}

/// Returns `Err(Exit(2))` on a refused mask.
pub(super) fn check_mask(ctx: &mut Ctx, cmd: &str, mask: &[u8], pl: &VPlan) -> R<()> {
    if let Some(msg) = mask_problem(mask, pl) {
        eout!(ctx, "rnav {cmd}: {msg}\n");
        return Err(Exit(2));
    }
    Ok(())
}

// ------------------------------------------------------------------ ballot

/// Prints the ballot: code candidates, then the comment/string tail.
pub(super) fn render_ballot(ctx: &mut Ctx, pl: &VPlan, root: &str) {
    let mut tw = TabWriter::new();
    let mut tail = false;
    for h in &pl.hunks {
        if h.class != "code" && !tail {
            ctx.out(&std::mem::replace(&mut tw, TabWriter::new()).finish());
            ctx.out("— comment/string occurrences (usually skip; vote 1 only for a real code site the classifier mistagged, or a string that's dynamic dispatch):\n".as_bytes());
            tail = true;
        }
        let file = rel_path(&h.file, root);
        let head = crate::bstr::dec(&format!("[{}] {file}:{}\t", h.id, h.line)).into_owned();
        if h.class == "code" {
            tw.write(&[head.as_slice(), &h.text, b"\n"].concat());
        } else {
            tw.write(&[head.as_slice(), h.class.as_bytes(), b"\t", &h.text, b"\n"].concat());
        }
    }
    ctx.out(&tw.finish());
}

/// The comment/string hunks the classifier may have got wrong.
pub(super) fn doubtful_tail(pl: &VPlan) -> Vec<&VHunk> {
    let mut last_code: HashMap<(&str, usize), usize> = HashMap::new();
    for h in &pl.hunks {
        if h.class == "code" {
            let e = last_code.entry((h.file.as_str(), h.line)).or_insert(h.offset);
            if h.offset > *e {
                *e = h.offset;
            }
        }
    }
    pl.hunks
        .iter()
        .filter(|h| {
            if h.class == "code" {
                return false;
            }
            if h.suspect {
                return true;
            }
            match last_code.get(&(h.file.as_str(), h.line)) {
                Some(&off) => !(h.class == "comment" && h.offset > off),
                None => false,
            }
        })
        .collect()
}

/// The doubtful hunks' count and ids (at most 8), for the ballot's note.
pub(super) fn doubt_summary(doubt: &[&VHunk]) -> String {
    let mut ids = Vec::new();
    for (i, h) in doubt.iter().enumerate() {
        if i == 8 {
            ids.push("…".to_string());
            break;
        }
        ids.push(format!("[{}]", h.id));
    }
    let noun = if doubt.len() > 1 { "occurrences" } else { "occurrence" };
    format!("{} comment/string {noun}, {},", doubt.len(), ids.join(" "))
}

/// Why the doubtful hunks are doubtful.
pub(super) fn doubt_reason(doubt: &[&VHunk]) -> &'static str {
    let open = doubt.iter().any(|h| h.suspect);
    let shared = doubt.iter().any(|h| !h.suspect);
    match (open, shared) {
        (true, true) => "on a line that also has a code occurrence, or inside a string/comment that never closes",
        (true, false) => "inside a string/comment that never closes",
        _ => "on a line that also has a code occurrence",
    }
}

// -------------------------------------------------------------- plan cache

/// How long a recorded plan stays fresh.
const TTL: std::time::Duration = std::time::Duration::from_secs(3600);

/// The plan cache key: a hash of the plan's inputs.
pub(super) fn key(kind: &str, old: &[u8], new: &[u8], scope: &str, round: &str, substring: bool) -> String {
    let mut b = Vec::new();
    for f in [kind.as_bytes(), old, new, &crate::bstr::dec(scope), round.as_bytes()] {
        b.extend_from_slice(f);
        b.push(0);
    }
    if substring {
        b.push(b'S');
    }
    use sha2::Digest;
    txn::hex(&sha2::Sha256::digest(&b))[..16].to_string()
}

/// The per-repo rnav dir as a path string (it makes the dir).
pub(super) fn rnav_dir(root: &str) -> String {
    pathrules::path_string(&crate::files::home_rnav_dir(&crate::bstr::os(root)))
}

fn plans_dir(dir: &str) -> String {
    OS.join(&[dir, "plans"])
}

fn expired(md: &fs::Metadata) -> bool {
    md.modified().ok().and_then(|t| std::time::SystemTime::now().duration_since(t).ok()).is_some_and(|d| d > TTL)
}

/// Records a fingerprint (an atomic write, then the sweep).
fn cache_write(dir: &str, key: &str, fp: &str) -> Result<(), String> {
    let r = txn::write_file(&OS.join(&[&plans_dir(dir), key]), fp.as_bytes());
    sweep(dir);
    r
}

/// Looks up a recorded fingerprint; an expired entry is removed.
pub(super) fn lookup(dir: &str, key: &str) -> Option<String> {
    let p = OS.join(&[&plans_dir(dir), key]);
    let md = fs::metadata(&p).ok()?;
    if expired(&md) {
        let _ = fs::remove_file(&p);
        return None;
    }
    let d = crate::fsx::read(crate::bstr::os(&p)).ok()?;
    Some(String::from_utf8_lossy(trim_space(&d)).into_owned())
}

/// Removes a recorded fingerprint.
pub(super) fn consume(dir: &str, key: &str) {
    let _ = fs::remove_file(&OS.join(&[&plans_dir(dir), key]));
}

/// Removes entries older than the TTL.
fn sweep(dir: &str) {
    let pd = plans_dir(dir);
    let Ok(rd) = std::fs::read_dir(crate::bstr::os(&pd)) else { return };
    for e in rd.flatten() {
        let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
        if md.is_dir() {
            continue;
        }
        if expired(&md) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Caches the ballot's fingerprint; say so if it can't be.
pub(super) fn record_plan(ctx: &mut Ctx, root: &str, key: &str, pl: &VPlan) {
    let fp = pl.fingerprint();
    if fp.is_empty() {
        return;
    }
    let dir = rnav_dir(root);
    if let Err(e) = cache_write(&dir, key, &fp) {
        eout!(ctx, "warning: couldn't record this plan in {dir} ({e}): a partial-vote commit won't find it and will say \"no fresh plan\". Make that dir writable or set RNAV_HOME to one that is (or commit with --force to skip the freshness check).\n");
    }
}

/// The plan-cache check before a partial vote is applied. `what` names the
/// intent ("rename", "drop"), `replan` the plan command to re-run.
pub(super) fn require_fresh(ctx: &mut Ctx, dir: &str, key: &str, pl: &VPlan, what: &str, replan: &str) -> R<()> {
    match lookup(dir, key) {
        None => {
            eout!(ctx, "rnav commit: no fresh plan for this {what} — a partial vote needs a matching plan. Run `{replan}` and re-vote (or --force to skip the freshness check).\n");
            Err(Exit(1))
        }
        Some(want) if want != pl.fingerprint() => {
            eout!(ctx, "rnav commit: stale plan — the tree changed since you planned, so the ballot is no longer the one you voted on. Nothing applied. Re-run `{replan}` and re-vote.\n");
            Err(Exit(1))
        }
        _ => Ok(()),
    }
}

/// `apply` under the commit's write guard; returns `Err(Exit(1))` on a failed splice.
pub(super) fn apply_or_err(ctx: &mut Ctx, pl: &VPlan, mask: &[u8]) -> R<usize> {
    match pl.apply(mask) {
        Ok(n) => Ok(n),
        Err(e) => {
            eout!(ctx, "rnav commit: splice failed (repo moved under the plan? re-plan): {e}\n");
            Err(Exit(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_match_go_range_span() {
        let datas: [&[u8]; 7] = [b"", b"a", b"a\n", b"a\nb", b"a\nb\n", b"\n\n\n", b"x\r\ny\r\n\r\nz"];
        for d in datas {
            let l = Lines::new(d);
            for lo in 0..7i64 {
                for hi in 0..7i64 {
                    let want = plan::range_span(d, lo, hi);
                    if lo >= 1 && hi >= 1 {
                        assert_eq!(l.range_span(lo as usize, hi as usize), want, "{d:?} {lo} {hi}");
                    }
                }
            }
            for p in 0..=d.len() {
                assert_eq!(l.line_at(p), plan::line_at(d, p));
            }
        }
    }

    #[test]
    fn case_variants_like_go() {
        let v = case_variants(b"rnav", b"nav");
        assert_eq!(
            v,
            vec![
                (b"rnav".to_vec(), b"nav".to_vec()),
                (b"Rnav".to_vec(), b"Nav".to_vec()),
                (b"RNAV".to_vec(), b"NAV".to_vec())
            ]
        );
        // Title cases the first byte only: a multi-byte first rune becomes U+FFFD.
        let v = case_variants("émile".as_bytes(), b"x");
        assert_eq!(v[1].0, ["\u{FFFD}".as_bytes(), &"émile".as_bytes()[1..]].concat());
        assert_eq!(v[2].0, "ÉMILE".as_bytes());
    }

    #[test]
    fn key_and_quote_rune() {
        assert_eq!(key("rename", b"a", b"bc", "", "", false).len(), 16);
        assert_ne!(key("rename", b"a", b"bc", "", "", false), key("rename", b"ab", b"c", "", "", false));
        assert_eq!(quote_rune('x'), "'x'");
        assert_eq!(quote_rune('\''), "'\\''");
        assert_eq!(quote_rune('"'), "'\"'");
        assert_eq!(quote_rune('\t'), "'\\t'");
        assert_eq!(quote_rune('\u{FFFD}'), "'\u{FFFD}'");
    }
}
