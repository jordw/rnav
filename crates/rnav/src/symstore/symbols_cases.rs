//! The symbol table as commands read it: `SymIndex` (loading, the ghost
//! filter, queries with symbol ids), its refusal of corrupt headers, and the
//! per-command `Store` cache over it.

use super::*;
use crate::index::store_cases::{corrupt_cases, entry, fe, good_index_bytes, seed_index, shared, TempDir};
use crate::index::{FileEntry, SymEntry, FLAG_SYMBOLS_COMPLETE};

fn seed(dir: &Path, files: &[FileEntry], syms: &[SymEntry]) {
    seed_index(dir, files, &[], syms, FLAG_SYMBOLS_COMPLETE);
}

/// (name, symbol id in the loaded table) of the hits.
fn query_ids(idx: &SymIndex, name: &str) -> Vec<(String, usize)> {
    idx.query(name.as_bytes())
        .into_iter()
        .map(|s| {
            let id = idx.syms.iter().position(|x| std::ptr::eq(x, s)).unwrap();
            (String::from_utf8_lossy(idx.name(s)).into_owned(), id)
        })
        .collect()
}

fn names(syms: &[SymbolInfo]) -> Vec<String> {
    let mut v: Vec<String> = syms.iter().map(|s| String::from_utf8_lossy(&s.name).into_owned()).collect();
    v.sort();
    v
}

/// The symbol table round trip: written, loaded, queried by name
/// (case-insensitively, as the name hash is).
#[test]
fn symbol_index_round_trip() {
    let d = TempDir::new();
    let syms = [
        SymEntry {
            file_id: 0,
            sym: crate::extract::Sym {
                name: b"hello".to_vec(),
                kind: 0,
                start_line: 3,
                end_line: 5,
                start_byte: 15,
                end_byte: 45,
            },
        },
        SymEntry {
            file_id: 0,
            sym: crate::extract::Sym {
                name: b"Config".to_vec(),
                kind: 2,
                start_line: 7,
                end_line: 10,
                start_byte: 47,
                end_byte: 80,
            },
        },
        SymEntry {
            file_id: 0,
            sym: crate::extract::Sym {
                name: b"hello".to_vec(),
                kind: 0,
                start_line: 20,
                end_line: 22,
                start_byte: 100,
                end_byte: 130,
            },
        },
    ];
    seed(d.path(), &[fe("main.go", 100, 500)], &syms);
    let h = index::read_header(d.path()).unwrap();
    assert_eq!(h.num_symbols, 3);
    let idx = SymIndex::load(d.path()).unwrap();
    assert_eq!(idx.syms.len(), 3);
    assert_eq!((idx.name(&idx.syms[0]), kind_string(idx.syms[0].kind)), (&b"hello"[..], "function"));
    assert_eq!((idx.name(&idx.syms[1]), kind_string(idx.syms[1].kind)), (&b"Config"[..], "struct"));
    assert_eq!(idx.syms[1].start_line, 7);
    assert_eq!(idx.syms[2].end_byte, 130);
    assert_eq!(query_ids(&idx, "hello").len(), 2);
    assert_eq!(query_ids(&idx, "Config").len(), 1);
    assert_eq!(query_ids(&idx, "config").len(), 1);
    assert!(query_ids(&idx, "nonexistent").is_empty());
}

/// Queries pair each hit with its position in the table; a missing name
/// has no hits, an empty table does not load.
#[test]
fn query_symbols_with_ids() {
    let d = TempDir::new();
    seed(d.path(), &[fe("a.go", 0, 100)], &[entry(0, "Alpha", 10), entry(0, "Beta", 20), entry(0, "Alpha", 30)]);
    let idx = SymIndex::load(d.path()).unwrap();
    assert_eq!(query_ids(&idx, "Alpha"), [("Alpha".to_string(), 0), ("Alpha".to_string(), 2)]);
    assert!(query_ids(&idx, "Nope").is_empty());
    let empty = TempDir::new();
    seed(empty.path(), &[fe("a.go", 0, 100)], &[]);
    assert!(SymIndex::load(empty.path()).is_none());
}

/// The table loads only from an index with symbols: no index, an index with
/// symbols, one with none.
#[test]
fn has_symbol_index_only_with_symbols() {
    let empty = TempDir::new();
    assert!(SymIndex::load(empty.path()).is_none());
    let with = TempDir::new();
    seed(with.path(), &[fe("a.go", 0, 10)], &[entry(0, "Foo", 5)]);
    assert!(SymIndex::load(with.path()).is_some());
    let zero = TempDir::new();
    seed(zero.path(), &[fe("a.go", 0, 10)], &[]);
    assert!(SymIndex::load(zero.path()).is_none());
}

