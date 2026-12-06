//! `plan`/`commit rename` and `drop --match`: the voted, ballot-driven edits,
//! ported from Go tests that drove them in-process (internal/plan
//! plan_test.go, dropmatch_test.go, fingerprint_test.go, apply_fuzz_test.go;
//! internal/plancache; internal/dispatch code_rename_test.go,
//! guards_test.go, mask_fuzz_test.go, plan_summary_test.go,
//! recordplan_test.go, report_test.go, ambiguity_test.go, dispatch_test.go,
//! flags_test.go). Rust hands rename and drop --match to Go until fair-gull's
//! native port lands, so every test here is #[ignore]d until then; with
//! RNAV_IT_GO=<Go rnav> they run against Go today (`cargo test --test
//! cmd_rename -- --ignored`), which is how they were checked.
mod common;
use common::*;

/// One ballot line: id, file, line, class ("code", "comment", "string"), text.
#[derive(Debug)]
#[allow(dead_code)] // id and file show in failure messages
struct Cand {
    id: usize,
    file: String,
    line: usize,
    class: String,
    text: String,
}

/// The candidates `plan` printed, in ballot order.
fn ballot(out: &str) -> Vec<Cand> {
    let mut v = Vec::new();
    let mut tail = false;
    for l in out.lines() {
        if l.starts_with("— comment/string occurrences") {
            tail = true;
            continue;
        }
        let Some(rest) = l.strip_prefix('[') else { continue };
        let Some(close) = rest.find("] ") else { continue };
        let Ok(id) = rest[..close].parse() else { continue };
        let rest = &rest[close + 2..];
        let (addr, mut text) = rest.split_once("  ").unwrap_or((rest, ""));
        let mut class = "code".to_string();
        if tail {
            let (c, t) = text.split_once("  ").unwrap_or((text, ""));
            class = c.to_string();
            text = t;
        }
        let (file, line) = addr.rsplit_once(':').unwrap();
        v.push(Cand { id, file: file.into(), line: line.parse().unwrap_or(0), class, text: text.into() });
    }
    v
}

fn mask_by(b: &[Cand], accept: impl Fn(&Cand) -> bool) -> String {
    b.iter().map(|c| if accept(c) { '1' } else { '0' }).collect()
}

/// TestRename_ClassificationRanksNotFilters: every occurrence is a votable
/// candidate, code first; a string mention is a tail hunk, and a code-prefix
/// mask leaves it untouched.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_classification_ranks_not_filters() {
    let src = "package p\nfunc Query() {}\nfunc dispatch(name string) {\n\tif name == \"Query\" { // dynamic dispatch by name\n\t\tQuery()\n\t}\n}\n";
    let r = Repo::plain("rank", &[("a.go", src)]);
    let b = ballot(&r.rnav(&["plan", "rename", "Query", "--to", "Lookup"]).ok().out());
    assert_eq!(b.len(), 3, "{b:?}");
    assert!(b[0].class == "code" && b[1].class == "code", "{b:?}");
    assert!(b[2].class == "string" && b[2].line == 4, "{b:?}");
    r.rnav(&["commit", "rename", "Query", "--to", "Lookup", "11"]).ok();
    let got = r.read("a.go");
    assert!(got.contains("\"Query\"") && !got.contains("func Query()"), "{got}");
}

/// TestRename_RecallSurvivesMisclassification: a Rust lifetime makes the
/// classifier read `'a … ` as a string; every textual occurrence still
/// reaches the ballot.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_recall_survives_misclassification() {
    let src = "fn borrow<'a>(x: &'a Thing) -> &'a Thing { x }\nfn use_thing(t: Thing) -> Thing { t }\n";
    let r = Repo::plain("recall", &[("probe.rs", src)]);
    let b = ballot(&r.rnav(&["plan", "rename", "Thing", "--to", "Widget"]).ok().out());
    assert_eq!(b.len(), 4, "a Thing occurrence was dropped: {b:?}");
    assert_eq!(b.iter().filter(|c| c.line == 1).count(), 2, "{b:?}");
}

