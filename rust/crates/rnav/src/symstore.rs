//! Port of internal/codeindex/ondemand's OnDemand (ondemand.go) as `orient`
//! and `focus` use it, on the shared index (store/symbols.go,
//! LoadSymbolIndex) and the parsers crate:
//!
//! - `symbols_with_dirty`: the index's symbols (ghosts filtered, files in
//!   the dirty tracker skipped) plus a fresh parse of every dirty file;
//!   SearchSymbols and AllSymbols.
//! - `resolve_symbol`: the name-posting lookup, else `parse_candidate_files`.
//! - `get_symbol`, `get_symbols_by_file`: a live parse of one file (Parse +
//!   resolveReceivers, as parseFile), cached per process.
//!
//! Go keeps paths as bytes; this port keeps them as Strings. A path that is
//! not UTF-8 (in the index, the tracker or a walk) is recorded with
//! `walk::note_non_utf8` and the command hands itself to Go
//! (readcmd::run), so no lossy path ever reaches the output.
//!
//! Where Go iterates a map (parseCandidateFiles's and parseAll's results),
//! its order is random; this port takes files in path order. Only an
//! ambiguity among names found by a live parse in more than one file shows
//! the difference (rust/SPIKE-step2-orient-focus.md).

use crate::gocompat::{decode_rune, go_lower_rune, quote, to_lower, trim_space};
use crate::index;
use crate::walk;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// ondemand.SymbolInfo (Body and ParentIndex are never read by orient/focus).
#[derive(Clone, Debug)]
pub struct SymbolInfo {
    pub typ: &'static str,
    pub name: Vec<u8>,
    pub file: String,
    pub start_line: u32,
    pub end_line: u32,
    pub start_byte: u32,
    pub end_byte: u32,
    pub receiver: Vec<u8>,
}

/// store.SymbolKind.String().
pub fn kind_string(k: u8) -> &'static str {
    match k {
        0 => "function",
        1 => "method",
        2 => "struct",
        3 => "class",
        4 => "interface",
        5 => "type",
        6 => "variable",
        7 => "constant",
        8 => "enum",
        9 => "impl",
        10 => "field",
        11 => "block",
        12 => "declared",
        _ => "unknown",
    }
}

/// A Go error as `err.Error()` prints it.
pub enum Error {
    /// AmbiguousSymbolError (rendered by the caller's ballot).
    Ambiguous {
        name: Vec<u8>,
        candidates: Vec<SymbolInfo>,
    },
    Msg(Vec<u8>),
}

impl Error {
    pub fn text(&self, root: &str) -> Vec<u8> {
        match self {
            Error::Msg(m) => m.clone(),
            Error::Ambiguous { name, candidates } => {
                // AmbiguousSymbolError.Error()
                let parts: Vec<String> = candidates
                    .iter()
                    .map(|c| {
                        let rel = c.file.strip_prefix(&format!("{root}/")).unwrap_or(&c.file);
                        format!("{}:{} ({})", rel, c.start_line, c.typ)
                    })
                    .collect();
                format!(
                    "symbol {} is ambiguous ({} definitions): {} — use [file] <symbol> to disambiguate",
                    quote(name),
                    candidates.len(),
                    parts.join(", ")
                )
                .into_bytes()
            }
        }
    }
}

/// Go's syscall.Errno strings for the errors a read can meet.
pub fn errno_text(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(1) => "operation not permitted".into(),
        Some(2) => "no such file or directory".into(),
        Some(5) => "input/output error".into(),
        Some(13) => "permission denied".into(),
        Some(20) => "not a directory".into(),
        Some(21) => "is a directory".into(),
        Some(36) => "file name too long".into(),
        Some(40) => "too many levels of symbolic links".into(),
        _ => {
            let s = e.to_string();
            match s.find(" (os error") {
                Some(i) => {
                    let mut t = s[..i].to_string();
                    if let Some(c) = t.get(..1) {
                        t.replace_range(..1, &c.to_lowercase());
                    }
                    t
                }
                None => s,
            }
        }
    }
}

/// *PathError text: "<op> <path>: <errno>".
pub fn path_error(op: &str, path: &str, e: &std::io::Error) -> String {
    format!("{op} {path}: {}", errno_text(e))
}

