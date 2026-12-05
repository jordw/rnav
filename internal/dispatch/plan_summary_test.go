package dispatch

import (
	"regexp"
	"strings"
	"testing"
)

// The plan summary line names what to vote and how to commit; it carries no
// opaque hash (one the agent can't use for anything).
func TestPlanSummary_NoOpaqueHash(t *testing.T) {
	root := codeRepo(t, map[string]string{"a.go": "package a\n\nfunc Foo() {}\n\nfunc bar() { Foo() }\n"})
	t.Setenv("RNAV_HOME", t.TempDir())
	t.Chdir(root)
	_, stderr := captureOutput(t, func() { runPlan([]string{"rename", "Foo", "--to", "Baz"}) })
	if !strings.Contains(stderr, "\nplan — 2 candidate hunks (rename Foo -> Baz)") {
		t.Errorf("summary line missing:\n%s", stderr)
	}
	if regexp.MustCompile(`plan [0-9a-f]{6}`).MatchString(stderr) {
		t.Errorf("summary still prints a plan hash:\n%s", stderr)
	}
}