/// TestRename_DefaultSweepsAllClasses and TestRename_Substring (with
/// TestCaseVariants: foo, Foo and FOO forms).
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_sweeps_all_classes_and_substrings() {
    let src = "package p\n// Query is the entry point.\nfunc Query() {}\nfunc dispatch(name string) {\n\tif name == \"Query\" { // string occurrence\n\t\tQuery()\n\t}\n}\n";
    let r = Repo::plain("classes", &[("a.go", src)]);
    let b = ballot(&r.rnav(&["plan", "rename", "Query", "--to", "Lookup"]).ok().out());
    let count = |k: &str| b.iter().filter(|c| c.class == k).count();
    assert_eq!((b.len(), count("code"), count("comment"), count("string")), (4, 2, 1, 1), "{b:?}");
    assert!(b[0].class == "code" && b[1].class == "code");
    let mask = mask_by(&b, |c| c.class != "comment");
    r.rnav(&["commit", "rename", "Query", "--to", "Lookup", &mask]).ok();
    let got = r.read("a.go");
    assert!(got.contains("// Query is the entry point.") && !got.contains("func Query()"), "{got}");

    let src = "package p\nvar fooDir string\nfunc HomeFooDir() string { return fooDir }\nconst FOO_HOME = \"FOO_HOME\"\n// the foo index lives under .foo/\n";
    let r = Repo::plain("substr", &[("a.go", src)]);
    let b = ballot(&r.rnav(&["plan", "rename", "foo", "--to", "bar", "--substring"]).ok().out());
    let mask = mask_by(&b, |c| c.class == "code");
    r.rnav(&["commit", "rename", "foo", "--to", "bar", "--substring", &mask]).ok();
    let got = r.read("a.go");
    for want in ["barDir", "HomeBarDir", "BAR_HOME", "// the foo index lives under .foo/", "\"FOO_HOME\""] {
        assert!(got.contains(want), "missing {want:?}:\n{got}");
    }
}

/// TestRename_MarksOccurrenceOnLine: two occurrences on one line render
/// distinguishably.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_marks_occurrence_on_line() {
    let r = Repo::plain("marks", &[("a.go", "package a\n\nfunc bar() int { return Foo() + Foo() }\n")]);
    let b = ballot(&r.rnav(&["plan", "rename", "Foo", "--to", "Baz"]).ok().out());
    let texts: Vec<&str> = b.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, vec!["func bar() int { return «Foo»() + Foo() }", "func bar() int { return Foo() + «Foo»() }"]);
}

/// TestFilterRound: --round tight keeps the modal directory, wide its
/// parent's subtree, widest everything; an unknown round does not narrow.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_rounds() {
    let r = Repo::plain(
        "rounds",
        &[
            ("internal/plan/a.go", "package plan\n\nvar _ = probeTok\n"),
            ("internal/plan/b.go", "package plan\n\nvar _ = probeTok\n"),
            ("internal/refs/c.go", "package refs\n\nvar _ = probeTok\n"),
            ("cmd/main.go", "package main\n\nvar _ = probeTok\n"),
        ],
    );
    for (round, want) in [("tight", 2), ("wide", 3), ("widest", 4), ("bogus", 4)] {
        let b = ballot(&r.rnav(&["plan", "rename", "probeTok", "--to", "x", "--round", round]).ok().out());
        assert_eq!(b.len(), want, "--round {round}: {b:?}");
    }
    let b = ballot(&r.rnav(&["plan", "rename", "probeTok", "--to", "x"]).ok().out());
    assert_eq!(b.len(), 4, "no round: no narrowing");
}

