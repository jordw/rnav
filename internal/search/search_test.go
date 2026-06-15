package search

import "testing"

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
