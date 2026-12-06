//! internal/dispatch's tests of the edit commands' helpers (dispatch_test.go,
//! addr_test.go, scoped_test.go, symdoc_test.go, symedit_test.go,
//! report_test.go, guards_test.go), ported where the helper has a Rust twin
//! here. Whole-command behaviour is in tests/cmd_edit.rs.
use super::*;

fn a(v: &[&str]) -> Vec<Arg> {
    v.iter().map(|s| s.as_bytes().to_vec()).collect()
}

#[test]
fn take_flag_value_cases() {
    let (rest, val) = take_flag_value(&a(&["rename", "Old", "--to", "New", "--round", "tight"]), "--to");
    assert_eq!((rest, val), (a(&["rename", "Old", "--round", "tight"]), b"New".to_vec()));
    let (rest, val) = take_flag_value(&a(&["a", "b"]), "--to");
    assert_eq!((rest, val), (a(&["a", "b"]), vec![]), "absent flag");
    let (rest, val) = take_flag_value(&a(&["x", "--to"]), "--to");
    assert_eq!((rest, val), (a(&["x", "--to"]), vec![]), "a dangling flag is not consumed");
}

#[test]
fn take_flag_cases() {
    assert_eq!(take_flag(&a(&["commit", "rename", "--verify"]), "--verify"), (a(&["commit", "rename"]), true));
    assert_eq!(take_flag(&a(&["commit", "rename"]), "--verify"), (a(&["commit", "rename"]), false));
}

#[test]
fn first_positional_cases() {
    assert_eq!(first_positional(&a(&["--in", "f.go", "replace"])), b"f.go");
    assert_eq!(first_positional(&a(&["replace", "--old", "x"])), b"replace");
    assert_eq!(first_positional(&a(&["--a", "--b"])), b"");
    assert_eq!(first_positional(&[]), b"");
}

#[test]
fn line_range_and_number() {
    for s in ["10-25", "1-1", "0-999"] {
        assert!(is_line_range(s), "{s}");
    }
    for s in ["10", "a-b", "10-", "-25", "10-25-30", "Symbol"] {
        assert!(!is_line_range(s), "{s}");
    }
    for (s, want) in
        [("120", true), ("1", true), ("0", false), ("-3", false), ("12-14", false), ("Foo", false), ("", false)]
    {
        assert_eq!(is_line_number(s), want, "{s:?}");
    }
}

#[test]
fn parse_range_target_cases() {
    for (input, want) in [
        ("internal/plan/plan.go:10-25", Some(("internal/plan/plan.go", 10, 25))),
        ("a.go:5-5", Some(("a.go", 5, 5))),
        ("a.go", None),
        ("internal/plan", None),
        ("a.go:Symbol", None),
        ("a.go:10-", None),
        ("a.go:10", None),
        ("C:/win/path.go:3-9", Some(("C:/win/path.go", 3, 9))),
    ] {
        assert_eq!(parse_range_target(input), want.map(|(f, lo, hi)| (f.to_string(), lo, hi)), "{input}");
    }
}

#[test]
fn cut_addr_cases() {
    for (input, file, rest, found) in [
        ("a.go:Sym", "a.go", "Sym", true),
        ("a.go:12", "a.go", "12", true),
        ("a.go", "a.go", "", false),
        ("Class:method", "Class", "method", true),
        (r"C:\other\x.go:Sym", r"C:\other\x.go", "Sym", true),
        (r"D:\other\x.go:3-9", r"D:\other\x.go", "3-9", true),
        ("C:/other/x.go:Sym", "C:/other/x.go", "Sym", true),
        (r"C:\other\x.go", r"C:\other\x.go", "", false),
        ("C:Sym", "C", "Sym", true),
        ("dir/a.go:Outer:inner", "dir/a.go", "Outer:inner", true),
    ] {
        assert_eq!(cut_addr(input), (file, rest, found), "{input}");
    }
}