/// TestPlan_Fingerprint_BindsVoteToBallot (and TestApply_HashGuard): a
/// stable re-plan commits; once the ballot moves, a vote cast on the old one
/// is refused with nothing applied; and a plan is consumed by its commit.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_vote_bound_to_ballot() {
    let r = Repo::plain("fp", &[("a.go", "package p\nfunc Greet() {}\nfunc main() { Greet() }\n")]);
    r.rnav(&["plan", "rename", "Greet", "--to", "Hello"]).ok();
    let moved = "package p\nfunc Greet2() { Greet() }\nfunc Greet() {}\nfunc main() { Greet() }\n";
    r.write("a.go", moved);
    let run = r.rnav(&["commit", "rename", "Greet", "--to", "Hello", "110"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(run.stderr.contains("stale plan") && run.stderr.contains("Nothing applied"), "{}", run.stderr);
    assert_eq!(r.read("a.go"), moved);
    r.rnav(&["plan", "rename", "Greet", "--to", "Hello"]).ok();
    let run = r.rnav(&["commit", "rename", "Greet", "--to", "Hello", "110"]);
    run.ok();
    assert!(run.stderr.contains("left: 1 code occurrence(s) of Greet"), "{}", run.stderr);
    let run = r.rnav(&["commit", "rename", "Greet", "--to", "Hello", "1"]);
    assert_eq!(run.code, 1, "the plan was consumed: {run:?}");
    assert!(run.stderr.contains("no fresh plan"), "{}", run.stderr);
}

/// TestFingerprint_MatchesLegacy and TestKey_StableAndDiscriminating, as the
/// cache shows them: `plan` records sha256("rename\0Old\0New\0scope\0round\0[S]")[:16]
/// holding the plan's fingerprint, sha256 over each hunk's
/// "file\0offset\0len\0repl\0" [:12] — plan caches from older builds must
/// still match.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_plan_cache_key_and_fingerprint() {
    use sha2::{Digest, Sha256};
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let src = "package p\nfunc Greet() {}\nfunc main() { Greet() }\n";
    let r = Repo::plain("cache", &[("a.go", src)]);
    r.rnav(&["plan", "rename", "Greet", "--to", "Hello"]).ok();
    let dirs = r.rnav_dirs();
    assert_eq!(dirs.len(), 1);
    let key = hex(&Sha256::digest(b"rename\0Greet\0Hello\0\0\0"))[..16].to_string();
    let entry = dirs[0].join("plans").join(&key);
    let fp = std::fs::read_to_string(&entry).unwrap_or_else(|e| panic!("{}: {e}", entry.display()));
    let file = r.root.join("a.go");
    let mut h = Sha256::new();
    for off in [src.find("Greet").unwrap(), src.rfind("Greet").unwrap()] {
        h.update(format!("{}\0{off}\0{}\0Hello\0", file.display(), "Greet".len()).as_bytes());
    }
    assert_eq!(fp.trim(), &hex(&h.finalize())[..12]);
    // Another intent field, another key.
    r.rnav(&["plan", "rename", "Greet", "--to", "Hello", "--substring"]).ok();
    let key_s = hex(&Sha256::digest(b"rename\0Greet\0Hello\0\0\0S"))[..16].to_string();
    assert!(dirs[0].join("plans").join(key_s).is_file());
}

/// plancache_test.go TestLookup_ExpiredEntryIsMiss and
/// TestWrite_SweepsExpiredSiblings: an entry older than an hour is no plan,
/// and the next plan sweeps it away.
#[cfg(unix)]
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_plan_cache_expires() {
    let r = Repo::plain("ttl", &[("a.go", "package p\nfunc Greet() {}\nfunc main() { Greet() }\n")]);
    r.rnav(&["plan", "rename", "Greet", "--to", "Hello"]).ok();
    let plans = r.rnav_dirs()[0].join("plans");
    let entry = std::fs::read_dir(&plans).unwrap().next().unwrap().unwrap().path();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3660);
    std::fs::File::options().write(true).open(&entry).unwrap().set_modified(old).unwrap();
    let run = r.rnav(&["commit", "rename", "Greet", "--to", "Hello", "10"]);
    assert!(run.code == 1 && run.stderr.contains("no fresh plan"), "an expired plan was used: {run:?}");

    r.rnav(&["plan", "rename", "Greet", "--to", "Hello"]).ok();
    let stale = plans.join("0123456789abcdef");
    std::fs::write(&stale, "deadbeef").unwrap();
    std::fs::File::options().write(true).open(&stale).unwrap().set_modified(old).unwrap();
    r.rnav(&["plan", "rename", "main", "--to", "y"]).ok(); // a plan with hunks is recorded, which sweeps
    assert!(!stale.exists(), "a stale sibling survived a sweep");
}