/// os.ReadFile with Go's error text ("open …" when the open fails, "read …"
/// when the read does, e.g. a directory).
pub fn read_file(path: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| path_error("open", path, &e))?;
    let mut v = Vec::new();
    f.read_to_end(&mut v).map_err(|e| path_error("read", path, &e))?;
    Ok(v)
}

// ------------------------------------------------------------- languages

/// strings.ToLower(filepath.Ext(path)), Go's lowering.
fn lower_ext(path: &str) -> Vec<u8> {
    to_lower(crate::signature::path_ext(path).as_bytes())
}

fn lang_of(path: &str) -> Option<(&'static str, bool)> {
    // (langForFile's id, fileScoped)
    let e = lower_ext(path);
    let id = match e.as_slice() {
        b".go" => "go",
        b".py" | b".pyi" => "python",
        b".js" | b".jsx" | b".mjs" | b".cjs" => "javascript",
        b".ts" | b".tsx" | b".mts" | b".cts" => "typescript",
        b".rs" => "rust",
        b".java" => "java",
        b".rb" => "ruby",
        b".c" | b".h" => "c",
        b".cpp" | b".cc" | b".hpp" | b".cxx" | b".hxx" | b".hh" => "cpp",
        b".cs" => "csharp",
        b".kt" | b".kts" => "kotlin",
        b".swift" => "swift",
        b".php" => "php",
        b".scala" | b".sc" => "scala",
        b".lua" => "lua",
        b".zig" => "zig",
        b".yml" | b".yaml" => return Some(("yaml", true)),
        b".erb" => return Some(("erb", true)),
        _ => return None,
    };
    Some((id, false))
}

/// ondemand.Supported.
pub fn supported(path: &str) -> bool {
    matches!(lang_of(path), Some((_, false)))
}

/// ondemand.Parseable.
pub fn parseable(path: &str) -> bool {
    lang_of(path).is_some()
}

/// ondemand.FileScoped.
pub fn file_scoped(path: &str) -> bool {
    matches!(lang_of(path), Some((_, true)))
}

/// langspec.ByPath(file) matched by ID or display name, strings.EqualFold.
pub fn lang_is(file: &str, id: &[u8]) -> bool {
    let e = lower_ext(file);
    let (lid, disp): (&str, &str) = match e.as_slice() {
        b".go" => ("go", "Go"),
        b".js" | b".jsx" | b".mjs" | b".cjs" => ("javascript", "JavaScript"),
        b".ts" | b".tsx" | b".mts" | b".cts" => ("typescript", "TypeScript"),
        b".py" | b".pyi" => ("python", "Python"),
        b".java" => ("java", "Java"),
        b".rs" => ("rust", "Rust"),
        b".rb" => ("ruby", "Ruby"),
        b".c" | b".h" => ("c", "C"),
        b".cpp" | b".cc" | b".cxx" | b".hpp" | b".hxx" | b".hh" => ("cpp", "C++"),
        b".cs" => ("csharp", "C#"),
        b".kt" | b".kts" => ("kotlin", "Kotlin"),
        b".swift" => ("swift", "Swift"),
        b".php" => ("php", "PHP"),
        b".lua" => ("lua", "Lua"),
        b".zig" => ("zig", "Zig"),
        b".scala" | b".sc" => ("scala", "Scala"),
        b".yml" | b".yaml" => ("yaml", "YAML"),
        b".erb" => ("erb", "ERB"),
        _ => return false,
    };
    equal_fold(lid.as_bytes(), id) || equal_fold(disp.as_bytes(), id)
}

/// unicode.SimpleFold orbits, as far as they can be told without Go's
/// tables: two runes fold together when Go's ToLower agrees, or when both
/// upper-case to the same single rune (ſ/s/S, ς/σ/Σ, µ/μ/Μ, ϐ/β, …).
fn fold_eq(a: char, b: char) -> bool {
    if a == b {
        return true;
    }
    // İ lowers to i and ı uppers to I, but neither is in i's orbit.
    if matches!(a, '\u{130}' | '\u{131}') || matches!(b, '\u{130}' | '\u{131}') {
        return false;
    }
    if go_lower_rune(a) == go_lower_rune(b) {
        return true;
    }
    let up = |c: char| {
        let mut u = c.to_uppercase();
        match (u.next(), u.next()) {
            (Some(x), None) => Some(x),
            _ => None,
        }
    };
    matches!((up(a), up(b)), (Some(x), Some(y)) if x == y)
}

