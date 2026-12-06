//! Ports of the Go tests of internal/codeindex/store (format, build, query,
//! locks, patch, stat, tick) and internal/codeindex/{codeindex,version}_test.go
//! (EnsureFreshTrigram). Map: rust/GO-TESTS-index-C.md.
//!
//! Go's builds take a walk function; Rust's always walk with `walk::Walker`,
//! which skips what the Go tests' walkers skip (.git, .rnav) and more
//! (.claude, gitignored, links, files over 1 MiB). Where a Go test needed a
//! walker that indexes what Rust's never does, the index is seeded with
//! `seed_index` instead. Go's helper functions that Rust inlines into
//! `patch_dirty_files` (rebuildFileTable, rebuildTrigramMap,
//! rebuildSymbolTable) are checked through `patch_dirty_files` on a seeded
//! index.

use super::*;
use crate::extract::Sym;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{RwLock, RwLockReadGuard};

// ------------------------------------------------------------- helpers

/// Taken shared by every test that takes an index lock, exclusively by the
/// one that forks: a child briefly holds a copy of every fd open at fork
/// time (until its exec), a tick-lock fd of another test thread included,
/// and a concurrent try-lock would then fail.
pub(crate) static FORK_GUARD: RwLock<()> = RwLock::new(());

pub(crate) fn shared() -> RwLockReadGuard<'static, ()> {
    FORK_GUARD.read().unwrap_or_else(|e| e.into_inner())
}

