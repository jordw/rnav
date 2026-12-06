//! Port of internal/codeindex/ondemand/rnavdir_test.go (HomeRnavDir: the
//! index dir under RNAV_HOME, with the in-repo .rnav/ fallback), through
//! the binary: `rnav files` builds the index where HomeRnavDir says, and
//! the environment is the process's own (Go's t.Setenv).
mod common;
use common::*;

fn repo(tag: &str) -> Repo {
    Repo::plain(tag, &[("main.go", "package main\n\nfunc Hello() {}\n")])
}

/// TestHomeRnavDir_UsesRnavHome: <RNAV_HOME>/repos/<key>/, with the
/// root.txt breadcrumb naming the repository.
#[test]
fn home_rnav_dir_uses_rnav_home() {
    let r = repo("rnavdir-home");
    let run = r.rnav(&["files", "Hello"]);
    run.ok();
    assert!(run.stdout.contains("main.go"), "{run:?}");
    let dirs = r.rnav_dirs();
    assert_eq!(dirs.len(), 1, "want one index dir under RNAV_HOME, have {dirs:?}");
    assert_eq!(dirs[0].parent().unwrap().parent().unwrap(), r.rnav_home);
    let crumb = std::fs::read_to_string(dirs[0].join("root.txt")).expect("breadcrumb missing");
    assert_eq!(crumb.trim_end(), r.root.to_str().unwrap());
    assert!(dirs[0].join("trigram.idx").is_file(), "no index in {}", dirs[0].display());
    assert!(!r.root.join(".rnav").exists(), "in-repo .rnav created although RNAV_HOME is usable");
}

/// TestHomeRnavDir_FallsBackWhenUnwritable: an RNAV_HOME that cannot hold
/// the data dir (a regular file) falls back to the in-repo .rnav/.
#[test]
fn home_rnav_dir_falls_back_when_unwritable() {
    let r = repo("rnavdir-file");
    let not_a_dir = r.base.join("file");
    std::fs::write(&not_a_dir, b"").unwrap();
    let run = r.run(&r.root, &["files", "Hello"], None, &[("RNAV_HOME", not_a_dir.to_str().unwrap())]);
    run.ok();
    assert!(run.stdout.contains("main.go"), "{run:?}");
    let fallback = r.root.join(".rnav");
    assert!(fallback.is_dir(), "fallback dir not created");
    assert!(fallback.join("trigram.idx").is_file(), "no index in the fallback dir");
}

/// TestHomeRnavDir_FallsBackWhenReadOnly: RNAV_HOME unset and a read-only
/// HOME: the in-repo .rnav/.
#[cfg(unix)]
#[test]
fn home_rnav_dir_falls_back_when_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let r = repo("rnavdir-ro");
    std::fs::set_permissions(&r.home, std::fs::Permissions::from_mode(0o500)).unwrap();
    // Root ignores directory permissions.
    let probe = r.home.join("probe");
    if std::fs::write(&probe, b"").is_ok() {
        let _ = std::fs::remove_file(&probe);
        std::fs::set_permissions(&r.home, std::fs::Permissions::from_mode(0o700)).unwrap();
        eprintln!("skip: directory permissions do not restrict this user");
        return;
    }
    let run = r.run(&r.root, &["files", "Hello"], None, &[("RNAV_HOME", "")]);
    std::fs::set_permissions(&r.home, std::fs::Permissions::from_mode(0o700)).unwrap();
    run.ok();
    assert!(run.stdout.contains("main.go"), "{run:?}");
    assert!(r.root.join(".rnav").join("trigram.idx").is_file(), "no index in the in-repo .rnav");
    assert!(!r.home.join(".rnav").exists());
}
