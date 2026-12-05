package dispatch

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// runCommitStdin runs `rnav commit <args>` in a subprocess with stdin from a
// regular file holding stdin (how shells hand over a heredoc), or /dev/null.
func runCommitStdin(t *testing.T, dir, stdin string, args ...string) (int, string) {
	t.Helper()
	in := os.DevNull
	if stdin != "" {
		in = filepath.Join(t.TempDir(), "stdin")
		if err := os.WriteFile(in, []byte(stdin), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	f, err := os.Open(in)
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	cmd := exec.Command(os.Args[0], "-test.run=TestCodeRenameHelper", "-test.count=1")
	cmd.Dir = dir
	cmd.Stdin = f
	cmd.Env = append(os.Environ(), "RNAV_CODE_HELPER="+strings.Join(args, "\x1f"), "HOME="+dir+".home", "RNAV_HOME=")
	var stderr strings.Builder
	cmd.Stderr = &stderr
	err = cmd.Run()
	if ee, ok := err.(*exec.ExitError); ok {
		return ee.ExitCode(), stderr.String()
	}
	if err != nil {
		t.Fatal(err)
	}
	return 0, stderr.String()
}

const targetSrc = "package p\n\nfunc keep() int { return 1 }\n\nfunc f() int {\n\tx := keep()\n\treturn x\n}\n"

// `replace --in file:Symbol` with edit blocks and no --new used to read the
// missing --new as "" and delete the whole symbol, exiting 0.
func TestReplaceSymbolTarget_BlocksOnStdin(t *testing.T) {
	root := codeRepo(t, map[string]string{"a.go": targetSrc})
	blocks := "<<<<<<< old\n\treturn x\n=======\n\treturn x + 1\n>>>>>>> new\n"
	code, stderr := runCommitStdin(t, root, blocks, "replace", "--in", "a.go:f")
	if code != 0 {
		t.Fatalf("exit %d:\n%s", code, stderr)
	}
	want := strings.Replace(targetSrc, "\treturn x\n", "\treturn x + 1\n", 1)
	if got := readFile(t, filepath.Join(root, "a.go")); got != want {
		t.Errorf("got:\n%s\nwant:\n%s", got, want)
	}
}

// With neither --new nor blocks, the symbol and range forms refuse.
func TestReplaceTarget_NoNewRefuses(t *testing.T) {
	for _, target := range []string{"a.go:f", "a.go:5-8"} {
		root := codeRepo(t, map[string]string{"a.go": targetSrc})
		code, stderr := runCommitStdin(t, root, "", "replace", "--in", target)
		if code != 2 {
			t.Errorf("%s: exit %d, want 2:\n%s", target, code, stderr)
		}
		if !strings.Contains(stderr, "nothing written") {
			t.Errorf("%s: stderr should say nothing was written:\n%s", target, stderr)
		}
		if got := readFile(t, filepath.Join(root, "a.go")); got != targetSrc {
			t.Errorf("%s: file changed despite the refusal:\n%s", target, got)
		}
	}
}

// An explicit --new '' still deletes: that is a stated intent.
func TestReplaceSymbolTarget_ExplicitEmptyNewDeletes(t *testing.T) {
	root := codeRepo(t, map[string]string{"a.go": targetSrc})
	code, stderr := runCommitStdin(t, root, "", "replace", "--in", "a.go:f", "--new", "")
	if code != 0 {
		t.Fatalf("exit %d:\n%s", code, stderr)
	}
	if got := readFile(t, filepath.Join(root, "a.go")); strings.Contains(got, "func f()") {
		t.Errorf("symbol not deleted:\n%s", got)
	}
}
