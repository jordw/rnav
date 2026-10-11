package dispatch

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/plan"
)

func TestAmbiguityBallot(t *testing.T) {
	amb := &ondemand.AmbiguousSymbolError{
		Name: "Balancer",
		Root: "/repo",
		Candidates: []ondemand.SymbolInfo{
			{Name: "Balancer", Type: "struct", File: "/repo/balancer.c", StartLine: 3},
			{Name: "Balancer", Type: "type", File: "/repo/balancer.h", StartLine: 4},
		},
	}
	got := ambiguityBallot(amb, "/repo")
	for _, want := range []string{
		`"Balancer" has 2 definitions`,
		"rnav focus balancer.c:Balancer",
		"# struct, line 3",
		"rnav focus balancer.h:Balancer",
		"# type, line 4",
	} {
		if !strings.Contains(got, want) {
			t.Errorf("ballot missing %q:\n%s", want, got)
		}
	}
	// Non-ambiguity errors fall through to the caller's own message.
	if got := ambiguityBallot(errors.New("plain miss"), "/repo"); got != "" {
		t.Errorf("plain error produced a ballot: %q", got)
	}
	if got := ambiguityBallot(nil, "/repo"); got != "" {
		t.Errorf("nil error produced a ballot: %q", got)
	}
}

// --code refuses a name with more than one definition, but a header and its
// source file count as one: they hold one symbol's declaration and body.
func TestDefinitionSites_StemsAndAmbiguity(t *testing.T) {
	t.Setenv("HOME", t.TempDir())
	root := t.TempDir()
	files := map[string]string{
		"lib/compute.h": "int compute(int x);\n",
		"lib/compute.c": "#include \"compute.h\"\nint compute(int x) { return x; }\n",
		"main.c":        "#include \"lib/compute.h\"\nint main(void) { return compute(1); }\n",
		"foo/Foo.ts":    "export class Foo { run(): void {} }\n",
		"bar/Bar.ts":    "export class Bar { run(): void {} }\n",
		"use.ts":        "import { Foo } from './foo/Foo';\nnew Foo().run();\n",
	}
	for rel, body := range files {
		p := filepath.Join(root, rel)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	defs := func(name string) []string {
		pl, err := plan.Rename(root, name, name+"2", "", "", false)
		if err != nil {
			t.Fatal(err)
		}
		return definitionSites(root, name, pl)
	}
	if got := defs("compute"); len(got) != 1 {
		t.Errorf("compute (prototype + body): want 1 definition site, got %v", got)
	}
	if got := defs("run"); len(got) != 2 {
		t.Errorf("run (two classes): want 2 definition sites, got %v", got)
	}
}
