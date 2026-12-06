//! `rnav changed` end to end, ported from internal/dispatch changed_test.go
//! (which called parseChangedSpec/collectChanges in-process): the symbol
//! changes per file are read back from the command's text output.
mod common;
use common::*;
use std::collections::{BTreeMap, BTreeSet};

const A_GO_V1: &str = "package a\n\nfunc Foo() int {\n\treturn 1\n}\n\nfunc Bar() int {\n\treturn 2\n}\n\ntype Server struct{}\n\nfunc (s *Server) Start() error {\n\treturn nil\n}\n";
const A_GO_V2: &str = "package a\n\nfunc Foo() int {\n\tx := 1\n\treturn x + 1\n}\n\nfunc Baz() {}\n\ntype Server struct{}\n\nfunc (s *Server) Start() error {\n\treturn nil\n}\n";
const A_GO_V3: &str = "package a\n\nfunc Foo() int {\n\tx := 1\n\treturn x + 1\n}\n\nfunc Baz() {}\n\ntype Server struct{}\n\nfunc (s *Server) Start() error {\n\tprintln(\"starting\")\n\treturn nil\n}\n";
const PHOTO_V1: &str = "class Photo:\n    def thumbnail_url(self):\n        return \"/t/\" + self.id\n\n    def size(self):\n        return 3\n";
const PHOTO_V2: &str = "class Photo:\n    def size(self):\n        return 3\n";

/// changedRepo: c1 (a.go, photo.py, old.go, notes.txt); c2 (Bar deleted,
/// Foo edited, Baz inserted above Start, thumbnail_url deleted, old.go
/// renamed to moved.go, notes.txt edited); work tree (Start edited,
/// untracked fresh.go).
struct Changed {
    r: Repo,
    c1: String,
    c2: String,
}

fn changed_repo() -> Changed {
    let r = Repo::bare("changed");
    for (p, b) in
        [("a.go", A_GO_V1), ("photo.py", PHOTO_V1), ("old.go", "package a\n\nfunc Keep() {}\n"), ("notes.txt", "one\n")]
    {
        r.write(p, b);
    }
    r.git(&["init", "-q"]);
    r.git(&["add", "-A"]);
    r.git(&["commit", "-q", "-m", "c1"]);
    let c1 = r.git(&["rev-parse", "--short", "HEAD"]);
    r.write("a.go", A_GO_V2);
    r.write("photo.py", PHOTO_V2);
    r.write("notes.txt", "one\ntwo\n");
    r.git(&["mv", "old.go", "moved.go"]);
    r.git(&["add", "-A"]);
    r.git(&["commit", "-q", "-m", "c2"]);
    let c2 = r.git(&["rev-parse", "--short", "HEAD"]);
    r.write("a.go", A_GO_V3);
    r.write("fresh.go", "package a\n\nfunc Fresh() {}\n");
    Changed { r, c1, c2 }
}

