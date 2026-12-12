//! Tests of is_glob, match_glob and fulltext (`files <text>`'s search, with and without the trigram pre-filter). A
//! child of files.rs, for its private search functions.
use super::{file_set, fulltext, is_glob, match_glob, LineMatch};
use crate::tmp_cases::TempDir;
use std::path::Path;

/// (path, line, text), sorted.
fn rows(v: Vec<LineMatch>) -> Vec<(String, i64, String)> {
    let mut r: Vec<_> =
        v.into_iter().map(|m| (m.path, m.line, String::from_utf8_lossy(&m.text).into_owned())).collect();
    r.sort();
    r
}

/// Fulltext search for `pattern`, over a walk (`set` None) and,
/// when the index dir has one, over the walk cache's file set; both must
/// agree.
fn search(root: &Path, rnav_dir: &Path, pattern: &str) -> Vec<(String, i64, String)> {
    let keep = |_: &str| true;
    let walked = rows(fulltext(root, rnav_dir, pattern.as_bytes(), &None, &keep));
    let set = file_set(root, Some(rnav_dir), &keep);
    if set.is_some() {
        assert_eq!(rows(fulltext(root, rnav_dir, pattern.as_bytes(), &set, &keep)), walked, "walk cache vs walk");
    }
    walked
}

/// Builds the index with no extractor: trigrams only.
fn build_index(repo: &TempDir, idx: &TempDir) {
    assert!(matches!(crate::index::build_full_from_walk(repo.path(), idx.path(), None), Ok(true)), "index build");
}

#[test]
fn is_glob_cases() {
    for (pat, want) in [
        ("**/*.go", true),
        ("cmd/*/main.go", true),
        ("TODO", false),
        ("func main", false),
        ("*.go", false), // single-segment star alone is treated as fulltext
    ] {
        assert_eq!(is_glob(pat.as_bytes()), want, "is_glob({pat:?})");
    }
}

#[test]
fn fulltext_lines() {
    let dir = TempDir::new("search");
    dir.write("a.go", b"package p\n// TODO: fix\nfunc f() {}\n// another TODO here\n");
    let got = search(dir.path(), &dir.path().join("no-index"), "TODO");
    assert_eq!(
        got,
        [
            ("a.go".to_string(), 2, "// TODO: fix".to_string()),
            ("a.go".to_string(), 4, "// another TODO here".to_string())
        ]
    );
}

/// The index pre-filter is transparent: results with an index are the
/// full scan's.
#[test]
fn fulltext_trigram_prefilter_matches_full_scan() {
    let (repo, idx) = (TempDir::new("search"), TempDir::new("search-idx"));
    repo.write("a.go", b"package p\nvar Alpha = 1\n// nothing here\n");
    repo.write("b.go", b"package p\nfunc f() { Alpha() }\n");
    repo.write("c.go", b"package p\nvar Gamma = 3\n");
    build_index(&repo, &idx);
    let with_idx = search(repo.path(), idx.path(), "Alpha");
    let full = search(repo.path(), &idx.path().join("absent"), "Alpha");
    assert_eq!(with_idx.len(), 2, "{with_idx:?}");
    assert_eq!(with_idx, full);
}

/// A match added after the index was built, in a changed file and in a new
/// one, is still found.
#[test]
fn fulltext_stale_index_still_finds() {
    let (repo, idx) = (TempDir::new("search"), TempDir::new("search-idx"));
    repo.write("a.go", b"package p\nvar Gamma = 1\n");
    build_index(&repo, &idx);
    repo.write("a.go", b"package p\nvar Gamma = 1\nfunc Zebra() {}\n");
    repo.write("d.go", b"package p\nvar Zebra = 2\n");
    let files: Vec<String> = search(repo.path(), idx.path(), "Zebra").into_iter().map(|r| r.0).collect();
    assert_eq!(files, ["a.go", "d.go"], "changed file + new file despite the stale index");
}

/// A sub-trigram pattern cannot use the index: full scan.
#[test]
fn fulltext_short_pattern_with_index() {
    let (repo, idx) = (TempDir::new("search"), TempDir::new("search-idx"));
    repo.write("a.go", b"package p\nx := ab\n");
    build_index(&repo, &idx);
    assert_eq!(search(repo.path(), idx.path(), "ab").len(), 1);
}

#[test]
fn match_glob_cases() {
    for (pat, rel, want) in [
        ("**/*.go", "internal/refs/refs.go", true),
        ("**/*.go", "README.md", false),
        ("**/refs.go", "internal/refs/refs.go", true),
        ("**/src/main.rs", "crates/rnav/src/main.rs", true),
        ("crates/parsers/**/main.rs", "crates/rnav/src/main.rs", false),
        ("a/**/b/**/c", "a/b/c", true),
        ("a/**/b/**/c", "a/x/b/y/z/c", true),
        ("a/**/b/c", "a/b/b/c", true),
        ("a/**", "a/b/c", true),
        ("internal/*/refs.go", "internal/refs/refs.go", true),
        ("internal/*/refs.go", "internal/a/b/refs.go", false),
        ("*.md", "README.md", true),
    ] {
        assert_eq!(match_glob(pat.as_bytes(), rel), want, "match_glob({pat:?}, {rel:?})");
    }
}
