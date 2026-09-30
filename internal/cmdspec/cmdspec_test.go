package cmdspec

import "testing"

// TestRegistrySurface pins the v2 8-verb surface (DESIGN.md §4A/§5). Changing
// this set is a deliberate design decision, not an incidental edit — update both
// the registry and this test together. `anchor` folded into `orient --address`
// and `emit` is deferred (DESIGN.md §5).
func TestRegistrySurface(t *testing.T) {
	want := map[string]Category{
		// Enumerators + the read act.
		"orient":  CategoryRead,
		"focus":   CategoryRead,
		"files":   CategoryRead,
		"refs":    CategoryRead,
		"changed": CategoryRead,
		// Framework routing (internal/framework): URL ↔ handler.
		"route": CategoryRead,
		// The edit act (plan = ballot/dry-run half, commit = apply half).
		"plan":   CategoryEdit,
		"commit": CategoryEdit,
		// Meta.
		"index":   CategoryMeta,
		"status":  CategoryMeta,
		"install": CategoryMeta,
		"verify":  CategoryMeta,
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
