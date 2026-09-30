package dispatch

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func touch(t *testing.T, root string, files ...string) {
	t.Helper()
	for _, f := range files {
		p := filepath.Join(root, f)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, nil, 0o644); err != nil {
			t.Fatal(err)
		}
	}
}

func TestTakeVerify(t *testing.T) {
	for _, c := range []struct {
		args []string
		mode string
	}{
		{[]string{"replace"}, verifyOff},
		{[]string{"replace", "--verify"}, verifyAll},
		{[]string{"--verify=related", "replace"}, verifyRelated},
	} {
		rest, mode := takeVerify(c.args)
		if mode != c.mode || len(rest) != 1 || rest[0] != "replace" {
			t.Errorf("takeVerify(%q) = %q, %q", c.args, rest, mode)
		}
	}
}

func TestDetectVerify(t *testing.T) {
	rails := t.TempDir()
	touch(t, rails, "bin/rails")
	if d, ok := detectVerify(rails); !ok || !strings.HasPrefix(d.cmd, "bin/rails test") {
		t.Errorf("rails: %+v %v", d, ok)
	}
	if err := os.WriteFile(filepath.Join(rails, "docker-compose.yml"), []byte("services:\n  web:\n    build: .\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if d, _ := detectVerify(rails); !strings.HasPrefix(d.cmd, "docker compose run --rm web bin/rails test") {
		t.Errorf("rails+compose: %+v", d)
	}

	npm := t.TempDir()
	if err := os.WriteFile(filepath.Join(npm, "package.json"), []byte(`{"scripts":{"test":"vitest run"}}`), 0o644); err != nil {
		t.Fatal(err)
	}
	if d, ok := detectVerify(npm); !ok || !strings.HasPrefix(d.cmd, "npm test --") {
		t.Errorf("npm: %+v %v", d, ok)
	}
	placeholder := t.TempDir()
	if err := os.WriteFile(filepath.Join(placeholder, "package.json"),
		[]byte(`{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}`), 0o644); err != nil {
		t.Fatal(err)
	}
	if _, ok := detectVerify(placeholder); ok {
		t.Error("the npm init placeholder test script should not be proposed")
	}
	if _, ok := detectVerify(t.TempDir()); ok {
		t.Error("empty dir: nothing to detect")
	}
}

func TestRelatedTests(t *testing.T) {
	root := t.TempDir()
	touch(t, root,
		"test/controllers/errors_controller_test.rb",
		"spec/models/user_spec.rb",
		"web/src/button.test.tsx",
		"pkg/tests_dir/tests/test_util.py",
	)
	got := relatedTests(root, []string{
		"app/controllers/errors_controller.rb",
		"app/views/errors/show.html.erb", // → the same controller test, once
		"app/models/user.rb",
		"web/src/button.tsx",
		"spec/models/user_spec.rb", // a changed test maps to itself
		"app/models/nothing.rb",
	})
	want := []string{
		"spec/models/user_spec.rb",
		"test/controllers/errors_controller_test.rb",
		"web/src/button.test.tsx",
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("relatedTests = %q, want %q", got, want)
	}
}

func TestGoPackages(t *testing.T) {
	got := goPackages([]string{"main.go", "internal/a/x.go", "internal/a/y_test.go", "README.md"})
	if want := []string{".", "./internal/a"}; !reflect.DeepEqual(got, want) {
		t.Errorf("goPackages = %q, want %q", got, want)
	}
}

func TestChangedLines(t *testing.T) {
	for _, c := range []struct {
		before, after string
		lo, hi        int
	}{
		{"a\nb\nc\n", "a\nB\nc\n", 2, 2},
		{"a\nb\nc\n", "a\nb\nx\ny\nc\n", 3, 4},
		{"a\nb\nc\n", "a\nc\n", 2, 2}, // a deletion reports the line that closed the gap
	} {
		lo, hi, ok := changedLines([]byte(c.before), []byte(c.after))
		if !ok || lo != c.lo || hi != c.hi {
			t.Errorf("changedLines(%q→%q) = %d-%d %v, want %d-%d", c.before, c.after, lo, hi, ok, c.lo, c.hi)
		}
	}
	if _, _, ok := changedLines([]byte("same"), []byte("same")); ok {
		t.Error("no change → ok=false")
	}
}

func TestRegexSyntax(t *testing.T) {
	for p, want := range map[string]bool{
		`a\|b`: true, `foo.*bar`: true, `^def `: true, `end$`: true, `[abc]x`: true,
		`(get|set)Value`: true,
		`a || b`:         false, `obj.method(`: false, `->Data`: false, `x[0]`: true,
	} {
		if got := regexSyntax.MatchString(p); got != want {
			t.Errorf("regexSyntax(%q) = %v, want %v", p, got, want)
		}
	}
}

func TestWhere(t *testing.T) {
	for f, want := range map[string]string{
		"test/models/user_test.rb":             "test",
		"spec/requests/errors_spec.rb":         "test",
		"src/__tests__/a.ts":                   "test",
		"app/views/errors/show.html.erb":       "view",
		"app/controllers/errors_controller.rb": "",
	} {
		if got := where(f); got != want {
			t.Errorf("where(%q) = %q, want %q", f, got, want)
		}
	}
}
