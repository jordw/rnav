package plan

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/structedit"
)

func TestSetPlanAndApply(t *testing.T) {
	root := t.TempDir()
	file := filepath.Join(root, "deploy.yml")
	src := "on:\n  push:\n    branches: [main]  # keep\n"
	if err := os.WriteFile(file, []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, r, err := Set(root, file, structedit.Op{Path: "on.push.branches", Value: "[master]"})
	if err != nil {
		t.Fatal(err)
	}
	if r.Action != "replace" || r.Old != "[main]" {
		t.Fatalf("result = %+v", r)
	}
	d := pl.Diffs[file]
	if !strings.Contains(d, "--- a/deploy.yml") || !strings.Contains(d, "+    branches: [master]  # keep") {
		t.Fatalf("diff:\n%s", d)
	}
	if n, err := pl.Apply(""); err != nil || n != 1 {
		t.Fatalf("Apply = %d, %v", n, err)
	}
	got, _ := os.ReadFile(file)
	if want := strings.Replace(src, "[main]", "[master]", 1); string(got) != want {
		t.Fatalf("got %q want %q", got, want)
	}
}

func TestSetPlanHashGuard(t *testing.T) {
	root := t.TempDir()
	file := filepath.Join(root, "cf.json")
	if err := os.WriteFile(file, []byte(`{"a": 1}`), 0o644); err != nil {
		t.Fatal(err)
	}
	pl, _, err := Set(root, file, structedit.Op{Path: "a", Value: "2"})
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(file, []byte(`{"a": 1, "b": 2}`), 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := pl.Apply(""); err == nil {
		t.Fatal("Apply succeeded on a file that moved under the plan")
	}
}