/// recordplan_test.go TestRecordPlan_WarnsWhenCacheUnwritable (and
/// plancache TestWrite_ReportsFailure): an unwritable plan cache is said up
/// front; a writable one stays quiet.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_warns_when_plan_cache_unwritable() {
    let r = Repo::plain("unwritable", &[("a.go", "package p\nfunc Greet() {}\n")]);
    let quiet = r.rnav(&["plan", "rename", "Greet", "--to", "Hello"]);
    quiet.ok();
    assert!(!quiet.stderr.contains("warning"), "{}", quiet.stderr);
    let plans = r.rnav_dirs()[0].join("plans");
    std::fs::remove_dir_all(&plans).unwrap();
    std::fs::write(&plans, "").unwrap();
    let run = r.rnav(&["plan", "rename", "Greet", "--to", "Hello"]);
    for want in ["warning: couldn't record this plan", "no fresh plan", "RNAV_HOME"] {
        assert!(run.stderr.contains(want), "warning missing {want:?}:\n{}", run.stderr);
    }
}

/// plan_summary_test.go TestPlanSummary_NoOpaqueHash.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_plan_summary_has_no_opaque_hash() {
    let r = Repo::plain("summary", &[("a.go", "package a\n\nfunc Foo() {}\n\nfunc bar() { Foo() }\n")]);
    let run = r.rnav(&["plan", "rename", "Foo", "--to", "Baz"]);
    assert!(run.out().contains("\nplan — 2 candidate hunks (rename Foo -> Baz)"), "{run:?}");
    let hashy = run.out().split("plan ").skip(1).any(|t| t.len() >= 6 && t[..6].bytes().all(|c| c.is_ascii_hexdigit()));
    assert!(!hashy, "summary still prints a plan hash:\n{}", run.out());
}

/// dispatch_test.go TestParseRenameIntent: the --to form and the quoted
/// 'Old->New' form are one intent.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_intent_forms() {
    let r = Repo::plain("intent", &[("a.go", "package a\n\nfunc Foo() {}\n")]);
    let a = r.rnav(&["plan", "rename", "Foo", "--to", "Bar"]).ok().out();
    let b = r.rnav(&["plan", "rename", "Foo->Bar"]).ok().out();
    assert!(a.contains("rename Foo -> Bar") && b.contains("rename Foo -> Bar"), "{a}\n{b}");
}

/// dispatch_test.go TestParseIDs, through --expand: "all", a comma list
/// (whitespace tolerated, non-numbers skipped), nothing for "".
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_expand_ids() {
    let src = "package p\n\nfunc t0() { tok() }\n\nfunc t1() { tok() }\n\nfunc t2() { tok() }\n\nfunc t3() { tok() }\n";
    let r = Repo::plain("expand", &[("a.go", src)]);
    let shown = |spec: &str| -> Vec<String> {
        let out = r.rnav(&["plan", "rename", "tok", "--to", "x", "--expand", spec]).ok().out();
        out.lines()
            .filter(|l| l.contains("(in function"))
            .map(|l| l.split_whitespace().next().unwrap().to_string())
            .collect()
    };
    assert_eq!(shown("all"), vec!["[0]", "[1]", "[2]", "[3]"]);
    assert_eq!(shown("0,2"), vec!["[0]", "[2]"]);
    assert_eq!(shown(" 1 , 3 "), vec!["[1]", "[3]"]);
    assert_eq!(shown("1,bad,2"), vec!["[1]", "[2]"]);
}

/// guards_test.go TestCheckMask and mask_fuzz_test.go FuzzMaskProblem: on a
/// code-first ballot a mask passes exactly when it is empty, or only 0/1/?,
/// no longer than the ballot and covering every code candidate; and then
/// apply_fuzz_test.go FuzzApplyMask: exactly the '1' hunks change.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_mask_rules() {
    // 3 code candidates, then a comment.
    let src = "package p\n\nvar a = tok\nvar b = tok\nvar c = tok\n\n// tok\n";
    let masks = [
        ("101", true),
        ("1?01", true),
        ("", true),
        ("1x1", false),
        ("10101", false),
        ("1", false),
        ("1é1", false),
        ("???", true),
        ("0000", true),
    ];
    for (mask, ok) in masks {
        let r = Repo::plain("mask", &[("a.go", src)]);
        r.rnav(&["plan", "rename", "tok", "--to", "TOK"]).ok();
        let mut args = vec!["commit", "rename", "tok", "--to", "TOK"];
        if !mask.is_empty() {
            args.push(mask);
        }
        let run = r.rnav(&args);
        if !ok {
            assert_eq!(run.code, 2, "mask {mask:?}: {run:?}");
            assert_eq!(r.read("a.go"), src, "mask {mask:?} applied something");
            continue;
        }
        assert_eq!(run.code, 0, "mask {mask:?}: {run:?}");
        let got = r.read("a.go");
        let lines: Vec<&str> = got.lines().collect();
        for (i, l) in [2, 3, 4, 6].iter().enumerate() {
            let voted = mask.is_empty() || mask.as_bytes().get(i) == Some(&b'1');
            assert_eq!(lines[*l].contains("TOK"), voted, "mask {mask:?}: candidate {i}: {got}");
        }
    }
}

