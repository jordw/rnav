//! A top-level variable owns the whole statement: a multi-line initializer
//! is one span, not its first line (so a symbol edit lands on all of it).

use parsers::types::{parse, SymbolInfo};

fn span(path: &str, src: &str, name: &str) -> (i64, i64) {
    let syms: Vec<SymbolInfo> = parse(path, src.as_bytes());
    let s = syms.iter().find(|s| s.name == name.as_bytes()).unwrap_or_else(|| panic!("no {name} in {path}"));
    (s.start_line as i64, s.end_line as i64)
}

#[test]
fn ts_variables() {
    let src = "export const routes = {\n  a: 1,\n  b: `x${\"}\"}`,\n};\nconst h = async (r: R) => {\n  return 1;\n};\nconst G = [\n  1,\n];\nconst one = 1, two = 2;\nlet c = foo\n  .bar()\n  .baz();\nconst re = /[{]/;\nexport function after() {}\n";
    for (name, want) in [
        ("routes", (1, 4)),
        ("h", (5, 7)),
        ("G", (8, 10)),
        ("one", (11, 11)),
        ("two", (11, 11)),
        ("c", (12, 14)),
        ("re", (15, 15)),
        ("after", (16, 16)),
    ] {
        assert_eq!(span("a.ts", src, name), want, "{name}");
    }
}

#[test]
fn ts_function_parameter_braces_are_not_the_body() {
    let src = "function f(o: { a: number; b: string }): void {\n  return;\n}\nfunction g<T extends { x: 1 }>(v: T) {\n  return v;\n}\nfunction h() {}\n";
    assert_eq!(span("a.ts", src, "f"), (1, 3));
    assert_eq!(span("a.ts", src, "g"), (4, 6));
    assert_eq!(span("a.ts", src, "h"), (7, 7));
}

#[test]
fn ts_apostrophes_in_jsx_text_do_not_run_away() {
    let src = "const A = () => <p>it's {x}</p>;\nfunction After() {}\n";
    assert_eq!(span("a.tsx", src, "A"), (1, 1));
    assert_eq!(span("a.tsx", src, "After"), (2, 2));
}

#[test]
fn python_variables() {
    let src = "BIG = {\n    \"a\": \"}\",\n    \"b\": [1,\n          2],\n}\nX: int = 5\nY = \"\"\"\n(\n\"\"\"\ndef f(): pass\n";
    assert_eq!(span("a.py", src, "BIG"), (1, 5));
    assert_eq!(span("a.py", src, "X"), (6, 6));
    assert_eq!(span("a.py", src, "Y"), (7, 9));
    assert_eq!(span("a.py", src, "f"), (10, 10));
}

#[test]
fn ruby_constants() {
    let src = "MAP = {\n  a: 1,\n  b: \"}\",\n}\nNAME = \"x\"\ndef go; end\n";
    assert_eq!(span("a.rb", src, "MAP"), (1, 4));
    assert_eq!(span("a.rb", src, "NAME"), (5, 5));
    assert_eq!(span("a.rb", src, "go"), (6, 6));
}

#[test]
fn kotlin_properties_and_line_numbers() {
    let src = "val c = listOf(\n    1,\n    \"(\",\n)\nval d = 2\nfun main() {}\n";
    assert_eq!(span("a.kt", src, "c"), (1, 4));
    assert_eq!(span("a.kt", src, "d"), (5, 5), "a newline inside a property must still count");
    assert_eq!(span("a.kt", src, "main"), (6, 6));
}

#[test]
fn go_struct_and_interface_results() {
    let src = "package p\n\nfunc (s *S) Set(k string) struct{} {\n\treturn struct{}{}\n}\n\nfunc Get() interface{ Close() } {\n\treturn nil\n}\n\nfunc ok() {}\n";
    assert_eq!(span("a.go", src, "Set"), (3, 5));
    assert_eq!(span("a.go", src, "Get"), (7, 9));
    assert_eq!(span("a.go", src, "ok"), (11, 11));
}