/// strings.EqualFold over bytes (an invalid byte is RuneError, which folds
/// only with itself).
pub fn equal_fold(a: &[u8], b: &[u8]) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (ra, wa) = decode_rune(&a[i..]);
        let (rb, wb) = decode_rune(&b[j..]);
        i += wa;
        j += wb;
        let ra = ra.unwrap_or('\u{FFFD}');
        let rb = rb.unwrap_or('\u{FFFD}');
        if ra == rb {
            continue;
        }
        if ra.is_ascii() && rb.is_ascii() {
            if ra.eq_ignore_ascii_case(&rb) {
                continue;
            }
            return false;
        }
        if !fold_eq(ra, rb) {
            return false;
        }
    }
    i == a.len() && j == b.len()
}

// ---------------------------------------------------------- symbol index

struct IdxSym {
    file_id: u32,
    name: (usize, usize),
    kind: u8,
    start_line: u32,
    end_line: u32,
    start_byte: u32,
    end_byte: u32,
}

/// store.LoadSymbolIndex, ghost-filtered as loadSymbolIndexCached.
struct SymIndex {
    data: memmap2::Mmap,
    files: Vec<String>,
    /// filepath.Join(root, files[i]), joined once per file on first use.
    abs: Vec<std::cell::OnceCell<String>>,
    syms: Vec<IdxSym>,
    name_posts: Vec<(u64, u32, u64)>,
    postings: (usize, usize),
}

fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn u64le(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}

/// filepath.Clean (gopath.rs, the build target's flavour).
fn clean(p: &str) -> String {
    crate::gopath::OS.clean(p)
}

impl SymIndex {
    fn load(rnav_dir: &Path) -> Option<SymIndex> {
        // HasSymbolIndex: a valid header with symbols.
        let h = index::read_header(rnav_dir)?;
        if h.num_symbols == 0 {
            return None;
        }
        let f = fs::File::open(rnav_dir.join(index::TRIGRAM_FILE)).ok()?;
        // SAFETY: read-only map of a file rnav replaces only by rename.
        let data = unsafe { memmap2::Mmap::map(&f) }.ok()?;
        let len = data.len() as u64;
        // The header was validated against this file's size by read_header;
        // a file swapped in between is re-checked here.
        let h = index::read_header_bytes(&data)?;
        if h.num_symbols == 0 || h.symbol_off > len || h.posting_off > len || h.file_table_off > h.posting_off {
            return None;
        }
        let ft = &data[h.file_table_off as usize..h.posting_off as usize];
        let mut files = Vec::with_capacity(h.num_files as usize);
        let mut sizes = Vec::with_capacity(h.num_files as usize);
        let mut pos = 0usize;
        for _ in 0..h.num_files {
            if pos + 2 > ft.len() {
                break;
            }
            let pl = u16::from_le_bytes([ft[pos], ft[pos + 1]]) as usize;
            pos += 2;
            if pos + pl + 16 > ft.len() {
                break;
            }
            let p = match std::str::from_utf8(&ft[pos..pos + pl]) {
                Ok(s) => s.to_string(),
                Err(_) => {
                    walk::note_non_utf8();
                    String::from_utf8_lossy(&ft[pos..pos + pl]).into_owned()
                }
            };
            pos += pl;
            sizes.push(u64le(ft, pos + 8) as i64);
            pos += 16;
            files.push(p);
        }
        let tail_off = h.symbol_off as usize;
        let tail = &data[tail_off..];
        let mut syms = Vec::with_capacity((h.num_symbols as usize).min(tail.len() / 23));
        let mut sp = 0usize;
        for _ in 0..h.num_symbols {
            if sp + 6 > tail.len() {
                break;
            }
            let file_id = u32le(tail, sp);
            let nl = u16::from_le_bytes([tail[sp + 4], tail[sp + 5]]) as usize;
            sp += 6;
            if sp + nl + 17 > tail.len() {
                break;
            }
            let o = sp + nl;
            let s = IdxSym {
                file_id,
                name: (tail_off + sp, nl),
                kind: tail[o],
                start_line: u32le(tail, o + 1),
                end_line: u32le(tail, o + 5),
                start_byte: u32le(tail, o + 9),
                end_byte: u32le(tail, o + 13),
            };
            sp += nl + 17;
            // Ghosts: offsets past their file's size (loadSymbolIndexCached).
            if (s.file_id as usize) < files.len() && s.end_byte as i64 <= sizes[s.file_id as usize] {
                syms.push(s);
            }
        }
        let mut name_posts = Vec::new();
        let mut postings = (0, 0);
        if h.name_post_off > 0 && h.num_name_keys > 0 {
            let np_start = h.name_post_off.wrapping_sub(h.symbol_off);
            let table_size = h.num_name_keys as u64 * 20;
            let table_off = (tail.len() as u64).wrapping_sub(table_size);
            if np_start <= table_off {
                postings = (tail_off + np_start as usize, tail_off + table_off as usize);
            }
            let mut npos = table_off;
            for _ in 0..h.num_name_keys {
                if npos.checked_add(20).is_none_or(|e| e > tail.len() as u64) {
                    break;
                }
                let o = npos as usize;
                name_posts.push((u64le(tail, o), u32le(tail, o + 8), u64le(tail, o + 12)));
                npos += 20;
            }
        }
        let abs = (0..files.len()).map(|_| std::cell::OnceCell::new()).collect();
        Some(SymIndex { data, files, abs, syms, name_posts, postings })
    }

