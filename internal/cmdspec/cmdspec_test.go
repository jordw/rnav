package cmdspec

import "testing"

// TestRegistrySurface pins the locked v1 verb set (DESIGN.md §5). Changing this
// set is a deliberate design decision, not an incidental edit — update both the
// registry and this test together.
func TestRegistrySurface(t *testing.T) {
	want := map[string]Category{
		"orient": CategoryRead,
		"focus":  CategoryRead,
		"files":  CategoryRead,
		"refs":   CategoryRead,
		"anchor": CategoryRead,
		"plan":   CategoryEdit,
		"commit": CategoryEdit,
		"emit":   CategoryEdit,
		"index":  CategoryMeta,
		"status": CategoryMeta,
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