/// report_test.go TestRenameSummary_ListsWhatIsLeft.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_summary_lists_what_is_left() {
    let r = Repo::plain(
        "left",
        &[
            ("a.go", "package p\n\nfunc Alpha() int { return 1 }\n"),
            ("b.go", "package p\n\n// Alpha is also named here.\nfunc use() int { return Alpha() + Alpha() }\n"),
        ],
    );
    r.rnav(&["plan", "rename", "Alpha", "--to", "Beta"]).ok();
    let run = r.rnav(&["commit", "rename", "Alpha", "--to", "Beta", "110"]);
    run.ok();
    for want in
        ["renamed 2 site(s) in 2 file(s)", "left: 1 code occurrence(s) of Alpha", "1 in comments/strings", "b.go:4"]
    {
        assert!(run.stderr.contains(want), "summary missing {want:?}:\n{}", run.stderr);
    }
}

/// code_rename_test.go TestCodeRename_ClassifierRepros: names the classifier
/// once mislabelled are renamed whole by --code, with nothing left.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn code_rename_classifier_repros() {
    for (name, file, src, old, new, want) in [
        (
            "rust lifetimes",
            "a.rs",
            "pub struct MyType;\npub fn use_val<'a>(x: &'a MyType) -> &'a MyType { x }\n",
            "MyType",
            "YourType",
            "pub struct YourType;\npub fn use_val<'a>(x: &'a YourType) -> &'a YourType { x }\n",
        ),
        (
            "go raw string",
            "a.go",
            "package p\n\nfunc greetHelper(n string) string { return n }\n\nfunc f(name string) string {\n\tmsg := `path\\to\\` + greetHelper(name)\n\treturn greetHelper(msg)\n}\n",
            "greetHelper",
            "hello",
            "package p\n\nfunc hello(n string) string { return n }\n\nfunc f(name string) string {\n\tmsg := `path\\to\\` + hello(name)\n\treturn hello(msg)\n}\n",
        ),
        (
            "ts template",
            "a.ts",
            "function foo() { return 1; }\nconst s = `val ${foo()} end`;\n",
            "foo",
            "bar",
            "function bar() { return 1; }\nconst s = `val ${bar()} end`;\n",
        ),
        (
            "cpp digit separator",
            "a.cpp",
            "int bar() { return 1; }\nint n = 1'000 + bar();\nint m = bar();\n",
            "bar",
            "baz",
            "int baz() { return 1; }\nint n = 1'000 + baz();\nint m = baz();\n",
        ),
        (
            "python docstring",
            "a.py",
            "def greet():\n    \"\"\"Docs.\n\n    greet is mentioned here\n    \"\"\"\n    return 1\n\ngreet()\n",
            "greet",
            "hello",
            "def hello():\n    \"\"\"Docs.\n\n    greet is mentioned here\n    \"\"\"\n    return 1\n\nhello()\n",
        ),
    ] {
        let r = Repo::plain("code", &[(file, src)]);
        let run = r.rnav(&["commit", "rename", old, "--to", new, "--code"]);
        assert_eq!(run.code, 0, "{name}: {run:?}");
        assert_eq!(r.read(file), want, "{name}");
        assert!(run.stderr.contains(&format!("left: no code occurrences of {old}")), "{name}: {}", run.stderr);
    }
}