    fn name(&self, s: &IdxSym) -> &[u8] {
        &self.data[s.name.0..s.name.0 + s.name.1]
    }

    fn info(&self, s: &IdxSym, root: &str) -> SymbolInfo {
        SymbolInfo {
            typ: kind_string(s.kind),
            name: self.name(s).to_vec(),
            file: self.abs[s.file_id as usize].get_or_init(|| join(root, &self.files[s.file_id as usize])).clone(),
            start_line: s.start_line,
            end_line: s.end_line,
            start_byte: s.start_byte,
            end_byte: s.end_byte,
            receiver: Vec::new(),
        }
    }

    /// QuerySymbolsWithIDs: the posting list of name's hash, names compared
    /// lower-cased. Posting IDs index the ghost-filtered table, as in Go.
    fn query(&self, name: &[u8]) -> Vec<&IdxSym> {
        if self.name_posts.is_empty() {
            return Vec::new();
        }
        let h = index::name_hash(name);
        let (mut lo, mut hi) = (0i64, self.name_posts.len() as i64 - 1);
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let np = self.name_posts[mid as usize];
            if np.0 == h {
                let post = &self.data[self.postings.0..self.postings.1];
                let want = to_lower(name);
                return index::decode_posting(post, np.2, np.1)
                    .into_iter()
                    .filter_map(|id| self.syms.get(id as usize))
                    .filter(|s| to_lower(self.name(s)) == want)
                    .collect();
            }
            if np.0 < h {
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        Vec::new()
    }
}

/// filepath.Join(root, rel) for an absolute root.
pub fn join(root: &str, rel: &str) -> String {
    clean(&format!("{root}/{rel}"))
}

/// staleness.Tracker.Dirty: the dirty list, trimmed, deduplicated, sorted.
fn tracker_dirty(rnav_dir: &Path) -> Vec<String> {
    let Ok(data) = fs::read(rnav_dir.join("trigram.dirty")) else { return Vec::new() };
    let mut set = Vec::new();
    for line in data.split(|&c| c == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let t = trim_space(line);
        if t.is_empty() || t == b"1" {
            continue;
        }
        match std::str::from_utf8(t) {
            Ok(s) => set.push(s.to_string()),
            Err(_) => {
                walk::note_non_utf8();
                set.push(String::from_utf8_lossy(t).into_owned());
            }
        }
    }
    set.sort();
    set.dedup();
    set
}

// ---------------------------------------------------------------- store

type Parsed = Result<Rc<Vec<SymbolInfo>>, String>;

/// ondemand.OnDemand for one command.
pub struct Store {
    /// The normalized root (NormalizeRoot): symbols' File paths hang off it.
    pub root: String,
    pub rnav_dir: PathBuf,
    cache: RefCell<HashMap<String, Parsed>>,
    idx: std::cell::OnceCell<Option<SymIndex>>,
    dirty: std::cell::OnceCell<Vec<String>>,
}

impl Store {
    pub fn new(root: String, rnav_dir: PathBuf) -> Store {
        Store {
            root,
            rnav_dir,
            cache: RefCell::new(HashMap::new()),
            idx: std::cell::OnceCell::new(),
            dirty: std::cell::OnceCell::new(),
        }
    }

