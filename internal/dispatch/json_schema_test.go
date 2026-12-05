package dispatch

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Every --json output carries the top-level schema version (docs/json.md),
// and its paths are repo-relative and slash-form like the human output — even
// when rnav runs from a subdirectory. STABILITY.md promises both for 1.x.
func TestJSONOutputs_SchemaAndRelativePaths(t *testing.T) {
	if JSONSchema != 1 {
		t.Fatalf("JSONSchema = %d: a schema bump needs docs/json.md, CHANGELOG.md and this test updated", JSONSchema)
	}
	t.Setenv("RNAV_HOME", t.TempDir())
	r := newChangedRepo(t)
	if err := os.MkdirAll(filepath.Join(r.dir, "sub"), 0o755); err != nil {
		t.Fatal(err)
	}
	writeFiles(t, r.dir, map[string]string{"sub/b.go": "package a\n\nfunc useBaz() { Baz() }\n"})
	t.Chdir(filepath.Join(r.dir, "sub"))

	decode := func(name, line string) map[string]any {
		t.Helper()
		var m map[string]any
		if err := json.Unmarshal([]byte(line), &m); err != nil {
			t.Fatalf("%s: bad json %q: %v", name, line, err)
		}
		if m["schema"] != float64(1) {
			t.Errorf("%s: schema = %v, want 1: %s", name, m["schema"], line)
		}
		return m
	}
	checkPath := func(name string, p any) {
		t.Helper()
		s, _ := p.(string)
		if s == "" || filepath.IsAbs(s) || strings.Contains(s, `\`) || strings.HasPrefix(s, "..") {
			t.Errorf("%s: path %q is not repo-relative slash form", name, p)
		}
	}

	out, _ := captureOutput(t, func() { runFiles([]string{"Baz", "--json"}) })
	m := decode("files", strings.TrimSpace(out))
	matches, _ := m["matches"].([]any)
	if len(matches) == 0 {
		t.Fatalf("files: no matches: %s", out)
	}
	for _, h := range matches {
		checkPath("files", h.(map[string]any)["file"])
	}

	out, _ = captureOutput(t, func() { runFiles([]string{"**/*.go", "--json"}) })
	m = decode("files glob", strings.TrimSpace(out))
	paths, _ := m["files"].([]any)
	if len(paths) == 0 {
		t.Fatalf("files glob: no files: %s", out)
	}
	for _, p := range paths {
		checkPath("files glob", p)
	}

	out, _ = captureOutput(t, func() { runRefs([]string{"Baz", "--json"}) })
	m = decode("refs", strings.TrimSpace(out))
	cands, _ := m["candidates"].([]any)
	if len(cands) == 0 {
		t.Fatalf("refs: no candidates: %s", out)
	}
	for _, c := range cands {
		checkPath("refs", c.(map[string]any)["file"])
	}

	out, _ = captureOutput(t, func() { runChanged([]string{"--json"}) })
	lines := strings.Split(strings.TrimSpace(out), "\n")
	if len(lines) == 0 || lines[0] == "" {
		t.Fatal("changed: no output")
	}
	for _, l := range lines {
		checkPath("changed", decode("changed", l)["file"])
	}
}
