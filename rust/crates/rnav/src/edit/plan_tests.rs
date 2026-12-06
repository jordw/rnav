//! internal/plan's tests of the planners Rust has (plan_test.go, batch_test.go,
//! race_test.go), ported. The ballot side (Rename, DropMatch, masks,
//! fingerprints, rounds) is the rename/drop --match port's: its Go tests are
//! CLI tests in tests/cmd_rename.rs, ignored until that lands.
use super::txn::go_tests::Scratch;
use super::*;
use std::fs;

fn test_root() -> &'static str {
    if cfg!(windows) {
        r"C:\repo"
    } else {
        "/repo"
    }
}

fn in_scope(file: &str, root: &str, scope: &str) -> bool {
    ScopeCache::new(root).in_scope(file, scope)
}

/// A scratch tree: name -> body.
fn write_files(files: &[(&str, &str)]) -> Scratch {
    let s = Scratch::new("plan");
    for (p, body) in files {
        let full = OS.join(&[&s.0, &OS.from_slash(p)]);
        fs::create_dir_all(OS.dir(&full)).unwrap();
        fs::write(&full, body).unwrap();
    }
    s
}

fn read(p: &str) -> String {
    String::from_utf8(fs::read(p).unwrap()).unwrap()
}

#[test]
fn in_scope_cases() {
    let root = test_root();
    let f = OS.join(&[root, "internal", "plan", "plan.go"]);
    for (scope, want) in [
        ("", true),
        ("plan.go", true),
        ("plan/plan.go", true),
        ("internal/plan", true),
        ("internal/plan/plan.go", true),
        ("internal/refs", false),
        ("refs.go", false),
    ] {
        assert_eq!(in_scope(&f, root, scope), want, "scope {scope:?}");
    }
}

#[test]
fn in_scope_normalizes() {
    let root = test_root();
    let f = OS.join(&[root, "internal", "plan", "plan.go"]);
    let abs_plan = OS.join(&[root, "internal", "plan"]);
    let abs_refs = OS.join(&[root, "internal", "refs"]);
    for (scope, want) in [
        (".", true),
        ("./", true),
        ("./internal/plan/", true),
        (abs_plan.as_str(), true),
        (abs_refs.as_str(), false),
        ("./internal/refs", false),
        (r"internal\plan", cfg!(windows)),
        (r".\internal\plan\plan.go", cfg!(windows)),
    ] {
        assert_eq!(in_scope(&f, root, scope), want, "scope {scope:?}");
    }
}

#[cfg(unix)]
#[test]
fn in_scope_symlink_scope_resolves_to_target() {
    let s = write_files(&[("a.go", "package a\n")]);
    std::os::unix::fs::symlink("a.go", OS.join(&[&s.0, "link.go"])).unwrap();
    assert!(in_scope(&OS.join(&[&s.0, "a.go"]), &s.0, "link.go"), "--in link.go should scope to a.go");
}

/// takeScope's comma list (guards_test.go TestTakeScope_Several, the InScope half).
#[test]
fn in_scope_comma_list() {
    let root = test_root();
    assert!(in_scope(&OS.join(&[root, "c", "x.go"]), root, "a,b,c"));
    assert!(!in_scope(&OS.join(&[root, "d", "x.go"]), root, "a,b,c"));
}

#[test]
fn range_span_cases() {
    let data = b"l1\nl2\nl3\nl4\n";
    for (lo, hi, want) in
        [(1, 1, Some((0, 3))), (2, 3, Some((3, 9))), (1, 4, Some((0, 12))), (4, 4, Some((9, 12))), (5, 5, None)]
    {
        assert_eq!(range_span(data, lo, hi), want, "{lo}-{hi}");
    }
    assert_eq!(range_span(b"a\nb\nc", 3, 3), Some((4, 5)), "last line, no newline");
}

#[test]
fn drop_and_replace_range() {
    let s = write_files(&[("a.txt", "l1\nl2\nl3\nl4\n")]);
    let f = OS.join(&[&s.0, "a.txt"]);
    let pl = range_edit(&f, 2, 3, b"", "drop").unwrap();
    assert_eq!(pl.hunks.len(), 1);
    assert!(pl.hunks[0].repl.is_empty());
    pl.apply().unwrap();
    assert_eq!(read(&f), "l1\nl4\n");
    assert!(range_edit(&f, 50, 60, b"", "drop").is_err(), "out of bounds");
    assert!(range_edit(&f, 3, 1, b"", "drop").is_err(), "inverted range");

    let s = write_files(&[("a.txt", "keep1\nOLD_A\nOLD_B\nkeep4\n")]);
    let f = OS.join(&[&s.0, "a.txt"]);
    range_edit(&f, 2, 3, b"NEW", "replace").unwrap().apply().unwrap();
    assert_eq!(read(&f), "keep1\nNEW\nkeep4\n", "new text without a newline still yields whole lines");
}

