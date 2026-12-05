package rpath

import (
	"path/filepath"
	"testing"
)

func TestRel(t *testing.T) {
	root := filepath.Join("r", "repo")
	got, err := Rel(root, filepath.Join(root, "internal", "plan", "plan.go"))
	if err != nil || got != "internal/plan/plan.go" {
		t.Fatalf("Rel = %q, %v", got, err)
	}
	if got, _ := Rel(root, root); got != "." {
		t.Fatalf("Rel(root, root) = %q", got)
	}
}

func TestAbs(t *testing.T) {
	if got, want := Abs("root", "a/b/c.go"), filepath.Join("root", "a", "b", "c.go"); got != want {
		t.Fatalf("Abs = %q, want %q", got, want)
	}
}

func TestFromUser(t *testing.T) {
	for _, c := range []struct {
		in   string
		sep  byte
		want string
	}{
		{`internal\plan`, '\\', "internal/plan"},
		{`internal\plan\x.go:Sym`, '\\', "internal/plan/x.go:Sym"},
		{"internal/plan", '\\', "internal/plan"},
		{`a\b`, '/', `a\b`},
	} {
		if got := fromUser(c.in, c.sep); got != c.want {
			t.Errorf("fromUser(%q, %q) = %q, want %q", c.in, c.sep, got, c.want)
		}
	}
}

func TestUnder(t *testing.T) {
	for _, c := range []struct {
		rel, scope string
		want       bool
	}{
		{"internal/plan/plan.go", "internal/plan", true},
		{"internal/plan/plan.go", "internal/plan/", true},
		{"internal/plan", "internal/plan", true},
		{"internal/planner/x.go", "internal/plan", false},
		{"x.go", "", true},
		{"x.go", ".", true},
	} {
		if got := Under(c.rel, c.scope); got != c.want {
			t.Errorf("Under(%q, %q) = %v", c.rel, c.scope, got)
		}
	}
}