/// TestCodeRename_RefusesDoubtfulSplit: a string occurrence on a line with a
/// code one makes --code refuse (the split may be the classifier's
/// mistake); the ballot it printed can be voted at once; the string left on
/// a renamed line is flagged.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn code_rename_refuses_doubtful_split() {
    let src = "package p\n\nfunc compute() int { return 1 }\n\nfunc g(string, int) int { return 0 }\n\nfunc f() int { return g(\"compute\", compute()) }\n";
    let r = Repo::plain("doubt", &[("a.go", src)]);
    let run = r.rnav(&["commit", "rename", "compute", "--to", "calc", "--code"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(r.read("a.go"), src);
    for want in
        ["nothing applied", "[2]", "may be mislabelled code", "on a line that also has a code occurrence", "<mask>"]
    {
        assert!(run.out().contains(want), "missing {want:?}:\n{}", run.out());
    }
    let run = r.rnav(&["commit", "rename", "compute", "--to", "calc", "110"]);
    run.ok();
    assert_eq!(r.read("a.go"), src.replace("compute()", "calc()"));
    assert!(
        run.stderr.contains("check: 1 of the comment/string occurrence(s) of compute") && run.stderr.contains("a.go:7"),
        "{}",
        run.stderr
    );
}

/// TestCodeRename_TrailingCommentNotDoubtful and _RefusesUnclosedString.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn code_rename_trailing_comment_and_unclosed_string() {
    let src = "package p\n\nfunc compute() int { return 1 }\n\nfunc f() int { return compute() } // compute again\n";
    let r = Repo::plain("trail", &[("a.go", src)]);
    r.rnav(&["commit", "rename", "compute", "--to", "calc", "--code"]).ok();
    assert_eq!(r.read("a.go"), src.replace("compute()", "calc()"));

    let src = "package p\n\nfunc Foo() {}\n\nvar s = \"Foo\n";
    let r = Repo::plain("unclosed", &[("a.go", src)]);
    let run = r.rnav(&["commit", "rename", "Foo", "--to", "Bar", "--code"]);
    assert!(run.code == 1 && run.out().contains("inside a string/comment that never closes"), "{run:?}");
    assert_eq!(r.read("a.go"), src);
}

/// ambiguity_test.go TestDefinitionSites_StemsAndAmbiguity: --code refuses a
/// name with several definitions, but a header and its source file are one.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn code_rename_definition_sites() {
    let files = [
        ("lib/compute.h", "int compute(int x);\n"),
        ("lib/compute.c", "#include \"compute.h\"\nint compute(int x) { return x; }\n"),
        ("main.c", "#include \"lib/compute.h\"\nint main(void) { return compute(1); }\n"),
        ("foo/Foo.ts", "export class Foo { run(): void {} }\n"),
        ("bar/Bar.ts", "export class Bar { run(): void {} }\n"),
        ("use.ts", "import { Foo } from './foo/Foo';\nnew Foo().run();\n"),
    ];
    let r = Repo::plain("defs", &files);
    r.rnav(&["commit", "rename", "compute", "--to", "compute2", "--code"]).ok();
    assert!(r.read("lib/compute.c").contains("compute2") && r.read("lib/compute.h").contains("compute2"));
    let run = r.rnav(&["commit", "rename", "run", "--to", "run2", "--code"]);
    assert_ne!(run.code, 0, "run has two definitions: {run:?}");
    assert!(!r.read("foo/Foo.ts").contains("run2"));
}

/// flags_test.go: `plan rename … --include-text` is retired but still
/// accepted; the rename-only flags help lists are accepted by rename.
#[test]
#[ignore = "needs native rename (fair-gull)"]
fn rename_flags() {
    let r = Repo::plain("rflags", &[("a.go", "package a\n\nfunc Old() {}\n")]);
    let run = r.rnav(&["plan", "rename", "Old", "--to", "New", "--include-text"]);
    assert!(run.code != 2 && !run.stderr.contains("unknown flag"), "{run:?}");
    for f in [&["--round", "tight"][..], &["--substring"], &["--expand", "all"]] {
        let run = r.rnav(&[&["plan", "rename", "Old", "--to", "New"][..], f].concat());
        assert!(!run.stderr.contains("unknown flag"), "{f:?}: {run:?}");
    }
    let run = r.rnav(&["commit", "rename", "Old", "--to", "New", "--code", "--force", "--verify"]);
    assert!(!run.stderr.contains("unknown flag"), "{run:?}");
}

// --------------------------------------------------------------- drop --match

