package plan

import (
	"os"
	"path/filepath"
	"testing"

	"github.com/jordw/rnav/internal/edit"
)

func TestParseRename(t *testing.T) {
	o, n, err := ParseRename("Old->New")
	if err != nil || o != "Old" || n != "New" {
		t.Fatalf("ParseRename = %q,%q,%v", o, n, err)
	}
	if _, _, err := ParseRename("noarrow"); err == nil {
		t.Error("expected error on missing ->")
	}
	if _, _, err := ParseRename("Old->"); err == nil {
		t.Error("expected error on empty new name")
	}
}

func TestInScope(t *testing.T) {
	root, f := "/repo", "/repo/internal/plan/plan.go"
	for _, c := range []struct {
		scope string
		want  bool
	}{
		{"", true},                      // repo-wide
		{"plan.go", true},               // basename
		{"plan/plan.go", true},          // path suffix
		{"internal/plan", true},         // directory
		{"internal/plan/plan.go", true}, // exact
		{"internal/refs", false},        // other dir
		{"refs.go", false},              // other basename
	} {
		if got := inScope(f, root, c.scope); got != c.want {
			t.Errorf("inScope(scope=%q) = %v, want %v", c.scope, got, c.want)
		}
	}
}

func TestFilterRound(t *testing.T) {
	root := "/r"
	h := func(f string) Hunk { return Hunk{File: f} }
	hunks := []Hunk{
		h("/r/internal/plan/a.go"),
		h("/r/internal/plan/b.go"), // modal dir: internal/plan (2)
		h("/r/internal/refs/c.go"), // internal/refs
		h("/r/cmd/main.go"),        // cmd
	}
	for _, c := range []struct {
		round string
		want  int
	}{
		{"tight", 2},   // internal/plan (the modal dir)
		{"wide", 3},    // internal/* (plan + refs)
		{"widest", 4},  // everything
		{"", 4},        // default = no narrowing
		{"bogus", 4},   // unrecognized = no narrowing (not empty!)
	} {
		if got := len(filterRound(hunks, root, c.round)); got != c.want {
			t.Errorf("filterRound(%q) = %d, want %d", c.round, got, c.want)
		}
	}
}

func TestAccepted(t *testing.T) {
	if !accepted("", 5) {
		t.Error("empty mask should accept all")
	}
	if !accepted("101", 0) || accepted("101", 1) || !accepted("101", 2) {
		t.Error("positional mask mismatch")
	}
	if accepted("1?0", 1) { // ? rejects at commit
		t.Error("? should reject")
	}
	if accepted("1", 5) { // beyond mask
		t.Error("out-of-range should reject")
	}
}

func newPlan(t *testing.T, file, content string, hunks ...Hunk) *Plan {
	t.Helper()
	if err := os.WriteFile(file, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
	h, err := edit.FileHash(file)
	if err != nil {
		t.Fatal(err)
	}
	for i := range hunks {
		hunks[i].ID = i
		hunks[i].File = file
		hunks[i].FileHash = h
	}
	return &Plan{Intent: "rename foo->bar", Hunks: hunks}
}

func TestApply_AcceptedSubset(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "x.txt") // "foo and foo again": foo@0, foo@8

	// mask "11" → both
	p := newPlan(t, f, "foo and foo again",
		Hunk{Offset: 0, Len: 3, Repl: "bar"},
		Hunk{Offset: 8, Len: 3, Repl: "bar"})
	n, err := p.Apply("11")
	if err != nil || n != 2 {
		t.Fatalf("Apply(11) = %d,%v", n, err)
	}
	if got, _ := os.ReadFile(f); string(got) != "bar and bar again" {
		t.Errorf("both: %q", got)
	}

	// mask "10" → only the first occurrence
	p = newPlan(t, f, "foo and foo again",
		Hunk{Offset: 0, Len: 3, Repl: "bar"},
		Hunk{Offset: 8, Len: 3, Repl: "bar"})
	if _, err := p.Apply("10"); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(f); string(got) != "bar and foo again" {
		t.Errorf("first only: %q", got)
	}
}

func TestApply_HashGuardRejectsStaleFile(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "x.txt")
	p := newPlan(t, f, "foo here", Hunk{Offset: 0, Len: 3, Repl: "bar"})
	// Mutate the file after planning → its hash no longer matches.
	os.WriteFile(f, []byte("CHANGED underneath"), 0o644)
	if _, err := p.Apply("1"); err == nil {
		t.Error("expected hash-guard rejection on a file changed since plan time")
	}
}
