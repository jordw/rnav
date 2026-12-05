package cmdspec

import (
	"strings"
	"testing"
)

// TestRegistrySurface pins the shipped command surface. Changing
// this set is a deliberate design decision, not an incidental edit — update both
// the registry and this test together. `anchor` folded into `orient --address`
// and `emit` is deferred (docs/history.md §5).
func TestRegistrySurface(t *testing.T) {
	want := map[string]Category{
		// Enumerators + the read act.
		"orient":  CategoryRead,
		"focus":   CategoryRead,
		"files":   CategoryRead,
		"refs":    CategoryRead,
		"changed": CategoryRead,
		// The edit act (plan = ballot/dry-run half, commit = apply half).
		"plan":   CategoryEdit,
		"commit": CategoryEdit,
		// Meta.
		"install": CategoryMeta,
		"verify":  CategoryMeta,
		"version": CategoryMeta,
	}

	if len(Registry) != len(want) {
		t.Fatalf("registry has %d commands, want %d", len(Registry), len(want))
	}
	for _, cmd := range Registry {
		cat, ok := want[cmd.Name]
		if !ok {
			t.Errorf("unexpected command %q in registry", cmd.Name)
			continue
		}
		if cmd.Category != cat {
			t.Errorf("command %q: category = %v, want %v", cmd.Name, cmd.Category, cat)
		}
		if cmd.Summary == "" {
			t.Errorf("command %q: empty summary", cmd.Name)
		}
	}
}

func TestLookup(t *testing.T) {
	if c := Lookup("plan"); c == nil || c.Name != "plan" {
		t.Fatalf("Lookup(plan) = %v, want the plan command", c)
	}
	if c := Lookup("nope"); c != nil {
		t.Fatalf("Lookup(nope) = %v, want nil", c)
	}
}

func TestLookupVersion(t *testing.T) {
	if c := Lookup("version"); c == nil || c.Category != CategoryMeta {
		t.Fatalf("Lookup(version) = %v, want the meta version command", c)
	}
	for _, gone := range []string{"index", "status"} {
		if Lookup(gone) != nil {
			t.Errorf("%s is unimplemented and must not be in the registry", gone)
		}
	}
}

// Help text is for users: no design-doc section references or internal jargon.
func TestHelpTextIsPlain(t *testing.T) {
	for _, cmd := range Registry {
		texts := []string{cmd.Summary}
		for _, f := range cmd.Flags {
			texts = append(texts, f.Help)
		}
		for _, s := range texts {
			for _, bad := range []string{"§", "DESIGN.md", "-> Plan", "handle", "hunk"} {
				if strings.Contains(s, bad) {
					t.Errorf("%s: help text %q contains %q", cmd.Name, s, bad)
				}
			}
		}
	}
}
