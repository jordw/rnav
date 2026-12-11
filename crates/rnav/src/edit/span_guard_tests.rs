use super::leaves_bracket_open as open;

#[test]
fn balanced_and_cut_short() {
    assert!(!open(b"func f() {\n\treturn 1\n}\n"));
    assert!(open(b"export const x = {\n"));
    assert!(open(b"val c = listOf(\n"));
    assert!(open(b"x = f('a',\n"), "an open call after a quoted arg");
}

#[test]
fn brackets_in_strings_and_comments_do_not_count() {
    for src in [
        "s := \"{\"\n",
        "s := `{{`\n",
        "x = 1 // {\n",
        "x = 1 # (\n",
        "x = 1 /* { */\n",
        "let c = '{';\n",
        "let c = '\\'';\n",
        "fn f<'a>(x: &'a str) {\n}\n",
        "// don't {\nx = 1\n",
        "D = \"\"\"\n(\n\"\"\"\n",
        "s = \"a\\\"{\"\n",
        "x = 'foo(bar'\n",
        "x = 'a {' + 'b ['\n",
        "-- ( open in a lua comment\nlocal x = 1\n",
        "i--;\nf(i)\n",
    ] {
        assert!(!open(src.as_bytes()), "false positive on {src:?}");
    }
}

#[test]
fn unterminated_block_comment_errs_balanced() {
    assert!(!open(b"x = { /* \n"));
}

#[test]
fn slashes_inside_code_are_not_comments() {
    for src in ["x = uri.sub(%r{^(\\w+://)?([^/:]+:)?}, \"\")\n", "u = f(a, b)://(\n)\n"] {
        assert!(!open(src.as_bytes()), "false positive on {src:?}");
    }
}

#[test]
fn trailing_backslash_does_not_run_past_the_end() {
    assert!(!open(b"s = \"abc\\"));
    assert!(!open(b"c = '\\"));
}