    fn idx(&self) -> Option<&SymIndex> {
        self.idx.get_or_init(|| SymIndex::load(&self.rnav_dir)).as_ref()
    }

    fn dirty(&self) -> &[String] {
        self.dirty.get_or_init(|| tracker_dirty(&self.rnav_dir))
    }

    /// o.absPath.
    pub fn abs_path(&self, p: &str) -> String {
        if p.starts_with('/') {
            p.to_string()
        } else {
            join(&self.root, p)
        }
    }

    /// parseFile: Stat, then (Parseable only) read, Parse, resolveReceivers.
    pub fn parse_file(&self, abs: &str) -> Parsed {
        if let Some(p) = self.cache.borrow().get(abs) {
            return p.clone();
        }
        let r = (|| {
            fs::metadata(abs).map_err(|e| path_error("stat", abs, &e))?;
            if !parseable(abs) {
                return Ok(Rc::new(Vec::new()));
            }
            let src = read_file(abs)?;
            let syms = crate::extract::parse_symbols(abs, &src);
            Ok(Rc::new(
                syms.into_iter()
                    .map(|s| SymbolInfo {
                        typ: s.typ,
                        name: s.name,
                        file: abs.to_string(),
                        start_line: s.start_line,
                        end_line: s.end_line,
                        start_byte: s.start_byte,
                        end_byte: s.end_byte,
                        receiver: s.receiver,
                    })
                    .collect(),
            ))
        })();
        self.cache.borrow_mut().insert(abs.to_string(), r.clone());
        r
    }

    /// GetSymbolsByFile.
    pub fn symbols_by_file(&self, file: &str) -> Parsed {
        self.parse_file(&self.abs_path(file))
    }

    /// GetSymbol: definitions over implementations, then the largest span;
    /// symbols without a valid span are skipped.
    pub fn get_symbol(&self, file: &str, name: &[u8]) -> Result<SymbolInfo, Error> {
        let syms = self.parse_file(&self.abs_path(file)).map_err(|e| Error::Msg(e.into_bytes()))?;
        let is_def = |t: &str| matches!(t, "struct" | "class" | "enum" | "type" | "interface" | "variable");
        let span = |s: &SymbolInfo| s.end_line as i64 - s.start_line as i64;
        let mut best: Option<&SymbolInfo> = None;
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
        match best {
            Some(b) => Ok(b.clone()),
            None => Err(Error::Msg(self.not_found_error(name, file))),
        }
    }

    /// symbolNotFoundError.
    fn not_found_error(&self, name: &[u8], file: &str) -> Vec<u8> {
        let q = quote(name);
        let syms = match self.parse_file(&self.abs_path(file)) {
            Ok(s) => s,
            Err(_) => return format!("symbol {q} not found in {file}").into_bytes(),
        };
        if syms.is_empty() {
            return format!("symbol {q} not found in {file} (no symbols found)").into_bytes();
        }
        let lname = to_lower(name);
        let mut best: Option<&[u8]> = None;
        let mut best_extra = name.len() as i64 + 1;
        for s in syms.iter() {
            let al = to_lower(&s.name);
            if contains(&al, &lname) {
                let extra = s.name.len() as i64 - name.len() as i64;
                if best.is_none() || extra < best_extra {
                    best_extra = extra;
                    best = Some(&s.name);
                }
            }
        }
        if best.is_none() {
            let mut best_dist = name.len() + 1;
            for s in syms.iter() {
                let d = levenshtein(&lname, &to_lower(&s.name));
                if d < best_dist {
                    best_dist = d;
                    best = Some(&s.name);
                }
            }
            if best_dist > 3 {
                best = None;
            }
        }
        match best {
            Some(b) if !b.is_empty() => {
                format!("symbol {q} not found in {file} — did you mean {}?", quote(b)).into_bytes()
            }
            _ => format!("symbol {q} not found in {file}").into_bytes(),
        }
    }