/// A scratch directory, removed on drop.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new() -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("rnav-gotests-{}-{n}-{}", std::process::id(), now_nanos()));
        fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn write(root: &Path, rel: &str, body: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

pub(crate) fn tri(t: &[u8; 3]) -> u32 {
    (t[0] as u32) << 16 | (t[1] as u32) << 8 | t[2] as u32
}

pub(crate) fn sym(name: &str, start_line: u32, end_line: u32, start_byte: u32, end_byte: u32) -> Sym {
    Sym { name: name.as_bytes().to_vec(), kind: 0, start_line, end_line, start_byte, end_byte }
}

pub(crate) fn entry(file_id: u32, name: &str, end_byte: u32) -> SymEntry {
    SymEntry { file_id, sym: sym(name, 1, 1, 0, end_byte) }
}

pub(crate) fn fe(path: &str, mtime: i64, size: i64) -> FileEntry {
    FileEntry { path: path.to_string(), mtime, size }
}

/// seedIndex: an index with exactly these files, trigram postings and
/// symbols, written as Go's Snapshot.Marshal writes it (atomically, so a
/// reader's map of the previous file stays valid).
pub(crate) fn seed_index(
    rnav_dir: &Path,
    files: &[FileEntry],
    tris: &[(u32, Vec<u32>)],
    symbols: &[SymEntry],
    flags: u32,
) {
    let mut m: IntMap<u32, Vec<u32>> = IntMap::default();
    for (t, ids) in tris {
        m.insert(*t, ids.clone());
    }
    let (post, entries) = build_postings(m);
    let (np, nposts) = if symbols.is_empty() { (Vec::new(), Vec::new()) } else { build_name_postings(symbols) };
    let st = SymTables { symbols, name_postings: &np, name_posts: &nposts, flags };
    fs::create_dir_all(rnav_dir).unwrap();
    atomic_write(&rnav_dir.join(TRIGRAM_FILE), &marshal(files, 0, &post, &entries, &st)).unwrap();
}

/// The store tests' toy extractor: a function symbol per "func NAME(".
fn func_extract(_path: &str, data: &[u8]) -> Vec<Sym> {
    let mut out = Vec::new();
    // The parts of bytes.Split(data, "func ") after the first.
    let mut rest = data;
    while let Some(i) = memchr::memmem::find(rest, b"func ") {
        rest = &rest[i + 5..];
        let part = &rest[..memchr::memmem::find(rest, b"func ").unwrap_or(rest.len())];
        let Some(end) = part.iter().position(|&b| b == b'(') else { continue };
        let name = crate::gocompat::trim_space(&part[..end]);
        if name.is_empty() {
            continue;
        }
        out.push(Sym {
            name: name.to_vec(),
            kind: 0,
            start_line: 1,
            end_line: 2,
            start_byte: 0,
            end_byte: data.len() as u32,
        });
    }
    out
}

fn load(rnav_dir: &Path) -> Loaded {
    load_index(rnav_dir, true).unwrap().expect("index loads")
}

fn header(rnav_dir: &Path) -> Header {
    read_header(rnav_dir).expect("valid header")
}

/// codeindex.HasSymbolIndex / store.HasSymbolIndex.
fn has_symbol_index(rnav_dir: &Path) -> bool {
    read_header(rnav_dir).is_some_and(|h| h.num_symbols > 0)
}

/// QuerySymbolsByName's hits, as the paths of their files (sorted).
fn defined_in(l: &Loaded, name: &str) -> Vec<String> {
    let mut v: Vec<String> = l
        .symbols
        .iter()
        .filter(|s| s.sym.name == name.as_bytes())
        .map(|s| l.files[s.file_id as usize].path.clone())
        .collect();
    v.sort();
    v
}

fn file_paths(l: &Loaded) -> Vec<&str> {
    l.files.iter().map(|f| f.path.as_str()).collect()
}

/// The posting list of trigram `t` in a loaded index (None: absent).
fn posting(l: &Loaded, t: u32) -> Option<Vec<u32>> {
    l.trigrams.iter().find(|e| e.tri == t).map(|e| decode_posting(&l.postings, e.offset, e.count))
}

/// A repo with .git/index (so git_index_mtime is non-zero) and `.rnav`
/// inside, built with the toy extractor (newPatchTestRepo).
fn patch_repo(files: &[(&str, &str)]) -> (TempDir, PathBuf) {
    let t = TempDir::new();
    let root = t.path();
    let rnav_dir = root.join(".rnav");
    fs::create_dir_all(&rnav_dir).unwrap();
    write(root, ".git/index", b"x");
    for (rel, body) in files {
        write(root, rel, body.as_bytes());
    }
    assert_eq!(build_full_from_walk(root, &rnav_dir, Some(func_extract)), Ok(true));
    (t, rnav_dir)
}

fn bump_git_index(root: &Path, payload: &str) {
    fs::write(root.join(".git/index"), payload).unwrap();
}

fn set_mtime(p: &Path, t: SystemTime) {
    fs::File::options().write(true).open(p).unwrap().set_times(fs::FileTimes::new().set_modified(t)).unwrap();
}

// ------------------------------------------------------- index_test.go

#[test]
fn query_trigrams_counts() {
    // Sea, ear, arc, rch, chT, hTe, Tex, ext
    assert_eq!(query_trigrams(b"SearchText").len(), 8);
    assert!(query_trigrams(b"ab").is_empty());
}

#[test]
fn format_round_trip() {
    let d = TempDir::new();
    let files = [
        fe("a.go", 100, 200),
        fe("b.go", 101, 300),
        fe("c.go", 102, 400),
        fe("dir/d.go", 103, 500),
        fe("dir/e.go", 104, 600),
        fe("f.go", 105, 700),
    ];
    let mut m: IntMap<u32, Vec<u32>> = IntMap::default();
    m.insert(tri(b"foo"), vec![0, 2, 5]);
    m.insert(tri(b"bar"), vec![1, 3]);
    m.insert(tri(b"baz"), vec![0, 1, 2, 3, 4, 5]);
    let (post, entries) = build_postings(m);
    let data = marshal(&files, 1234567890, &post, &entries, &SymTables::default());
    fs::write(d.path().join(TRIGRAM_FILE), &data).unwrap();
    let h = read_header_bytes(&data).unwrap();
    assert_eq!((h.num_files, h.num_trigrams, h.git_mtime), (6, 3, 1234567890));
    let l = load(d.path());
    assert_eq!(l.files.len(), 6);
    for (a, b) in l.files.iter().zip(&files) {
        assert_eq!((&a.path, a.mtime, a.size), (&b.path, b.mtime, b.size));
    }
    assert_eq!(l.trigrams.len(), 3);
    assert_eq!(posting(&l, tri(b"foo")), Some(vec![0, 2, 5]));
    assert_eq!(posting(&l, tri(b"bar")), Some(vec![1, 3]));
    assert_eq!(posting(&l, tri(b"baz")), Some(vec![0, 1, 2, 3, 4, 5]));
    // The trigram-only reader agrees.
    let lt = load_index(d.path(), false).unwrap().unwrap();
    assert_eq!(lt.trigrams.len(), 3);
    assert_eq!(lt.files.len(), 6);
}

#[test]
fn varint_round_trip() {
    for v in [0u32, 1, 127, 128, 255, 256, 16383, 16384, (1 << 21) - 1, 1 << 21, u32::MAX] {
        let mut buf = Vec::new();
        write_varint(&mut buf, v);
        assert_eq!(read_varint(&buf), (v, buf.len()), "varint({v})");
    }
}

#[test]
fn intersect_sorted() {
    assert_eq!(intersect(&[1, 3, 5, 7, 9], &[2, 3, 5, 8, 9]), vec![3, 5, 9]);
}

#[test]
fn build_and_query() {
    let _g = shared();
    let (dir, rnav) = (TempDir::new(), TempDir::new());
    write(dir.path(), "hello.go", b"package main\nfunc main() { fmt.Println(\"hello world\") }");
    write(dir.path(), "foo.go", b"package main\nfunc foo() { return 42 }");
    write(dir.path(), "bar.go", b"package main\nfunc bar() { fmt.Println(\"hello\") }");
    assert_eq!(build_full_from_walk(dir.path(), rnav.path(), None), Ok(true));
    assert_eq!(query(rnav.path(), &query_trigrams(b"hello")), Some(vec!["bar.go".to_string(), "hello.go".to_string()]));
    assert_eq!(query(rnav.path(), &query_trigrams(b"return 42")), Some(vec!["foo.go".to_string()]));
    // TestBuildFullFromWalk (its progress callback is Go-only).
    let (dir, rnav) = (TempDir::new(), TempDir::new());
    write(dir.path(), "main.go", b"package main\nfunc main() { fmt.Println(\"trigram test\") }");
    write(dir.path(), "lib.go", b"package main\nfunc helper() string { return \"data\" }");
    assert_eq!(build_full_from_walk(dir.path(), rnav.path(), None), Ok(true));
    assert!(rnav.path().join(TRIGRAM_FILE).exists());
    assert_eq!(query(rnav.path(), &query_trigrams(b"trigram test")), Some(vec!["main.go".to_string()]));
}

// ----------------------------------------------- format_corrupt_test.go

/// goodIndexBytes: one file, one symbol, every offset field set.
pub(crate) fn good_index_bytes() -> Vec<u8> {
    fn foo(_: &str, _: &[u8]) -> Vec<Sym> {
        vec![sym("Foo", 2, 2, 10, 21)]
    }
    let (dir, rnav) = (TempDir::new(), TempDir::new());
    write(dir.path(), "a.go", b"package a\nfunc Foo(){}\n");
    assert_eq!(build_full_from_walk(dir.path(), rnav.path(), Some(foo)), Ok(true));
    let data = fs::read(rnav.path().join(TRIGRAM_FILE)).unwrap();
    assert_eq!(&data[..8], MAGIC);
    let h = read_header_bytes(&data).unwrap();
    assert!(h.num_symbols == 1 && h.symbol_off > 0 && h.name_post_off > 0 && h.num_name_keys == 1);
    data
}

/// The corruptions of TestReaders_CorruptHeader_NoPanic: (name, mutation,
/// readers that must fail: file table, full load, trigram load).
pub(crate) type Mutation = fn(&mut Vec<u8>);
pub(crate) fn corrupt_cases() -> Vec<(&'static str, Mutation, [bool; 3])> {
    vec![
        ("fileTableOff_gt_postingOff", |b| b[28..36].copy_from_slice(&(1u64 << 40).to_le_bytes()), [true, true, true]),
        (
            "postingOff_beyond_eof",
            |b| {
                let v = (b.len() + (1 << 20)) as u64;
                b[36..44].copy_from_slice(&v.to_le_bytes())
            },
            [true, true, true],
        ),
        (
            "symbolOff_beyond_eof",
            |b| {
                let v = (b.len() + (1 << 20)) as u64;
                b[48..56].copy_from_slice(&v.to_le_bytes())
            },
            [false, true, true],
        ),
        ("numNameKeys_huge", |b| b[64..68].copy_from_slice(&(1u32 << 30).to_le_bytes()), [false, true, false]),
        ("numTrigrams_huge", |b| b[16..20].copy_from_slice(&(1u32 << 30).to_le_bytes()), [false, true, true]),
    ]
}

#[test]
fn readers_corrupt_header_no_panic() {
    let _g = shared();
    let good = good_index_bytes();
    for (name, mutate, must_fail) in corrupt_cases() {
        let mut data = good.clone();
        mutate(&mut data);
        let dir = TempDir::new();
        let d = dir.path();
        fs::write(d.join(TRIGRAM_FILE), &data).unwrap();
        let run = |label: &str, f: &dyn Fn() -> bool, must: bool| {
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .unwrap_or_else(|_| panic!("{label} panicked on {name}"));
            assert!(!(must && ok), "{label} accepted {name}");
        };
        run("LoadFileTable", &|| load_file_table(d).is_some(), must_fail[0]);
        run("Unmarshal", &|| matches!(load_index(d, true), Ok(Some(_))), must_fail[1]);
        run("UnmarshalTrigrams", &|| matches!(load_index(d, false), Ok(Some(_))), must_fail[2]);
        // Every corruption breaks the header's layout.
        run("ReadHeader", &|| read_header(d).is_some(), true);
        run("ReadHeaderBytes", &|| read_header_bytes(&data).is_some(), true);
        run("IndexLoads", &|| index_loads(d), must_fail[1]);
        // The other readers of the file only must not panic.
        run("Query", &|| query(d, &query_trigrams(b"Foo")).is_some(), false);
        run("ContentFilter", &|| with_content_filter(d, &query_trigrams(b"Foo"), |m| m.is_some()), false);
        run("StatChanges", &|| stat_changes(d, d).is_some(), false);
    }
}

#[test]
fn decode_posting_corrupt_count_is_bounded() {
    let got = decode_posting(&[1, 1, 1], 0, 1 << 31);
    assert_eq!(got, vec![1, 2, 3]);
    assert!(got.capacity() <= 3, "cap {}", got.capacity());
}

// ---------------------------------------------- lock_blocking_test.go

#[test]
fn blocking_tick_lock_waits_for_holder() {
    let _g = shared();
    let t = TempDir::new();
    let rnav_dir = t.path().join(".rnav");
    let held = lock_file(&rnav_dir, true).expect("blocking lock");
    assert!(lock_file(&rnav_dir, false).is_none(), "non-blocking tick lock succeeded while held");
    let (tx, rx) = std::sync::mpsc::channel();
    let dir2 = rnav_dir.clone();
    let h = std::thread::spawn(move || {
        let l = lock_file(&dir2, true);
        tx.send((l.is_some(), std::time::Instant::now())).unwrap();
    });
    std::thread::sleep(Duration::from_millis(100));
    let released = std::time::Instant::now();
    drop(held);
    let (ok, at) = rx.recv_timeout(Duration::from_secs(5)).expect("second acquire never returned");
    assert!(ok);
    assert!(at >= released, "second acquire did not wait for the holder");
    h.join().unwrap();
}

// ------------------------------------------------------- mmap_test.go

#[test]
fn map_read_only() {
    let t = TempDir::new();
    let p = t.path().join("f");
    fs::write(&p, "hello, mapped world").unwrap();
    let f = fs::File::open(&p).unwrap();
    let m = crate::fsx::map_read(&f).unwrap();
    assert_eq!(&m[..], b"hello, mapped world");
}

// ---------------------------------------------------- phantom_test.go

/// TestPhantomSymbols_PruneOnDelete: a deleted file's symbols leave the
/// symbol table on the next tick.
#[test]
fn phantom_symbols_prune_on_delete() {
    let _g = shared();
    let (t, rnav_dir) = patch_repo(&[
        ("alive.go", "package a\nfunc aliveSymbol() {}\n"),
        ("phantom.go", "package a\nfunc phantomSymbol() {}\n"),
    ]);
    let root = t.path();
    assert_eq!(defined_in(&load(&rnav_dir), "phantomSymbol"), ["phantom.go"]);
    fs::remove_file(root.join("phantom.go")).unwrap();
    bump_git_index(root, "xx");
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    let l = load(&rnav_dir);
    assert!(defined_in(&l, "phantomSymbol").is_empty(), "phantom-symbols regression");
    assert_eq!(defined_in(&l, "aliveSymbol"), ["alive.go"]);
    assert!(!file_paths(&l).contains(&"phantom.go"));
}

// ----------------------------------------------- patch_extract_test.go

#[test]
fn patch_symbols_modify_reextracts() {
    let _g = shared();
    let (t, rnav_dir) = patch_repo(&[("a.go", "package a\nfunc foo() {}\n")]);
    let root = t.path();
    assert_eq!(defined_in(&load(&rnav_dir), "foo"), ["a.go"]);
    write(root, "a.go", b"package a\nfunc bar() {}\n");
    bump_git_index(root, "xx");
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    let l = load(&rnav_dir);
    assert!(defined_in(&l, "foo").is_empty(), "stale symbol not pruned");
    assert_eq!(defined_in(&l, "bar"), ["a.go"]);
}

#[test]
fn patch_symbols_add_reextracts() {
    let _g = shared();
    let (t, rnav_dir) = patch_repo(&[("existing.go", "package a\nfunc existingFn() {}\n")]);
    let root = t.path();
    write(root, "added.go", b"package a\nfunc baz() {}\n");
    bump_git_index(root, "xx");
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    let l = load(&rnav_dir);
    assert_eq!(defined_in(&l, "baz"), ["added.go"]);
    assert_eq!(defined_in(&l, "existingFn"), ["existing.go"]);
    assert!(file_paths(&l).contains(&"added.go"));
}

#[test]
fn patch_symbols_nil_extractor_drops_without_replacement() {
    let _g = shared();
    let (t, rnav_dir) = patch_repo(&[("a.go", "package a\nfunc foo() {}\n")]);
    let root = t.path();
    write(root, "a.go", b"package a\nfunc bar() {}\n");
    bump_git_index(root, "xx");
    incremental_tick(root, &rnav_dir, None).unwrap();
    let l = load(&rnav_dir);
    assert!(defined_in(&l, "foo").is_empty(), "dirty symbols not dropped");
    assert!(defined_in(&l, "bar").is_empty(), "nil extractor should not re-extract");
}

/// TestSymbolsComplete_Flag, "text-only repo, with extractor".
#[test]
fn symbols_complete_flag_text_only_repo() {
    let _g = shared();
    let (t, rnav_dir) = patch_repo(&[("README.md", "just text\n"), ("notes.txt", "more text\n")]);
    let root = t.path();
    let h = header(&rnav_dir);
    assert!(h.num_symbols == 0 && h.flags & FLAG_SYMBOLS_COMPLETE != 0);
    assert!(has_complete_symbols(&rnav_dir) && !has_symbol_index(&rnav_dir));
    // An edit keeps it complete.
    write(root, "notes.txt", b"changed text\n");
    bump_git_index(root, "1");
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    let h = header(&rnav_dir);
    assert!(h.num_symbols == 0 && h.flags & FLAG_SYMBOLS_COMPLETE != 0, "after a text edit: {h:?}");
    // The first source file: the tick adds its symbols.
    write(root, "a.go", b"package a\nfunc first() {}\n");
    bump_git_index(root, "22");
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    let h = header(&rnav_dir);
    assert!(h.num_symbols == 1 && h.flags & FLAG_SYMBOLS_COMPLETE != 0, "after adding a.go: {h:?}");
    assert_eq!(defined_in(&load(&rnav_dir), "first"), ["a.go"]);
    // A tick without the extractor clears the flag.
    write(root, "notes.txt", b"again\n");
    bump_git_index(root, "333");
    incremental_tick(root, &rnav_dir, None).unwrap();
    assert!(header(&rnav_dir).flags & FLAG_SYMBOLS_COMPLETE == 0);
    assert!(!has_complete_symbols(&rnav_dir));
}

/// TestSymbolsComplete_Flag, "trigram-only build".
#[test]
fn symbols_complete_flag_trigram_only_build() {
    let _g = shared();
    let (t, rnav_dir) = patch_repo(&[]);
    let root = t.path();
    write(root, "a.go", b"package a\nfunc foo() {}\n");
    assert_eq!(build_full_from_walk(root, &rnav_dir, None), Ok(true));
    let h = header(&rnav_dir);
    assert!(h.num_symbols == 0 && h.flags & FLAG_SYMBOLS_COMPLETE == 0 && !has_complete_symbols(&rnav_dir));
    // A tick with the extractor must not start a partial symbol table.
    write(root, "b.go", b"package a\nfunc bar() {}\n");
    bump_git_index(root, "4444");
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    let h = header(&rnav_dir);
    assert!(h.num_symbols == 0 && h.flags & FLAG_SYMBOLS_COMPLETE == 0, "tick of a trigram-only index: {h:?}");
    // A full build with the extractor re-extracts every file.
    assert_eq!(build_full_from_walk(root, &rnav_dir, Some(func_extract)), Ok(true));
    let h = header(&rnav_dir);
    assert!(h.num_symbols == 2 && h.flags & FLAG_SYMBOLS_COMPLETE != 0, "full build over it: {h:?}");
}

// ----------------------------------------------- patch_helpers_test.go
//
// rebuildFileTable / rebuildTrigramMap / rebuildSymbolTable are inlined in
// patch_dirty_files: each case patches a seeded index and reads it back.

/// A root with these files on disk and an index seeded over it.
fn seeded(
    on_disk: &[(&str, &[u8])],
    files: &[FileEntry],
    tris: &[(u32, Vec<u32>)],
    syms: &[SymEntry],
    flags: u32,
) -> (TempDir, TempDir) {
    let (root, rnav) = (TempDir::new(), TempDir::new());
    for (rel, body) in on_disk {
        write(root.path(), rel, body);
    }
    seed_index(rnav.path(), files, tris, syms, flags);
    (root, rnav)
}

fn dirty(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn rebuild_file_table_drops_deleted() {
    let files = [fe("a.go", 1, 10), fe("b.go", 2, 20), fe("c.go", 3, 30)];
    let syms = [entry(0, "A", 1), entry(1, "B", 1), entry(2, "C", 1)];
    let (root, rnav) = seeded(&[], &files, &[], &syms, FLAG_SYMBOLS_COMPLETE);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["b.go"]), Some(func_extract)).unwrap();
    let l = load(rnav.path());
    let got: Vec<_> = l.files.iter().map(|f| (f.path.as_str(), f.mtime, f.size)).collect();
    assert_eq!(got, [("a.go", 1, 10), ("c.go", 3, 30)]);
    // TestRebuildSymbolTable_RemapsAfterDeletion: C moves from id 2 to 1.
    let ids: Vec<_> =
        l.symbols.iter().map(|s| (String::from_utf8_lossy(&s.sym.name).into_owned(), s.file_id)).collect();
    assert_eq!(ids, [("A".to_string(), 0), ("C".to_string(), 1)]);
}

