package dispatch

import (
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

// fakeProbe models a system: onPath maps names to LookPath results; files
// are the paths that exist (compared after filepath.Clean).
func fakeProbe(goos string, onPath map[string]string, execPath string, files ...string) shellProbe {
	have := map[string]bool{}
	for _, f := range files {
		have[filepath.Clean(filepath.FromSlash(f))] = true
	}
	return shellProbe{
		goos: goos,
		lookPath: func(name string) (string, error) {
			if p, ok := onPath[name]; ok {
				return filepath.FromSlash(p), nil
			}
			return "", errors.New("not found")
		},
		gitExecPath: func() string { return execPath },
		exists:      func(p string) bool { return have[filepath.Clean(p)] },
	}
}

func TestFindShell(t *testing.T) {
	gitRoot := "/c/Program Files/Git"
	for _, c := range []struct {
		name string
		p    shellProbe
		want string
	}{
		{"sh on PATH", fakeProbe("windows", map[string]string{"sh": "/x/sh.exe"}, ""), "/x/sh.exe"},
		{"from git --exec-path", fakeProbe("windows", nil, gitRoot+"/mingw64/libexec/git-core",
			gitRoot+"/bin/sh.exe", gitRoot+"/usr/bin/sh.exe"), gitRoot + "/bin/sh.exe"},
		{"arm64 layout, usr/bin only", fakeProbe("windows", nil, gitRoot+"/clangarm64/libexec/git-core",
			gitRoot+"/usr/bin/sh.exe"), gitRoot + "/usr/bin/sh.exe"},
		{"from git.exe on PATH", fakeProbe("windows", map[string]string{"git": gitRoot + "/cmd/git.exe"}, "",
			gitRoot+"/bin/sh.exe"), gitRoot + "/bin/sh.exe"},
		{"none", fakeProbe("windows", map[string]string{"git": gitRoot + "/cmd/git.exe"}, gitRoot+"/mingw64/libexec/git-core"), ""},
		{"unix ignores git layout", fakeProbe("linux", nil, gitRoot+"/mingw64/libexec/git-core", gitRoot+"/bin/sh.exe"), ""},
	} {
		got := findShell(c.p)
		if c.want != "" {
			c.want = filepath.Clean(filepath.FromSlash(c.want))
		}
		if got != c.want {
			t.Errorf("%s: findShell = %q, want %q", c.name, got, c.want)
		}
	}
}

func TestPlatformArgv(t *testing.T) {
	withSh := fakeProbe("windows", map[string]string{"sh": "/git/bin/sh.exe"}, "")
	noSh := fakeProbe("windows", nil, "")
	sh := filepath.FromSlash("/git/bin/sh.exe")
	line := []string{"sh", "-c", `go test ./... && echo "ok"`}
	hook := []string{filepath.Join("repo", ".rnav", "verify")}
	vet := []string{"go", "vet", "./..."}
	for _, c := range []struct {
		name    string
		argv    []string
		hook    bool
		p       shellProbe
		want    []string
		wantErr string
	}{
		{"unix untouched", line, false, fakeProbe("linux", nil, ""), line, ""},
		{"unix hook untouched", hook, true, fakeProbe("darwin", nil, ""), hook, ""},
		{"windows argv untouched", vet, false, noSh, vet, ""},
		{"windows line via sh", line, false, withSh, []string{sh, "-c", line[2]}, ""},
		{"windows line via cmd", line, false, noSh, []string{"cmd", "/c", line[2]}, ""},
		{"windows hook via sh", hook, true, withSh, []string{sh, ".rnav/verify"}, ""},
		{"windows hook, no sh", hook, true, noSh, nil, "Git for Windows"},
	} {
		got, err := platformArgv(c.argv, c.hook, c.p)
		if c.wantErr != "" {
			if err == nil || !strings.Contains(err.Error(), c.wantErr) {
				t.Errorf("%s: err = %v, want one naming %q", c.name, err, c.wantErr)
			}
			continue
		}
		if err != nil || !reflect.DeepEqual(got, c.want) {
			t.Errorf("%s: = %q, %v; want %q", c.name, got, err, c.want)
		}
	}
}

func TestCmdExeLine(t *testing.T) {
	if got, want := cmdExeLine(`go test ./... && echo "a b"`), `cmd.exe /d /s /c "go test ./... && echo "a b""`; got != want {
		t.Errorf("cmdExeLine = %s, want %s", got, want)
	}
}

// TestRunSteps uses the test binary itself as a portable command: an empty
// -test.run pattern succeeds, an unknown flag fails, and
// TestVerifyStepHelper leaves a marker file when it runs.
func TestRunSteps(t *testing.T) {
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	marker := filepath.Join(t.TempDir(), "ran")
	env := append(os.Environ(), "RNAV_STEP_MARKER="+marker)
	ok := []string{exe, "-test.run=^$"}
	bad := []string{exe, "-test.no-such-flag"}
	mark := []string{exe, "-test.run=^TestVerifyStepHelper$"}
	if _, err := runSteps(t.TempDir(), env, [][]string{ok, mark}); err != nil {
		t.Fatalf("ok steps failed: %v", err)
	}
	if _, err := os.Stat(marker); err != nil {
		t.Fatalf("second step did not run: %v", err)
	}
	os.Remove(marker)
	out, err := runSteps(t.TempDir(), env, [][]string{ok, bad, mark})
	if err == nil {
		t.Fatal("a failing step should fail the check")
	}
	if !strings.Contains(string(out), "no-such-flag") {
		t.Errorf("output of the failing step missing: %s", out)
	}
	if _, err := os.Stat(marker); err == nil {
		t.Error("the step after a failure ran")
	}
}

func TestVerifyStepHelper(t *testing.T) {
	if p := os.Getenv("RNAV_STEP_MARKER"); p != "" {
		if err := os.WriteFile(p, nil, 0o644); err != nil {
			t.Fatal(err)
		}
	}
}