    /// symbolsWithDirty: None when there is no symbol index to read.
    fn symbols_with_dirty(&self, m: &dyn Fn(&[u8]) -> bool, limit: usize) -> Option<Vec<SymbolInfo>> {
        let idx = self.idx()?;
        let dirty = self.dirty();
        let dset: HashSet<&str> = dirty.iter().map(String::as_str).collect();
        let mut out = Vec::new();
        let full = |n: usize| limit > 0 && n >= limit;
        // Per file: is it dirty (looked up once per file id).
        let mut file_dirty: Vec<Option<bool>> = vec![None; idx.files.len()];
        for s in &idx.syms {
            if !m(idx.name(s)) {
                continue;
            }
            let fid = s.file_id as usize;
            let d = *file_dirty[fid].get_or_insert_with(|| dset.contains(idx.files[fid].as_str()));
            if d {
                continue;
            }
            out.push(idx.info(s, &self.root));
            if full(out.len()) {
                return Some(out);
            }
        }
        for rel in dirty {
            let Ok(syms) = self.parse_file(&join(&self.root, rel)) else { continue };
            for s in syms.iter() {
                if !m(&s.name) {
                    continue;
                }
                out.push(s.clone());
                if full(out.len()) {
                    return Some(out);
                }
            }
        }
        Some(out)
    }

