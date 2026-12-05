package dispatch

import (
	"path/filepath"
	"testing"
)

// `commit replace --in file:Symbol --new` keeps the symbol's doc comment when
// --new is just the code, and replaces it when --new brings its own (it used
// to keep the old one too, duplicating it).
func TestReplaceSymbol_DocComment(t *testing.T) {
	const src = "package p\n\n// F does a thing.\n//go:noinline\nfunc F() int { return 1 }\n\n// G stays.\nfunc G() {}\n"
	for _, c := range []struct{ name, newS, want string }{
		{"code only: the doc comment stays", "func F() int { return 2 }\n",
			"package p\n\n// F does a thing.\n//go:noinline\nfunc F() int { return 2 }\n\n// G stays.\nfunc G() {}\n"},
		{"with its own doc comment: the old one is replaced", "// F does another thing.\nfunc F() int { return 2 }\n",
			"package p\n\n// F does another thing.\nfunc F() int { return 2 }\n\n// G stays.\nfunc G() {}\n"},
		{"leading blank lines don't hide the comment", "\n// F, again.\nfunc F() int { return 3 }\n",
			"package p\n\n\n// F, again.\nfunc F() int { return 3 }\n\n// G stays.\nfunc G() {}\n"},
	} {
		root := codeRepo(t, map[string]string{"a.go": src})
		code, stderr := runCommitStdin(t, root, c.newS, "replace", "--in", "a.go:F", "--new", "@-")
		if code != 0 {
			t.Fatalf("%s: exit %d:\n%s", c.name, code, stderr)
		}
		if got := readFile(t, filepath.Join(root, "a.go")); got != c.want {
			t.Errorf("%s:\ngot:\n%s\nwant:\n%s", c.name, got, c.want)
		}
	}
}

func TestStartsWithLeadingLine(t *testing.T) {
	for text, want := range map[string]bool{
		"// doc\nfunc F() {}":          true,
		"\n\n  /** doc */\nclass A {}": true,
		"# doc\ndef f(): pass":         true,
		"@Override\nvoid f() {}":       true,
		"#[derive(Debug)]\nstruct S;":  true,
		"func F() {}\n// trailing":     false,
		"#include <x.h>\nint f();":     false,
		"":                             false,
	} {
		if got := startsWithLeadingLine(text); got != want {
			t.Errorf("startsWithLeadingLine(%q) = %v, want %v", text, got, want)
		}
	}
}
