package main

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
)

// TestMain lets the test binary stand in for rnav: with RNAV_TEST_AS_RNAV set
// it runs main() on its arguments, so the end-to-end tests below can start
// real rnav processes (several at once) without a separate build.
func TestMain(m *testing.M) {
	if os.Getenv("RNAV_TEST_AS_RNAV") == "1" {
		main()
		os.Exit(0)
	}
	os.Exit(m.Run())
}

// e2eRepo is a throwaway git repository with its own RNAV_HOME.
type e2eRepo struct {
	t    *testing.T
	root string
	home string
}

func newE2ERepo(t *testing.T, files map[string]string) *e2eRepo {
	t.Helper()
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not on PATH")
	}
	base := t.TempDir()
	r := &e2eRepo{t: t, root: filepath.Join(base, "repo"), home: filepath.Join(base, "home")}
	for _, d := range []string{r.root, r.home} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	for name, body := range files {
		r.write(name, body)
	}
	r.git("init", "-q")
	r.git("add", "-A")
	r.git("commit", "-q", "-m", "init")
	return r
}

func (r *e2eRepo) write(name, body string) {
	r.t.Helper()
	p := filepath.Join(r.root, filepath.FromSlash(name))
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		r.t.Fatal(err)
	}
	if err := os.WriteFile(p, []byte(body), 0o644); err != nil {
		r.t.Fatal(err)
	}
}

func (r *e2eRepo) read(name string) string {
	r.t.Helper()
	b, err := os.ReadFile(filepath.Join(r.root, filepath.FromSlash(name)))
	if err != nil {
		r.t.Fatal(err)
	}
	return string(b)
}

func (r *e2eRepo) git(args ...string) {
	r.t.Helper()
	cmd := exec.Command("git", append([]string{"-c", "user.name=t", "-c", "user.email=t@t.invalid", "-c", "core.autocrlf=false"}, args...)...)
	cmd.Dir = r.root
	if out, err := cmd.CombinedOutput(); err != nil {
		r.t.Fatalf("git %v: %v\n%s", args, err, out)
	}
}

// e2eCalls alternates Go and Rust processes when RNAV_E2E_RUST names the Rust rnav.
var e2eCalls atomic.Int64

// rnav runs one rnav process in the repo and returns its exit code and output.
// Safe to call from several goroutines.
func (r *e2eRepo) rnav(stdin string, args ...string) (int, string) {
	cmd := exec.Command(os.Args[0], args...)
	cmd.Dir = r.root
	cmd.Env = append(os.Environ(), "RNAV_TEST_AS_RNAV=1", "RNAV_HOME="+r.home, "RNAV_VERIFY_CMD=")
	if rs := os.Getenv("RNAV_E2E_RUST"); rs != "" && e2eCalls.Add(1)%2 == 0 {
		// Every other call runs the Rust rnav (scripts/rs-ci-diff): Go and
		// Rust processes then commit to the same files at once, through the
		// same lock files. Rust hands what it does not run to this binary.
		native := os.Getenv("RNAV_E2E_RUST_NATIVE")
		if native == "" {
			native = "plan,commit"
		}
		cmd = exec.Command(rs, args...)
		cmd.Dir = r.root
		cmd.Env = append(os.Environ(), "RNAV_TEST_AS_RNAV=1", "RNAV_HOME="+r.home, "RNAV_VERIFY_CMD=",
			"RNAV_GO="+os.Args[0], "RNAV_RS_NATIVE="+native)
	}
	if stdin != "" {
		cmd.Stdin = strings.NewReader(stdin)
	}
	out, err := cmd.CombinedOutput()
	code := 0
	if ee, ok := err.(*exec.ExitError); ok {
		code = ee.ExitCode()
	} else if err != nil {
		return -1, err.Error()
	}
	return code, string(out)
}

// mustRnav runs rnav and fails the test unless it exits 0.
func (r *e2eRepo) mustRnav(args ...string) string {
	r.t.Helper()
	code, out := r.rnav("", args...)
	if code != 0 {
		r.t.Fatalf("rnav %v: exit %d\n%s", args, code, out)
	}
	return out
}

// rnavDirs returns the repo's index directories under RNAV_HOME.
func (r *e2eRepo) rnavDirs() []string {
	dirs, _ := filepath.Glob(filepath.Join(r.home, "repos", "*"))
	return dirs
}

// goFiles is a small Go package: n files, each with a function and a type.
func goFiles(n int) map[string]string {
	files := map[string]string{"go.mod": "module example.com/m\n\ngo 1.24\n"}
	for i := 0; i < n; i++ {
		files[fmt.Sprintf("pkg/f%03d.go", i)] = fmt.Sprintf(
			"package pkg\n\n// Func%03d is number %d.\nfunc Func%03d() int { return %d }\n\ntype Type%03d struct{ N int }\n",
			i, i, i, i, i)
	}
	return files
}
