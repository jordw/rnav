//! Port of internal/codeindex/staleness/staleness_test.go. Rust has no
//! free-standing Capture/Check: the snapshot is the index's file table
//! (`build_full_from_walk` captures it) and the check is `stat_changes`
//! (Go's statChanges + CheckWithDirMtimes). The dirty tracker is
//! `tracker_mark`/`tracker_dirty`/`tracker_clear`. A child of index.rs, for
//! those private functions.
use super::{build_full_from_walk, load_file_table, stat_changes, tracker_clear, tracker_dirty, tracker_mark};
use crate::gotests_tmp::TempDir;
use std::path::Path;
use std::time::{Duration, SystemTime};

struct Fixture {
    root: TempDir,
    idx: TempDir,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Fixture {
        let f = Fixture { root: TempDir::new("stale"), idx: TempDir::new("stale-idx") };
        for (rel, body) in files {
            f.root.write(rel, body.as_bytes());
        }
        f
    }

    /// Capture: a trigram-only index of the tree as it is now.
    fn capture(&self) {
        assert!(matches!(build_full_from_walk(self.root.path(), self.idx.path(), None), Ok(true)), "capture failed");
    }

    /// Check: (added, modified, deleted).
    fn check(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let (d, _) = stat_changes(self.root.path(), self.idx.path()).expect("no snapshot");
        (d.added, d.modified, d.deleted)
    }

    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.root.path().join(rel)
    }
}

fn set_mtime(p: &Path, t: SystemTime) {
    std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

fn none() -> Vec<String> {
    Vec::new()
}

#[test]
fn capture_produces_entries_per_file() {
    let f = Fixture::new(&[("a.go", "package a\n"), ("sub/b.go", "package sub\n")]);
    f.capture();
    let mut files = load_file_table(f.idx.path()).expect("file table");
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let paths: Vec<&str> = files.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, ["a.go", "sub/b.go"]);
    for e in &files {
        assert_ne!(e.mtime, 0, "zero mtime in entry {}", e.path);
    }
    assert_eq!(f.check(), (none(), none(), none()));
}

#[test]
fn check_mtime_change() {
    let f = Fixture::new(&[("a.go", "package a\n")]);
    f.capture();
    set_mtime(&f.path("a.go"), SystemTime::now() + Duration::from_secs(5));
    assert_eq!(f.check(), (none(), vec!["a.go".to_string()], none()));
}

/// Silent replace: same mtime, larger body.
#[test]
fn check_size_change_with_same_mtime() {
    let f = Fixture::new(&[("a.go", "package a\n")]);
    f.capture();
    let orig = std::fs::metadata(f.path("a.go")).unwrap().modified().unwrap();
    std::fs::write(f.path("a.go"), "package a\n\nfunc Foo() {}\n").unwrap();
    set_mtime(&f.path("a.go"), orig);
    assert_eq!(std::fs::metadata(f.path("a.go")).unwrap().modified().unwrap(), orig);
    assert_eq!(f.check(), (none(), vec!["a.go".to_string()], none()));
}

#[test]
fn check_deleted() {
    let f = Fixture::new(&[("a.go", "package a\n"), ("b.go", "package a\n")]);
    f.capture();
    std::fs::remove_file(f.path("a.go")).unwrap();
    assert_eq!(f.check(), (none(), none(), vec!["a.go".to_string()]));
}

#[test]
fn check_added() {
    let f = Fixture::new(&[("a.go", "package a\n")]);
    f.capture();
    f.root.write("b.go", b"package b\n");
    assert_eq!(f.check(), (vec!["b.go".to_string()], none(), none()));
}

/// Permission changes touch neither mtime nor size: the diff stays clean.
#[cfg(unix)]
#[test]
fn check_permission_only_change_is_clean() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(&[("a.go", "package a\n")]);
    f.capture();
    std::fs::set_permissions(f.path("a.go"), std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(f.check(), (none(), none(), none()));
}

#[test]
fn tracker_mark_dirty_clear() {
    let d = TempDir::new("tracker");
    let dir = d.path();
    assert!(tracker_dirty(dir).is_empty(), "fresh tracker reports dirty");
    tracker_mark(dir, &["a.go".to_string(), "b.go".to_string()]);
    assert_eq!(tracker_dirty(dir), ["a.go", "b.go"]);
    // A duplicate mark is deduped on read.
    tracker_mark(dir, &["a.go".to_string()]);
    assert_eq!(tracker_dirty(dir), ["a.go", "b.go"]);
    tracker_clear(dir);
    assert!(tracker_dirty(dir).is_empty(), "after clear");
}

#[test]
fn tracker_ignores_legacy_bool_and_empty_lines() {
    let d = TempDir::new("tracker");
    d.write("trigram.dirty", b"1\n\nfoo.go\n\n");
    assert_eq!(tracker_dirty(d.path()), ["foo.go"]);
}

/// Concurrent O_APPEND marks must not lose any (in-process threads here).
#[test]
fn tracker_concurrent_mark_union() {
    let d = TempDir::new("tracker");
    let dir = d.path();
    let name = |g: usize, i: usize| format!("g/{g}/{i}.go");
    std::thread::scope(|s| {
        for g in 0..8 {
            s.spawn(move || {
                for i in 0..25 {
                    tracker_mark(dir, &[name(g, i)]);
                }
            });
        }
    });
    let mut want: Vec<String> = (0..8).flat_map(|g| (0..25).map(move |i| name(g, i))).collect();
    want.sort();
    assert_eq!(tracker_dirty(dir), want, "concurrent marks: the union must be preserved");
}
