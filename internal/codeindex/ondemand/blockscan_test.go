package ondemand

import (
	"strings"
	"testing"
)

func TestFirstTopLevelBrace_IgnoresStringsAndComments(t *testing.T) {
	for _, c := range []struct {
		body string
		want int // index of the real '{', or -1
	}{
		{`func f() { x }`, 9},
		{`fn f(sep = "{") {`, 16},   // brace inside a string is skipped
		{`fn f() /* { */ {`, 15},    // brace inside a block comment is skipped
		{"fn f() // {\n{", 12},      // brace in a line comment skipped; real one next line
		{`val x = '{'`, -1},         // brace inside a char literal, no real brace
		{"fn f() {\n// }\n}", 7},    // first real '{' at col 7
	} {
		if got := firstTopLevelBrace(c.body); got != c.want {
			t.Errorf("firstTopLevelBrace(%q) = %d, want %d", c.body, got, c.want)
		}
	}
}

func TestBraceSignature_BraceInStringDoesNotTruncate(t *testing.T) {
	// The old strings.Index cut the signature at the '{' inside the default-value
	// string, losing the rest of the parameter list.
	got := braceSignature(`function f(sep = "{") { return sep }`)
	want := `function f(sep = "{")`
	if got != want {
		t.Errorf("braceSignature = %q, want %q", got, want)
	}
}

func TestCollapseBlocks_BraceInStringPicksRealClose(t *testing.T) {
	// The '}' inside the string on line 2 must NOT be mistaken for the block's
	// closing brace (the old per-rune counter did exactly that, collapsing to the
	// wrong line and leaking the block body).
	body := "if cond {\n\ts := \"}\"\n\tmore()\n}\nafter()"
	got := collapseBlocks(body)

	if strings.Contains(got, "more()") || strings.Contains(got, `s :=`) {
		t.Errorf("block body leaked (wrong close line):\n%s", got)
	}
	if !strings.Contains(got, "after()") {
		t.Errorf("code after the block was dropped:\n%s", got)
	}
	if strings.Count(got, "...") != 1 {
		t.Errorf("want exactly one collapsed body, got:\n%s", got)
	}
	// Structure: header, collapsed body, real closing brace, trailing stmt.
	lines := strings.Split(got, "\n")
	if len(lines) != 4 || !strings.HasPrefix(lines[0], "if cond {") || strings.TrimSpace(lines[2]) != "}" {
		t.Errorf("unexpected skeleton:\n%s", got)
	}
}

func TestCollapseBlocks_StringOnlyBraceIsNotABlock(t *testing.T) {
	// `if s == "{"` opens no block — its only '{' is inside a string — so nothing
	// should be collapsed.
	body := "if s == \"{\" {\n\treturn\n}"
	got := collapseBlocks(body)
	// The real block (the trailing `{`) still collapses; the point is it isn't
	// fooled into treating the string brace as the opener.
	if !strings.Contains(got, `if s == "{"`) {
		t.Errorf("header mangled:\n%s", got)
	}
}
