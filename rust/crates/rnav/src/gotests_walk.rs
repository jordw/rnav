//! Port of internal/codeindex/walk/walk_test.go: the repo walk
//! (`walk::Walker`, Go's RepoFiles), `IgnoreFilter`, the root .gitignore
//! matcher (`gitignore::Matcher`, Go's LoadGitIgnore), `is_binary` and
//! `is_always_ignored_path`.
use crate::gitignore::Matcher;
use crate::gotests_tmp::TempDir;
use crate::walk::{is_always_ignored_path, is_binary, IgnoreFilter, Walker};

/// RepoFiles' repo-relative paths, sorted.
fn collect(root: &TempDir) -> Vec<String> {
    let mut v = Walker::new(root.path()).collect();
    v.sort();
    v
}

#[test]
fn repo_files_gitignore_and_always_ignored() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"ignored.txt\ntmp/\n");
    r.write("kept.txt", b"hello");
    r.write("ignored.txt", b"nope");
    r.write("tmp/inside.txt", b"also nope");
    r.write(".git/config", b"x");
    r.write(".rnav/session.json", b"x");
    r.write(".claude/note.md", b"x");
    r.write("pkg/a.txt", b"a");
    assert_eq!(collect(&r), [".gitignore", "kept.txt", "pkg/a.txt"]);
}

#[test]
fn repo_files_skips_nested_git_worktrees() {
    let r = TempDir::new("walk");
    r.write("src/a.go", b"package a");
    r.write("worktrees/agent/.git", b"gitdir: ../../.git/worktrees/agent\n");
    r.write("worktrees/agent/src/b.go", b"package b");
    r.write("vendor/repo/.git/config", b"x");
    r.write("vendor/repo/src/c.go", b"package c");
    assert_eq!(collect(&r), ["src/a.go"]);
}

#[test]
fn repo_files_allows_root_git_file() {
    let r = TempDir::new("walk");
    r.write(".git", b"gitdir: ../.git/worktrees/root\n");
    r.write("src/a.go", b"package a");
    assert_eq!(collect(&r), ["src/a.go"]);
}

#[test]
fn repo_files_max_size_excluded() {
    let r = TempDir::new("walk");
    r.write("small.bin", &[0u8; 1024]);
    r.write("big.bin", &vec![0u8; (1 << 20) + 1]);
    assert_eq!(collect(&r), ["small.bin"]);
}

#[test]
fn repo_files_default_ignore_fallback() {
    let r = TempDir::new("walk");
    r.write("src/a.go", b"package a");
    r.write("node_modules/pkg/index.js", b"x");
    r.write("vendor/x.go", b"x");
    r.write("target/out.bin", b"x");
    assert_eq!(collect(&r), ["src/a.go"]);
}

#[test]
fn repo_files_skips_dirs_via_gitignore() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"build/\n");
    r.write("build/artifact.o", b"x");
    r.write("src/a.go", b"package a");
    assert_eq!(collect(&r), [".gitignore", "src/a.go"]);
}

/// A .gitignore in a subdirectory applies to that subtree, relative to its
/// own directory, and a deeper file can re-include what a shallower one
/// ignored.
#[test]
fn repo_files_nested_gitignore() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"*.log\n");
    r.write("fixtures/.gitignore", b"**/bin/\n/out.txt\n!keep.log\n");
    r.write("fixtures/demo/App.cs", b"class App {}");
    r.write("fixtures/demo/bin/Demo.dll", b"x");
    r.write("fixtures/out.txt", b"x");
    r.write("fixtures/demo/out.txt", b"x");
    r.write("fixtures/keep.log", b"x");
    r.write("fixtures/drop.log", b"x");
    r.write("bin/tool.sh", b"x");
    assert_eq!(
        collect(&r),
        [
            ".gitignore",
            "bin/tool.sh",
            "fixtures/.gitignore",
            "fixtures/demo/App.cs",
            "fixtures/demo/out.txt",
            "fixtures/keep.log"
        ]
    );
    let f = IgnoreFilter::new(r.path());
    assert!(
        f.ignored("fixtures/demo/bin/Demo.dll") && !f.ignored("fixtures/demo/App.cs"),
        "IgnoreFilter disagrees with the walk on nested .gitignore"
    );
}

#[test]
fn is_binary_sniff() {
    assert!(!is_binary(b"package main\n"), "text reported binary");
    assert!(is_binary(b"MZ\x90\x00\x03"), "NUL in header not reported binary");
    let mut late = b"a".repeat(9000);
    late.push(0);
    assert!(!is_binary(&late), "NUL past the 8000-byte sniff window reported binary");
}

