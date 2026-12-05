package langspec

import (
	"strings"
	"testing"
)

// TestRegistry_StructuralSanity catches bookkeeping mistakes inside
// the registry itself before any drift test runs against it. It does
// not validate against external dispatch tables — those checks live
// in the packages that own the tables.
func TestRegistry_StructuralSanity(t *testing.T) {
	seenID := map[string]string{}
	seenExt := map[string]string{}

	for _, c := range Registry {
		if c.ID == "" {
			t.Errorf("entry with empty ID: %+v", c)
			continue
		}
		if prev, ok := seenID[c.ID]; ok {
			t.Errorf("duplicate ID %q (also on %q)", c.ID, prev)
		}
		seenID[c.ID] = c.ID
		if c.DisplayName == "" {
			t.Errorf("%s: empty DisplayName", c.ID)
		}
		if len(c.Extensions) == 0 {
			t.Errorf("%s: no extensions", c.ID)
		}
		for _, ext := range c.Extensions {
			if !strings.HasPrefix(ext, ".") {
				t.Errorf("%s: extension %q must begin with '.'", c.ID, ext)
			}
			if strings.ToLower(ext) != ext {
				t.Errorf("%s: extension %q must be lowercase", c.ID, ext)
			}
			if prev, ok := seenExt[ext]; ok {
				t.Errorf("extension %q claimed by %q and %q", ext, prev, c.ID)
			}
			seenExt[ext] = c.ID
		}

		switch c.EvalTier {
		case "primary", "verified", "experimental":
		default:
			t.Errorf("%s: unknown EvalTier %q", c.ID, c.EvalTier)
		}
	}
}

func TestByExt_Lookup(t *testing.T) {
	cases := map[string]string{
		".go":    "go",
		".tsx":   "typescript",
		".cjs":   "javascript",
		".pyi":   "python",
		".kts":   "kotlin",
		".sc":    "scala",
		".CPP":   "cpp", // case-insensitive
		".phtml": "",    // intentionally excluded
		".c++":   "",    // intentionally excluded
		".unk":   "",
	}
	for ext, wantID := range cases {
		got := ByExt(ext)
		if wantID == "" {
			if got != nil {
				t.Errorf("ByExt(%q) = %s, want nil", ext, got.ID)
			}
			continue
		}
		if got == nil {
			t.Errorf("ByExt(%q) = nil, want %s", ext, wantID)
			continue
		}
		if got.ID != wantID {
			t.Errorf("ByExt(%q) = %s, want %s", ext, got.ID, wantID)
		}
	}
}

func TestByPath(t *testing.T) {
	if c := ByPath("/foo/bar/main.go"); c == nil || c.ID != "go" {
		t.Errorf("ByPath(main.go) = %v, want go", c)
	}
	if c := ByPath("Foo.D.TS"); c == nil || c.ID != "typescript" {
		t.Errorf("ByPath(Foo.D.TS) = %v, want typescript (filepath.Ext returns .TS)", c)
	}
	if c := ByPath("Makefile"); c != nil {
		t.Errorf("ByPath(Makefile) = %v, want nil", c)
	}
}

func TestExtensionsWith(t *testing.T) {
	primary := ExtensionsWith(func(c *Capability) bool { return c.EvalTier == "primary" })
	if len(primary) == 0 {
		t.Fatal("no primary-tier extensions")
	}
	for _, ext := range primary {
		if c := ByExt(ext); c == nil || c.EvalTier != "primary" {
			t.Errorf("ExtensionsWith(primary) returned %q whose owner isn't primary", ext)
		}
	}
	if got := ExtensionsWith(func(*Capability) bool { return false }); len(got) != 0 {
		t.Errorf("a false predicate matched %v", got)
	}
}

func TestNoSymbolsReason(t *testing.T) {
	if got := NoSymbolsReason("a.go"); got != "" {
		t.Errorf("Go parses symbols; got %q", got)
	}
	if got := NoSymbolsReason("a.unknown"); got != "" {
		t.Errorf("unregistered extension: got %q, want empty", got)
	}
	saved := Registry
	t.Cleanup(func() { Registry = saved })
	Registry = append([]Capability{{ID: "x", DisplayName: "Xlang", Extensions: []string{".x"}}}, saved...)
	if got, want := NoSymbolsReason("a.x"), "Xlang has no symbol parser"; got != want {
		t.Errorf("got %q, want %q", got, want)
	}
}
