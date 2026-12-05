package output

import (
	"path/filepath"
	"testing"
)

func TestRelFor(t *testing.T) {
	root := filepath.Join(string(filepath.Separator)+"repo", "r")
	if got := RelFor(root, filepath.Join(root, "internal", "plan", "plan.go")); got != "internal/plan/plan.go" {
		t.Errorf("RelFor = %q", got)
	}
	if got := RelFor("/repo/r", "/repo/r/a/b.go"); got != "a/b.go" {
		t.Errorf("RelFor slash = %q", got)
	}
	if got := RelFor("/repo/r", "/repo/rr/a.go"); got != "/repo/rr/a.go" {
		t.Errorf("RelFor outside = %q", got)
	}
}
