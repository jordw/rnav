package edit

import (
	"fmt"
	"strings"
	"testing"
)

func TestDiffPreview_Basic(t *testing.T) {
	content := "line1\nline2\nline3\nline4\nline5\n"
	path := tmpFile(t, content)

	// Replace "line3" (bytes 12-17) with "LINE_THREE"
	diff, err := DiffPreview(path, 12, 17, "LINE_THREE")
	if err != nil {
		t.Fatal(err)
	}

	if !strings.Contains(diff, "-line3") {
		t.Error("diff should contain removed line")
	}
	if !strings.Contains(diff, "+LINE_THREE") {
		t.Error("diff should contain added line")
	}
	if !strings.Contains(diff, "@@") {
		t.Error("diff should contain hunk header")
	}
}

func TestDiffPreview_NoChange(t *testing.T) {
	content := "abc"
	path := tmpFile(t, content)

	diff, err := DiffPreview(path, 0, 3, "abc")
	if err != nil {
		t.Fatal(err)
	}

	// Should produce a diff even for "same" content (it's a span replacement)
	if diff == "" {
		t.Error("expected non-empty diff output")
	}
}

func TestDiffPreview_InvalidRange(t *testing.T) {
	path := tmpFile(t, "abc")

	_, err := DiffPreview(path, 10, 20, "x")
	if err == nil {
		t.Error("expected error for invalid range")
	}
}

func TestDiffPreview_FileNotFound(t *testing.T) {
	_, err := DiffPreview("/nonexistent/file.go", 0, 1, "x")
	if err == nil {
		t.Error("expected error for missing file")
	}
}

func TestDiffPreview_HasHeaders(t *testing.T) {
	path := tmpFile(t, "hello\nworld\n")

	diff, err := DiffPreview(path, 0, 5, "HELLO")
	if err != nil {
		t.Fatal(err)
	}

	if !strings.HasPrefix(diff, "--- a/") {
		t.Error("diff should start with --- a/ header")
	}
	if !strings.Contains(diff, "+++ b/") {
		t.Error("diff should contain +++ b/ header")
	}
}

// A small edit in a large file (past the LCS table limit) must diff as that
// edit alone: the old greedy fallback paired unrelated lines and showed code
// as removed and re-added.
func TestUnifiedDiff_LargeFileSmallEdit(t *testing.T) {
	var b strings.Builder
	for i := 0; i < 3000; i++ {
		fmt.Fprintf(&b, "line %d\n", i%50) // repetitive, so a greedy match goes wrong
	}
	old := b.String()
	nw := strings.Replace(old, "line 7\nline 8\n", "line 7\nline 8 changed\n", 1)
	d := UnifiedDiff("f", []byte(old), []byte(nw))
	var minus, plus int
	for _, l := range strings.Split(d, "\n") {
		switch {
		case strings.HasPrefix(l, "---"), strings.HasPrefix(l, "+++"):
		case strings.HasPrefix(l, "-"):
			minus++
		case strings.HasPrefix(l, "+"):
			plus++
		}
	}
	if minus != 1 || plus != 1 {
		t.Fatalf("want one line out, one in; got -%d +%d:\n%s", minus, plus, d)
	}
}

func TestChangedRuns(t *testing.T) {
	before := []byte("a\nb\nc\nd\ne\n")
	after := []byte("a\nB\nc\nd\nd2\ne\n")
	runs, ok := ChangedRuns(before, after)
	if !ok || len(runs) != 2 {
		t.Fatalf("want 2 runs, got %+v (ok=%v)", runs, ok)
	}
	if r := runs[0]; r.At != 2 || len(r.Removed) != 1 || r.Removed[0] != "b" || len(r.Added) != 1 || r.Added[0] != "B" {
		t.Errorf("run 0: %+v", r)
	}
	if r := runs[1]; r.At != 5 || len(r.Removed) != 0 || len(r.Added) != 1 || r.Added[0] != "d2" {
		t.Errorf("run 1: %+v", r)
	}
}
