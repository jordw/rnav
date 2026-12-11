//! Tests of the lexkit scanner and scope stack.
//!
//! lexkit has no shared interpolated-string scanner (each parser keeps its
//! own), so the two interpolated-string tests run on the Ruby parser's
//! (`"…#{…}…"`, with `rb_skip_interp` skipping the interpolation).

use crate::lexkit::{is_default_ident_start, Scanner, Scope, ScopeStack, DEFAULT_IDENT_CONT, DEFAULT_IDENT_START};
use crate::ruby::rb_scan_interp_string;

fn rest<'a>(s: &Scanner<'a>) -> &'a [u8] {
    &s.src[s.pos..]
}

#[test]
fn scanner_peek_and_advance() {
    let mut s = Scanner::new(b"abc");
    assert_eq!(s.peek(), b'a');
    assert_eq!(s.peek_at(1), b'b');
    assert_eq!(s.peek_at(5), 0, "PeekAt out of bounds");
    assert!(!s.eof(), "premature EOF");
    s.next();
    s.next();
    s.next();
    assert!(s.eof(), "EOF after advance");
    assert_eq!(s.peek(), 0, "Peek at EOF");
}

#[test]
fn scanner_line_counting() {
    let mut s = Scanner::new(b"a\nb\nc");
    assert_eq!(s.line, 1);
    s.advance(2);
    assert_eq!(s.line, 2);
    s.advance(2);
    assert_eq!(s.line, 3);
}

#[test]
fn scanner_starts_with() {
    let mut s = Scanner::new(b"foo bar");
    assert!(s.starts_with(b"foo"));
    assert!(!s.starts_with(b"bar"));
    s.advance(4);
    assert!(s.starts_with(b"bar"));
}

#[test]
fn scanner_skip_line_comment() {
    let mut s = Scanner::new(b"// hello\nnext");
    s.advance(2);
    s.skip_line_comment();
    assert_eq!(s.peek(), b'\n');
    assert_eq!(s.line, 1, "line moved");
}

#[test]
fn scanner_skip_block_comment() {
    let mut s = Scanner::new(b"/* line1\nline2 */after");
    s.advance(2);
    s.skip_block_comment(b"*/");
    assert_eq!(rest(&s), b"after");
    assert_eq!(s.line, 2);
}

#[test]
fn scanner_scan_simple_string() {
    for (name, input, rem) in [
        ("basic", &b"\"hello\"rest"[..], &b"rest"[..]),
        ("escaped_quote", b"\"a\\\"b\"rest", b"rest"),
        ("newline_in_body", b"\"a\nb\"rest", b"rest"),
        ("unterminated", b"\"abc", b""),
    ] {
        let mut s = Scanner::new(input);
        s.scan_simple_string(b'"');
        assert_eq!(rest(&s), rem, "{name}");
    }
}

/// Ruby's `#{…}` string, where the interpolation must be skipped and the
/// scan stop right after the closing quote.
#[test]
fn scanner_scan_interpolated_string() {
    let mut s = Scanner::new(b"\"hello #{name}!\"rest");
    rb_scan_interp_string(&mut s, b'"');
    assert_eq!(rest(&s), b"rest");
    // A quote inside the interpolation does not end the string.
    let mut s = Scanner::new(b"\"a #{h[\"}\"]} b\"rest");
    rb_scan_interp_string(&mut s, b'"');
    assert_eq!(rest(&s), b"rest");
}

/// Nested interpolated string: "a #{"b #{c}"}"end.
#[test]
fn scanner_scan_interpolated_string_nested() {
    let mut s = Scanner::new(b"\"a #{\"b #{c}\"}\"end");
    rb_scan_interp_string(&mut s, b'"');
    assert_eq!(rest(&s), b"end");
}

#[test]
fn scanner_scan_slash_regex() {
    for (input, rem) in [
        (&b"/abc/g rest"[..], &b" rest"[..]),
        (b"/\\//g rest", b" rest"),
        (b"/[a/b]/i rest", b" rest"),
        (b"/foo/gimsuy rest", b" rest"),
    ] {
        let mut s = Scanner::new(input);
        s.scan_slash_regex();
        assert_eq!(rest(&s), rem, "in={:?}", String::from_utf8_lossy(input));
    }
}

#[test]
fn scanner_scan_ident() {
    let src = b"foo_bar123 baz";
    let mut s = Scanner::new(src);
    let id = s.scan_ident_table(&DEFAULT_IDENT_START, &DEFAULT_IDENT_CONT);
    assert_eq!(id, b"foo_bar123");
    assert_eq!(s.peek(), b' ', "stopped wrong");
    // Zero-copy: the returned slice is a subslice of src.
    assert!(std::ptr::eq(id.as_ptr(), src.as_ptr()), "scan_ident should be zero-copy");
}

#[test]
fn scanner_scan_ident_empty_on_non_ident() {
    let mut s = Scanner::new(b"123abc");
    let id = s.scan_ident_table(&DEFAULT_IDENT_START, &DEFAULT_IDENT_CONT);
    assert!(id.is_empty());
    assert_eq!(s.pos, 0, "scanner advanced on failed ident");
}

#[test]
fn scanner_skip_balanced() {
    fn strs(sc: &mut Scanner) -> bool {
        if sc.peek() == b'"' {
            sc.scan_simple_string(b'"');
            return true;
        }
        false
    }
    let mut s = Scanner::new(b"(a(\"b)\", c(1)))after");
    s.skip_balanced(b'(', b')', Some(strs));
    assert_eq!(rest(&s), b"after");
}