#[test]
fn line_helpers() {
    let data = b"aaa\nbb foo\nc";
    assert_eq!(line_at(data, 7), 2);
    assert_eq!(line_text_at(data, 7), b"bb foo");
}

#[test]
fn replace_multi_occurrence() {
    let s = write_files(&[("a.go", "a := foo\nb := foo\nc := bar\n")]);
    let pl = replace(&s.0, b"foo", b"FOO", b"").unwrap();
    assert_eq!(pl.hunks.len(), 2);
    assert_eq!((pl.hunks[0].line, pl.hunks[1].line), (1, 2));
    pl.apply().unwrap();
    assert_eq!(read(&OS.join(&[&s.0, "a.go"])), "a := FOO\nb := FOO\nc := bar\n");
}

#[test]
fn apply_hash_guard_rejects_stale_file() {
    let s = write_files(&[("x.txt", "foo here")]);
    let pl = replace(&s.0, b"foo", b"bar", b"").unwrap();
    fs::write(OS.join(&[&s.0, "x.txt"]), "CHANGED underneath").unwrap();
    assert!(pl.apply().is_err(), "hash guard must refuse a file changed since plan time");
}

#[test]
fn adapt_eol_cases() {
    let (o, n) = adapt_eol(b"a\r\nb\r\n", b"a\nb", b"x\ny");
    assert_eq!((o.as_slice(), n.as_slice()), (&b"a\r\nb"[..], &b"x\r\ny"[..]));
    for (data, old) in [("a\nb\n", "a\nb"), ("a\r\nb\r\n", "a"), ("a\nb\r\n", "a\nb")] {
        assert_eq!(adapt_eol(data.as_bytes(), old.as_bytes(), b"").0, old.as_bytes(), "{data:?} {old:?}");
    }
}

#[test]
fn replace_crlf() {
    let s = write_files(&[("a.go", "func c() {\r\n\treturn 1\r\n}\r\n")]);
    let pl = replace(&s.0, b"\treturn 1\n}", b"\treturn 3\n}", b"").unwrap();
    assert_eq!(pl.hunks.len(), 1);
    pl.apply().unwrap();
    assert_eq!(read(&OS.join(&[&s.0, "a.go"])), "func c() {\r\n\treturn 3\r\n}\r\n");
}

// --------------------------------------------------------- batch_test.go

