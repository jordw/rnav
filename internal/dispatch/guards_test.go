package dispatch

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/plan"
)

// exitCode runs the named helper (below) in a subprocess — the guards exit the
// process — and returns its exit status and stderr.
func exitCode(t *testing.T, helper string) (int, string) {
	t.Helper()
	cmd := exec.Command(os.Args[0], "-test.run=TestGuardHelper", "-test.count=1")
	cmd.Env = append(os.Environ(), "RNAV_GUARD_HELPER="+helper)
	var stderr strings.Builder
	cmd.Stderr = &stderr
	err := cmd.Run()
	if ee, ok := err.(*exec.ExitError); ok {
		return ee.ExitCode(), stderr.String()
	}
	if err != nil {
		t.Fatal(err)
	}
	return 0, stderr.String()
}

// TestGuardHelper is the subprocess body for exitCode; a no-op in a normal run.
func TestGuardHelper(t *testing.T) {
	h := os.Getenv("RNAV_GUARD_HELPER")
	if h == "" {
		return
	}
	ballot := &plan.Plan{Hunks: []plan.Hunk{
		{ID: 0, Class: "code"}, {ID: 1, Class: "code"}, {ID: 2, Class: "code"}, {ID: 3, Class: "comment"},
	}}
	switch h {
	case "mask-ok-code-prefix":
		checkMask("commit", "101", ballot)
	case "mask-ok-full":
		checkMask("commit", "1?01", ballot)
	case "mask-bad-char":
		checkMask("commit", "1x1", ballot)
	case "mask-too-long":
		checkMask("commit", "10101", ballot)
	case "mask-short-of-code":
		checkMask("commit", "1", ballot)
	case "flags-ok":
		checkFlags("commit replace", []string{"--in", "a.go", "--old", "-x", "--new", "y", "--verify=related", "--all"},
			[]string{"--in", "--old", "--new"}, []string{"--all", "--verify"})
	case "flags-typo":
		checkFlags("commit replace", []string{"--in", "a.go", "--verfy"}, []string{"--in"}, nil)
	case "flags-after-dashdash":
		checkFlags("files", []string{"--", "-i"}, nil, []string{"--word"})
	}
	os.Exit(0)
}

func TestCheckMask(t *testing.T) {
	for helper, want := range map[string]int{
		"mask-ok-code-prefix": 0, // the comment tail may be left off
		"mask-ok-full":        0,
		"mask-bad-char":       2,
		"mask-too-long":       2,
		"mask-short-of-code":  2,
	} {
		if got, stderr := exitCode(t, helper); got != want {
			t.Errorf("%s: exit %d, want %d (stderr: %s)", helper, got, want, stderr)
		}
	}
}

func TestCheckFlags(t *testing.T) {
	for helper, want := range map[string]int{
		"flags-ok":             0,
		"flags-typo":           2,
		"flags-after-dashdash": 0,
	} {
		if got, stderr := exitCode(t, helper); got != want {
			t.Errorf("%s: exit %d, want %d (stderr: %s)", helper, got, want, stderr)
		}
	}
}

func TestRepoRootAndRebase(t *testing.T) {
	root := t.TempDir()
	if r, err := filepath.EvalSymlinks(root); err == nil {
		root = r
	}
	sub := filepath.Join(root, "sub", "deep")
	if err := os.MkdirAll(filepath.Join(root, ".git"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(sub, "b.go"), []byte("package deep\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if got := repoRoot(sub); got != root {
		t.Fatalf("repoRoot(%s) = %s, want %s", sub, got, root)
	}
	noGit := t.TempDir()
	if got := repoRoot(noGit); got != noGit {
		t.Errorf("repoRoot without .git = %s, want the dir itself", got)
	}

	wd, _ := os.Getwd()
	defer os.Chdir(wd)
	if err := os.Chdir(sub); err != nil {
		t.Fatal(err)
	}
	for arg, want := range map[string]string{
		"b.go":       "sub/deep/b.go",
		"b.go:Foo":   "sub/deep/b.go:Foo",
		"b.go:3-5":   "sub/deep/b.go:3-5",
		".":          "sub/deep",
		"Foo":        "Foo",        // a symbol, not a path
		"other/x.go": "other/x.go", // not under the cwd: left for root-relative lookup
		"":           "",
	} {
		if got := rebaseArg(root, arg); got != want {
			t.Errorf("rebaseArg(%q) = %q, want %q", arg, got, want)
		}
	}
}

func TestIsLineNumber(t *testing.T) {
	for s, want := range map[string]bool{"120": true, "1": true, "0": false, "-3": false, "12-14": false, "Foo": false, "": false} {
		if got := isLineNumber(s); got != want {
			t.Errorf("isLineNumber(%q) = %v, want %v", s, got, want)
		}
	}
}

// --in is repeatable and takes comma lists; a second scope given after a
// space would otherwise be read as a search pattern.
func TestTakeScope_Several(t *testing.T) {
	root := t.TempDir()
	rest, scope := takeScope(root, []string{"pat", "--in", "a,b", "--in", "c"})
	if strings.Join(rest, " ") != "pat" {
		t.Errorf("rest = %v, want [pat]", rest)
	}
	for _, s := range []string{"a", "b", "c"} {
		if !strings.Contains(","+scope+",", ","+s+",") {
			t.Errorf("scope %q missing %q", scope, s)
		}
	}
	if !plan.InScope(filepath.Join(root, "c", "x.go"), root, scope) || plan.InScope(filepath.Join(root, "d", "x.go"), root, scope) {
		t.Errorf("InScope with %q: want c/x.go in, d/x.go out", scope)
	}
}