#[test]
fn rebuild_file_table_replaces_modified_and_appends_new() {
    let files = [fe("a.go", 1, 10), fe("b.go", 2, 20)];
    let (root, rnav) =
        seeded(&[("b.go", b"package b\nfunc B() {}\n"), ("new.go", b"x")], &files, &[], &[], FLAG_SYMBOLS_COMPLETE);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["b.go", "new.go"]), Some(func_extract)).unwrap();
    let l = load(rnav.path());
    assert_eq!(file_paths(&l), ["a.go", "b.go", "new.go"]);
    assert_eq!((l.files[0].mtime, l.files[0].size), (1, 10), "a.go disturbed");
    let md = fs::metadata(root.path().join("b.go")).unwrap();
    assert_eq!((l.files[1].mtime, l.files[1].size), (mtime_nanos(&md), md.len() as i64), "b.go not replaced in place");
    assert_eq!(l.files[2].size, 1);
    // TestRebuildSymbolTable_CompleteEmptyIndexStartsTable: a complete,
    // empty table takes the patched file's symbols and stays complete.
    assert_eq!(defined_in(&l, "B"), ["b.go"]);
    assert!(l.header.flags & FLAG_SYMBOLS_COMPLETE != 0 && l.header.num_name_keys == 1);
}

#[test]
fn rebuild_trigram_map_filters_deleted_and_dirty() {
    // a.go (0) is modified to hold only "new", b.go (1) is deleted, c.go (2)
    // is unchanged; "abc" was in all three, "xyz" only in b.go.
    let files = [fe("a.go", 1, 1), fe("b.go", 1, 1), fe("c.go", 1, 1)];
    let tris = [(tri(b"abc"), vec![0, 1, 2]), (tri(b"xyz"), vec![1])];
    let (root, rnav) = seeded(&[("a.go", b"new")], &files, &tris, &[], 0);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["a.go", "b.go"]), None).unwrap();
    let l = load(rnav.path());
    assert_eq!(file_paths(&l), ["a.go", "c.go"]);
    assert_eq!(posting(&l, tri(b"abc")), Some(vec![1]), "abc keeps only c.go, at its new id");
    assert_eq!(posting(&l, tri(b"xyz")), None, "xyz must be dropped");
    assert_eq!(posting(&l, tri(b"new")), Some(vec![0]), "new comes from a.go's patch");
}

