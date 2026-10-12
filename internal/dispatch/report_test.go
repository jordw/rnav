package dispatch

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/plan"
)

func fiveFuncs(body [5]string) string {
	var b strings.Builder
	b.WriteString("package p\n")
	for i, name := range []string{"first", "second", "third", "fourth", "last"} {
		b.WriteString("\nfunc " + name + "() int {\n\treturn " + body[i] + "\n}\n")
	}
	return b.String()
}

// Two edits far apart name their own symbols — not the first few symbols of
// the span between them, which is what a single first-to-last-change span did.
func TestReportTouched_SeparateEdits(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "p.go")
	before := fiveFuncs([5]string{"1", "2", "3", "4", "5"})
	after := fiveFuncs([5]string{"10", "2", "3", "4", "50"})
	if err := os.WriteFile(f, []byte(after), 0o644); err != nil {
		t.Fatal(err)
	}
	_, stderr := captureOutput(t, func() {
		reportTouched(dir, map[string][]byte{f: []byte(before)}, []string{f})
	})
	for _, want := range []string{"p.go:first", "p.go:last"} {
		if !strings.Contains(stderr, want) {
			t.Errorf("report missing %s:\n%s", want, stderr)
		}
	}
	for _, not := range []string{"second", "third", "fourth"} {
		if strings.Contains(stderr, not) {
			t.Errorf("report names untouched %s:\n%s", not, stderr)
		}
	}
}

// Past the per-file cap the report says how many it left out.
// The diff after a commit shows only changed lines, each run headed by the
// file:line of its first changed line (not the hunk's context start).
func TestShowChanges_HeadsEachRunAtItsLine(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "p.go")
	before := fiveFuncs([5]string{"1", "2", "3", "4", "5"})
	after := fiveFuncs([5]string{"10", "2", "3", "4", "50"})
	if err := os.WriteFile(f, []byte(after), 0o644); err != nil {
		t.Fatal(err)
	}
	_, stderr := captureOutput(t, func() {
		showChanges(dir, map[string][]byte{f: []byte(before)}, []string{f})
	})
	lines := strings.Split(after, "\n")
	for _, want := range []string{"return 10", "return 50"} {
		ln := 0
		for i, l := range lines {
			if strings.Contains(l, want) {
				ln = i + 1
			}
		}
		if !strings.Contains(stderr, fmt.Sprintf("p.go:%d\n", ln)) || !strings.Contains(stderr, "+\t"+want) {
			t.Errorf("want a p.go:%d run adding %q:\n%s", ln, want, stderr)
		}
	}
	if strings.Contains(stderr, "return 3") {
		t.Errorf("context lines leaked into the diff:\n%s", stderr)
	}
}

// After a partial rename the summary lists what of the old name was left in
// code, so the agent needn't grep for it.
func TestRenameSummary_ListsWhatIsLeft(t *testing.T) {
	t.Setenv("HOME", t.TempDir())
	root := t.TempDir()
	for rel, body := range map[string]string{
		"a.go": "package p\n\nfunc Alpha() int { return 1 }\n",
		"b.go": "package p\n\n// Alpha is also named here.\nfunc use() int { return Alpha() + Alpha() }\n",
	} {
		if err := os.WriteFile(filepath.Join(root, rel), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	pl, err := plan.Rename(root, "Alpha", "Beta", "", "", false)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := pl.Apply("110"); err != nil { // the def and one call; one call left
		t.Fatal(err)
	}
	_, stderr := captureOutput(t, func() {
		renameSummary(root, "Alpha", "Beta", "", "110", pl, false)
	})
	for _, want := range []string{"renamed 2 site(s) in 2 file(s)", "left: 1 code occurrence(s) of Alpha", "1 in comments/strings", "b.go:4"} {
		if !strings.Contains(stderr, want) {
			t.Errorf("summary missing %q:\n%s", want, stderr)
		}
	}
}

func TestReportTouched_SaysWhatItOmits(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "p.go")
	var before, after strings.Builder
	before.WriteString("package p\n")
	after.WriteString("package p\n")
	for i := 0; i < 9; i++ {
		name := "f" + string(rune('a'+i))
		before.WriteString("\nfunc " + name + "() int {\n\treturn 1\n}\n")
		after.WriteString("\nfunc " + name + "() int {\n\treturn 2\n}\n")
	}
	if err := os.WriteFile(f, []byte(after.String()), 0o644); err != nil {
		t.Fatal(err)
	}
	_, stderr := captureOutput(t, func() {
		reportTouched(dir, map[string][]byte{f: []byte(before.String())}, []string{f})
	})
	if !strings.Contains(stderr, "3 more edited symbol(s)") {
		t.Errorf("want an omitted count:\n%s", stderr)
	}
}

// A batch edit's line is counted in the text after the batch's earlier edits;
// srcSymbol resolves it in that text, not in the on-disk file.
func TestSrcSymbol(t *testing.T) {
	src := []byte(fiveFuncs([5]string{"1", "2", "3", "4", "5"}))
	// line 7 is `func second() int {`
	if got := srcSymbol("p.go", src, 7); got != " [second]" {
		t.Errorf("srcSymbol line 7 = %q, want [second]", got)
	}
	if got := srcSymbol("p.go", src, 1); got != "" {
		t.Errorf("srcSymbol on the package line = %q, want none", got)
	}
}

// files --in narrows fulltext hits to a file or directory.
func TestFiles_InScope(t *testing.T) {
	t.Setenv("HOME", t.TempDir())
	dir := t.TempDir()
	for path, body := range map[string]string{
		".git/HEAD":  "ref: refs/heads/main\n",
		"a/x.go":     "package a\n\nvar needle = 1\n",
		"b/y.go":     "package b\n\nvar needle = 2\n",
		"b/sub/z.go": "package sub\n\nvar needle = 3\n",
	} {
		p := filepath.Join(dir, path)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	wd, _ := os.Getwd()
	defer os.Chdir(wd)
	if err := os.Chdir(dir); err != nil {
		t.Fatal(err)
	}
	stdout, _ := captureOutput(t, func() { runFiles([]string{"needle", "--in", "b"}) })
	if strings.Contains(stdout, "a/x.go") || !strings.Contains(stdout, "b/y.go") || !strings.Contains(stdout, "b/sub/z.go") {
		t.Errorf("files --in b:\n%s", stdout)
	}
}