/// dropmatch_test.go TestDropMatch_VotedSweep.
#[test]
#[ignore = "needs native drop --match (fair-gull)"]
fn drop_match_voted_sweep() {
    let src = "package p\nfunc a() {\n\tdebugPrint(\"a\")\n\twork()\n\tdebugPrint(\"b\")\n}\n// debugPrint is chatty\n";
    let r = Repo::plain("dropsweep", &[("a.go", src)]);
    let b = ballot(&r.rnav(&["plan", "drop", "--match", "debugPrint"]).ok().out());
    let classes: Vec<&str> = b.iter().map(|c| c.class.as_str()).collect();
    assert_eq!(classes, vec!["code", "code", "comment"], "{b:?}");
    r.rnav(&["commit", "drop", "--match", "debugPrint", "01"]).ok();
    let got = r.read("a.go");
    assert!(!got.contains("debugPrint(\"b\")"), "accepted hunk not deleted:\n{got}");
    assert!(
        got.contains("debugPrint(\"a\")") && got.contains("// debugPrint is chatty") && got.contains("work()"),
        "{got}"
    );
}

/// TestDropMatch_ExtendsToStatement, _BracketsInStringsDontExtend,
/// _MergesOverlappingRegions, and TestExtendStatement's cases.
#[test]
#[ignore = "needs native drop --match (fair-gull)"]
fn drop_match_statement_extent() {
    let r = Repo::plain(
        "extend",
        &[("a.go", "package p\nfunc a() {\n\tdebugPrint(\n\t\t\"multi\",\n\t\tline,\n\t)\n\twork()\n}\n")],
    );
    let b = ballot(&r.rnav(&["plan", "drop", "--match", "debugPrint"]).ok().out());
    assert!(b.len() == 1 && b[0].text.contains("(+3 lines)"), "{b:?}");
    r.rnav(&["commit", "drop", "--match", "debugPrint", "1"]).ok();
    assert_eq!(r.read("a.go"), "package p\nfunc a() {\n\twork()\n}\n");

    let r = Repo::plain("strbracket", &[("a.go", "package p\nvar x = probe(\"(\")\nvar keep = 1\n")]);
    let b = ballot(&r.rnav(&["plan", "drop", "--match", "probe"]).ok().out());
    assert!(b.len() == 1 && b[0].line == 2, "{b:?}");
    r.rnav(&["commit", "drop", "--match", "probe", "1"]).ok();
    assert!(r.read("a.go").contains("var keep = 1"), "a '(' inside a string extended the hunk:\n{}", r.read("a.go"));

    let r = Repo::plain("merge", &[("a.go", "package p\nvar x = probe(\n\tprobe(1),\n)\n")]);
    let b = ballot(&r.rnav(&["plan", "drop", "--match", "probe"]).ok().out());
    assert_eq!(b.len(), 1, "overlapping regions should merge: {b:?}");
    r.rnav(&["commit", "drop", "--match", "probe", "1"]).ok();
    assert_eq!(r.read("a.go"), "package p\n");

    // extendStatement: a balanced line stays one line, a closer-only line
    // never extends, an unclosed bracket falls back to its own line.
    for (src, want) in [
        ("balanced(mark)\nnext\n", "next\n"),
        ("close_only mark)\nnext\n", "next\n"),
        ("never(mark\nclosed\n", "closed\n"),
    ] {
        let r = Repo::plain("ext", &[("a.txt", src)]);
        r.rnav(&["plan", "drop", "--match", "mark"]).ok();
        r.rnav(&["commit", "drop", "--match", "mark", "1"]).ok();
        assert_eq!(r.read("a.txt"), want, "{src:?}");
    }
}

/// TestDropMatch_FingerprintChangesWhenBallotMoves.
#[test]
#[ignore = "needs native drop --match (fair-gull)"]
fn drop_match_vote_bound_to_ballot() {
    let r = Repo::plain("dropfp", &[("a.go", "package p\nvar a = probe(1)\n")]);
    r.rnav(&["plan", "drop", "--match", "probe"]).ok();
    let moved = "package p\nvar z = probe(0)\nvar a = probe(1)\n";
    r.write("a.go", moved);
    let run = r.rnav(&["commit", "drop", "--match", "probe", "10"]);
    assert_ne!(run.code, 0, "a stale drop vote applied: {run:?}");
    assert_eq!(r.read("a.go"), moved);
}
