package search

import (
	"os"
	"path/filepath"
	"testing"

	"github.com/jordw/rnav/internal/codeindex"
)

// buildIndex builds a trigram index for repo under rnavDir (no symbol extractor
// needed — trigrams come from raw content).
func buildIndex(t *testing.T, repo, rnavDir string) {
	t.Helper()
	if err := codeindex.BuildFullFromWalk(repo, rnavDir, codeindex.RepoFiles, nil); err != nil {
		t.Fatal(err)
	}
}

func writeFile(t *testing.T, dir, name, body string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(dir, name), []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
}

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
	got, err := Fulltext(dir, "", "TODO") // "" rnavDir → full-scan path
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

// TestFulltext_TrigramPrefilterMatchesFullScan proves the index pre-filter is
// transparent: results with an index are byte-identical to a full scan.
func TestFulltext_TrigramPrefilterMatchesFullScan(t *testing.T) {
	repo := t.TempDir()
	idx := t.TempDir()
	writeFile(t, repo, "a.go", "package p\nvar Alpha = 1\n// nothing here\n")
	writeFile(t, repo, "b.go", "package p\nfunc f() { Alpha() }\n")
	writeFile(t, repo, "c.go", "package p\nvar Gamma = 3\n") // no "Alpha" trigrams
	buildIndex(t, repo, idx)

	withIdx, err := Fulltext(repo, idx, "Alpha")
	if err != nil {
		t.Fatal(err)
	}
	full, err := Fulltext(repo, "", "Alpha")
	if err != nil {
		t.Fatal(err)
	}
	if len(withIdx) != len(full) || len(withIdx) != 2 {
		t.Fatalf("indexed=%d full=%d, want both 2", len(withIdx), len(full))
	}
	for i := range full {
		if withIdx[i] != full[i] {
			t.Errorf("match %d differs: %+v vs %+v", i, withIdx[i], full[i])
		}
	}
}

// TestFulltext_StaleIndexStillFinds is the correctness guarantee: a match added
// AFTER the index was built — in a changed file (stat mismatch) and in a new file
// (unknown to the index) — is still found, even though the stale index has no
// trigram for it and would prune those files if trusted.
func TestFulltext_StaleIndexStillFinds(t *testing.T) {
	repo := t.TempDir()
	idx := t.TempDir()
	writeFile(t, repo, "a.go", "package p\nvar Gamma = 1\n")
	buildIndex(t, repo, idx) // "Zebra" is nowhere at index time

	// Change an indexed file (adds a line → size differs) and add a brand-new
	// file — both now contain "Zebra", the index does not know.
	writeFile(t, repo, "a.go", "package p\nvar Gamma = 1\nfunc Zebra() {}\n")
	writeFile(t, repo, "d.go", "package p\nvar Zebra = 2\n")

	got, err := Fulltext(repo, idx, "Zebra")
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 2 {
		t.Fatalf("got %d matches, want 2 (changed file + new file) despite the stale index", len(got))
	}
	files := map[string]bool{}
	for _, m := range got {
		files[filepath.Base(m.Path)] = true
	}
	if !files["a.go"] || !files["d.go"] {
		t.Errorf("matched files = %v, want both a.go (changed) and d.go (new)", files)
	}
}

// TestFulltext_ShortPatternWithIndex: a sub-trigram pattern can't use the index,
// so it must fall back to the full scan and still find everything.
func TestFulltext_ShortPatternWithIndex(t *testing.T) {
	repo := t.TempDir()
	idx := t.TempDir()
	writeFile(t, repo, "a.go", "package p\nx := ab\n")
	buildIndex(t, repo, idx)
	got, err := Fulltext(repo, idx, "ab") // 2 chars < trigram
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 {
		t.Fatalf("got %d, want 1 (short pattern falls back to full scan)", len(got))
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