/// The whole table and per-name lookups, read from
/// disk by a command's Store, and nothing without an index.
#[test]
fn lookup_and_load_all_from_disk() {
    let (root, d) = (TempDir::new(), TempDir::new());
    let files = [fe("a.go", 0, 100), fe("b.go", 0, 200)];
    seed(d.path(), &files, &[entry(0, "Foo", 10), entry(1, "Bar", 20), entry(1, "Foo", 30)]);
    let idx = SymIndex::load(d.path()).unwrap();
    assert_eq!((idx.syms.len(), idx.files.len()), (3, 2));
    assert_eq!(query_ids(&idx, "Foo").len(), 2);
    assert_eq!(query_ids(&idx, "Bar").len(), 1);
    assert!(query_ids(&idx, "missing").is_empty());
    let st = Store::new(crate::pathrules::path_string(root.path()), d.path().to_path_buf());
    let all = st.all_symbols();
    assert_eq!(names(&all), ["Bar", "Foo", "Foo"]);
    assert!(all.iter().all(|s| s.file.ends_with("a.go") || s.file.ends_with("b.go")));
    // Twice: the second answer comes from the command's cached table.
    assert_eq!(names(&st.all_symbols()), ["Bar", "Foo", "Foo"]);
    assert_eq!(names(&st.search_symbols(b"bar", 0)), ["Bar"]);
    // No index: nothing loads.
    let none = TempDir::new();
    assert!(SymIndex::load(none.path()).is_none());
    assert!(Store::new(crate::pathrules::path_string(root.path()), none.path().to_path_buf()).all_symbols().is_empty());
}

/// The ghost filter: a symbol ending past its file's
/// size is dropped.
#[test]
fn ghost_filter() {
    let d = TempDir::new();
    seed(d.path(), &[fe("a.go", 0, 50)], &[entry(0, "Live", 30), entry(0, "Ghost", 999)]);
    let idx = SymIndex::load(d.path()).unwrap();
    let got: Vec<&[u8]> = idx.syms.iter().map(|s| idx.name(s)).collect();
    assert_eq!(got, [&b"Live"[..]]);
    assert!(query_ids(&idx, "Ghost").is_empty());
}

/// A Store keeps the table it loaded; a new one (each command starts with an
/// empty cache) sees the index as it is now.
#[test]
fn store_cache_and_reload() {
    let (root, d) = (TempDir::new(), TempDir::new());
    let root_s = crate::pathrules::path_string(root.path());
    seed(d.path(), &[fe("a.go", 0, 100)], &[entry(0, "First", 10)]);
    let st = Store::new(root_s.clone(), d.path().to_path_buf());
    assert_eq!(names(&st.all_symbols()), ["First"]);
    seed(d.path(), &[fe("a.go", 0, 100)], &[entry(0, "Second", 10)]);
    assert_eq!(names(&st.all_symbols()), ["First"], "the cached table must not change under a command");
    let st = Store::new(root_s, d.path().to_path_buf());
    assert_eq!(names(&st.all_symbols()), ["Second"]);
}

/// SymIndex::load on a corrupt header: every corruption of
/// the header's offsets or counts is refused without a panic.
#[test]
fn load_symbol_index_corrupt_header_no_panic() {
    let _g = shared();
    let good = good_index_bytes();
    for (name, mutate, _) in corrupt_cases() {
        let mut data = good.clone();
        mutate(&mut data);
        let d = TempDir::new();
        fs::write(d.path().join(index::TRIGRAM_FILE), &data).unwrap();
        let loaded = std::panic::catch_unwind(|| SymIndex::load(d.path()).is_some())
            .unwrap_or_else(|_| panic!("SymIndex::load panicked on {name}"));
        // numTrigrams is not a field the symbol table reads, but the header
        // check every reader shares refuses it too.
        assert!(!loaded, "SymIndex::load accepted {name}");
    }
    // Another format version: not loaded.
    let mut data = good.clone();
    let v = u32::from_le_bytes(data[8..12].try_into().unwrap());
    data[8..12].copy_from_slice(&(v + 1).to_le_bytes());
    let d = TempDir::new();
    fs::write(d.path().join(index::TRIGRAM_FILE), &data).unwrap();
    assert!(SymIndex::load(d.path()).is_none(), "SymIndex::load accepted a foreign format version");
}