#[test]
fn scanner_skip_angles() {
    let mut s = Scanner::new(b"<T extends Array<number>>rest");
    s.skip_angles();
    assert_eq!(rest(&s), b"rest");
}

#[test]
fn scope_stack() {
    let mut ss: ScopeStack<&str> = ScopeStack::new();
    assert_eq!(ss.depth(), 0);
    ss.push(Scope { data: "class", sym_idx: 0, open_line: 1 });
    ss.push(Scope { data: "method", sym_idx: 1, open_line: 5 });
    assert_eq!(ss.depth(), 2);
    assert_eq!(ss.top().map(|e| e.data), Some("method"));
    assert_eq!(ss.nearest_sym(), 1);
    // No `any` method: callers iterate the entries.
    assert!(ss.entries.iter().any(|e| e.data == "class"));
    let e = ss.pop();
    assert_eq!(e.map(|e| e.data), Some("method"));
    assert_eq!(ss.nearest_sym(), 0);
}

#[test]
fn scope_stack_empty_pop() {
    let mut ss: ScopeStack<i32> = ScopeStack::default();
    assert!(ss.pop().is_none());
    assert!(ss.top().is_none());
    assert_eq!(ss.nearest_sym(), -1);
}

#[test]
fn ident_predicates() {
    for (c, start, cont) in [
        (b'a', true, true),
        (b'Z', true, true),
        (b'_', true, true),
        (b'0', false, true),
        (b'9', false, true),
        (b' ', false, false),
        (b'$', false, false),
    ] {
        assert_eq!(is_default_ident_start(c), start, "IsDefaultIdentStart({:?})", c as char);
        assert_eq!(DEFAULT_IDENT_START[c as usize], start, "DEFAULT_IDENT_START[{:?}]", c as char);
        assert_eq!(DEFAULT_IDENT_CONT[c as usize], cont, "DEFAULT_IDENT_CONT[{:?}]", c as char);
    }
}

#[test]
fn scanner_skip_ws_and_cslash_comments() {
    for (name, src, want_byte, want_line) in [
        ("plain spaces", "   x", b'x', 1),
        ("tabs and crlf", "\t\r\n x", b'x', 2),
        ("line comment then code", "// hi\nx", b'x', 2),
        ("line comment stops at newline, not past", "//c\n//d\ny", b'y', 3),
        ("block comment same line", "/* a */x", b'x', 1),
        ("block comment multiline counts newlines", "/* a\nb\n */x", b'x', 3),
        ("mixed ws and both comments", "  // a\n  /* b\nc */  z", b'z', 3),
        ("slash that is not a comment is left alone", "a / b", b'a', 1),
        ("division operator not treated as comment", "x/y", b'x', 1),
        ("unterminated block goes to EOF", "/* never closed", 0, 1),
    ] {
        let mut s = Scanner::new(src.as_bytes());
        s.skip_ws_and_cslash_comments();
        let got = if s.eof() { 0 } else { s.peek() };
        assert_eq!(got, want_byte, "{name}: rest byte");
        assert_eq!(s.line, want_line, "{name}: line");
    }
}

fn stmt_end(src: &str, strs: Option<crate::lexkit::StringScanner>) -> i64 {
    Scanner::new(src.as_bytes()).statement_end_line(strs)
}

fn quotes(s: &mut Scanner) -> bool {
    match s.peek() {
        q @ (b'"' | b'\'') => {
            s.scan_simple_string(q);
            true
        }
        b'#' => {
            s.skip_line_comment();
            true
        }
        _ => false,
    }
}

#[test]
fn statement_end_line_cases() {
    for (name, src, want) in [
        ("one line", "x = 1\ny = 2\n", 1),
        ("semicolon", "x = 1; y = 2\n", 1),
        ("object literal", "x = {\n  a: 1,\n  b: [\n    2,\n  ],\n}\nnext\n", 6),
        ("call", "x = f(\n  1,\n  2)\nnext\n", 3),
        ("trailing operator", "x =\n  5\nnext\n", 2),
        ("trailing comma", "a = 1,\n  b = 2\nnext\n", 2),
        ("method chain", "x = foo\n  .bar()\n  .baz()\nnext\n", 3),
        ("leading &&", "x = a\n  && b\nnext\n", 2),
        ("backslash", "x = 1 + \\\n  2\nnext\n", 2),
        ("unmatched close ends it", "x = 1)\ny\n", 1),
        ("eof", "x = 1", 1),
    ] {
        assert_eq!(stmt_end(src, Some(quotes)), want, "{name}");
    }
}

#[test]
fn statement_end_line_ignores_brackets_in_strings_and_comments() {
    assert_eq!(stmt_end("x = \"{\" # (\ny\n", Some(quotes)), 1);
    assert_eq!(stmt_end("x = '[' + {\n  a: ')',\n}\nz\n", Some(quotes)), 3);
}

#[test]
fn statement_end_line_unterminated_bracket_is_one_line() {
    assert_eq!(stmt_end("x = f(\n1\n2\n", None), 1);
}

#[test]
fn statement_end_line_does_not_move_the_cursor() {
    let mut s = Scanner::new(b"x = {\n}\n");
    assert_eq!(s.statement_end_line(None), 2);
    assert_eq!((s.pos, s.line), (0, 1));
}
