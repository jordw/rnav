//! Port of internal/codeindex/store (trigram half) + staleness + the
//! EnsureFreshTrigram facade: rnav's on-disk trigram index, **in Go's exact
//! format v3**.
//!
//! One shared index (rust/README.md, "One index"): Go and Rust use the same
//! index dir, the same `extractor-version` stamp (Go's `indexStamp()`), the
//! same trust rule (stamp matches and `HasCompleteSymbols`, i.e. the header's
//! FlagSymbolsComplete)
//! and the same lock files. The index holds every file's symbols, and this
//! build's symbol extractor does not yet cover all of Go's languages, so
//! Rust only *reads* the shared index: whenever it would have to write (a
//! full build, or a tick past the read-only Staleness fast path) it runs
//! `rnav-go __ensure-index`, which does exactly what the Go command would
//! have done at that point, under Go's locks. When the Rust extractor matches
//! Go's for every language, `NATIVE_WRITER` flips and the writer below (today
//! trigram-only, as checked by scripts/rsdiff-index) gains the symbol half.

use crate::extract::{Sym, PARSE_STACK, PATCH_STACK};
use crate::trigram::extract_trigrams;
use crate::walk::{self, IgnoreFilter, Walker};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const TRIGRAM_FILE: &str = "trigram.idx";
const MAGIC: &[u8; 8] = b"RNAVTRI\0";
const CURRENT_VERSION: u32 = 4;
const V2_HEADER: usize = 44;
const HEADER: usize = 72;
/// Go's store.FlagSymbolsComplete: the symbol table covers every file (the
/// extractor ran over all of them), even when it is empty. Never set by this
/// trigram-only writer, as by Go's extractor-less builds.
pub const FLAG_SYMBOLS_COMPLETE: u32 = 1;
/// Go's codeindex.ExtractorVersion: the symbol extractors that filled an
/// index. Shared, not Rust's own: a Rust-written index must be one Go trusts
/// (tests::stamp_matches_go checks it against the Go source).
pub const EXTRACTOR_VERSION: &str = "3";
/// Go's indexStamp(): "format <store.FormatVersion> extractor <ExtractorVersion>\n".
pub fn index_stamp() -> String {
    format!("format {CURRENT_VERSION} extractor {EXTRACTOR_VERSION}\n")
}
const STAMP_FILE: &str = "extractor-version";
/// Whether this binary writes the shared index itself (full builds, ticks,
/// patches, symbols included, byte-identical to Go: scripts/rsdiff-index).
/// Off, every write goes through `rnav-go __ensure-index`.
const NATIVE_WRITER: bool = true;
/// Go's store.TickLockFile: every index writer holds it (try-lock for a
/// tick, blocking for a full build).
pub const TICK_LOCK_FILE: &str = ".tick.lock";
const WALK_STAMP_FILE: &str = ".walk.stamp";
const WALK_STAMP_MAGIC: &str = "rnav-walk 1 ";
const WALK_TTL: Duration = Duration::from_secs(3);
const DIR_MTIME_SLACK: i64 = 2_000_000_000;
const DEFER_PATCH_MIN_BYTES: u64 = 32 << 20;
const DEFER_PATCH_MAX_FILES: usize = 256;

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: String,
    pub mtime: i64,
    pub size: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub num_files: u32,
    pub num_trigrams: u32,
    pub git_mtime: i64,
    pub file_table_off: u64,
    pub posting_off: u64,
    pub num_symbols: u32,
    pub symbol_off: u64,
    pub name_post_off: u64,
    pub num_name_keys: u32,
    pub flags: u32,
}

fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn u64le(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}

pub fn mtime_nanos(md: &fs::Metadata) -> i64 {
    md.mtime() * 1_000_000_000 + md.mtime_nsec()
}

/// ReadHeaderBytes + validateHeaderLayout.
pub fn read_header_bytes(data: &[u8]) -> Option<Header> {
    if data.len() < V2_HEADER || &data[..8] != MAGIC || u32le(data, 8) != CURRENT_VERSION {
        return None;
    }
    let mut h = Header {
        num_files: u32le(data, 12),
        num_trigrams: u32le(data, 16),
        git_mtime: u64le(data, 20) as i64,
        file_table_off: u64le(data, 28),
        posting_off: u64le(data, 36),
        num_symbols: 0,
        symbol_off: 0,
        name_post_off: 0,
        num_name_keys: 0,
        flags: 0,
    };
    if data.len() >= HEADER {
        h.num_symbols = u32le(data, 44);
        h.symbol_off = u64le(data, 48);
        h.name_post_off = u64le(data, 56);
        h.num_name_keys = u32le(data, 64);
        h.flags = u32le(data, 68);
    }
    validate(&h, data.len() as u64).then_some(h)
}

fn validate(h: &Header, size: u64) -> bool {
    if size < V2_HEADER as u64 {
        return false;
    }
    if h.file_table_off < V2_HEADER as u64 || h.file_table_off > size {
        return false;
    }
    if h.posting_off < h.file_table_off || h.posting_off > size {
        return false;
    }
    let end = if h.num_symbols > 0 { h.symbol_off } else { size };
    if end < h.posting_off || end > size {
        return false;
    }
    if h.num_trigrams as u64 > (end - h.posting_off) / 16 {
        return false;
    }
    if h.num_symbols > 0 && h.name_post_off > 0 && h.num_name_keys > 0 {
        if h.name_post_off < h.symbol_off || h.name_post_off > size {
            return false;
        }
        if h.num_name_keys as u64 > (size - h.name_post_off) / 20 {
            return false;
        }
    }
    true
}