/// file -> (its header line, its symbol changes as "+ kind name" / "~ …" / "- …").
fn parse(out: &str) -> BTreeMap<String, (String, BTreeSet<String>)> {
    let mut m: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    let mut cur = String::new();
    for l in out.lines() {
        if let Some(rest) = l.strip_prefix("  ") {
            let f: Vec<&str> = rest.split_whitespace().collect();
            if f.len() >= 3 && ["+", "~", "-"].contains(&f[0]) && !cur.is_empty() {
                m.get_mut(&cur).unwrap().1.insert(format!("{} {} {}", f[0], f[1], f[2]));
            }
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 2 && f[0].len() == 1 && "MADRCTU".contains(f[0]) {
            cur = if f[0] == "R" && f.len() >= 4 { f[3].to_string() } else { f[1].to_string() };
            m.insert(cur.clone(), (l.to_string(), BTreeSet::new()));
        }
    }
    m
}

fn set(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// TestChangedSingleCommit (and TestChangedCommandOutput's text checks).
#[test]
fn changed_single_commit() {
    let c = changed_repo();
    let run = c.r.rnav(&["changed", &c.c2]);
    run.ok();
    let files = parse(&run.stdout);
    assert_eq!(files.len(), 4, "{}", run.stdout);
    // Start shifted down a line, its text unchanged: not reported.
    assert_eq!(files["a.go"].1, set(&["+ function Baz", "~ function Foo", "- function Bar"]));
    assert!(run.stdout.contains("~ function  Foo  +2/-1"), "Foo's delta:\n{}", run.stdout);
    assert!(run.stdout.contains(&format!("was {}^:a.go:7", c.c2)), "Bar's old line:\n{}", run.stdout);
    // Deleting a method reports the method, not its class too.
    assert_eq!(files["photo.py"].1, set(&["- method Photo.thumbnail_url"]));
    assert!(files["moved.go"].0.starts_with("R old.go -> moved.go") && files["moved.go"].1.is_empty());
    assert!(files["notes.txt"].0.contains("notes.txt  +1/-0  (no symbol support)"));
    for want in [format!("changed in {}", c.c2), "M a.go  +3/-4".into(), "a.go:Baz".into()] {
        assert!(run.stdout.contains(&want), "output missing {want:?}:\n{}", run.stdout);
    }
    assert!(run.out().contains("4 files changed; symbols: 1 added, 2 removed, 1 modified"), "summary:\n{}", run.out());
    // The range form is the same comparison.
    let rng = c.r.rnav(&["changed", &format!("{}..{}", c.c1, c.c2)]);
    assert_eq!(parse(&rng.stdout)["a.go"].1, files["a.go"].1);
}

/// TestChangedSinceIncludesWorktree.
#[test]
fn changed_since_includes_worktree() {
    let c = changed_repo();
    let run = c.r.rnav(&["changed", "--since", &c.c1]);
    run.ok();
    assert!(run.out().contains("uncommitted"), "header should say it includes uncommitted changes:\n{}", run.out());
    let files = parse(&run.stdout);
    assert_eq!(files["a.go"].1, set(&["+ function Baz", "~ function Foo", "- function Bar", "~ method Server.Start"]));
    assert!(files["fresh.go"].0.starts_with("A fresh.go") && files["fresh.go"].0.contains("(untracked)"));
    assert_eq!(files["fresh.go"].1, set(&["+ function Fresh"]));
}

/// TestChangedDefaultIsWorktreeVsHEAD.
#[test]
fn changed_default_is_worktree_vs_head() {
    let c = changed_repo();
    let files = parse(&c.r.rnav(&["changed"]).stdout);
    assert_eq!(files.keys().collect::<Vec<_>>(), vec!["a.go", "fresh.go"]);
    assert_eq!(files["a.go"].1, set(&["~ method Server.Start"]));
}

/// TestChangedRootCommit.
#[test]
fn changed_root_commit() {
    let c = changed_repo();
    let files = parse(&c.r.rnav(&["changed", &c.c1]).stdout);
    assert_eq!(files["a.go"].1, set(&["+ function Foo", "+ function Bar", "+ struct Server", "+ method Server.Start"]));
}

/// TestChangedBadRevision.
#[test]
fn changed_bad_revision() {
    let c = changed_repo();
    let run = c.r.rnav(&["changed", "nope"]);
    assert_ne!(run.code, 0);
    assert!(run.stderr.contains("nope"), "{}", run.stderr);
}

/// TestChangedCommandOutput's --in and --json checks.
#[test]
fn changed_in_and_json() {
    let c = changed_repo();
    let out = c.r.rnav(&["changed", &c.c2, "--in", "photo.py"]).stdout;
    assert!(!out.contains("a.go") && out.contains("photo.py"), "--in photo.py should keep only photo.py:\n{out}");
    let out = c.r.rnav(&["changed", "--since", &c.c1, "--json"]).stdout;
    assert!(
        out.lines()
            .any(|l| l.contains(r#""change":"modified","kind":"method","name":"Server.Start","address":"a.go:Start""#)),
        "json missing modified Server.Start:\n{out}"
    );
    assert!(out.lines().all(|l| l.starts_with("{\"schema\":1,") && l.ends_with('}')), "{out}");
}

/// TestChangedMoveAcrossFiles: a symbol moved to another file is linked as
/// moved on both sides.
#[test]
fn changed_move_across_files() {
    let c = changed_repo();
    c.r.git(&["add", "-A"]);
    c.r.git(&["commit", "-q", "-m", "c3"]);
    c.r.write("a.go", &A_GO_V3.replacen("func Baz() {}\n", "", 1));
    c.r.write("baz.go", "package a\n\nfunc Baz() {}\n");
    let out = c.r.rnav(&["changed", "--json"]).stdout;
    let moved = out.lines().filter(|l| l.contains("\"name\":\"Baz\"")).flat_map(|l| l.matches("\"moved\":")).count();
    assert_eq!(moved, 2, "Baz should be linked as moved on both sides:\n{out}");
}

/// TestChanged_CRLF: in a CRLF repo (committed CRLF, or checked out CRLF from
/// LF blobs) one changed symbol is reported alone.
#[test]
fn changed_crlf() {
    let src = "package a\n\nfunc Foo() int {\n\tx := 1\n\treturn x\n}\n\nfunc Bar() {\n\tFoo()\n}\n";
    let crlf = src.replace('\n', "\r\n");
    for autocrlf in ["false", "true"] {
        let r = Repo::bare("crlf");
        r.git(&["init", "-q"]);
        r.git(&["config", "core.autocrlf", autocrlf]);
        r.write("a.go", &crlf);
        r.git(&["-c", &format!("core.autocrlf={autocrlf}"), "add", "-A"]);
        r.git(&["-c", &format!("core.autocrlf={autocrlf}"), "commit", "-q", "-m", "c1"]);
        r.write("a.go", &crlf.replacen("x := 1", "x := 2", 1));
        let run = r.rnav(&["changed"]);
        let files = parse(&run.stdout);
        assert_eq!(files.keys().collect::<Vec<_>>(), vec!["a.go"], "autocrlf={autocrlf}: {}", run.out());
        assert_eq!(files["a.go"].1, set(&["~ function Foo"]), "autocrlf={autocrlf}");
    }
}
