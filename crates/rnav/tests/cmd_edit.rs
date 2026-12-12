//! The edit commands end to end: `rnav commit` run in a subprocess, its
//! output and the files it leaves checked.
mod common;
use common::*;

const TARGET_SRC: &str = "package p\n\nfunc keep() int { return 1 }\n\nfunc f() int {\n\tx := keep()\n\treturn x\n}\n";

#[test]
fn create_refuses_existing_files() {
    let r = Repo::plain("existing", &[("existing.txt", "original")]);
    let run = r.rnav(&["commit", "create", "existing.txt", "--content", "replacement"]);
    assert!(run.code == 1 && run.stderr.contains("file exists"), "{run:?}");
    assert_eq!(std::fs::read_to_string(r.path("existing.txt")).unwrap(), "original");
}

#[cfg(unix)]
#[test]
fn create_preserves_dangling_symlink() {
    let r = Repo::plain("dangling", &[]);
    let link = r.path("link");
    std::os::unix::fs::symlink("missing", &link).unwrap();
    let run = r.rnav(&["commit", "create", "link", "--content", "replacement"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(std::fs::read_link(link).unwrap(), std::path::Path::new("missing"));
    assert!(!r.path("missing").exists());
}

#[cfg(unix)]
#[test]
fn lock_directory_failure_blocks_edits() {
    let r = Repo::plain("lockfail", &[("file.txt", "original")]);
    let tmp = r.path("file.txt");
    let run = r.run(
        &r.root,
        &["commit", "replace", "--in", "file.txt", "--old", "original", "--new", "changed"],
        None,
        &[("TMPDIR", tmp.to_str().unwrap())],
    );
    assert!(run.code == 1 && run.stderr.contains("lock directory"), "{run:?}");
    assert_eq!(std::fs::read_to_string(tmp).unwrap(), "original");
}

/// `replace --in file:Symbol` with
/// edit blocks on stdin and no --new edits inside the symbol (it once read
/// the missing --new as "" and deleted the symbol).
#[test]
fn replace_symbol_target_blocks_on_stdin() {
    let r = Repo::plain("blocks", &[("a.go", TARGET_SRC)]);
    let blocks = "<<<<<<< old\n\treturn x\n=======\n\treturn x + 1\n>>>>>>> new\n";
    r.rnav_stdin(blocks, &["commit", "replace", "--in", "a.go:f"]).ok();
    assert_eq!(r.read("a.go"), TARGET_SRC.replacen("\treturn x\n", "\treturn x + 1\n", 1));
}

/// `replace --in` a symbol or a line range with no --new refuses (exit 2)
/// and writes nothing.
#[test]
fn replace_target_no_new_refuses() {
    for target in ["a.go:f", "a.go:5-8"] {
        let r = Repo::plain("nonew", &[("a.go", TARGET_SRC)]);
        let run = r.rnav(&["commit", "replace", "--in", target]);
        assert_eq!(run.code, 2, "{target}: {run:?}");
        assert!(run.stderr.contains("nothing written"), "{target}: {}", run.stderr);
        assert_eq!(r.read("a.go"), TARGET_SRC, "{target}: file changed despite the refusal");
    }
}

/// `replace --in file:Symbol --new ""` deletes the symbol.
#[test]
fn replace_symbol_target_explicit_empty_new_deletes() {
    let r = Repo::plain("emptynew", &[("a.go", TARGET_SRC)]);
    r.rnav(&["commit", "replace", "--in", "a.go:f", "--new", ""]).ok();
    assert!(!r.read("a.go").contains("func f()"), "symbol not deleted:\n{}", r.read("a.go"));
}

/// Replacing a symbol keeps its doc comment unless the new text brings its
/// own.
#[test]
fn replace_symbol_doc_comment() {
    let src = "package p\n\n// F does a thing.\n//go:noinline\nfunc F() int { return 1 }\n\n// G stays.\nfunc G() {}\n";
    for (name, new, want) in [
        (
            "code only: the doc comment stays",
            "func F() int { return 2 }\n",
            "package p\n\n// F does a thing.\n//go:noinline\nfunc F() int { return 2 }\n\n// G stays.\nfunc G() {}\n",
        ),
        (
            "with its own doc comment: the old one is replaced",
            "// F does another thing.\nfunc F() int { return 2 }\n",
            "package p\n\n// F does another thing.\nfunc F() int { return 2 }\n\n// G stays.\nfunc G() {}\n",
        ),
        (
            "leading blank lines don't hide the comment",
            "\n// F, again.\nfunc F() int { return 3 }\n",
            "package p\n\n\n// F, again.\nfunc F() int { return 3 }\n\n// G stays.\nfunc G() {}\n",
        ),
    ] {
        let r = Repo::plain("symdoc", &[("a.go", src)]);
        let run = r.rnav_stdin(new, &["commit", "replace", "--in", "a.go:F", "--new", "@-"]);
        assert_eq!(run.code, 0, "{name}: {run:?}");
        assert_eq!(r.read("a.go"), want, "{name}");
    }
}

/// A missing @file exits 2 and says so.
#[test]
fn load_arg_missing_file_exits_2() {
    let r = Repo::plain("loadarg", &[("a.go", TARGET_SRC)]);
    let missing = r.base.join("nope.txt");
    let run = r.rnav(&["commit", "replace", "--in", "a.go", "--old", &format!("@{}", missing.display()), "--new", "x"]);
    assert_eq!(run.code, 2, "{run:?}");
    assert!(run.stderr.contains("could not be read"), "{}", run.stderr);
    assert_eq!(r.read("a.go"), TARGET_SRC);
}

/// A symbol whose indexed span stops inside a bracket (the parsers end a
/// multi-line TS `type` alias at its first line) is refused for replace and
/// insert, and the file is untouched. A line range is the way through.
#[test]
fn symbol_edit_refuses_a_span_that_leaves_a_bracket_open() {
    let src = "export type Routes = {\n  a: 1;\n};\n\nexport function after() {}\n";
    let r = Repo::plain("spanguard", &[("c.ts", src)]);
    let run = r.rnav_stdin("export type Routes = {};\n", &["commit", "replace", "--in", "c.ts:Routes", "--new", "@-"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(run.stderr.contains("bracket still open") && run.stderr.contains("c.ts:1-"), "{}", run.stderr);
    let run = r.rnav_stdin("const z = 1;\n", &["commit", "insert", "--after", "c.ts:Routes", "--content", "@-"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(r.read("c.ts"), src, "a refused edit wrote the file");
    r.rnav_stdin("export type Routes = {};\n", &["commit", "replace", "--in", "c.ts:1-3", "--new", "@-"]).ok();
    assert_eq!(r.read("c.ts"), "export type Routes = {};\n\nexport function after() {}\n");
}

fn five_funcs(body: [&str; 5]) -> String {
    let mut b = String::from("package p\n");
    for (i, name) in ["first", "second", "third", "fourth", "last"].iter().enumerate() {
        b += &format!("\nfunc {name}() int {{\n\treturn {}\n}}\n", body[i]);
    }
    b
}

/// Two edits far apart name their own
/// symbols, and the diff after the commit shows only the changed lines, each
/// run headed by its own file:line.
#[test]
fn commit_reports_touched_symbols_and_runs() {
    let before = five_funcs(["1", "2", "3", "4", "5"]);
    let r = Repo::plain("report", &[("p.go", &before)]);
    let blocks = "<<<<<<< old\n\treturn 1\n=======\n\treturn 10\n>>>>>>> new\n<<<<<<< old\n\treturn 5\n=======\n\treturn 50\n>>>>>>> new\n";
    let run = r.rnav_stdin(blocks, &["commit", "replace", "--in", "p.go"]);
    run.ok();
    let out = run.out();
    for want in ["p.go:first", "p.go:last"] {
        assert!(out.contains(want), "report missing {want}:\n{out}");
    }
    for not in ["second", "third", "fourth"] {
        assert!(!out.contains(not), "report names untouched {not}:\n{out}");
    }
    let after = r.read("p.go");
    for want in ["return 10", "return 50"] {
        let ln = after.lines().position(|l| l.contains(want)).unwrap() + 1;
        assert!(
            out.contains(&format!("p.go:{ln}\n")) && out.contains(&format!("+\t{want}")),
            "no p.go:{ln} run adding {want}:\n{out}"
        );
    }
    assert!(!out.contains("return 3"), "context lines leaked into the diff:\n{out}");
}

/// Past the per-file cap the report
/// says how many symbols it left out.
#[test]
fn commit_report_says_what_it_omits() {
    let mut before = String::from("package p\n");
    for i in 0..9 {
        before += &format!("\nfunc f{}() int {{\n\treturn 1\n}}\n", (b'a' + i) as char);
    }
    let r = Repo::plain("omit", &[("p.go", &before)]);
    let run = r.rnav(&["commit", "replace", "--in", "p.go", "--old", "return 1", "--new", "return 2", "--all"]);
    run.ok();
    assert!(run.out().contains("3 more edited symbol(s)"), "want an omitted count:\n{}", run.out());
}

/// A flag a command does not take exits 2 naming it; every
/// accepted spelling gets past the flag check.
#[test]
fn check_cmd_flags_exit_codes() {
    let r = Repo::plain("flags", &[("a.go", "package p\n\nfunc Foo() {}\n"), ("a.json", "{\"n\": 1}\n")]);
    for (args, rejected) in [
        (&["files", "Foo", "--json"][..], false),
        (&["files", "Foo", "--verify"], true),
        (&["plan", "replace", "--old", "-x", "--new", "y", "--verify"], true),
        (&["commit", "replace", "--old", "-x", "--new", "y", "--verify=related"], false),
        (&["commit", "set", "a.json", "n", "-5", "--verify"], false),
        (&["commit", "set", "a.json", "n", "5", "--bogus"], true),
        (&["focus", "a.go", "--pad", "3"], false),
        (&["orient", "X", "--kind", "function", "--nope"], true),
        (&["commit", "replace", "--in", "a.go", "--old", "-x", "--new", "y", "--verify=related", "--all"], false),
        (&["commit", "replace", "--in", "a.go", "--verfy"], true),
        (&["files", "--", "-i"], false),
    ] {
        let run = r.rnav(args);
        if rejected {
            assert_eq!(run.code, 2, "{args:?}: {run:?}");
            assert!(run.stderr.contains("unknown flag"), "{args:?}: {}", run.stderr);
        } else {
            assert!(run.code != 2 && !run.stderr.contains("unknown flag"), "{args:?}: {run:?}");
        }
    }
}

/// The flags `rnav help <command>` lists: (name, takes a value).
fn advertised(r: &Repo, cmd: &str) -> Vec<(String, bool)> {
    let help = r.rnav(&["help", cmd]);
    help.ok();
    let mut v = Vec::new();
    let mut in_flags = false;
    for l in help.stdout.lines() {
        if l == "Flags:" {
            in_flags = true;
            continue;
        }
        if !in_flags || !l.starts_with("  --") {
            if in_flags && l.is_empty() {
                break;
            }
            continue;
        }
        let mut f = l.split_whitespace();
        let name = f.next().unwrap().to_string();
        if name.contains('=') {
            continue; // --verify=related: a mode of --verify
        }
        let takes = f.next().is_some_and(|a| a.starts_with('<'));
        v.push((name, takes));
    }
    v
}

/// The flags a command's check names when it rejects one: "(accepts …)".
fn accepted(r: &Repo, args: &[&str]) -> Vec<String> {
    let mut a: Vec<&str> = args.to_vec();
    a.push("--zz-not-a-flag");
    let run = r.rnav(&a);
    assert_eq!(run.code, 2, "{a:?}: {run:?}");
    let s = &run.stderr;
    let i = s.find("(accepts ").unwrap_or_else(|| panic!("{a:?}: no accepts list: {s}"));
    s[i + 9..s[i..].find(')').unwrap() + i]
        .split(", ")
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .collect()
}

/// What `rnav help <command>`
/// advertises and what the command accepts are one set: every flag a
/// subcommand accepts is advertised, and every advertised flag passes the
/// check of some subcommand (plan/commit: across their subcommands). The
/// flags of rename and drop --match (--to, --code, --round, --substring,
/// --match …) are checked in cmd_rename.rs.
#[test]
fn help_flags_match_accepted_flags() {
    let r = Repo::plain("helpflags", &[("a.go", "package p\n"), ("a.json", "{}\n")]);
    let forms: &[(&str, &[&[&str]])] = &[
        ("orient", &[&["orient", "X"]]),
        ("focus", &[&["focus", "a.go"]]),
        ("files", &[&["files", "x"]]),
        ("refs", &[&["refs", "X"]]),
        ("changed", &[&["changed"]]),
        ("plan", &[&["plan", "replace"], &["plan", "set", "a.json", "a", "1"]]),
        (
            "commit",
            &[
                &["commit", "replace"],
                &["commit", "insert"],
                &["commit", "drop", "--in", "a.go:1-1"],
                &["commit", "create", "new.txt"],
                &["commit", "set", "a.json", "a", "1"],
            ],
        ),
        ("verify", &[&["verify"]]),
        ("install", &[&["install"]]),
    ];
    let rename_only = ["--to", "--code", "--round", "--substring", "--force", "--expand", "--include-text", "--match"];
    for (cmd, subs) in forms {
        let adv = advertised(&r, cmd);
        let mut union: Vec<String> = Vec::new();
        for sub in *subs {
            for f in accepted(&r, sub) {
                assert!(
                    adv.iter().any(|(n, _)| *n == f),
                    "rnav {}: accepts {f}, but help doesn't list it",
                    sub.join(" ")
                );
                union.push(f);
            }
        }
        for (name, _) in &adv {
            if (*cmd == "plan" || *cmd == "commit") && rename_only.contains(&name.as_str()) && !union.contains(name) {
                continue;
            }
            assert!(union.contains(name), "rnav {cmd}: help advertises {name}, but the command rejects it");
        }
    }
}

/// Arguments typed from a subdirectory are
/// cwd-relative; a symbol and a path not under the cwd stay as typed; --in
/// repeats and takes comma lists.
#[test]
fn args_rebased_from_subdirectory() {
    let r = Repo::plain(
        "rebase",
        &[
            ("sub/deep/b.go", "package deep\n\nfunc Foo() int {\n\treturn 1\n}\n"),
            ("other/x.go", "package other\n\nfunc Bar() int { return 2 }\n"),
        ],
    );
    let sub = r.path("sub/deep");
    let at = |args: &[&str]| r.run(&sub, args, None, &[]);
    for target in ["b.go", "b.go:Foo", "b.go:3-5", "Foo", "other/x.go"] {
        let run = at(&["focus", target]);
        assert_eq!(run.code, 0, "focus {target} from sub/deep: {run:?}");
    }
    assert!(at(&["focus", "b.go:Foo"]).stdout.starts_with("sub/deep/b.go:"), "addresses print repo-relative");
    at(&["commit", "replace", "--in", "b.go:Foo", "--old", "return 1", "--new", "return 3"]).ok();
    assert!(r.read("sub/deep/b.go").contains("return 3"));
    at(&["commit", "replace", "--in", ".", "--old", "return 3", "--new", "return 4"]).ok();
    assert!(r.read("sub/deep/b.go").contains("return 4"));

    let r = Repo::plain(
        "scopes",
        &[("a/x.go", "needle\n"), ("b/x.go", "needle\n"), ("c/x.go", "needle\n"), ("d/x.go", "needle\n")],
    );
    let run = r.rnav(&["plan", "replace", "--old", "needle", "--new", "pin", "--in", "a,b", "--in", "c"]);
    run.ok();
    let out = run.out();
    for d in ["a/x.go", "b/x.go", "c/x.go"] {
        assert!(out.contains(d), "scope misses {d}:\n{out}");
    }
    assert!(!out.contains("d/x.go"), "scope has d/x.go:\n{out}");
}

/// An absolute
/// path outside the repository addresses a symbol (and a line) like any
/// other path.
#[test]
fn absolute_addr_outside_repo_edits() {
    let r = Repo::plain("absaddr", &[("in.go", "package p\n")]);
    let other_dir = r.base.join("other");
    std::fs::create_dir_all(&other_dir).unwrap();
    let other = other_dir.join("x.go");
    std::fs::write(&other, "package q\n\nfunc Far() int { return 1 }\n").unwrap();
    let o = other.to_str().unwrap();
    r.rnav(&["commit", "insert", "--after", &format!("{o}:Far"), "--content", "func Near() int { return 2 }"]).ok();
    r.rnav(&["commit", "insert", "--before", &format!("{o}:3"), "--content", "// line 3"]).ok();
    assert_eq!(
        std::fs::read_to_string(&other).unwrap(),
        "package q\n\n// line 3\nfunc Far() int { return 1 }\n\nfunc Near() int { return 2 }\n"
    );
}
