package dispatch

import (
	"bytes"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

func TestInsertPoint(t *testing.T) {
	src := []byte("package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n")
	sym := func(start, end int) *ondemand.SymbolInfo {
		return &ondemand.SymbolInfo{StartLine: uint32(start), EndLine: uint32(end)}
	}
	cases := []struct {
		name  string
		a     editAddr
		after bool
		want  string
	}{
		{"before symbol goes above its doc and directives", editAddr{sym: sym(5, 5)}, false,
			"package p\n\nfunc X() {}\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n"},
		{"after symbol leaves a blank line", editAddr{sym: sym(5, 5)}, true,
			"package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc X() {}\n\nfunc B() {}\n"},
		{"after the last symbol", editAddr{sym: sym(7, 7)}, true,
			"package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n\nfunc X() {}\n"},
		{"after line N", editAddr{line: 1}, true,
			"package p\nfunc X() {}\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n"},
		{"end of file", editAddr{}, true,
			"package p\n\n// Doc.\n//go:noinline\nfunc A() {}\n\nfunc B() {}\n\nfunc X() {}\n"},
	}
	for _, c := range cases {
		off, text := insertPoint(src, c.a, c.after, "func X() {}")
		got := string(src[:off]) + text + string(src[off:])
		if got != c.want {
			t.Errorf("%s:\ngot  %q\nwant %q", c.name, got, c.want)
		}
	}
}

// Preprocessor lines above a C function are not its doc: inserting before the
// function must not hop above #include.
func TestLeadingStart_StopsAtPreprocessor(t *testing.T) {
	lines := bytes.SplitAfter([]byte("#include <x.h>\n// doc\nint f(void);\n"), []byte("\n"))
	if got := leadingStart(lines, 3); got != 2 {
		t.Errorf("leadingStart = %d, want 2 (the doc line, below #include)", got)
	}
}
