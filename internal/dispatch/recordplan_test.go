package dispatch

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/plan"
)

// When the plan cache can't be written, `plan` says so up front instead of
// leaving commit to fail with an unexplained "no fresh plan".
func TestRecordPlan_WarnsWhenCacheUnwritable(t *testing.T) {
	t.Setenv("RNAV_HOME", t.TempDir())
	root := t.TempDir()
	dir := ondemand.HomeRnavDir(root)
	if err := os.WriteFile(filepath.Join(dir, "plans"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	pl := &plan.Plan{Hunks: []plan.Hunk{{File: "a.go", Offset: 1, Len: 1, Repl: "x"}}}
	_, stderr := captureOutput(t, func() { recordPlan(root, "k", pl) })
	for _, want := range []string{"warning: couldn't record this plan", "no fresh plan", "RNAV_HOME"} {
		if !strings.Contains(stderr, want) {
			t.Errorf("warning missing %q:\n%s", want, stderr)
		}
	}
	// A writable cache stays quiet.
	os.Remove(filepath.Join(dir, "plans"))
	if _, stderr := captureOutput(t, func() { recordPlan(root, "k", pl) }); stderr != "" {
		t.Errorf("unexpected output on success: %q", stderr)
	}
}
