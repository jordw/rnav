package search

import (
	"os"
	"path/filepath"
	"testing"
)

func TestIsGlob(t *testing.T) {
	for _, c := range []struct {
		pat  string
		glob bool
	}{
		{"**/*.go", true},
		{"cmd/*/main.go", true},
		{"TODO", false},
		{"func main", false},
		{"*.go", false}, // single-segment star alone is treated as fulltext
	} {
		if got := IsGlob(c.pat); got != c.glob {
			t.Errorf("IsGlob(%q) = %v, want %v", c.pat, got, c.glob)
		}
	}
}

func TestFulltext_Lines(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "a.go"),
		[]byte("package p\n// TODO: fix\nfunc f() {}\n// another TODO here\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	got, err := Fulltext(dir, "TODO")
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 2 {
		t.Fatalf("got %d line matches, want 2", len(got))
	}
	if got[0].Line != 2 || got[1].Line != 4 {
		t.Errorf("lines = %d,%d want 2,4", got[0].Line, got[1].Line)
	}
	if got[0].Text != "// TODO: fix" {
		t.Errorf("text = %q", got[0].Text)
	}
}

func TestMatchGlob(t *testing.T) {
	for _, c := range []struct {
		pat, rel string
		want     bool
	}{
		{"**/*.go", "internal/refs/refs.go", true},
		{"**/*.go", "README.md", false},
		{"**/refs.go", "internal/refs/refs.go", true},
		{"internal/*/refs.go", "internal/refs/refs.go", true},
		{"internal/*/refs.go", "internal/a/b/refs.go", false},
		{"*.md", "README.md", true},
	} {
		if got := MatchGlob(c.pat, c.rel); got != c.want {
			t.Errorf("MatchGlob(%q, %q) = %v, want %v", c.pat, c.rel, got, c.want)
		}
	}
}