#[test]
fn rebuild_trigram_map_unchanged_files_get_remapped_ids() {
    let files = [fe("a.go", 1, 1), fe("b.go", 1, 1), fe("c.go", 1, 1)];
    let (root, rnav) = seeded(&[], &files, &[(tri(b"foo"), vec![0, 2])], &[], 0);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["b.go"]), None).unwrap();
    assert_eq!(posting(&load(rnav.path()), tri(b"foo")), Some(vec![0, 1]), "ids must remap from {{0,2}} to {{0,1}}");
}

/// TestRebuildFileTable_IDMappingsAreSelfConsistent: after a delete, a
/// replace and an append, every posting and symbol points at its own file.
#[test]
fn rebuild_ids_are_self_consistent() {
    let files = [fe("a.go", 1, 1), fe("b.go", 1, 1), fe("c.go", 1, 1), fe("d.go", 1, 1)];
    let tris = [(tri(b"aaa"), vec![0]), (tri(b"ddd"), vec![3]), (tri(b"bbb"), vec![1])];
    let syms = [entry(0, "inA", 1), entry(1, "inB", 1), entry(2, "inC", 1), entry(3, "inD", 1)];
    let on_disk: &[(&str, &[u8])] = &[("new.go", b"nnn func inNew("), ("c.go", b"ccc func inC2(")];
    let (root, rnav) = seeded(on_disk, &files, &tris, &syms, FLAG_SYMBOLS_COMPLETE);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["b.go", "c.go", "new.go"]), Some(func_extract)).unwrap();
    let l = load(rnav.path());
    assert_eq!(file_paths(&l), ["a.go", "c.go", "d.go", "new.go"]);
    for (t, path) in [(b"aaa", "a.go"), (b"ddd", "d.go"), (b"ccc", "c.go"), (b"nnn", "new.go")] {
        let ids = posting(&l, tri(t)).unwrap_or_default();
        let paths: Vec<_> = ids.iter().map(|&i| l.files[i as usize].path.as_str()).collect();
        assert_eq!(paths, [path], "{}", String::from_utf8_lossy(t));
    }
    assert_eq!(posting(&l, tri(b"bbb")), None);
    for (name, path) in [("inA", "a.go"), ("inC2", "c.go"), ("inD", "d.go"), ("inNew", "new.go")] {
        assert_eq!(defined_in(&l, name), [path]);
    }
    assert!(defined_in(&l, "inB").is_empty() && defined_in(&l, "inC").is_empty());
}