    /// SearchSymbols(pattern, limit): case-insensitive substring of the name.
    pub fn search_symbols(&self, pattern: &[u8], limit: usize) -> Vec<SymbolInfo> {
        let lp = to_lower(pattern);
        let m = |n: &[u8]| contains(&to_lower(n), &lp);
        if let Some(r) = self.symbols_with_dirty(&m, limit) {
            return r;
        }
        let mut out = Vec::new();
        for (_, syms) in self.parse_candidate_files(pattern) {
            for s in syms.iter() {
                if m(&s.name) {
                    out.push(s.clone());
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// AllSymbols.
    pub fn all_symbols(&self) -> Vec<SymbolInfo> {
        if let Some(r) = self.symbols_with_dirty(&|_| true, 0) {
            return r;
        }
        let mut out = Vec::new();
        for (_, syms) in self.parse_all() {
            out.extend(syms.iter().cloned());
        }
        out
    }

    /// ResolveSymbol.
    pub fn resolve_symbol(&self, name: &[u8]) -> Result<SymbolInfo, Error> {
        if let Some(idx) = self.idx() {
            let entries = idx.query(name);
            if !entries.is_empty() {
                let dset: HashSet<&str> = self.dirty().iter().map(String::as_str).collect();
                let cands: Vec<SymbolInfo> = entries
                    .into_iter()
                    .filter(|e| !dset.contains(idx.files[e.file_id as usize].as_str()))
                    .map(|e| idx.info(e, &self.root))
                    .collect();
                let mut cands = prefer_exact_case(name, cands);
                if cands.len() == 1 {
                    return Ok(cands.pop().unwrap());
                }
                if !cands.is_empty() {
                    return Err(Error::Ambiguous { name: name.to_vec(), candidates: cands });
                }
            }
        }
        let mut cands = Vec::new();
        for (_, syms) in self.parse_candidate_files(name) {
            for s in syms.iter() {
                if equal_fold(&s.name, name) {
                    cands.push(s.clone());
                }
            }
        }
        let mut cands = prefer_exact_case(name, cands);
        match cands.len() {
            0 => {
                let q = quote(name);
                Err(Error::Msg(format!("symbol {q} not found (try: rnav files {q} for text search)").into_bytes()))
            }
            1 => Ok(cands.pop().unwrap()),
            _ => Err(Error::Ambiguous { name: name.to_vec(), candidates: cands }),
        }
    }

    /// parseAll: every Supported file of the walk, parsed (in path order;
    /// Go's map order is random).
    fn parse_all(&self) -> BTreeMap<String, Rc<Vec<SymbolInfo>>> {
        let root = PathBuf::from(&self.root);
        let mut out = BTreeMap::new();
        for rel in walk::Walker::new(&root).collect() {
            let abs = join(&self.root, &rel);
            if !supported(&abs) {
                continue;
            }
            if let Ok(s) = self.parse_file(&abs) {
                out.insert(abs, s);
            }
        }
        out
    }

    /// parseCandidateFiles: files the trigram index says may hold `text`
    /// (content-checked), plus dirty files that do; everything when there
    /// is no index or no trigram to ask with.
    fn parse_candidate_files(&self, text: &[u8]) -> BTreeMap<String, Rc<Vec<SymbolInfo>>> {
        let lower = to_lower(text);
        let mut tris = index::query_trigrams(&lower);
        let indexed = index::index_loads(&self.rnav_dir);
        let mut cand: Vec<String> = Vec::new();
        let add = |tris: &[u32], cand: &mut Vec<String>| {
            if let Some(paths) = index::query(&self.rnav_dir, tris) {
                for rel in paths {
                    let abs = join(&self.root, &rel);
                    if supported(&abs) {
                        cand.push(abs);
                    }
                }
            }
        };
        if indexed && !tris.is_empty() {
            add(&tris, &mut cand);
        }
        if !indexed {
            return self.parse_all();
        }
        if tris.is_empty() && text.len() >= 2 {
            let mut sp = b" ".to_vec();
            sp.extend_from_slice(&lower);
            tris = index::query_trigrams(&sp);
            if !tris.is_empty() {
                add(&tris, &mut cand);
            }
        }
        if tris.is_empty() {
            return self.parse_all();
        }
        let has_text = |p: &str| fs::read(p).is_ok_and(|d| contains(&to_lower(&d), &lower));
        let mut out = BTreeMap::new();
        let handled: HashSet<String> = cand.iter().filter_map(|p| crate::readcmd::rel(&self.root, p)).collect();
        for p in &cand {
            if has_text(p) {
                if let Ok(s) = self.parse_file(p) {
                    out.insert(p.clone(), s);
                }
            }
        }
        for rel in self.dirty() {
            if handled.contains(rel) {
                continue;
            }
            let abs = join(&self.root, rel);
            if supported(&abs) && has_text(&abs) {
                if let Ok(s) = self.parse_file(&abs) {
                    out.insert(abs, s);
                }
            }
        }
        out
    }
}

/// preferExactCase.
fn prefer_exact_case(name: &[u8], cands: Vec<SymbolInfo>) -> Vec<SymbolInfo> {
    if cands.iter().any(|c| c.name == name) {
        return cands.into_iter().filter(|c| c.name == name).collect();
    }
    cands
}

pub fn contains(hay: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || memchr::memmem::find(hay, needle).is_some()
}

/// levenshtein over bytes.
fn levenshtein(a: &[u8], b: &[u8]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![0; b.len() + 1];
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (cur[j - 1] + 1).min(prev[j] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_fold_like_go() {
        assert!(equal_fold(b"struct", "\u{17F}truct".as_bytes()));
        assert!(equal_fold(b"Kotlin", "\u{212A}otlin".as_bytes()));
        assert!(equal_fold(b"C++", b"c++"));
        assert!(!equal_fold(b"c", b"c+"));
        assert!(!equal_fold(b"i", "\u{130}".as_bytes()));
        assert!(equal_fold("\u{3C2}".as_bytes(), "\u{3A3}".as_bytes()));
        assert!(!equal_fold(b"i", "\u{131}".as_bytes()));
        // Go: both bytes are RuneError, which equals itself.
        assert!(equal_fold(b"a\xff", b"a\xfe"));
    }

    #[test]
    fn levenshtein_basic() {
        assert_eq!(levenshtein(b"kitten", b"sitting"), 3);
        assert_eq!(levenshtein(b"", b"ab"), 2);
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_string(12), "declared");
        assert_eq!(kind_string(13), "unknown");
    }
}