/// TestDirFiles_ScopedWalk. Go's DirFiles (a walk of one subdirectory under
/// the root's .gitignore) has no Rust function: the Rust commands filter the
/// repo walk by prefix, which must give the same set.
#[test]
fn scoped_walk_is_the_repo_walk_under_the_dir() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"build/\n");
    r.write("pkg/a.txt", b"a");
    r.write("pkg/b.txt", b"b");
    r.write("other/c.txt", b"c");
    r.write("pkg/build/out.o", b"x");
    let got: Vec<String> = collect(&r).into_iter().filter(|p| p.starts_with("pkg/")).collect();
    assert_eq!(got, ["pkg/a.txt", "pkg/b.txt"]);
}

/// TestLoadGitIgnore_MissingReturnsNil (Go's nil-matcher no-op is Rust's
/// None).
#[test]
fn load_gitignore_missing_is_none() {
    let r = TempDir::new("walk");
    assert!(Matcher::load(r.path(), false).is_none());
    assert!(Matcher::load(r.path(), true).is_none());
}

#[test]
fn gitignore_matcher_basics() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"*.log\nbuild/\n!build/keep.txt\n/top.only");
    for compiled in [false, true] {
        let m = Matcher::load(r.path(), compiled).expect("matcher");
        for (path, is_dir, want) in [
            ("a.log", false, true),
            ("sub/b.log", false, true),
            ("build", true, true),
            ("build/keep.txt", false, false),
            ("top.only", false, true),
            ("nested/top.only", false, false), // anchored: only root
            ("readme.md", false, false),
        ] {
            assert_eq!(m.is_ignored(path, is_dir), want, "is_ignored({path:?}, is_dir={is_dir}) compiled={compiled}");
        }
    }
}

#[test]
fn is_always_ignored_path_cases() {
    for (rel, want) in [
        (".claude/worktrees/agent-a04ff5ea/AGENTS.md", true),
        (".git/index", true),
        (".rnav/sessions/abc.json", true),
        ("vendor/somepkg/.git/HEAD", true),
        ("foo/.claude/bar.txt", true),
        (".github/workflows/ci.yml", false),
        (".gitignore", false),
        (".vscode/settings.json", false),
        ("docs/.claudeignore", false),
        ("foo/agitated/bar.go", false),
        ("my.git.backup/file", false),
        ("internal/walk/walk.go", false),
        ("cmd/commands.go", false),
        ("", false),
    ] {
        assert_eq!(is_always_ignored_path(rel), want, "is_always_ignored_path({rel:?})");
    }
}

#[test]
fn ignore_filter_cases() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"/tmp/*\n/log/*\nbuild/\n!log/.keep\n");
    let f = IgnoreFilter::new(r.path());
    for (rel, want) in [
        ("real.go", false),
        ("pkg/util.go", false),
        ("tmp/cache/junk.txt", true),
        ("tmp/x.txt", true),
        ("log/test.log", true),
        ("log/.keep", false),
        ("build/out.o", true),
        ("src/build/keep.go", true),
        (".git/config", true),
        (".rnav/index", true),
    ] {
        assert_eq!(f.ignored(rel), want, "ignored({rel:?})");
    }
}

#[test]
fn ignore_filter_no_gitignore() {
    let r = TempDir::new("walk");
    let f = IgnoreFilter::new(r.path());
    assert!(f.ignored("node_modules/react/index.js"), "node_modules should be ignored via DefaultIgnore");
    assert!(!f.ignored("src/app.go"), "src/app.go should not be ignored");
}

/// Symlinked files are skipped at the root and in subtrees.
#[cfg(unix)]
#[test]
fn repo_files_skips_symlinked_files() {
    let r = TempDir::new("walk");
    r.write("a.go", b"package a");
    r.write("pkg/b.go", b"package pkg");
    std::os::unix::fs::symlink("a.go", r.path().join("link.go")).unwrap();
    std::os::unix::fs::symlink("b.go", r.path().join("pkg").join("blink.go")).unwrap();
    assert_eq!(collect(&r), ["a.go", "pkg/b.go"]);
}

/// TestMatchPatternStarStopsAtSlash: a .gitignore '*' never crosses '/'.
#[test]
fn match_pattern_star_stops_at_slash() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"build/*.go\n");
    let m = Matcher::load(r.path(), false).unwrap();
    assert!(!m.is_ignored("build/a/b.go", false), "build/*.go matched build/a/b.go");
    assert!(m.is_ignored("build/b.go", false), "build/*.go did not match build/b.go");
}

/// TestIgnoreFilterBackslashInput, its CRLF .gitignore half (Rust's filter
/// takes slash paths only; Go's backslash-input path is not ported).
#[test]
fn ignore_filter_crlf_gitignore() {
    let r = TempDir::new("walk");
    r.write(".gitignore", b"gen/\r\n*.log\r\n");
    let f = IgnoreFilter::new(r.path());
    for rel in ["gen/x.go", "a/b.log"] {
        assert!(f.ignored(rel), "{rel:?} not ignored (CRLF .gitignore)");
    }
    assert!(!f.ignored("src/x.go"), "src/x.go ignored");
}
