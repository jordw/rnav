package dispatch

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// runCodeRename runs `rnav commit <args>` in a subprocess rooted at dir (commit
// exits the process) and returns its exit status and stderr.
func runCodeRename(t *testing.T, dir string, args ...string) (int, string) {
	t.Helper()
	cmd := exec.Command(os.Args[0], "-test.run=TestCodeRenameHelper", "-test.count=1")
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "RNAV_CODE_HELPER="+strings.Join(args, "\x1f"), "HOME="+dir+".home", "RNAV_HOME=")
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

// TestCodeRenameHelper is the subprocess body for runCodeRename.
func TestCodeRenameHelper(t *testing.T) {
	a := os.Getenv("RNAV_CODE_HELPER")
	if a == "" {
		return
	}
	runCommit(strings.Split(a, "\x1f"))
	os.Exit(0)
}

func codeRepo(t *testing.T, files map[string]string) string {
	t.Helper()
	root := t.TempDir()
	if err := os.Mkdir(filepath.Join(root, ".git"), 0o755); err != nil {
		t.Fatal(err)
	}
	for rel, body := range files {
		if err := os.WriteFile(filepath.Join(root, rel), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return root
}

func readFile(t *testing.T, path string) string {
	t.Helper()
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

// Each case used to be misclassified, so --code renamed only part of the name
// and still reported "left: no code occurrences".
func TestCodeRename_ClassifierRepros(t *testing.T) {
	for _, tc := range []struct {
		name, file, src, old, new, want string
	}{
		{"rust lifetimes", "a.rs",
			"pub struct MyType;\npub fn use_val<'a>(x: &'a MyType) -> &'a MyType { x }\n",
			"MyType", "YourType",
			"pub struct YourType;\npub fn use_val<'a>(x: &'a YourType) -> &'a YourType { x }\n"},
		{"go raw string", "a.go",
			"package p\n\nfunc greetHelper(n string) string { return n }\n\nfunc f(name string) string {\n\tmsg := `path\\to\\` + greetHelper(name)\n\treturn greetHelper(msg)\n}\n",
			"greetHelper", "hello",
			"package p\n\nfunc hello(n string) string { return n }\n\nfunc f(name string) string {\n\tmsg := `path\\to\\` + hello(name)\n\treturn hello(msg)\n}\n"},
		{"ts template", "a.ts",
			"function foo() { return 1; }\nconst s = `val ${foo()} end`;\n",
			"foo", "bar",
			"function bar() { return 1; }\nconst s = `val ${bar()} end`;\n"},
		{"cpp digit separator", "a.cpp",
			"int bar() { return 1; }\nint n = 1'000 + bar();\nint m = bar();\n",
			"bar", "baz",
			"int baz() { return 1; }\nint n = 1'000 + baz();\nint m = baz();\n"},
		{"python docstring", "a.py",
			"def greet():\n    \"\"\"Docs.\n\n    greet is mentioned here\n    \"\"\"\n    return 1\n\ngreet()\n",
			"greet", "hello",
			"def hello():\n    \"\"\"Docs.\n\n    greet is mentioned here\n    \"\"\"\n    return 1\n\nhello()\n"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			root := codeRepo(t, map[string]string{tc.file: tc.src})
			code, stderr := runCodeRename(t, root, "rename", tc.old, "--to", tc.new, "--code")
			if code != 0 {
				t.Fatalf("exit %d, want 0:\n%s", code, stderr)
			}
			if got := readFile(t, filepath.Join(root, tc.file)); got != tc.want {
				t.Errorf("file after rename:\n%s\nwant:\n%s", got, tc.want)
			}
			if !strings.Contains(stderr, "left: no code occurrences of "+tc.old) {
				t.Errorf("summary should report nothing left:\n%s", stderr)
			}
		})
	}
}

// A string occurrence on the same line as a code one makes --code refuse:
// the split itself may be the classifier's mistake.
func TestCodeRename_RefusesDoubtfulSplit(t *testing.T) {
	src := "package p\n\nfunc compute() int { return 1 }\n\nfunc g(string, int) int { return 0 }\n\nfunc f() int { return g(\"compute\", compute()) }\n"
	root := codeRepo(t, map[string]string{"a.go": src})
	code, stderr := runCodeRename(t, root, "rename", "compute", "--to", "calc", "--code")
	if code != 1 {
		t.Fatalf("exit %d, want 1:\n%s", code, stderr)
	}
	if got := readFile(t, filepath.Join(root, "a.go")); got != src {
		t.Errorf("file changed despite the refusal:\n%s", got)
	}
	for _, want := range []string{"nothing applied", "[2]", "may be mislabelled code", "on a line that also has a code occurrence", "<mask>"} {
		if !strings.Contains(stderr, want) {
			t.Errorf("stderr missing %q:\n%s", want, stderr)
		}
	}
	// The ballot it printed can be voted straight away (the plan was cached).
	code, stderr = runCodeRename(t, root, "rename", "compute", "--to", "calc", "110")
	if code != 0 {
		t.Fatalf("vote: exit %d:\n%s", code, stderr)
	}
	want := strings.ReplaceAll(src, "compute()", "calc()")
	if got := readFile(t, filepath.Join(root, "a.go")); got != want {
		t.Errorf("after vote:\n%s\nwant:\n%s", got, want)
	}
	// The string left on a renamed line is flagged, not passed off as done.
	if !strings.Contains(stderr, "check: 1 of the comment/string occurrence(s) of compute") || !strings.Contains(stderr, "a.go:7") {
		t.Errorf("summary should flag the string on the renamed line:\n%s", stderr)
	}
}

// A comment after every code occurrence on its line (`x := f() // f again`)
// cannot be hiding code, so --code applies without a vote.
func TestCodeRename_TrailingCommentNotDoubtful(t *testing.T) {
	src := "package p\n\nfunc compute() int { return 1 }\n\nfunc f() int { return compute() } // compute again\n"
	root := codeRepo(t, map[string]string{"a.go": src})
	code, stderr := runCodeRename(t, root, "rename", "compute", "--to", "calc", "--code")
	if code != 0 {
		t.Fatalf("exit %d, want 0:\n%s", code, stderr)
	}
	want := strings.ReplaceAll(src, "compute()", "calc()")
	if got := readFile(t, filepath.Join(root, "a.go")); got != want {
		t.Errorf("got:\n%s\nwant:\n%s", got, want)
	}
}

// An occurrence inside a string that never closes is suspect too.
func TestCodeRename_RefusesUnclosedString(t *testing.T) {
	src := "package p\n\nfunc Foo() {}\n\nvar s = \"Foo\n"
	root := codeRepo(t, map[string]string{"a.go": src})
	code, stderr := runCodeRename(t, root, "rename", "Foo", "--to", "Bar", "--code")
	if code != 1 || !strings.Contains(stderr, "inside a string/comment that never closes") {
		t.Fatalf("exit %d, want 1 with the unclosed-string reason:\n%s", code, stderr)
	}
	if got := readFile(t, filepath.Join(root, "a.go")); got != src {
		t.Errorf("file changed despite the refusal:\n%s", got)
	}
}