#[test]
fn rebuild_symbol_table_not_kept_when_old_has_none() {
    // Not complete, no symbols: a tick never starts a symbol table.
    let (root, rnav) = seeded(&[("a.go", b"func Foo(")], &[fe("a.go", 1, 1)], &[], &[], 0);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["a.go"]), Some(func_extract)).unwrap();
    let h = header(rnav.path());
    assert!(h.num_symbols == 0 && h.num_name_keys == 0 && h.flags & FLAG_SYMBOLS_COMPLETE == 0, "{h:?}");
}

#[test]
fn rebuild_symbol_table_nil_extractor_drops_dirty() {
    let (root, rnav) =
        seeded(&[("a.go", b"func Foo(")], &[fe("a.go", 1, 1)], &[], &[entry(0, "Foo", 1)], FLAG_SYMBOLS_COMPLETE);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["a.go"]), None).unwrap();
    let l = load(rnav.path());
    assert!(l.symbols.is_empty(), "{:?}", l.symbols);
    assert!(l.header.flags & FLAG_SYMBOLS_COMPLETE == 0);
}

#[test]
fn rebuild_symbol_table_extractor_merges_fresh_with_remapped() {
    let files = [fe("a.go", 1, 1), fe("b.go", 1, 1)];
    let syms = [entry(0, "OldFoo", 1), entry(1, "Bar", 1)];
    let (root, rnav) = seeded(&[("a.go", b"func NewFoo(")], &files, &[], &syms, FLAG_SYMBOLS_COMPLETE);
    patch_dirty_files(root.path(), rnav.path(), &dirty(&["a.go"]), Some(func_extract)).unwrap();
    let l = load(rnav.path());
    assert!(defined_in(&l, "OldFoo").is_empty());
    assert_eq!(defined_in(&l, "NewFoo"), ["a.go"]);
    assert_eq!(defined_in(&l, "Bar"), ["b.go"]);
    assert!(l.header.flags & FLAG_SYMBOLS_COMPLETE != 0);
}

#[test]
fn collect_patches_stat_failure_marks_deleted() {
    let root = TempDir::new();
    let (patches, deleted) = collect_patches(root.path(), &dirty(&["missing.go"]), None);
    assert!(patches.is_empty());
    assert!(deleted.contains("missing.go"));
}

#[test]
fn collect_patches_readable_file() {
    fn foo(_: &str, _: &[u8]) -> Vec<Sym> {
        vec![sym("Foo", 0, 0, 0, 0)]
    }
    let root = TempDir::new();
    write(root.path(), "a.go", b"package a\nfunc Foo() {}\n");
    let (patches, deleted) = collect_patches(root.path(), &dirty(&["a.go"]), None);
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].0.path, "a.go");
    assert!(!patches[0].1.is_empty(), "expected trigrams");
    assert!(patches[0].2.is_empty(), "no extractor, no symbols");
    assert!(deleted.is_empty());
    let (patches, _) = collect_patches(root.path(), &dirty(&["a.go"]), Some(foo));
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].2, [sym("Foo", 0, 0, 0, 0)], "extractor output lost");
}

#[test]
fn collect_patches_binary_file_recorded_without_trigrams() {
    let root = TempDir::new();
    write(root.path(), "blob.bin", &[0, 1, 2, 3]);
    let (patches, deleted) = collect_patches(root.path(), &dirty(&["blob.bin"]), Some(func_extract));
    assert_eq!(patches.len(), 1);
    assert_eq!((patches[0].0.path.as_str(), patches[0].0.size), ("blob.bin", 4));
    assert!(patches[0].1.is_empty() && patches[0].2.is_empty());
    assert!(!deleted.contains("blob.bin"));
}

#[test]
fn stat_changes_binary_file_is_not_perpetually_added() {
    let _g = shared();
    let (root, rnav) = (TempDir::new(), TempDir::new());
    write(root.path(), "a.go", b"package a\n");
    write(root.path(), "tool.o", b"\x7fELF\x00\x00");
    assert_eq!(build_full_from_walk(root.path(), rnav.path(), None), Ok(true));
    assert_eq!(file_paths(&load(rnav.path())), ["a.go", "tool.o"]);
    if let Some((d, _)) = stat_changes(root.path(), rnav.path()) {
        assert!(
            d.added.is_empty() && d.modified.is_empty() && d.deleted.is_empty(),
            "unchanged tree reported as changed"
        );
    }
}

#[cfg(unix)]
#[test]
fn stat_changes_ignores_what_the_walk_skips() {
    let _g = shared();
    let (root, rnav) = (TempDir::new(), TempDir::new());
    let r = root.path();
    write(r, ".gitignore", b"*.log\n");
    write(r, "a.go", b"package a\n");
    assert_eq!(build_full_from_walk(r, rnav.path(), None), Ok(true));
    std::thread::sleep(Duration::from_millis(10));
    write(r, "debug.log", b"noise");
    write(r, "huge.txt", &vec![0u8; 2 << 20]);
    std::os::unix::fs::symlink("a.go", r.join("alias.go")).unwrap();
    if let Some((d, _)) = stat_changes(r, rnav.path()) {
        assert!(d.added.is_empty(), "walk-skipped paths reported as added: {:?}", d.added);
    }
    write(r, "b.go", b"package a\n");
    let (d, _) = stat_changes(r, rnav.path()).expect("changes");
    assert_eq!(d.added, ["b.go"]);
}

// ---------------------------------------------------------- stat_test.go

/// TestStatChanges_PrunesAlwaysIgnoredEntries: an index from before the
/// always-ignored policy holds a `.claude/worktrees/...` path (seeded: no
/// Rust walk indexes one); a stat pass reports it deleted although it
/// exists.
#[test]
fn stat_changes_prunes_always_ignored_entries() {
    let root = TempDir::new();
    let r = root.path();
    let rnav_dir = r.join(".rnav");
    write(r, ".git/index", b"x");
    let stale = ".claude/worktrees/agent-foo/AGENTS.md";
    write(r, "alive.go", b"package a\n");
    write(r, stale, b"stale\n");
    let stat = |rel: &str| {
        let md = fs::metadata(r.join(rel)).unwrap();
        fe(rel, mtime_nanos(&md), md.len() as i64)
    };
    seed_index(&rnav_dir, &[stat(stale), stat("alive.go")], &[], &[], 0);
    assert!(load_file_table(&rnav_dir).unwrap().iter().any(|f| f.path == stale));
    let (d, _) = stat_changes(r, &rnav_dir).expect("changes");
    assert!(d.deleted.iter().any(|p| p == stale), "{:?}", d.deleted);
    assert!(!d.deleted.iter().any(|p| p == "alive.go"), "{:?}", d.deleted);
}