#[test]
fn in_note_and_excerpt() {
    assert_eq!(in_note(b""), b"");
    assert_eq!(in_note(b"pkg/file.go"), b" --in pkg/file.go");
    assert_eq!(excerpt(b"plain"), br#""plain""#);
    assert_eq!(excerpt(b"first\nsecond"), "\"first …\"".as_bytes());
    assert_eq!(excerpt("x".repeat(70).as_bytes()), format!("\"{}…\"", "x".repeat(60)).as_bytes());
}

/// TestLoadArg's non-exiting paths (a missing @file exits 2: tests/cmd_edit.rs).
#[test]
fn load_arg_cases() {
    let s = txn::go_tests::Scratch::new("loadarg");
    let path = s.file("body.txt", b"loaded\n");
    for (input, want) in [
        ("literal".to_string(), "literal".to_string()),
        (format!("@{path}"), "loaded\n".to_string()),
        ("@@notafile".to_string(), "@notafile".to_string()),
        (format!("@@{path}"), format!("@{path}")),
    ] {
        assert_eq!(load_arg("plan", "--old", input.as_bytes()), want.as_bytes(), "{input}");
    }
}

#[test]
fn starts_with_leading_line_cases() {
    for (text, want) in [
        ("// doc\nfunc F() {}", true),
        ("\n\n  /** doc */\nclass A {}", true),
        ("# doc\ndef f(): pass", true),
        ("@Override\nvoid f() {}", true),
        ("#[derive(Debug)]\nstruct S;", true),
        ("func F() {}\n// trailing", false),
        ("#include <x.h>\nint f();", false),
        ("", false),
    ] {
        assert_eq!(starts_with_leading_line(text.as_bytes()), want, "{text:?}");
    }
}

/// TestLeadingStart_StopsAtPreprocessor.
#[test]
fn leading_start_stops_at_preprocessor() {
    let lines = split_lines(b"#include <x.h>\n// doc\nint f(void);\n");
    assert_eq!(leading_start(&lines, 3), 2);
}

#[test]
fn insert_point_cases() {
    let src = b"package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n";
    let sym =
        |start: u32, end: u32| Some(Sym { name: vec![], start_line: start, end_line: end, start_byte: 0, end_byte: 0 });
    let addr = |sym: Option<Sym>, line: i64| EditAddr { file: String::new(), rel: String::new(), line, sym };
    for (name, at, after, want) in [
        (
            "before symbol goes above its doc and directives",
            addr(sym(5, 5), 0),
            false,
            "package p\n\nfunc X() {}\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n",
        ),
        (
            "after symbol leaves a blank line",
            addr(sym(5, 5), 0),
            true,
            "package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc X() {}\n\nfunc B() {}\n",
        ),
        (
            "after the last symbol",
            addr(sym(7, 7), 0),
            true,
            "package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n\nfunc X() {}\n",
        ),
        (
            "after line N",
            addr(None, 1),
            true,
            "package p\nfunc X() {}\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n",
        ),
        (
            "end of file",
            addr(None, 0),
            true,
            "package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n\nfunc X() {}\n",
        ),
    ] {
        let (off, text) = insert_point(src, &at, after, b"func X() {}");
        let got = [&src[..off], text.as_slice(), &src[off..]].concat();
        assert_eq!(String::from_utf8(got).unwrap(), want, "{name}");
    }
}

fn five_funcs(body: [&str; 5]) -> String {
    let mut b = String::from("package p\n");
    for (i, name) in ["first", "second", "third", "fourth", "last"].iter().enumerate() {
        b += &format!("\nfunc {name}() int {{\n\treturn {}\n}}\n", body[i]);
    }
    b
}

/// TestSrcSymbol: a batch edit's line resolves in the text it was counted in.
#[test]
fn src_symbol_cases() {
    let src = five_funcs(["1", "2", "3", "4", "5"]);
    assert_eq!(src_symbol("p.go", src.as_bytes(), 7), b" [second]");
    assert_eq!(src_symbol("p.go", src.as_bytes(), 1), b"");
}

/// TestRepoRootAndRebase, the repoRoot half (the rebase half runs from a
/// subdirectory: tests/cmd_edit.rs).
#[test]
fn repo_root_cases() {
    let s = txn::go_tests::Scratch::new("root");
    let sub = OS.join(&[&s.0, "sub", "deep"]);
    std::fs::create_dir_all(OS.join(&[&s.0, ".git"])).unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    assert_eq!(repo_root(&sub), s.0);
    let nogit = txn::go_tests::Scratch::new("nogit");
    // A scratch dir under the system temp dir: no .git above it.
    assert_eq!(repo_root(&nogit.0), nogit.0);
}
