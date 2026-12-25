//! Regression tests for previously pinned parser line-drift and scoping bugs.
use parsers::cpp::parse_cpp;
use parsers::csharp::parse_csharp;
use parsers::php::parse_php;
use parsers::ruby::parse_ruby;
use parsers::rust::parse_rust;
use parsers::swift::parse_swift;

#[test]
fn csharp_enum_no_trailing_comma_and_raw_interp_string() {
    let src = b"enum Color {\n    Red = 1,\n    Blue = (\n        2\n    )\n}\nclass After {\n    void M() {\n        var s = $\"\"\"\n            hello\n            } not end\n            \"\"\";\n    }\n    void Next() {}\n}\n";
    let res = parse_csharp(src);
    let after = res.symbols.iter().find(|s| s.name == b"After").expect("After");
    assert_eq!(after.start_line, 7);
    assert_eq!(after.end_line, 15);
    let m = res.symbols.iter().find(|s| s.name == b"M").expect("M");
    assert_eq!(m.start_line, 8);
    assert_eq!(m.end_line, 13);
    let next = res.symbols.iter().find(|s| s.name == b"Next").expect("Next");
    assert_eq!(next.start_line, 14);
    assert_eq!(next.end_line, 14);
}

#[test]
fn swift_protocol_bodyless_func_and_multiline_tuple() {
    let src = b"protocol Service {\n    func fetch(id: Int) -> String\n    var count: Int { get }\n    func reset()\n}\nstruct S {\n    var (a,\n         b) = (1, 2)\n    func after() {}\n}\n";
    let res = parse_swift(src);
    let fetch = res.symbols.iter().find(|s| s.name == b"fetch").expect("fetch");
    assert_eq!((fetch.start_line, fetch.end_line), (2, 2));
    let count = res.symbols.iter().find(|s| s.name == b"count").expect("count");
    assert_eq!(count.start_line, 3);
    let reset = res.symbols.iter().find(|s| s.name == b"reset").expect("reset");
    assert_eq!((reset.start_line, reset.end_line), (4, 4));
    let after = res.symbols.iter().find(|s| s.name == b"after").expect("after");
    assert_eq!(after.start_line, 9);
}

#[test]
fn php_multiline_const_line_numbers() {
    let src =
        b"<?php\nclass C {\n    const ITEMS = [\n        'a',\n        'b',\n    ];\n    public function run() {}\n}\n";
    let res = parse_php(src);
    let run = res.symbols.iter().find(|s| s.name == b"run").expect("run");
    assert_eq!(run.start_line, 7);
}

#[test]
fn cpp_enum_initializer_does_not_close_namespace() {
    let src = b"namespace n {\n    enum E { A = 1 };\n    int f() { return 0; }\n}\n";
    let res = parse_cpp(src);
    let ns = res.symbols.iter().position(|s| s.name == b"n").expect("namespace n");
    assert_eq!(res.symbols[ns].end_line, 4);
    let f = res.symbols.iter().find(|s| s.name == b"f").expect("f");
    assert_eq!(f.parent, ns as i64);
}

#[test]
fn ruby_trailing_colon_class_not_empty() {
    let src = b"class Foo::\nend\n";
    let res = parse_ruby(src);
    assert!(res.symbols.iter().all(|s| !s.name.is_empty()), "emitted empty symbol name");
}

#[test]
fn rust_break_not_treated_as_raw_byte_string() {
    let src = b"fn f() {\n    loop {\n        break;\n    }\n}\nfn g() {}\n";
    let res = parse_rust(src);
    let names: Vec<&[u8]> = res.symbols.iter().map(|s| s.name.as_slice()).collect();
    assert_eq!(names, vec![&b"f"[..], &b"g"[..]]);
}