#[test]
fn stat_changes_skips_ignored_dirs_in_new_scan() {
    let _g = shared();
    let root = TempDir::new();
    let r = root.path();
    let rnav_dir = r.join(".rnav");
    write(r, ".git/index", b"x");
    write(r, "alive.go", b"package a\n");
    assert_eq!(build_full_from_walk(r, &rnav_dir, None), Ok(true));
    write(r, ".claude/worktrees/agent-foo/AGENTS.md", b"new\n");
    let (d, _) = stat_changes(r, &rnav_dir).expect("changes");
    assert!(!d.added.iter().any(|p| p.contains(".claude")), "{:?}", d.added);
}

// ----------------------------------------------------- tick_lock_test.go

#[test]
fn tick_lock_acquire_release_reacquire() {
    let _g = shared();
    let t = TempDir::new();
    let rnav_dir = t.path().join(".rnav");
    drop(lock_file(&rnav_dir, false).expect("first acquire"));
    drop(lock_file(&rnav_dir, false).expect("re-acquire after release"));
    // The lock file stays: removing it would race another acquirer.
    assert!(rnav_dir.join(TICK_LOCK_FILE).exists());
}

#[test]
fn tick_lock_contention() {
    let _g = shared();
    let t = TempDir::new();
    let rnav_dir = t.path().join(".rnav");
    let _held = lock_file(&rnav_dir, false).expect("primary acquire");
    // Each acquire opens its own file description: contention is visible
    // within one process (flock on Unix, LockFileEx on Windows).
    assert!(lock_file(&rnav_dir, false).is_none(), "second try-lock succeeded while held");
}

#[test]
fn tick_lock_serializes_holders() {
    let _g = shared();
    let t = TempDir::new();
    let rnav_dir = t.path().join(".rnav");
    let active = AtomicUsize::new(0);
    let max_active = AtomicUsize::new(0);
    let wins = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..16 {
            s.spawn(|| {
                let deadline = std::time::Instant::now() + Duration::from_millis(200);
                while std::time::Instant::now() < deadline {
                    let Some(l) = lock_file(&rnav_dir, false) else {
                        std::thread::sleep(Duration::from_millis(2));
                        continue;
                    };
                    let n = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(n, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(5));
                    active.fetch_sub(1, Ordering::SeqCst);
                    drop(l);
                    wins.fetch_add(1, Ordering::SeqCst);
                    return;
                }
            });
        }
    });
    assert!(max_active.load(Ordering::SeqCst) <= 1, "lock permitted concurrent holders");
    assert!(wins.load(Ordering::SeqCst) > 0, "no thread ever acquired the lock");
}

const HELPER_ENV: &str = "RNAV_TICK_LOCK_TEST";