/// ReadHeader: reads just the header (with a stat for validation).
pub fn read_header(rnav_dir: &Path) -> Option<Header> {
    let mut f = fs::File::open(rnav_dir.join(TRIGRAM_FILE)).ok()?;
    let size = f.metadata().ok()?.len();
    let mut buf = [0u8; HEADER];
    let mut n = 0;
    while n < HEADER {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    if n < V2_HEADER || &buf[..8] != MAGIC || u32le(&buf, 8) != CURRENT_VERSION {
        return None;
    }
    let mut h = Header {
        num_files: u32le(&buf, 12),
        num_trigrams: u32le(&buf, 16),
        git_mtime: u64le(&buf, 20) as i64,
        file_table_off: u64le(&buf, 28),
        posting_off: u64le(&buf, 36),
        num_symbols: 0,
        symbol_off: 0,
        name_post_off: 0,
        num_name_keys: 0,
        flags: 0,
    };
    if n >= HEADER {
        h.num_symbols = u32le(&buf, 44);
        h.symbol_off = u64le(&buf, 48);
        h.name_post_off = u64le(&buf, 56);
        h.num_name_keys = u32le(&buf, 64);
        h.flags = u32le(&buf, 68);
    }
    validate(&h, size).then_some(h)
}

/// Whether every path in a file table is UTF-8 (parse_file_table is lossy).
fn file_table_utf8(ft: &[u8], num_files: u32) -> bool {
    let mut pos = 0usize;
    for _ in 0..num_files {
        if pos + 2 > ft.len() {
            break;
        }
        let pl = u16::from_le_bytes([ft[pos], ft[pos + 1]]) as usize;
        pos += 2;
        if pos + pl + 16 > ft.len() {
            break;
        }
        if std::str::from_utf8(&ft[pos..pos + pl]).is_err() {
            return false;
        }
        pos += pl + 16;
    }
    true
}

fn parse_file_table(ft: &[u8], num_files: u32) -> Vec<FileEntry> {
    let mut files = Vec::with_capacity(num_files as usize);
    let mut pos = 0usize;
    for _ in 0..num_files {
        if pos + 2 > ft.len() {
            break;
        }
        let pl = u16::from_le_bytes([ft[pos], ft[pos + 1]]) as usize;
        pos += 2;
        if pos + pl + 16 > ft.len() {
            break;
        }
        let path = String::from_utf8_lossy(&ft[pos..pos + pl]).into_owned();
        pos += pl;
        let mtime = u64le(ft, pos) as i64;
        let size = u64le(ft, pos + 8) as i64;
        pos += 16;
        files.push(FileEntry { path, mtime, size });
    }
    files
}

/// LoadFileTable.
#[allow(dead_code)] // files reads it via with_content_filter; kept for other readers
pub fn load_file_table(rnav_dir: &Path) -> Option<Vec<FileEntry>> {
    let mut f = fs::File::open(rnav_dir.join(TRIGRAM_FILE)).ok()?;
    let size = f.metadata().ok()?.len();
    let mut hdr = [0u8; HEADER];
    let mut n = 0;
    while n < HEADER {
        match f.read(&mut hdr[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    if n < V2_HEADER || &hdr[..8] != MAGIC || u32le(&hdr, 8) != CURRENT_VERSION {
        return None;
    }
    let num_files = u32le(&hdr, 12);
    let fto = u64le(&hdr, 28);
    let po = u64le(&hdr, 36);
    // Go validates with only these two offsets set (others zero).
    let h = Header {
        num_files,
        num_trigrams: 0,
        git_mtime: 0,
        file_table_off: fto,
        posting_off: po,
        num_symbols: 0,
        symbol_off: 0,
        name_post_off: 0,
        num_name_keys: 0,
        flags: 0,
    };
    if !validate(&h, size) {
        return None;
    }
    f.seek(SeekFrom::Start(fto)).ok()?;
    let mut data = vec![0u8; (po - fto) as usize];
    f.read_exact(&mut data).ok()?;
    Some(parse_file_table(&data, num_files))
}

fn read_varint(d: &[u8]) -> (u32, usize) {
    let mut v = 0u32;
    for (i, &b) in d.iter().take(5).enumerate() {
        v |= ((b & 0x7f) as u32) << (7 * i);
        if b < 0x80 {
            return (v, i + 1);
        }
    }
    (0, 0)
}

pub fn decode_posting(data: &[u8], offset: u64, count: u32) -> Vec<u32> {
    if offset >= data.len() as u64 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity((count as usize).min(data.len() - offset as usize));
    let mut pos = offset as usize;
    let mut prev = 0u32;
    for _ in 0..count {
        let (d, n) = read_varint(&data[pos..]);
        if n == 0 {
            break;
        }
        pos += n;
        prev = prev.wrapping_add(d);
        out.push(prev);
    }
    out
}

fn write_varint(buf: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        buf.push(v as u8 | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

pub struct TrigramEntry {
    pub tri: u32,
    pub count: u32,
    pub offset: u64,
}

/// A multiply-xorshift hasher for integer keys (trigrams, name hashes). The
/// maps it serves are only ever read in sorted key order, so the hasher
/// changes speed, never output; SipHash made the trigram inversion half of a
/// cold build.
#[derive(Default, Clone, Copy)]
pub struct IntHasher(u64);

impl std::hash::Hasher for IntHasher {
    fn finish(&self) -> u64 {
        let h = self.0.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^ (h >> 29)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 << 8 | b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.0 = n as u64;
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

pub type IntMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<IntHasher>>;

/// BuildPostings: Go's map inversion (the faithful algorithm).
pub fn build_postings(mut tri_map: IntMap<u32, Vec<u32>>) -> (Vec<u8>, Vec<TrigramEntry>) {
    let mut tris: Vec<u32> = tri_map.keys().copied().collect();
    tris.sort_unstable();
    let mut post = Vec::new();
    let mut entries = Vec::with_capacity(tris.len());
    for t in tris {
        let ids = tri_map.get_mut(&t).unwrap();
        ids.sort_unstable();
        ids.dedup();
        let offset = post.len() as u64;
        let mut prev = 0u32;
        for &id in ids.iter() {
            write_varint(&mut post, id.wrapping_sub(prev));
            prev = id;
        }
        entries.push(TrigramEntry { tri: t, count: ids.len() as u32, offset });
    }
    (post, entries)
}

/// store.SymbolEntry.
#[derive(Clone, Debug)]
pub struct SymEntry {
    pub file_id: u32,
    pub sym: Sym,
}

/// store.NameHash: FNV-1a 64 of strings.ToLower(name) (Go's lowering).
pub fn name_hash(name: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in crate::gocompat::to_lower(name) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// store.BuildNamePostings: symbol IDs grouped by name hash, hashes sorted,
/// IDs ascending, delta-varint encoded. Entries are (hash, count, offset).
pub fn build_name_postings(symbols: &[SymEntry]) -> (Vec<u8>, Vec<(u64, u32, u64)>) {
    let mut by_hash: IntMap<u64, Vec<u32>> = IntMap::default();
    for (i, s) in symbols.iter().enumerate() {
        by_hash.entry(name_hash(&s.sym.name)).or_default().push(i as u32);
    }
    let mut hashes: Vec<u64> = by_hash.keys().copied().collect();
    hashes.sort_unstable();
    let mut post = Vec::new();
    let mut entries = Vec::with_capacity(hashes.len());
    for h in hashes {
        let ids = &by_hash[&h]; // ascending already: pushed in index order
        let offset = post.len() as u64;
        let mut prev = 0u32;
        for &id in ids {
            write_varint(&mut post, id.wrapping_sub(prev));
            prev = id;
        }
        entries.push((h, ids.len() as u32, offset));
    }
    (post, entries)
}

/// What a Snapshot.Marshal writes beyond the trigram half.
#[derive(Default)]
struct SymTables<'a> {
    symbols: &'a [SymEntry],
    name_postings: &'a [u8],
    name_posts: &'a [(u64, u32, u64)],
    flags: u32,
}

/// Snapshot.Marshal, byte for byte (lengths are Go's uint16 truncations).
fn marshal(files: &[FileEntry], git_mtime: i64, postings: &[u8], entries: &[TrigramEntry], st: &SymTables) -> Vec<u8> {
    let ft_len: usize = files.iter().map(|f| 2 + f.path.len() + 16).sum();
    let sym_len: usize = st.symbols.iter().map(|s| 23 + s.sym.name.len()).sum();
    let mut b = Vec::with_capacity(
        HEADER
            + ft_len
            + postings.len()
            + entries.len() * 16
            + sym_len
            + st.name_postings.len()
            + st.name_posts.len() * 20,
    );
    b.extend_from_slice(MAGIC);
    b.extend_from_slice(&CURRENT_VERSION.to_le_bytes());
    b.extend_from_slice(&(files.len() as u32).to_le_bytes());
    b.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    b.extend_from_slice(&git_mtime.to_le_bytes());
    b.extend_from_slice(&[0u8; 16]); // fileTableOff, postingOff
    b.extend_from_slice(&(st.symbols.len() as u32).to_le_bytes());
    b.extend_from_slice(&[0u8; 16]); // symbolOff, namePostOff
    b.extend_from_slice(&(st.name_posts.len() as u32).to_le_bytes());
    b.extend_from_slice(&st.flags.to_le_bytes());
    let fto = b.len() as u64;
    for f in files {
        b.extend_from_slice(&(f.path.len() as u16).to_le_bytes());
        b.extend_from_slice(f.path.as_bytes());
        b.extend_from_slice(&f.mtime.to_le_bytes());
        b.extend_from_slice(&f.size.to_le_bytes());
    }
    let po = b.len() as u64;
    b.extend_from_slice(postings);
    for e in entries {
        b.push((e.tri >> 16) as u8);
        b.push((e.tri >> 8) as u8);
        b.push(e.tri as u8);
        b.push(0);
        b.extend_from_slice(&e.count.to_le_bytes());
        b.extend_from_slice(&e.offset.to_le_bytes());
    }
    let so = b.len() as u64;
    for s in st.symbols {
        b.extend_from_slice(&s.file_id.to_le_bytes());
        b.extend_from_slice(&(s.sym.name.len() as u16).to_le_bytes());
        b.extend_from_slice(&s.sym.name);
        b.push(s.sym.kind);
        b.extend_from_slice(&s.sym.start_line.to_le_bytes());
        b.extend_from_slice(&s.sym.end_line.to_le_bytes());
        b.extend_from_slice(&s.sym.start_byte.to_le_bytes());
        b.extend_from_slice(&s.sym.end_byte.to_le_bytes());
    }
    let npo = b.len() as u64;
    b.extend_from_slice(st.name_postings);
    for &(h, c, o) in st.name_posts {
        b.extend_from_slice(&h.to_le_bytes());
        b.extend_from_slice(&c.to_le_bytes());
        b.extend_from_slice(&o.to_le_bytes());
    }
    b[28..36].copy_from_slice(&fto.to_le_bytes());
    b[36..44].copy_from_slice(&po.to_le_bytes());
    b[48..56].copy_from_slice(&so.to_le_bytes());
    b[56..64].copy_from_slice(&npo.to_le_bytes());
    b
}

/// atomic.WriteFile: temp file in the same dir, fsync, rename.
fn atomic_write(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let base = path.file_name().unwrap().to_string_lossy();
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = dir.join(format!("{}.{}{}.tmp", base, std::process::id(), nonce % 1_000_000_007));
    let res = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        f.write_all(body)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn git_index_mtime(root: &Path) -> i64 {
    fs::metadata(root.join(".git").join("index")).map(|m| mtime_nanos(&m)).unwrap_or(0)
}

use std::os::unix::fs::DirBuilderExt;

fn lock_file(rnav_dir: &Path, blocking: bool) -> Option<fs::File> {
    // os.MkdirAll(rnavDir, 0o700)
    fs::DirBuilder::new().recursive(true).mode(0o700).create(rnav_dir).ok()?;
    use std::os::unix::fs::OpenOptionsExt;
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(rnav_dir.join(TICK_LOCK_FILE))
        .ok()?;
    if blocking {
        f.lock().ok()?;
    } else {
        f.try_lock().ok()?;
    }
    Some(f)
}

fn tracker_path(rnav_dir: &Path) -> PathBuf {
    rnav_dir.join("trigram.dirty")
}

fn tracker_clear(rnav_dir: &Path) {
    let _ = fs::remove_file(tracker_path(rnav_dir));
}

fn tracker_dirty(rnav_dir: &Path) -> Vec<String> {
    let Ok(data) = fs::read(tracker_path(rnav_dir)) else { return Vec::new() };
    if std::str::from_utf8(&data).is_err() {
        walk::note_non_utf8();
    }
    let text = String::from_utf8_lossy(&data);
    let mut set: Vec<String> =
        text.split('\n').map(|l| l.trim()).filter(|l| !l.is_empty() && *l != "1").map(|s| s.to_string()).collect();
    set.sort();
    set.dedup();
    set
}

fn tracker_mark(rnav_dir: &Path, paths: &[String]) {
    let mut s = String::new();
    for p in paths {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        s.push_str(p);
        s.push('\n');
    }
    if s.is_empty() {
        return;
    }
    let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(rnav_dir);
    use std::os::unix::fs::OpenOptionsExt;
    if let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).mode(0o600).open(tracker_path(rnav_dir)) {
        let _ = f.write_all(s.as_bytes());
    }
}

/// A symbol extractor: Go's SymbolExtractFn (`extract::index_extract` in
/// use; tests inject others).
pub type Extract = fn(&str, &[u8]) -> Vec<Sym>;

/// One file's fresh (or reused) entry, trigrams and symbols.
type FileData = (FileEntry, Vec<u32>, Vec<Sym>);

/// `root/rel` as the extractor's path argument (Go passes the absolute path;
/// the extractor reads only its extension).
fn abs_str(root: &Path, rel: &str) -> String {
    let mut a = root.to_string_lossy().into_owned();
    if !a.ends_with('/') {
        a.push('/');
    }
    a.push_str(rel);
    a
}

/// Runs `f` on `n` scoped threads with the parser stack (`PARSE_STACK`) when
/// `big`, else with the default stack. Returns how many started.
fn spawn_workers<'s, 'e, F>(s: &'s std::thread::Scope<'s, 'e>, n: usize, big: bool, f: &'s F) -> usize
where
    F: Fn() + Sync,
{
    let mut started = 0;
    for _ in 0..n {
        let mut b = std::thread::Builder::new();
        if big {
            b = b.stack_size(PARSE_STACK);
        }
        if b.spawn_scoped(s, f).is_ok() {
            started += 1;
        }
    }
    started
}

/// BuildFullFromWalk: Ok(true) where Go returns nil, Ok(false) on Go's
/// errors (lock, write). `extract` None is Go's nil extractor (trigram-only,
/// as `tools/rsoracle -index` builds; never a shared index).
pub fn build_full_from_walk(root: &Path, rnav_dir: &Path, extract: Option<Extract>) -> Result<bool, NeedGo> {
    let Some(_lock) = lock_file(rnav_dir, true) else { return Ok(false) };
    let paths = Walker::new(root).collect();
    if walk::non_utf8_seen() {
        return Err(NeedGo::NonUtf8Path);
    }
    if paths.is_empty() {
        return Ok(true);
    }
    let git_mt = git_index_mtime(root);
    // Old index: reuse trigrams (and symbols) of files whose mtime is unchanged.
    let old = load_index(rnav_dir, true)?;
    let mut old_by_path: HashMap<String, FileData> = HashMap::new();
    if let Some(old) = &old {
        for f in &old.files {
            old_by_path.insert(f.path.clone(), (f.clone(), Vec::new(), Vec::new()));
        }
        for te in &old.trigrams {
            for id in decode_posting(&old.postings, te.offset, te.count) {
                if (id as usize) < old.files.len() {
                    if let Some(e) = old_by_path.get_mut(&old.files[id as usize].path) {
                        e.1.push(te.tri);
                    }
                }
            }
        }
        // Per-file symbols, skipping ghosts (offsets past the file's size).
        for s in &old.symbols {
            if (s.file_id as usize) < old.files.len() {
                let f = &old.files[s.file_id as usize];
                if s.sym.end_byte as i64 > f.size {
                    continue;
                }
                if let Some(e) = old_by_path.get_mut(&f.path) {
                    e.2.push(s.sym.clone());
                }
            }
        }
    }
    let has_old_syms = old.as_ref().is_some_and(|o| o.header.flags & FLAG_SYMBOLS_COMPLETE != 0);
    struct Need {
        rel: String,
        mtime: i64,
        size: i64,
    }
    let mut need = Vec::new();
    let mut results: Vec<FileData> = Vec::new();
    for rel in paths {
        let Ok(md) = fs::metadata(root.join(&rel)) else { continue };
        let mt = mtime_nanos(&md);
        // Reuse only if the old symbol table is complete (a trigram-only
        // build has none for its files) or no extractor runs.
        if let Some((oe, tris, syms)) = old_by_path.get_mut(&rel) {
            if oe.mtime == mt && !tris.is_empty() && (has_old_syms || extract.is_none()) {
                let fe = FileEntry { path: rel, mtime: mt, size: md.len() as i64 };
                results.push((fe, std::mem::take(tris), std::mem::take(syms)));
                continue;
            }
        }
        need.push(Need { rel, mtime: mt, size: md.len() as i64 });
    }
    // Nothing changed: no rewrite at all.
    if need.is_empty() && has_old_syms {
        tracker_clear(rnav_dir);
        return Ok(true);
    }
    drop(old_by_path);
    let workers = walk::num_cpu().max(8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let fresh = std::sync::Mutex::new(Vec::with_capacity(need.len()));
    let work = || {
        let mut seen = vec![0u8; crate::trigram::BITSET_BYTES];
        let mut dirty = Vec::with_capacity(1024);
        let mut local: Vec<FileData> = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if i >= need.len() {
                break;
            }
            let n = &need[i];
            let Ok(data) = fs::read(root.join(&n.rel)) else { continue };
            let (tris, syms) = if walk::is_binary(&data) {
                (Vec::new(), Vec::new())
            } else {
                let tris = extract_trigrams(&data, &mut seen, &mut dirty);
                let syms = extract.map(|f| f(&abs_str(root, &n.rel), &data)).unwrap_or_default();
                (tris, syms)
            };
            local.push((FileEntry { path: n.rel.clone(), mtime: n.mtime, size: n.size }, tris, syms));
        }
        fresh.lock().unwrap().extend(local);
    };
    let started = std::thread::scope(|s| spawn_workers(s, workers, extract.is_some(), &work));
    if started == 0 {
        return Err(NeedGo::NoStack);
    }
    results.extend(fresh.into_inner().unwrap());
    results.sort_by(|a, b| a.0.path.cmp(&b.0.path));
    let mut tri_map: IntMap<u32, Vec<u32>> = IntMap::default();
    let mut files = Vec::with_capacity(results.len());
    let mut symbols: Vec<SymEntry> = Vec::new();
    for (i, (fe, tris, syms)) in results.into_iter().enumerate() {
        files.push(fe);
        for t in tris {
            tri_map.entry(t).or_default().push(i as u32);
        }
        symbols.extend(syms.into_iter().map(|sym| SymEntry { file_id: i as u32, sym }));
    }
    let (post, entries) = build_postings(tri_map);
    let (name_postings, name_posts) =
        if symbols.is_empty() { (Vec::new(), Vec::new()) } else { build_name_postings(&symbols) };
    let st = SymTables {
        symbols: &symbols,
        name_postings: &name_postings,
        name_posts: &name_posts,
        // Every file went through the extractor: complete, however many
        // symbols it holds (none, in a repo of text).
        flags: if extract.is_some() { FLAG_SYMBOLS_COMPLETE } else { 0 },
    };
    let data = marshal(&files, git_mt, &post, &entries, &st);
    if atomic_write(&rnav_dir.join(TRIGRAM_FILE), &data).is_err() {
        return Ok(false);
    }
    tracker_clear(rnav_dir);
    Ok(true)
}

pub struct Loaded {
    pub header: Header,
    pub files: Vec<FileEntry>,
    pub trigrams: Vec<TrigramEntry>,
    pub postings: Vec<u8>,
    /// Empty unless loaded `with_symbols`.
    pub symbols: Vec<SymEntry>,
}

/// Why the native writer hands a write to Go instead.
#[derive(Debug, PartialEq, Eq)]
pub enum NeedGo {
    /// A path (walked, in the index or in the dirty tracker) is not UTF-8:
    /// this port keeps paths as `String`, Go keeps their bytes.
    NonUtf8Path,
    /// No thread with the parser stack could be started.
    NoStack,
}

/// loadIndex (`Unmarshal`) with `with_symbols`, else loadIndexTrigrams
/// (`UnmarshalTrigrams`): the same checks, the same errors (None), in the
/// same order. Err when a path is not UTF-8.
fn load_index(rnav_dir: &Path, with_symbols: bool) -> Result<Option<Loaded>, NeedGo> {
    let Ok(data) = fs::read(rnav_dir.join(TRIGRAM_FILE)) else { return Ok(None) };
    let Some(h) = read_header_bytes(&data) else { return Ok(None) };
    let len = data.len() as u64;
    let mut files = Vec::with_capacity((h.num_files as usize).min(data.len() / 18));
    let mut pos = h.file_table_off;
    for _ in 0..h.num_files {
        if pos + 2 > len {
            return Ok(None); // truncated file table
        }
        let pl = u16::from_le_bytes([data[pos as usize], data[pos as usize + 1]]) as u64;
        pos += 2;
        if pos + pl + 16 > len {
            return Ok(None);
        }
        let p = pos as usize;
        let Ok(path) = String::from_utf8(data[p..p + pl as usize].to_vec()) else { return Err(NeedGo::NonUtf8Path) };
        let mtime = u64le(&data, p + pl as usize) as i64;
        let size = u64le(&data, p + pl as usize + 8) as i64;
        pos += pl + 16;
        files.push(FileEntry { path, mtime, size });
    }
    let tsize = h.num_trigrams as u64 * 16;
    let toff = if h.symbol_off > 0 { h.symbol_off.wrapping_sub(tsize) } else { len.wrapping_sub(tsize) };
    let postings = if h.posting_off <= len && toff >= h.posting_off && toff <= len {
        data[h.posting_off as usize..toff as usize].to_vec()
    } else {
        Vec::new()
    };
    let mut trigrams = Vec::with_capacity(h.num_trigrams as usize);
    let mut tpos = toff;
    for _ in 0..h.num_trigrams {
        if tpos.checked_add(16).is_none_or(|e| e > len) {
            return Ok(None); // truncated trigram table
        }
        let o = tpos as usize;
        trigrams.push(TrigramEntry {
            tri: (data[o] as u32) << 16 | (data[o + 1] as u32) << 8 | data[o + 2] as u32,
            count: u32le(&data, o + 4),
            offset: u64le(&data, o + 8),
        });
        tpos += 16;
    }
    let mut symbols = Vec::new();
    if with_symbols && h.num_symbols > 0 && h.symbol_off > 0 {
        // unmarshalSymbols: stops (no error) at the first truncated entry.
        symbols.reserve((h.num_symbols as usize).min(data.len() / 23));
        let mut sp = h.symbol_off;
        for _ in 0..h.num_symbols {
            if sp + 6 > len {
                break;
            }
            let o = sp as usize;
            let file_id = u32le(&data, o);
            let nl = u16::from_le_bytes([data[o + 4], data[o + 5]]) as u64;
            sp += 6;
            if sp + nl + 17 > len {
                break;
            }
            let o = sp as usize;
            let n = nl as usize;
            symbols.push(SymEntry {
                file_id,
                sym: Sym {
                    name: data[o..o + n].to_vec(),
                    kind: data[o + n],
                    start_line: u32le(&data, o + n + 1),
                    end_line: u32le(&data, o + n + 5),
                    start_byte: u32le(&data, o + n + 9),
                    end_byte: u32le(&data, o + n + 13),
                },
            });
            sp += nl + 17;
        }
    }
    Ok(Some(Loaded { header: h, files, trigrams, postings, symbols }))
}

/// store.QueryTrigrams over an (already lowercased) query.
pub fn query_trigrams(q: &[u8]) -> Vec<u32> {
    if q.len() < 3 {
        return Vec::new();
    }
    let mut v: Vec<u32> = q.windows(3).map(|w| (w[0] as u32) << 16 | (w[1] as u32) << 8 | w[2] as u32).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push(a[i]);
            i += 1;
            j += 1;
        } else if a[i] < b[j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// store.Query: candidate paths (sorted), or None when there is no index.
#[allow(dead_code)] // files reads it via with_content_filter; kept for other readers
pub fn query(rnav_dir: &Path, tris: &[u32]) -> Option<Vec<String>> {
    if tris.is_empty() {
        return None;
    }
    let f = fs::File::open(rnav_dir.join(TRIGRAM_FILE)).ok()?;
    let size = f.metadata().ok()?.len();
    if size < V2_HEADER as u64 {
        return None;
    }
    // SAFETY: read-only map of a file rnav replaces only by rename.
    let data = unsafe { memmap2::Mmap::map(&f) }.ok()?;
    let h = read_header_bytes(&data)?;
    let need: HashSet<u32> = query_ids(&data, &h, tris)?.into_iter().collect();
    let ft = &data[h.file_table_off as usize..h.posting_off as usize];
    let mut paths = Vec::with_capacity(need.len());
    let mut pos = 0usize;
    for i in 0..h.num_files {
        if pos + 2 > ft.len() {
            break;
        }
        let pl = u16::from_le_bytes([ft[pos], ft[pos + 1]]) as usize;
        pos += 2;
        if pos + pl + 16 > ft.len() {
            break;
        }
        if need.contains(&i) {
            paths.push(String::from_utf8_lossy(&ft[pos..pos + pl]).into_owned());
        }
        pos += pl + 16;
    }
    paths.sort();
    Some(paths)
}

/// Query's matching file ids (sorted), on a mapped, validated index.
fn query_ids(data: &[u8], h: &Header, tris: &[u32]) -> Option<Vec<u32>> {
    if h.num_trigrams == 0 {
        return None;
    }
    let tsize = h.num_trigrams as u64 * 16;
    let toff = if h.symbol_off > 0 { h.symbol_off - tsize } else { data.len() as u64 - tsize };
    let tri = &data[toff as usize..(toff + tsize) as usize];
    let post: &[u8] = if h.posting_off <= data.len() as u64 && toff >= h.posting_off {
        &data[h.posting_off as usize..toff as usize]
    } else {
        &[]
    };
    let n = h.num_trigrams as usize;
    let mut lists: Vec<Vec<u32>> = Vec::new();
    for &t in tris {
        // binary search
        let (mut lo, mut hi) = (0isize, n as isize - 1);
        let mut found = None;
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let o = mid as usize * 16;
            let v = (tri[o] as u32) << 16 | (tri[o + 1] as u32) << 8 | tri[o + 2] as u32;
            if v == t {
                found = Some(mid as usize);
                break;
            }
            if v < t {
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        let Some(i) = found else {
            lists.clear();
            lists.push(Vec::new());
            break;
        };
        let o = i * 16;
        lists.push(decode_posting(post, u64le(tri, o + 8), u32le(tri, o + 4)));
    }
    lists.sort_by_key(|l| l.len());
    let mut result = lists[0].clone();
    for l in &lists[1..] {
        if result.is_empty() {
            break;
        }
        result = intersect(&result, l);
    }
    Some(result)
}

/// FxHash-style hasher for the content filter's path keys (no HashDoS
/// concern: the keys are this repo's own paths).
#[derive(Default)]
pub struct PathHasher(u64);

impl std::hash::Hasher for PathHasher {
    fn write(&mut self, b: &[u8]) {
        let (words, rest) = b.as_chunks::<8>();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        for &x in rest {
            self.add(x as u64);
        }
    }
    fn write_u8(&mut self, x: u8) {
        self.add(x as u64);
    }
    fn write_usize(&mut self, x: usize) {
        self.add(x as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

impl PathHasher {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// Indexed path -> (mtime, size, is a trigram candidate).
pub type ContentMap<'a> = HashMap<&'a [u8], (i64, i64, bool), std::hash::BuildHasherDefault<PathHasher>>;

/// codeindex.ContentFilter's data (Query's candidates and LoadFileTable's
/// entries) from one map of the index, keyed by the path's bytes: `f` gets
/// None where Go's ContentFilter has no filter (the index is missing or
/// invalid, or no trigram matches the query's shape). A path listed twice
/// takes the last entry's stat and is a candidate if any entry is, as Go's
/// two maps do.
pub fn with_content_filter<R>(rnav_dir: &Path, tris: &[u32], f: impl FnOnce(Option<&ContentMap>) -> R) -> R {
    let map = (|| {
        if tris.is_empty() {
            return None;
        }
        let file = fs::File::open(rnav_dir.join(TRIGRAM_FILE)).ok()?;
        if file.metadata().ok()?.len() < V2_HEADER as u64 {
            return None;
        }
        // SAFETY: read-only map of a file rnav replaces only by rename.
        let data = unsafe { memmap2::Mmap::map(&file) }.ok()?;
        let h = read_header_bytes(&data)?;
        let ids = query_ids(&data, &h, tris)?;
        Some((data, h, ids))
    })();
    let Some((data, h, ids)) = map else { return f(None) };
    let ft = &data[h.file_table_off as usize..h.posting_off as usize];
    let mut m: ContentMap = HashMap::with_capacity_and_hasher(h.num_files as usize, Default::default());
    let (mut pos, mut next) = (0usize, 0usize);
    for i in 0..h.num_files {
        if pos + 2 > ft.len() {
            break;
        }
        let pl = u16::from_le_bytes([ft[pos], ft[pos + 1]]) as usize;
        pos += 2;
        if pos + pl + 16 > ft.len() {
            break;
        }
        while next < ids.len() && ids[next] < i {
            next += 1;
        }
        let cand = next < ids.len() && ids[next] == i;
        let mt = u64le(ft, pos + pl) as i64;
        let sz = u64le(ft, pos + pl + 8) as i64;
        let e = m.entry(&ft[pos..pos + pl]).or_insert((mt, sz, false));
        *e = (mt, sz, e.2 || cand);
        pos += pl + 16;
    }
    f(Some(&m))
}

// ---------------------------------------------------------------- tick

/// Go's store.Staleness.
pub fn staleness_pub(root: &Path, rnav_dir: &Path) -> bool {
    staleness(root, rnav_dir)
}

fn staleness(root: &Path, rnav_dir: &Path) -> bool {
    let Some(h) = read_header(rnav_dir) else { return true };
    if git_index_mtime(root) != h.git_mtime {
        return true;
    }
    match fs::metadata(rnav_dir.join(WALK_STAMP_FILE)).and_then(|m| m.modified()) {
        Ok(t) => SystemTime::now().duration_since(t).map(|d| d > WALK_TTL).unwrap_or(false),
        Err(_) => true,
    }
}

fn stamp_walk(rnav_dir: &Path) {
    let p = rnav_dir.join(WALK_STAMP_FILE);
    let now = SystemTime::now();
    let ok = fs::File::options()
        .write(true)
        .open(&p)
        .and_then(|f| f.set_times(fs::FileTimes::new().set_accessed(now).set_modified(now)));
    if ok.is_err() {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&p);
    }
}

fn read_walk_stamp(rnav_dir: &Path) -> (i64, Vec<String>) {
    let Ok(data) = fs::read_to_string(rnav_dir.join(WALK_STAMP_FILE)) else { return (0, Vec::new()) };
    let (first, rest) = data.split_once('\n').unwrap_or((&data, ""));
    let Some(num) = first.strip_prefix(WALK_STAMP_MAGIC) else { return (0, Vec::new()) };
    let Ok(since) = num.parse::<i64>() else { return (0, Vec::new()) };
    (since, rest.split('\n').filter(|l| !l.is_empty()).map(|s| s.to_string()).collect())
}

fn record_walk(rnav_dir: &Path, start: i64, watch: &[String]) {
    let mut b = String::new();
    b.push_str(WALK_STAMP_MAGIC);
    b.push_str(&start.to_string());
    b.push('\n');
    for d in watch {
        b.push_str(d);
        b.push('\n');
    }
    if atomic_write(&rnav_dir.join(WALK_STAMP_FILE), b.as_bytes()).is_err() {
        stamp_walk(rnav_dir);
    }
}

fn stamp_mtime(root: &Path, rnav_dir: &Path) {
    let Ok(f) = fs::OpenOptions::new().read(true).write(true).open(rnav_dir.join(TRIGRAM_FILE)) else { return };
    use std::os::unix::fs::FileExt;
    let mut buf = [0u8; HEADER];
    if f.read_exact_at(&mut buf, 0).is_err() {
        return;
    }
    let _ = f.write_all_at(&git_index_mtime(root).to_le_bytes(), 20);
}

fn now_nanos() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0)
}

struct Diff {
    added: Vec<String>,
    modified: Vec<String>,
    deleted: Vec<String>,
}

/// statChanges + staleness.CheckWithDirMtimes.
fn stat_changes(root: &Path, rnav_dir: &Path) -> Option<(Diff, Vec<String>)> {
    let files = {
        let f = fs::File::open(rnav_dir.join(TRIGRAM_FILE)).ok()?;
        let data = unsafe { memmap2::Mmap::map(&f) }.ok()?;
        let h = read_header_bytes(&data)?;
        if h.num_files == 0 {
            return None;
        }
        let ft = &data[h.file_table_off as usize..h.posting_off as usize];
        let files = parse_file_table(ft, h.num_files);
        if files.iter().any(|f| f.path.contains('\u{FFFD}')) && !file_table_utf8(ft, h.num_files) {
            walk::note_non_utf8();
        }
        files
    };
    if files.is_empty() {
        return None;
    }
    // snapshot is a map keyed by path: dedupe like Go's map would.
    let mut snap: HashMap<String, FileEntry> = HashMap::with_capacity(files.len());
    for f in files {
        snap.insert(f.path.clone(), f);
    }
    let refs: Vec<FileEntry> = snap.into_values().collect();
    let (since_opt, watched) = read_walk_stamp(rnav_dir);
    let filter = IgnoreFilter::new(root);
    let is_ignored = walk::is_always_ignored_path;
    let skip_dir = |rel: &str| filter.skips_dir(root, rel);

    // Phase 1: parallel stat.
    #[derive(Clone, Copy, Default)]
    struct R {
        deleted: bool,
        changed: bool,
    }
    let mut results = vec![R::default(); refs.len()];
    {
        let workers = walk::num_cpu().max(4);
        let chunk = refs.len().div_ceil(workers).max(1);
        std::thread::scope(|s| {
            for (rs, out) in refs.chunks(chunk).zip(results.chunks_mut(chunk)) {
                s.spawn(move || {
                    for (r, o) in rs.iter().zip(out.iter_mut()) {
                        match fs::metadata(root.join(&r.path)) {
                            Err(_) => o.deleted = true,
                            Ok(md) => {
                                if mtime_nanos(&md) != r.mtime || md.len() as i64 != r.size {
                                    o.changed = true;
                                }
                            }
                        }
                    }
                });
            }
        });
    }
    struct DirInfo {
        max_mtime: i64,
        has_files: bool,
        ancestor: bool,
    }
    let mut dirs: HashMap<String, DirInfo> = HashMap::with_capacity(4096);
    let mut indexed: HashSet<&str> = HashSet::with_capacity(refs.len());
    for r in &refs {
        indexed.insert(&r.path);
        let dir = walk::parent(&r.path).to_string();
        if !dirs.contains_key(&dir) {
            dirs.insert(dir.clone(), DirInfo { max_mtime: 0, has_files: false, ancestor: true });
            let mut a = dir.clone();
            while a != "." && a != "/" {
                a = walk::parent(&a).to_string();
                if dirs.contains_key(&a) {
                    break;
                }
                dirs.insert(a.clone(), DirInfo { max_mtime: 0, has_files: false, ancestor: true });
            }
        }
        let d = dirs.get_mut(&dir).unwrap();
        d.has_files = true;
        if r.mtime > d.max_mtime {
            d.max_mtime = r.mtime;
        }
    }
    let skip = |rel: &str| is_ignored(rel) || skip_dir(rel);
    for w in &watched {
        if !dirs.contains_key(w) && !w.is_empty() && !skip(w) {
            dirs.insert(w.clone(), DirInfo { max_mtime: 0, has_files: false, ancestor: false });
        }
    }
    let mut diff = Diff { added: Vec::new(), modified: Vec::new(), deleted: Vec::new() };
    for (r, res) in refs.iter().zip(&results) {
        if is_ignored(&r.path) {
            diff.deleted.push(r.path.clone());
            continue;
        }
        if res.deleted {
            diff.deleted.push(r.path.clone());
        } else if res.changed {
            diff.modified.push(r.path.clone());
        }
    }
    let mut watch: HashSet<String> = HashSet::new();
    let since = since_opt - DIR_MTIME_SLACK;
    for (dir, d) in &dirs {
        let Ok(md) = fs::metadata(root.join(dir)) else { continue };
        if !md.is_dir() {
            continue;
        }
        if !d.ancestor {
            watch.insert(dir.clone());
        }
        let mt = mtime_nanos(&md);
        if since_opt > 0 && mt < since && !(d.has_files && mt > d.max_mtime) {
            continue;
        }
        let Ok(rd) = fs::read_dir(root.join(dir)) else { continue };
        for e in rd.flatten() {
            let name = walk::name_of(&e.file_name());
            let rel = path_join(dir, &name);
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if !dirs.contains_key(&rel) && !skip(&rel) {
                    scan_new_dir(root, &rel, &indexed, &skip, &mut diff.added, &mut watch);
                }
                continue;
            }
            if is_ignored(&rel) {
                continue;
            }
            if !indexed.contains(rel.as_str()) {
                diff.added.push(rel);
            }
        }
    }
    diff.modified.sort();
    diff.deleted.sort();
    diff.added.sort();
    let mut w: Vec<String> = watch.into_iter().collect();
    w.sort();
    // Keep only what the walk would admit.
    diff.added.retain(|rel| filter.admits(root, rel));
    Some((diff, w))
}

/// path.Join(dir, name) for dir possibly ".".
fn path_join(dir: &str, name: &str) -> String {
    if dir == "." || dir.is_empty() {
        name.to_string()
    } else {
        format!("{}/{}", dir, name)
    }
}

fn scan_new_dir(
    root: &Path,
    dir: &str,
    indexed: &HashSet<&str>,
    skip: &dyn Fn(&str) -> bool,
    out: &mut Vec<String>,
    watch: &mut HashSet<String>,
) {
    let Ok(rd) = fs::read_dir(root.join(dir)) else { return };
    watch.insert(dir.to_string());
    for e in rd.flatten() {
        let name = walk::name_of(&e.file_name());
        let rel = path_join(dir, &name);
        if walk::is_always_ignored_path(&rel) {
            continue;
        }
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            // opts.SkipDir is set (IgnoreFilter.SkipsDir); skip() also re-checks IsIgnored, harmless.
            if skip(&rel) {
                continue;
            }
            scan_new_dir(root, &rel, indexed, skip, out, watch);
            continue;
        }
        if !indexed.contains(rel.as_str()) {
            out.push(rel);
        }
    }
}

/// collectPatches: stat + read + re-extract each dirty file, in order.
/// Missing files land in the deleted set; unreadable ones keep their old
/// entry (skipped here).
fn collect_patches(root: &Path, dirty: &[String], extract: Option<Extract>) -> (Vec<FileData>, HashSet<String>) {
    let mut deleted = HashSet::new();
    let mut patches = Vec::new();
    let mut seen = vec![0u8; crate::trigram::BITSET_BYTES];
    let mut dbuf = Vec::new();
    for rel in dirty {
        let abs = root.join(rel);
        let Ok(md) = fs::metadata(&abs) else {
            deleted.insert(rel.clone());
            continue;
        };
        let Ok(data) = fs::read(&abs) else { continue };
        let (tris, syms) = if walk::is_binary(&data) {
            (Vec::new(), Vec::new())
        } else {
            let tris = extract_trigrams(&data, &mut seen, &mut dbuf);
            (tris, extract.map(|f| f(&abs_str(root, rel), &data)).unwrap_or_default())
        };
        patches.push((FileEntry { path: rel.clone(), mtime: mtime_nanos(&md), size: md.len() as i64 }, tris, syms));
    }
    (patches, deleted)
}

/// PatchDirtyFiles: re-index only the dirty files and patch them into the
/// index (drop deleted ones, replace or append the rest), carrying the
/// symbol table over (rebuildSymbolTable).
fn patch_dirty_files(root: &Path, rnav_dir: &Path, dirty: &[String], extract: Option<Extract>) -> Result<(), NeedGo> {
    let Some(old) = load_index(rnav_dir, false)? else { return Ok(()) };
    let dirty_set: HashSet<&str> = dirty.iter().map(|s| s.as_str()).collect();
    // Parsers recurse: extract on a thread with the parser stack.
    let (patches, deleted) = if extract.is_some() {
        std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(PATCH_STACK)
                .spawn_scoped(s, || collect_patches(root, dirty, extract))
                .ok()
                .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
        })
        .ok_or(NeedGo::NoStack)?
    } else {
        collect_patches(root, dirty, None)
    };
    // rebuildFileTable
    let mut files: Vec<FileEntry> = Vec::new();
    let mut old_to_new: HashMap<u32, u32> = HashMap::new();
    for (i, f) in old.files.iter().enumerate() {
        if deleted.contains(&f.path) {
            continue;
        }
        old_to_new.insert(i as u32, files.len() as u32);
        files.push(f.clone());
    }
    let mut by_path: HashMap<String, u32> = files.iter().enumerate().map(|(i, f)| (f.path.clone(), i as u32)).collect();
    for (fe, _, _) in &patches {
        if let Some(&e) = by_path.get(&fe.path) {
            files[e as usize] = fe.clone();
        } else {
            by_path.insert(fe.path.clone(), files.len() as u32);
            files.push(fe.clone());
        }
    }
    // rebuildTrigramMap
    let mut tri_map: IntMap<u32, Vec<u32>> = IntMap::default();
    for te in &old.trigrams {
        let mut kept = Vec::new();
        for id in decode_posting(&old.postings, te.offset, te.count) {
            if id as usize >= old.files.len() {
                continue;
            }
            if dirty_set.contains(old.files[id as usize].path.as_str()) {
                continue;
            }
            if let Some(&n) = old_to_new.get(&id) {
                kept.push(n);
            }
        }
        if !kept.is_empty() {
            tri_map.insert(te.tri, kept);
        }
    }
    for (fe, tris, _) in &patches {
        let Some(&id) = by_path.get(&fe.path) else { continue };
        for &t in tris {
            tri_map.entry(t).or_default().push(id);
        }
    }
    let (post, entries) = build_postings(tri_map);
    // rebuildSymbolTable: (symbols, kept). Not kept when the old table can't
    // be carried over: unloadable, or no symbols and not complete (a tick
    // never starts a symbol table).
    let (symbols, kept): (Vec<SymEntry>, bool) = 'sym: {
        let mut remapped = Vec::new();
        if old.header.num_symbols > 0 {
            let full = match load_index(rnav_dir, true)? {
                Some(f) if !f.symbols.is_empty() => f,
                _ => break 'sym (Vec::new(), false),
            };
            // remapSymbols(full.Symbols, full.Files, files, dirtySet)
            let new_id: HashMap<&str, u32> =
                files.iter().enumerate().map(|(i, f)| (f.path.as_str(), i as u32)).collect();
            for s in full.symbols {
                if s.file_id as usize >= full.files.len() {
                    continue;
                }
                let p = full.files[s.file_id as usize].path.as_str();
                if dirty_set.contains(p) {
                    continue;
                }
                let Some(&id) = new_id.get(p) else { continue };
                remapped.push(SymEntry { file_id: id, sym: s.sym });
            }
        } else if old.header.flags & FLAG_SYMBOLS_COMPLETE == 0 {
            break 'sym (Vec::new(), false);
        }
        for (fe, _, syms) in patches {
            if syms.is_empty() {
                continue;
            }
            let Some(&id) = by_path.get(&fe.path) else { continue };
            remapped.extend(syms.into_iter().map(|sym| SymEntry { file_id: id, sym }));
        }
        (remapped, true)
    };
    let (name_postings, name_posts) =
        if symbols.is_empty() { (Vec::new(), Vec::new()) } else { build_name_postings(&symbols) };
    // Still complete only if it was, its table carried over, and the files
    // rewritten here were re-extracted.
    let complete = kept && extract.is_some() && old.header.flags & FLAG_SYMBOLS_COMPLETE != 0;
    let st = SymTables {
        symbols: &symbols,
        name_postings: &name_postings,
        name_posts: &name_posts,
        flags: if complete { FLAG_SYMBOLS_COMPLETE } else { 0 },
    };
    let data = marshal(&files, git_index_mtime(root), &post, &entries, &st);
    let _ = atomic_write(&rnav_dir.join(TRIGRAM_FILE), &data);
    tracker_clear(rnav_dir);
    Ok(())
}

fn defer_patch(rnav_dir: &Path, n: usize) -> bool {
    if n > DEFER_PATCH_MAX_FILES {
        return false;
    }
    fs::metadata(rnav_dir.join(TRIGRAM_FILE)).map(|m| m.len() >= DEFER_PATCH_MIN_BYTES).unwrap_or(false)
}

/// IncrementalTick. Err(NeedGo) only before anything was written.
fn incremental_tick(root: &Path, rnav_dir: &Path, extract: Option<Extract>) -> Result<(), NeedGo> {
    if !staleness(root, rnav_dir) {
        return Ok(());
    }
    let Some(_lock) = lock_file(rnav_dir, false) else { return Ok(()) };
    if !staleness(root, rnav_dir) {
        return Ok(());
    }
    let start = now_nanos();
    let changes = stat_changes(root, rnav_dir);
    let tracked = tracker_dirty(rnav_dir);
    if walk::non_utf8_seen() {
        return Err(NeedGo::NonUtf8Path);
    }
    match changes {
        Some((changes, watch)) => {
            let mut dirty: Vec<String> = Vec::new();
            dirty.extend(changes.modified);
            dirty.extend(changes.deleted);
            dirty.extend(changes.added);
            dirty.extend(tracked.iter().cloned());
            dirty.sort();
            dirty.dedup();
            if !dirty.is_empty() && defer_patch(rnav_dir, dirty.len()) {
                let known: HashSet<&String> = tracked.iter().collect();
                let fresh: Vec<String> = dirty.iter().filter(|p| !known.contains(p)).cloned().collect();
                tracker_mark(rnav_dir, &fresh);
                stamp_mtime(root, rnav_dir);
                record_walk(rnav_dir, start, &watch);
                return Ok(());
            }
            if !dirty.is_empty() {
                patch_dirty_files(root, rnav_dir, &dirty, extract)?;
                record_walk(rnav_dir, start, &watch);
                return Ok(());
            }
            stamp_mtime(root, rnav_dir);
            record_walk(rnav_dir, start, &watch);
        }
        None => {
            stamp_mtime(root, rnav_dir);
            stamp_walk(rnav_dir);
        }
    }
    Ok(())
}

/// store.HasCompleteSymbols: a valid header with FlagSymbolsComplete, however
/// many symbols (none, in a repo of only text).
pub fn has_complete_symbols(rnav_dir: &Path) -> bool {
    read_header(rnav_dir).is_some_and(|h| h.flags & FLAG_SYMBOLS_COMPLETE != 0)
}

/// Whether Go's EnsureFreshTrigram would trust this index as it is (and only
/// tick it) rather than rebuild it.
pub fn trusted(rnav_dir: &Path) -> bool {
    fs::read(rnav_dir.join(STAMP_FILE)).is_ok_and(|got| got == index_stamp().as_bytes())
        && has_complete_symbols(rnav_dir)
}

/// codeindex.EnsureFreshTrigram: nothing to do when the index is trusted
/// and the read-only Staleness fast path says nothing moved (Go's
/// IncrementalTick returns at the same point, before any lock or write);
/// otherwise a full build or a tick, written natively (`NATIVE_WRITER`) with
/// Go's rule, locks and bytes. `RNAV_RS_GO_WRITER=1` hands every write to
/// `rnav-go __ensure-index` instead (debugging), as does a path this port
/// cannot carry (`NeedGo`).
pub fn ensure_fresh(root: &Path, rnav_dir: &Path) {
    if trusted(rnav_dir) && !staleness(root, rnav_dir) {
        return;
    }
    let go_writer = std::env::var_os("RNAV_RS_GO_WRITER").is_some_and(|v| v == "1");
    if NATIVE_WRITER && !go_writer && ensure_fresh_native(root, rnav_dir).is_ok() {
        return;
    }
    ensure_fresh_go();
}

/// Runs `rnav-go __ensure-index` in this process's cwd and env, so Go finds
/// the same repo root and RNAV_HOME. Like Go's own ensureIndex, a failure is
/// not an error: search stays correct on a stale or missing index.
pub fn ensure_fresh_go() {
    let Ok(go) = crate::handoff::find_go() else { return };
    let _ = std::process::Command::new(go)
        .arg("__ensure-index")
        .env("RNAV_FROM_RS", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// EnsureFreshTrigram's body, Go's rule exactly, with the production
/// extractor. Err only before anything was written: the caller then hands
/// the whole decision to Go.
pub fn ensure_fresh_native(root: &Path, rnav_dir: &Path) -> Result<(), NeedGo> {
    let stamp = rnav_dir.join(STAMP_FILE);
    if !trusted(rnav_dir) {
        // A full build still reuses entries whose mtime is unchanged, so an
        // outdated index is dropped first to force re-extraction.
        if has_complete_symbols(rnav_dir) {
            let _ = fs::remove_file(rnav_dir.join(TRIGRAM_FILE));
        }
        if build_full_from_walk(root, rnav_dir, Some(crate::extract::index_extract))? {
            use std::os::unix::fs::OpenOptionsExt;
            // os.WriteFile(stamp, ..., 0o644)
            if let Ok(mut f) = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o644).open(&stamp) {
                let _ = f.write_all(index_stamp().as_bytes());
            }
        }
        return Ok(());
    }
    incremental_tick(root, rnav_dir, Some(crate::extract::index_extract))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// name_hash is store.NameHash: values printed by Go 1.24 (Unicode 15),
    /// incl. Greek final sigma, U+0130, the Kelvin sign, invalid UTF-8, an
    /// Adlam capital and U+A7DA (Unicode 16: Go leaves it, Rust lowers it).
    #[test]
    fn name_hash_matches_go() {
        let cases: &[(&[u8], u64)] = &[
            (b"Foo", 0xdcb27518fed9d577),
            ("ΣΊΣΥΦΟΣ".as_bytes(), 0xf1c86de967280162),
            ("İstanbul".as_bytes(), 0x27f662aa9fee77a7),
            ("\u{212A}elvin".as_bytes(), 0x8628f5a42e26c3b4),
            (b"a\xffb", 0x6793f3a9fb1eeead),
            ("\u{1E900}x".as_bytes(), 0x6aeba0f800e2c667),
            ("\u{A7DA}z".as_bytes(), 0x4995d905e3d3cb2a),
            (b"", 0xcbf29ce484222325),
        ];
        for &(n, h) in cases {
            assert_eq!(name_hash(n), h, "{}", String::from_utf8_lossy(n));
        }
    }

    /// The stamp and format are Go's, read from the Go source of this repo.
    #[test]
    fn stamp_matches_go() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let top = here.join("../../..");
        let ci = fs::read_to_string(top.join("internal/codeindex/codeindex.go")).unwrap();
        assert!(
            ci.contains(&format!("const ExtractorVersion = \"{EXTRACTOR_VERSION}\"")),
            "codeindex.ExtractorVersion changed: update EXTRACTOR_VERSION (and the Rust extractor)"
        );
        assert!(ci.contains("\"format %d extractor %s\\n\", store.FormatVersion, ExtractorVersion"));
        let fmt = fs::read_to_string(top.join("internal/codeindex/store/format.go")).unwrap();
        assert!(fmt.contains("FormatVersion = currentVersion"));
        assert!(fmt.contains(&format!("currentVersion = {CURRENT_VERSION}")), "store's format version changed");
        let lock = fs::read_to_string(top.join("internal/codeindex/store/tick_lock.go")).unwrap();
        assert!(lock.contains(&format!("TickLockFile = \"{TICK_LOCK_FILE}\"")));
        assert!(fmt.contains("v2HeaderSize + 4 + 8 + 8 + 4 + 4 //"), "store's header size changed: update HEADER");
        assert_eq!(HEADER, 44 + 4 + 8 + 8 + 4 + 4);
        assert!(fmt.contains(&format!("const FlagSymbolsComplete uint32 = {FLAG_SYMBOLS_COMPLETE}")));
        // The trust rule (`trusted`): stamp and HasCompleteSymbols, nothing else.
        assert!(ci.contains(
            "if got, _ := os.ReadFile(stamp); !store.HasCompleteSymbols(rnavDir) || string(got) != indexStamp() {"
        ));
        let syms = fs::read_to_string(top.join("internal/codeindex/store/symbols.go")).unwrap();
        assert!(syms.contains(
            "func HasCompleteSymbols(rnavDir string) bool {\n\th, err := ReadHeader(rnavDir)\n\treturn err == nil && h.SymbolsComplete()\n}"
        ));
        assert!(fmt.contains("func (h Header) SymbolsComplete() bool { return h.Flags&FlagSymbolsComplete != 0 }"));
        assert!(fmt.contains("binary.LittleEndian.Uint32(buf[68:72])"), "flags are no longer at 68..72");
        assert_eq!(index_stamp(), "format 4 extractor 3\n");
    }
}