#[test]
fn parse_edits_cases() {
    let input = "<<<<<<< old\na := \"x\" + $y\n=======\na := `z`\n>>>>>>> new\n\n<<<<<<< sub/b.yml\nline1\nline2\n=======\n>>>>>>>\n";
    let e = parse_edits(input.as_bytes()).unwrap();
    assert_eq!(e.len(), 2);
    assert_eq!(
        e[0],
        Edit { old: br#"a := "x" + $y"#.to_vec(), new: b"a := `z`".to_vec(), scope: vec![], drop_line: false }
    );
    assert_eq!(
        e[1],
        Edit { old: b"line1\nline2".to_vec(), new: vec![], scope: b"sub/b.yml".to_vec(), drop_line: true }
    );
    let e = parse_edits(b"<<<<<<<\nx\n=======\n\n>>>>>>>\n").unwrap();
    assert!(e.len() == 1 && !e[0].drop_line, "a blank new section is an empty replacement, not a drop");
}

#[test]
fn parse_edits_errors() {
    for (name, input) in [
        ("empty", ""),
        ("stray text", "hello\n<<<<<<<\nx\n=======\ny\n>>>>>>>\n"),
        ("unclosed", "<<<<<<<\nx\n=======\ny\n"),
        ("no separator", "<<<<<<<\nx\n>>>>>>>\n"),
        ("empty old", "<<<<<<<\n=======\ny\n>>>>>>>\n"),
        ("reopen inside", "<<<<<<<\nx\n<<<<<<<\nx\n=======\ny\n>>>>>>>\n"),
    ] {
        assert!(parse_edits(input.as_bytes()).is_err(), "{name}: want an error");
    }
}

fn ed(old: &str, new: &str, scope: &str, drop_line: bool) -> Edit {
    Edit { old: old.into(), new: new.into(), scope: scope.into(), drop_line }
}

#[test]
fn replace_batch_dependent_and_atomic() {
    let s = write_files(&[
        ("deploy.yml", "name: ci\nsteps:\n  - run: make\n  - run: old-step\n"),
        ("other.yml", "name: other\n"),
    ]);
    let edits = [
        ed("run: make", "run: make build", "", false),
        ed("make build", "make build test", "", false),
        ed("  - run: old-step\n", "", "", true),
        ed("name: other", "name: renamed", "other.yml", false),
    ];
    let (pl, res) = replace_batch(&s.0, &edits, b"deploy.yml").ok().unwrap();
    assert_eq!(pl.hunks.len(), 2);
    assert_eq!(res[1].count, 1);
    pl.apply().unwrap();
    assert_eq!(read(&OS.join(&[&s.0, "deploy.yml"])), "name: ci\nsteps:\n  - run: make build test\n");
    assert_eq!(read(&OS.join(&[&s.0, "other.yml"])), "name: renamed\n");

    let before = read(&OS.join(&[&s.0, "deploy.yml"]));
    match replace_batch(&s.0, &[ed("name: ci", "name: x", "", false), ed("absent", "y", "", false)], b"deploy.yml") {
        Err(BatchErr::NoMatch { index, .. }) => assert_eq!(index, 1, "the miss names edit 2"),
        Ok(_) => panic!("a batch with a missing edit succeeded"),
    }
    assert_eq!(read(&OS.join(&[&s.0, "deploy.yml"])), before, "a failed batch modified the file");
}

#[test]
fn replace_all_drop_line() {
    let (out, n, _) = replace_every(b"a x b\nx\nc\n", b"x", b"", true).unwrap();
    assert_eq!((out.as_slice(), n), (&b"a  b\nc\n"[..], 2));
}

#[test]
fn unescape_candidates_cases() {
    let cands = unescape_candidates(br#"say \"hi\" \$HOME"#);
    assert!(cands.iter().any(|c| c == br#"say \"hi\" $HOME"#), "mixed variant missing: {cands:?}");
    assert_eq!(cands[0], br#"say "hi" $HOME"#, "first candidate undoes everything");
    assert!(unescape_candidates(b"plain").is_empty());
}

#[test]
fn replace_batch_crlf() {
    let s = write_files(&[("a.go", "x\r\ny\r\nz\r\n")]);
    let (pl, res) = replace_batch(&s.0, &[ed("x\ny", "X\nY", "", false)], b"").ok().unwrap();
    assert_eq!(res[0].count, 1);
    pl.apply().unwrap();
    assert_eq!(read(&OS.join(&[&s.0, "a.go"])), "X\r\nY\r\nz\r\n");
}

// ---------------------------------------------------------- race_test.go

const RACE_SRC: &str = "package p\n\nvar (\n\tA = 9\n\tB = 7\n)\n";
const RACE_OTHER: &str = "package p\n\nvar (\n\tA = 10\n\tB = 7\n)\n";

/// The concurrent-edit contract: a plan is hash-guarded by the reading it was
/// made from, so another process's commit after that read makes Apply refuse
/// rather than splice stale offsets into the new text. (Go swaps the planners'
/// file read to commit right after it; Rust has no such hook, so the other
/// commit lands after planning, which the same guard must catch.)
#[test]
fn plan_then_other_commit_refuses() {
    type Planner = fn(&str, &str) -> Plan;
    let planners: [(&str, Planner); 4] = [
        ("replace", |root, _| replace(root, b"B = 7\n", b"B = 8\n", b"c.go").unwrap()),
        ("replace batch", |root, _| replace_batch(root, &[ed("B = 7", "B = 8", "", false)], b"c.go").ok().unwrap().0),
        ("replace range", |_, file| range_edit(file, 5, 5, b"\tB = 8\n", "replace").unwrap()),
        ("insert", |_, file| insert(file, RACE_SRC.find("\tB").unwrap(), b"\tC = 1\n").unwrap()),
    ];
    for (name, mk) in planners {
        let s = write_files(&[("c.go", RACE_SRC)]);
        let file = OS.join(&[&s.0, "c.go"]);
        let pl = mk(&s.0, &file);
        assert!(!pl.hunks.is_empty(), "{name}: plan found nothing to edit");
        fs::write(&file, RACE_OTHER).unwrap();
        assert!(pl.apply().is_err(), "{name}: Apply wrote a plan made from text the file no longer holds");
        assert_eq!(read(&file), RACE_OTHER, "{name}: the other commit's text was changed");
    }
}