/// TestTickLock_MultiProcess: children of this test binary race for the
/// try-lock; exactly one wins. Each child marks itself ready, and the
/// barrier opens once all are, so none starts after the winner let go.
#[test]
fn tick_lock_multi_process() {
    let _g = FORK_GUARD.write().unwrap_or_else(|e| e.into_inner());
    let exe = std::env::current_exe().unwrap();
    let t = TempDir::new();
    let rnav_dir = t.path().join(".rnav");
    fs::create_dir_all(&rnav_dir).unwrap();
    let barrier = rnav_dir.join("barrier");
    const N: usize = 6;
    let mut children = Vec::new();
    for _ in 0..N {
        let c = std::process::Command::new(&exe)
            .args(["--exact", "index::gotests_store::tick_lock_helper_entry", "--test-threads=1", "--nocapture"])
            .env(HELPER_ENV, "1")
            .env("RNAV_TICK_LOCK_DIR", &rnav_dir)
            .env("RNAV_TICK_LOCK_BARRIER", &barrier)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        children.push(c);
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let ready = fs::read_dir(&rnav_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("ready."))
            .count();
        if ready == N || std::time::Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::write(&barrier, "go").unwrap();
    let (mut wins, mut losses) = (0, 0);
    for c in children {
        let out = c.wait_with_output().unwrap();
        match out.status.code() {
            Some(0) => wins += 1,
            Some(2) => losses += 1,
            other => panic!("child exited {other:?}: {}", String::from_utf8_lossy(&out.stderr)),
        }
    }
    assert_eq!((wins, losses), (1, N - 1), "want exactly one lock winner");
    let holder = fs::read_to_string(rnav_dir.join("holder")).unwrap();
    assert!(!holder.trim().is_empty());
}

/// TestTickLock_HelperEntry: a no-op unless run by tick_lock_multi_process.
#[test]
fn tick_lock_helper_entry() {
    if std::env::var_os(HELPER_ENV).is_none_or(|v| v != "1") {
        return;
    }
    let (Some(dir), Some(barrier)) =
        (std::env::var_os("RNAV_TICK_LOCK_DIR"), std::env::var_os("RNAV_TICK_LOCK_BARRIER"))
    else {
        std::process::exit(3)
    };
    let (dir, barrier) = (PathBuf::from(dir), PathBuf::from(barrier));
    fs::write(dir.join(format!("ready.{}", std::process::id())), "").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !barrier.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let Some(lock) = lock_file(&dir, false) else { std::process::exit(2) };
    fs::write(dir.join("holder"), format!("{}\n", std::process::id())).unwrap();
    // Hold it long enough for every racer to see it taken.
    std::thread::sleep(Duration::from_millis(500));
    drop(lock);
    std::process::exit(0);
}

// --------------------------------------------------- tick_newdir_test.go

struct TickRepo {
    _t: TempDir,
    root: PathBuf,
    rnav_dir: PathBuf,
}

fn tick_repo(files: &[(&str, &str)]) -> TickRepo {
    let t = TempDir::new();
    let root = t.path().to_path_buf();
    let rnav_dir = root.join(".rnav");
    fs::create_dir_all(&rnav_dir).unwrap();
    for (rel, body) in files {
        write(&root, rel, body.as_bytes());
    }
    assert_eq!(build_full_from_walk(&root, &rnav_dir, Some(func_extract)), Ok(true));
    TickRepo { _t: t, root, rnav_dir }
}

impl TickRepo {
    fn write(&self, rel: &str, body: &str) {
        write(&self.root, rel, body.as_bytes());
    }
    fn rename(&self, from: &str, to: &str) {
        let dst = self.root.join(to);
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        fs::rename(self.root.join(from), dst).unwrap();
    }
    /// A reconciling tick, as a command runs one once WALK_TTL has passed.
    fn tick(&self) {
        let stamp = self.rnav_dir.join(WALK_STAMP_FILE);
        if stamp.exists() {
            set_mtime(&stamp, SystemTime::now() - WALK_TTL - Duration::from_secs(1));
        }
        assert!(staleness(&self.root, &self.rnav_dir), "tick would fast-path");
        incremental_tick(&self.root, &self.rnav_dir, Some(func_extract)).unwrap();
    }
    fn want(&self, name: &str, files: &[&str]) {
        assert_eq!(defined_in(&load(&self.rnav_dir), name), files, "{name}");
    }
}

const NESTED: &[(&str, &str)] = &[("a/b/x.go", "package b\nfunc InX() {}\n")];

#[test]
fn tick_new_sibling_dir_under_fileless_parent() {
    let _g = shared();
    for prior_tick in [false, true] {
        let r = tick_repo(NESTED);
        if prior_tick {
            r.tick();
        }
        r.write("a/new1/y.go", "package new1\nfunc InSiblingNewDir() {}\n");
        r.tick();
        r.want("InSiblingNewDir", &["a/new1/y.go"]);
        r.want("InX", &["a/b/x.go"]);
    }
}

#[test]
fn tick_new_dir_at_fileless_root() {
    let _g = shared();
    let r = tick_repo(NESTED);
    r.tick();
    r.write("top/q.go", "package top\nfunc InTop() {}\n");
    r.write("root.go", "package root\nfunc InRoot() {}\n");
    r.tick();
    r.want("InTop", &["top/q.go"]);
    r.want("InRoot", &["root.go"]);
}

#[test]
fn tick_nested_new_dirs() {
    let _g = shared();
    let r = tick_repo(NESTED);
    r.tick();
    r.write("a/b/c/d/e/deep.go", "package e\nfunc InDeep() {}\n");
    r.write("a/n1/n2/mid.go", "package n2\nfunc InMid() {}\n");
    r.tick();
    r.want("InDeep", &["a/b/c/d/e/deep.go"]);
    r.want("InMid", &["a/n1/n2/mid.go"]);
}

#[test]
fn tick_file_later_added_to_empty_new_dir() {
    let _g = shared();
    let r = tick_repo(NESTED);
    r.tick();
    fs::create_dir_all(r.root.join("a/empty/deeper")).unwrap();
    r.tick();
    r.tick();
    r.write("a/empty/deeper/late.go", "package deeper\nfunc InLate() {}\n");
    r.tick();
    r.want("InLate", &["a/empty/deeper/late.go"]);
    // Once it holds an indexed file the directory needn't be watched.
    r.tick();
    assert_eq!(read_walk_stamp(&r.rnav_dir).1, Vec::<String>::new());
}

#[test]
fn tick_renamed_dir() {
    let _g = shared();
    let r = tick_repo(&[("a/b/x.go", "package b\nfunc InX() {}\n"), ("a/b/s/z.go", "package s\nfunc InZ() {}\n")]);
    r.tick();
    r.rename("a/b", "a/c");
    r.tick();
    r.want("InX", &["a/c/x.go"]);
    r.want("InZ", &["a/c/s/z.go"]);
}

#[test]
fn tick_moved_dir_to_new_parent() {
    let _g = shared();
    let r = tick_repo(&[
        ("a/b/x.go", "package b\nfunc InX() {}\n"),
        ("keep/k.go", "package keep\nfunc InK() {}\n"),
        ("a/b/s/z.go", "package s\nfunc InZ() {}\n"),
    ]);
    r.tick();
    r.rename("a/b", "elsewhere/deep/b");
    r.tick();
    r.want("InX", &["elsewhere/deep/b/x.go"]);
    r.want("InZ", &["elsewhere/deep/b/s/z.go"]);
    r.want("InK", &["keep/k.go"]);
}

#[test]
fn tick_deleted_dir() {
    let _g = shared();
    let r = tick_repo(&[
        ("a/b/x.go", "package b\nfunc InX() {}\n"),
        ("a/b/s/z.go", "package s\nfunc InZ() {}\n"),
        ("keep/k.go", "package keep\nfunc InK() {}\n"),
    ]);
    r.tick();
    fs::remove_dir_all(r.root.join("a")).unwrap();
    r.tick();
    r.want("InX", &[]);
    r.want("InZ", &[]);
    r.want("InK", &["keep/k.go"]);
}

#[test]
fn tick_new_file_then_newer_edit_in_same_dir() {
    let _g = shared();
    let r = tick_repo(&[("a/x.go", "package a\nfunc InX() {}\n"), ("a/w.go", "package a\nfunc InW() {}\n")]);
    r.tick();
    r.write("a/y.go", "package a\nfunc InY() {}\n");
    r.write("a/w.go", "package a\nfunc InW2() {}\n");
    set_mtime(&r.root.join("a/w.go"), SystemTime::now() + Duration::from_secs(3600));
    patch_dirty_files(&r.root, &r.rnav_dir, &dirty(&["a/w.go"]), Some(func_extract)).unwrap();
    r.want("InW2", &["a/w.go"]);
    r.tick();
    r.want("InW2", &["a/w.go"]);
    r.want("InY", &["a/y.go"]);
}

#[test]
fn tick_new_dirs_follow_walk_policy() {
    let _g = shared();
    let r = tick_repo(&[(".gitignore", "ignored/\n"), ("a/b/x.go", "package b\nfunc InX() {}\n")]);
    r.tick();
    r.write("a/.hidden/h.go", "package h\nfunc InHidden() {}\n");
    r.write("a/build/g.go", "package g\nfunc InBuild() {}\n");
    r.write("a/ignored/i.go", "package i\nfunc InIgnored() {}\n");
    fs::create_dir_all(r.root.join("a/ignored/empty")).unwrap();
    r.tick();
    r.want("InHidden", &["a/.hidden/h.go"]);
    r.want("InBuild", &["a/build/g.go"]);
    r.want("InIgnored", &[]);
    r.tick();
    assert_eq!(read_walk_stamp(&r.rnav_dir).1, Vec::<String>::new(), "ignored dirs are not watched");
}

#[test]
fn read_walk_stamp_legacy_or_missing() {
    let t = TempDir::new();
    let d = t.path();
    assert_eq!(read_walk_stamp(d), (0, Vec::new()), "missing stamp");
    stamp_walk(d); // legacy: empty content
    assert_eq!(read_walk_stamp(d), (0, Vec::new()), "empty stamp");
    record_walk(d, 1234567890, &dirty(&["a/empty", "b"]));
    assert_eq!(read_walk_stamp(d), (1234567890, dirty(&["a/empty", "b"])));
}

// ---------------------------------------------------------- tick_test.go

/// TestStaleness_WalkTTLCatchesExternalEdits: in a repo without .git, an
/// edit nobody reports is picked up once the walk stamp is older than
/// WALK_TTL, and the reconciling tick restarts the clock.
#[test]
fn staleness_walk_ttl_catches_external_edits() {
    let _g = shared();
    let t = TempDir::new();
    let root = t.path();
    let rnav_dir = root.join(".rnav");
    write(root, "a.go", b"package a\nfunc oldName() {}\n");
    assert_eq!(build_full_from_walk(root, &rnav_dir, Some(func_extract)), Ok(true));
    write(root, "a.go", b"package a\nfunc renamedName() {}\n");
    // Within the TTL the fast path holds.
    stamp_walk(&rnav_dir);
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    assert_eq!(defined_in(&load(&rnav_dir), "oldName"), ["a.go"], "inside WALK_TTL the tick should fast-path");
    // Past it the tick reconciles.
    set_mtime(&rnav_dir.join(WALK_STAMP_FILE), SystemTime::now() - WALK_TTL - Duration::from_secs(1));
    incremental_tick(root, &rnav_dir, Some(func_extract)).unwrap();
    let l = load(&rnav_dir);
    assert!(defined_in(&l, "oldName").is_empty(), "external edit invisible");
    assert_eq!(defined_in(&l, "renamedName"), ["a.go"]);
    assert!(!staleness(root, &rnav_dir), "tick did not restart the walk-TTL clock");
}

/// TestIncrementalTick_DefersSmallPatchOnLargeIndex.
#[test]
fn incremental_tick_defers_small_patch_on_large_index() {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            DEFER_LIMITS.with(|c| c.set(None));
        }
    }
    let _g = shared();
    let (root, rnav) = (TempDir::new(), TempDir::new());
    let (r, d) = (root.path(), rnav.path());
    write(r, "a.go", b"package a\nfunc Alpha() {}\n");
    write(r, "b.go", b"package a\nfunc Beta() {}\n");
    assert_eq!(build_full_from_walk(r, d, None), Ok(true));
    let _reset = Reset;
    DEFER_LIMITS.with(|c| c.set(Some((0, 1)))); // every index is "large"; cap of one file
    let idx = d.join(TRIGRAM_FILE);
    let before = fs::read(&idx).unwrap();
    std::thread::sleep(Duration::from_millis(10));
    write(r, "a.go", b"package a\nfunc AlphaRenamed() {}\n");
    let _ = fs::remove_file(d.join(WALK_STAMP_FILE)); // force a reconcile
    incremental_tick(r, d, None).unwrap();
    assert_eq!(tracker_dirty(d), ["a.go"], "want a.go pending");
    let after = fs::read(&idx).unwrap();
    assert!(before[HEADER..] == after[HEADER..], "index body rewritten for a deferred change");
    // A second changed file exceeds the cap: both are patched, the tracker cleared.
    write(r, "b.go", b"package a\nfunc BetaRenamed() {}\n");
    let _ = fs::remove_file(d.join(WALK_STAMP_FILE));
    incremental_tick(r, d, None).unwrap();
    assert!(tracker_dirty(d).is_empty(), "want tracker cleared after patch");
    if let Some((c, _)) = stat_changes(r, d) {
        assert!(c.modified.is_empty(), "index still stale after patch: {:?}", c.modified);
    }
}

