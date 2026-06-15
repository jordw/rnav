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

		// Capability implication: rename without scope is a contradiction.
		if c.SameFileRename && !c.Scope {
			t.Errorf("%s: SameFileRename=true but Scope=false", c.ID)
		}
		if c.CrossFileRename && !c.Scope {
			t.Errorf("%s: CrossFileRename=true but Scope=false", c.ID)
		}
		if c.CrossFileRename && !c.SameFileRename {
			t.Errorf("%s: CrossFileRename=true but SameFileRename=false", c.ID)
		}
		// Imports without symbol parsing makes no sense — both are emitted
		// by the same parse_<lang>.go.
		if c.ParseImports && !c.ParseSymbols {
			t.Errorf("%s: ParseImports=true but ParseSymbols=false", c.ID)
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
	scopeExts := ExtensionsWith(func(c *Capability) bool { return c.Scope })
	for _, ext := range scopeExts {
		c := ByExt(ext)
		if c == nil || !c.Scope {
			t.Errorf("ExtensionsWith(Scope) returned %q whose owner has Scope=false", ext)
		}
	}
	// Scala must NOT appear — it's parser-only.
	for _, ext := range scopeExts {
		if ext == ".scala" || ext == ".sc" {
			t.Errorf("ExtensionsWith(Scope) included scala ext %q; scala has Scope=false", ext)
		}
	}
}
