package ondemand

import (
	"sort"
	"testing"

	"github.com/jordw/rnav/internal/langspec"
)

// hintOnFail logs a pointer to the registry file when the calling
// test has any failed assertion. Use as `defer hintOnFail(t)` at the
// top of each drift test — the existing t.Errorf messages stay
// focused on the specific drift, and the hint trails them.
func hintOnFail(t *testing.T) {
	t.Helper()
	if t.Failed() {
		t.Log("hint: edit internal/langspec/langspec.go to declare the language, then update the dispatch map to match")
	}
}

// TestLangByExt_RegistryParity asserts that langByExt's keys exactly
// match the union of every Extensions slice in the registry. Whenever
// a language is added to the registry, this test forces langByExt to
// be updated; whenever an extension is added to langByExt without
// registry support, this test fires.
func TestLangByExt_RegistryParity(t *testing.T) {
	defer hintOnFail(t)
	gotExts := keysOf(langByExt)
	wantExts := langspec.ExtensionsWith(func(c *langspec.Capability) bool { return true })
	assertExtSetsEqual(t, "langByExt", gotExts, wantExts)

	// Per-extension language ID must match the registry's ID.
	for ext, cfg := range langByExt {
		c := langspec.ByExt(ext)
		if c == nil {
			t.Errorf("langByExt has %q but registry does not", ext)
			continue
		}
		if cfg.id != c.ID {
			t.Errorf("langByExt[%q].id = %q, registry says %q", ext, cfg.id, c.ID)
		}
	}
}

// TestParse_RegistryParity asserts the parsers dispatch map (used by
// Parse) registers exactly the extensions whose owning language has
// ParseSymbols=true.
func TestParse_RegistryParity(t *testing.T) {
	defer hintOnFail(t)
	for _, c := range langspec.Registry {
		for _, ext := range c.Extensions {
			_, registered := parsers[ext]
			if c.ParseSymbols && !registered {
				t.Errorf("registry says %s ParseSymbols=true but parsers[%q] is missing", c.ID, ext)
			}
			if !c.ParseSymbols && registered {
				t.Errorf("registry says %s ParseSymbols=false but parsers[%q] is registered", c.ID, ext)
			}
		}
	}
	for ext := range parsers {
		if langspec.ByExt(ext) == nil {
			t.Errorf("parsers[%q] has no entry in langspec registry", ext)
		}
	}
}

// TestSupportsImports_RegistryParity asserts SupportsImports agrees
// with langspec.HasParseImports for every registered extension AND
// for a handful of negatives.
func TestSupportsImports_RegistryParity(t *testing.T) {
	defer hintOnFail(t)
	for _, c := range langspec.Registry {
		for _, ext := range c.Extensions {
			got := SupportsImports(ext)
			want := c.ParseImports
			if got != want {
				t.Errorf("SupportsImports(%q) = %v, registry %s wants %v", ext, got, c.ID, want)
			}
		}
	}
	for _, ext := range []string{".phtml", ".c++", ".h++", ".unk"} {
		if SupportsImports(ext) {
			t.Errorf("SupportsImports(%q) = true, expected false (unregistered)", ext)
		}
	}
}

// TestImportParsers_RegistryParity asserts the importParsers map keys
// match exactly the extensions whose owning language has
// ParseImports=true.
func TestImportParsers_RegistryParity(t *testing.T) {
	defer hintOnFail(t)
	for _, c := range langspec.Registry {
		for _, ext := range c.Extensions {
			_, registered := importParsers[ext]
			if c.ParseImports && !registered {
				t.Errorf("registry says %s ParseImports=true but importParsers[%q] is missing", c.ID, ext)
			}
			if !c.ParseImports && registered {
				t.Errorf("registry says %s ParseImports=false but importParsers[%q] is registered", c.ID, ext)
			}
		}
	}
	for ext := range importParsers {
		if langspec.ByExt(ext) == nil {
			t.Errorf("importParsers[%q] has no entry in langspec registry", ext)
		}
	}
}

func keysOf(m map[string]*langConfig) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	return out
}

func assertExtSetsEqual(t *testing.T, label string, got, want []string) {
	t.Helper()
	gs := append([]string(nil), got...)
	ws := append([]string(nil), want...)
	sort.Strings(gs)
	sort.Strings(ws)
	gset := map[string]bool{}
	wset := map[string]bool{}
	for _, e := range gs {
		gset[e] = true
	}
	for _, e := range ws {
		wset[e] = true
	}
	for _, e := range gs {
		if !wset[e] {
			t.Errorf("%s has unexpected ext %q (not in registry)", label, e)
		}
	}
	for _, e := range ws {
		if !gset[e] {
			t.Errorf("%s missing ext %q (registry expects it)", label, e)
		}
	}
}
