//! Port of internal/codeindex/ondemand/blockscan_test.go (the brace scan
//! behind signatures). A child of signature.rs, for its private helpers.
use super::{brace_signature, first_top_level_brace};

/// TestFirstTopLevelBrace_IgnoresStringsAndComments (Go's -1 is None).
#[test]
fn first_top_level_brace_ignores_strings_and_comments() {
    for (body, want) in [
        ("func f() { x }", Some(9)),
        ("fn f(sep = \"{\") {", Some(16)), // brace inside a string is skipped
        ("fn f() /* { */ {", Some(15)),    // brace inside a block comment is skipped
        ("fn f() // {\n{", Some(12)),      // brace in a line comment skipped; real one next line
        ("val x = '{'", None),             // brace inside a char literal, no real brace
        ("fn f() {\n// }\n}", Some(7)),    // first real '{' at col 7
    ] {
        assert_eq!(first_top_level_brace(body.as_bytes()), want, "first_top_level_brace({body:?})");
    }
}

/// TestBraceSignature_BraceInStringDoesNotTruncate.
#[test]
fn brace_signature_brace_in_string_does_not_truncate() {
    let got = brace_signature(b"function f(sep = \"{\") { return sep }");
    assert_eq!(String::from_utf8_lossy(&got), "function f(sep = \"{\")");
}