// ----------------------------------- codeindex_test.go, version_test.go

static RACE_CALLS: AtomicUsize = AtomicUsize::new(0);
fn race_extract(_: &str, _: &[u8]) -> Vec<Sym> {
    RACE_CALLS.fetch_add(1, Ordering::SeqCst);
    vec![sym("F", 2, 2, 0, 0)]
}

/// TestEnsureFreshTrigram_FirstBuildRunsOnce, as far as Rust has it: Go's
/// per-process sync.Once makes racing first builds one build (the
/// extractor runs once); Rust has no Once (one command, one call), so
/// racing callers serialize on the tick lock instead. What must hold is the
/// end state: a trusted index with the symbol, whoever built it.
#[test]
fn ensure_fresh_racing_first_builds_end_trusted() {
    let _g = shared();
    let (root, rnav) = (TempDir::new(), TempDir::new());
    write(root.path(), "a.go", b"package p\nfunc F() {}\n");
    std::thread::scope(|s| {
        for _ in 0..16 {
            s.spawn(|| ensure_fresh_with(root.path(), rnav.path(), race_extract).unwrap());
        }
    });
    assert!(trusted(rnav.path()) && has_symbol_index(rnav.path()));
    assert_eq!(defined_in(&load(rnav.path()), "F"), ["a.go"]);
    assert!(RACE_CALLS.load(Ordering::SeqCst) >= 1);
}

/// TestEnsureFreshTrigram_DistinctDirsBuildIndependently.
#[test]
fn ensure_fresh_distinct_dirs_build_independently() {
    let _g = shared();
    let root = TempDir::new();
    write(root.path(), "a.go", b"package p\nfunc F() {}\n");
    for _ in 0..2 {
        let rnav = TempDir::new();
        ensure_fresh_with(root.path(), rnav.path(), race_extract).unwrap();
        assert!(has_symbol_index(rnav.path()));
    }
}

static FOREIGN_CALLS: AtomicUsize = AtomicUsize::new(0);
fn foreign_extract(_: &str, _: &[u8]) -> Vec<Sym> {
    FOREIGN_CALLS.fetch_add(1, Ordering::SeqCst);
    vec![sym("F", 2, 2, 0, 0)]
}

/// TestEnsureFreshTrigram_ForeignIndexIsRebuilt: an index of another format
/// version, or stamped by other extractors, is rebuilt, never read.
#[test]
fn ensure_fresh_foreign_index_is_rebuilt() {
    let _g = shared();
    let (root, rnav) = (TempDir::new(), TempDir::new());
    let d = rnav.path();
    write(root.path(), "a.go", b"package p\nfunc F() {}\n");
    let calls = || FOREIGN_CALLS.load(Ordering::SeqCst);
    let build = || ensure_fresh_with(root.path(), d, foreign_extract).unwrap();
    build();
    assert!(calls() == 1 && has_symbol_index(d), "first build: calls={}", calls());
    build(); // nothing changed: reused, not re-extracted
    assert_eq!(calls(), 1, "unchanged index re-extracted");

    // Another format version on disk: every reader refuses it.
    let idx = d.join(TRIGRAM_FILE);
    let mut data = fs::read(&idx).unwrap();
    data[8..12].copy_from_slice(&(CURRENT_VERSION + 1).to_le_bytes());
    fs::write(&idx, &data).unwrap();
    assert!(!has_symbol_index(d), "HasSymbolIndex accepted a foreign format version");
    assert!(read_header(d).is_none(), "ReadHeader accepted a foreign format version");
    assert!(read_header_bytes(&data).is_none(), "ReadHeaderBytes accepted a foreign format version");
    assert!(load_file_table(d).is_none(), "LoadFileTable accepted a foreign format version");
    assert!(matches!(load_index(d, true), Ok(None)), "Unmarshal accepted a foreign format version");
    assert!(matches!(load_index(d, false), Ok(None)), "UnmarshalTrigrams accepted a foreign format version");
    assert!(query(d, &query_trigrams(b"func")).is_none());
    build();
    assert!(calls() == 2 && has_symbol_index(d), "foreign format: calls={} (want 2, a rebuild)", calls());

    // Same format, another rnav's extractors (or a pre-1.0 stamp): rebuilt.
    for s in ["3", "format 3 extractor 999\n"] {
        fs::write(d.join(STAMP_FILE), s).unwrap();
        let before = calls();
        build();
        assert_eq!(calls(), before + 1, "stamp {s:?}: want a rebuild");
        assert_eq!(fs::read_to_string(d.join(STAMP_FILE)).unwrap(), index_stamp());
    }
}
