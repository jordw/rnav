package dispatch

import (
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

// changedRepo is a scratch git repo with two commits and uncommitted work:
//
//	c1: a.go (Foo, Bar, Server.Start), photo.py (Photo.thumbnail_url, Photo.size),
//	    old.go (Keep), notes.txt
//	c2: Bar deleted, Foo's body edited, Baz inserted above Start (Start shifts
//	    but is unchanged), thumbnail_url deleted, old.go renamed to moved.go,
//	    notes.txt edited
//	worktree: Start's body edited, untracked fresh.go (Fresh)
type changedRepo struct {
	dir, c1, c2 string
}

func runGit(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(),
		"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@example.com",
		"GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@example.com",
		"GIT_CONFIG_GLOBAL="+os.DevNull, "GIT_CONFIG_NOSYSTEM=1")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
	return strings.TrimSpace(string(out))
}

func writeFiles(t *testing.T, dir string, files map[string]string) {
	t.Helper()
	for name, src := range files {
		p := filepath.Join(dir, name)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte(src), 0o644); err != nil {
			t.Fatal(err)
		}
	}
}

const (
	aGoV1 = `package a

func Foo() int {
	return 1
}

func Bar() int {
	return 2
}

type Server struct{}

func (s *Server) Start() error {
	return nil
}
`
	aGoV2 = `package a

func Foo() int {
	x := 1
	return x + 1
}

func Baz() {}

type Server struct{}

func (s *Server) Start() error {
	return nil
}
`
	aGoV3 = `package a

func Foo() int {
	x := 1
	return x + 1
}

func Baz() {}

type Server struct{}

func (s *Server) Start() error {
	println("starting")
	return nil
}
`
	photoV1 = `class Photo:
    def thumbnail_url(self):
        return "/t/" + self.id

    def size(self):
        return 3
`
	photoV2 = `class Photo:
    def size(self):
        return 3
`
	oldGo = `package a

func Keep() {}
`
)

func newChangedRepo(t *testing.T) changedRepo {
	t.Helper()
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not installed")
	}
	dir := t.TempDir()
	if r, err := filepath.EvalSymlinks(dir); err == nil {
		dir = r
	}
	runGit(t, dir, "init", "-q")
	writeFiles(t, dir, map[string]string{
		"a.go": aGoV1, "photo.py": photoV1, "old.go": oldGo, "notes.txt": "one\n",
	})
	runGit(t, dir, "add", "-A")
	runGit(t, dir, "commit", "-q", "-m", "c1")
	c1 := runGit(t, dir, "rev-parse", "--short", "HEAD")

	writeFiles(t, dir, map[string]string{"a.go": aGoV2, "photo.py": photoV2, "notes.txt": "one\ntwo\n"})
	runGit(t, dir, "mv", "old.go", "moved.go")
	runGit(t, dir, "add", "-A")
	runGit(t, dir, "commit", "-q", "-m", "c2")
	c2 := runGit(t, dir, "rev-parse", "--short", "HEAD")

	writeFiles(t, dir, map[string]string{"a.go": aGoV3, "fresh.go": "package a\n\nfunc Fresh() {}\n"})
	return changedRepo{dir: dir, c1: c1, c2: c2}
}

func (r changedRepo) changes(t *testing.T, since string, args ...string) (changeSpec, map[string]fileChange) {
	t.Helper()
	spec, err := parseChangedSpec(r.dir, since, args)
	if err != nil {
		t.Fatal(err)
	}
	files, err := collectChanges(r.dir, spec)
	if err != nil {
		t.Fatal(err)
	}
	m := map[string]fileChange{}
	for _, f := range files {
		m[f.Path] = f
	}
	return spec, m
}

// symSet renders a file's symbol changes as "+ kind name" / "~ kind name" /
// "- kind name@oldline" for compact comparison.
func symSet(f fileChange) map[string]bool {
	m := map[string]bool{}
	for _, s := range f.Symbols {
		switch s.Change {
		case "added":
			m["+ "+s.Kind+" "+s.Name] = true
		case "modified":
			m["~ "+s.Kind+" "+s.Name] = true
		case "removed":
			m["- "+s.Kind+" "+s.Name] = true
		}
	}
	return m
}

func wantSyms(t *testing.T, f fileChange, want ...string) {
	t.Helper()
	got := symSet(f)
	if len(got) != len(want) {
		t.Errorf("%s: got %v, want %v", f.Path, got, want)
		return
	}
	for _, w := range want {
		if !got[w] {
			t.Errorf("%s: missing %q in %v", f.Path, w, got)
		}
	}
}

func TestChangedSingleCommit(t *testing.T) {
	r := newChangedRepo(t)
	spec, files := r.changes(t, "", r.c2)
	if spec.worktree() {
		t.Fatal("a single commit must not include the working tree")
	}
	if len(files) != 4 {
		t.Fatalf("files = %v, want a.go, photo.py, moved.go, notes.txt", files)
	}
	// Start shifted down a line but its text is unchanged: not reported.
	wantSyms(t, files["a.go"], "+ function Baz", "~ function Foo", "- function Bar")
	for _, s := range files["a.go"].Symbols {
		if s.Name == "Bar" && s.OldLine != 7 {
			t.Errorf("Bar old line = %d, want 7", s.OldLine)
		}
		if s.Name == "Foo" && (s.Plus != 2 || s.Minus != 1) {
			t.Errorf("Foo delta = +%d/-%d, want +2/-1", s.Plus, s.Minus)
		}
	}
	// Deleting a method reports the method, not its class as modified too.
	wantSyms(t, files["photo.py"], "- method Photo.thumbnail_url")

	mv := files["moved.go"]
	if mv.Status != "R" || mv.OldPath != "old.go" || len(mv.Symbols) != 0 {
		t.Errorf("rename = %+v, want R old.go -> moved.go with no symbol changes", mv)
	}
	n := files["notes.txt"]
	if n.Supported || n.Added != 1 || n.Deleted != 0 {
		t.Errorf("notes.txt = %+v, want unsupported +1/-0", n)
	}

	// The range form is the same comparison.
	_, rng := r.changes(t, "", r.c1+".."+r.c2)
	wantSyms(t, rng["a.go"], "+ function Baz", "~ function Foo", "- function Bar")
}

func TestChangedSinceIncludesWorktree(t *testing.T) {
	r := newChangedRepo(t)
	spec, files := r.changes(t, r.c1)
	if !spec.worktree() || !strings.Contains(spec.header(), "uncommitted") {
		t.Fatalf("header %q should say it includes uncommitted changes", spec.header())
	}
	wantSyms(t, files["a.go"], "+ function Baz", "~ function Foo", "- function Bar", "~ method Server.Start")
	fresh := files["fresh.go"]
	if !fresh.Untracked || fresh.Status != "A" {
		t.Errorf("fresh.go = %+v, want untracked A", fresh)
	}
	wantSyms(t, fresh, "+ function Fresh")
}

func TestChangedDefaultIsWorktreeVsHEAD(t *testing.T) {
	r := newChangedRepo(t)
	_, files := r.changes(t, "")
	if len(files) != 2 {
		t.Fatalf("files = %v, want a.go and fresh.go", files)
	}
	wantSyms(t, files["a.go"], "~ method Server.Start")
}

func TestChangedRootCommit(t *testing.T) {
	r := newChangedRepo(t)
	_, files := r.changes(t, "", r.c1)
	wantSyms(t, files["a.go"], "+ function Foo", "+ function Bar", "+ struct Server", "+ method Server.Start")
}

func TestChangedBadRevision(t *testing.T) {
	r := newChangedRepo(t)
	if _, err := parseChangedSpec(r.dir, "", []string{"nope"}); err == nil {
		t.Fatal("unknown revision should be an error")
	}
}

// End to end through the command: addresses are cwd-relative, removed symbols say where they were, --in scopes, --json parses.
func TestChangedCommandOutput(t *testing.T) {
	r := newChangedRepo(t)
	t.Chdir(r.dir)
	out, errOut := captureOutput(t, func() { runChanged([]string{r.c2}) })
	for _, want := range []string{
		"changed in " + r.c2,
		"M a.go  +3/-4",
		"a.go:Baz",
		"was " + r.c2 + "^:a.go:7",
		"- method  Photo.thumbnail_url",
		"R old.go -> moved.go",
		"notes.txt  +1/-0  (no symbol support)",
	} {
		if !strings.Contains(out, want) {
			t.Errorf("output missing %q:\n%s", want, out)
		}
	}
	if !strings.Contains(errOut, "4 files changed; symbols: 1 added, 2 removed, 1 modified") {
		t.Errorf("summary: %q", errOut)
	}

	out, _ = captureOutput(t, func() { runChanged([]string{r.c2, "--in", "photo.py"}) })
	if strings.Contains(out, "a.go") || !strings.Contains(out, "photo.py") {
		t.Errorf("--in photo.py should keep only photo.py:\n%s", out)
	}

	out, _ = captureOutput(t, func() { runChanged([]string{"--since", r.c1, "--json"}) })
	var sawStart bool
	for _, line := range strings.Split(strings.TrimSpace(out), "\n") {
		var f changedFileJSON
		if err := json.Unmarshal([]byte(line), &f); err != nil {
			t.Fatalf("bad json %q: %v", line, err)
		}
		for _, s := range f.Symbols {
			if s.Name == "Server.Start" && s.Change == "modified" && s.Address == "a.go:Start" {
				sawStart = true
			}
		}
	}
	if !sawStart {
		t.Errorf("json missing modified Server.Start:\n%s", out)
	}
}

func TestChangedMoveAcrossFiles(t *testing.T) {
	r := newChangedRepo(t)
	runGit(t, r.dir, "add", "-A")
	runGit(t, r.dir, "commit", "-q", "-m", "c3")
	writeFiles(t, r.dir, map[string]string{
		"a.go":     strings.Replace(aGoV3, "func Baz() {}\n", "", 1),
		"baz.go":   "package a\n\nfunc Baz() {}\n",
		"fresh.go": "package a\n\nfunc Fresh() {}\n",
	})
	_, files := r.changes(t, "")
	var moved int
	for _, f := range files {
		for _, s := range f.Symbols {
			if s.Name == "Baz" && s.Moved != "" {
				moved++
			}
		}
	}
	if moved != 2 {
		t.Errorf("Baz should be linked as moved on both sides; files = %+v", files)
	}
}

func TestLineDiff(t *testing.T) {
	a := []string{"a", "b", "c", "d"}
	b := []string{"a", "x", "c", "d", "e"}
	if p, m := lineDiff(a, b); p != 2 || m != 1 {
		t.Errorf("lineDiff = +%d/-%d, want +2/-1", p, m)
	}
}

// TestChanged_CRLF: in a repo whose files are CRLF — committed that way
// (autocrlf false) or checked out that way from LF blobs (autocrlf true) —
// changing one symbol reports that symbol only, not every symbol of the file.
func TestChanged_CRLF(t *testing.T) {
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not installed")
	}
	src := "package a\n\nfunc Foo() int {\n\tx := 1\n\treturn x\n}\n\nfunc Bar() {\n\tFoo()\n}\n"
	crlf := strings.ReplaceAll(src, "\n", "\r\n")
	for _, autocrlf := range []string{"false", "true"} {
		t.Run("autocrlf="+autocrlf, func(t *testing.T) {
			dir := t.TempDir()
			if r, err := filepath.EvalSymlinks(dir); err == nil {
				dir = r
			}
			runGit(t, dir, "init", "-q")
			runGit(t, dir, "config", "core.autocrlf", autocrlf)
			writeFiles(t, dir, map[string]string{"a.go": crlf})
			runGit(t, dir, "add", "-A")
			runGit(t, dir, "commit", "-q", "-m", "c1")
			writeFiles(t, dir, map[string]string{"a.go": strings.Replace(crlf, "x := 1", "x := 2", 1)})
			r := changedRepo{dir: dir}
			_, files := r.changes(t, "")
			f, ok := files["a.go"]
			if !ok || len(files) != 1 {
				t.Fatalf("changed files = %v, want just a.go", files)
			}
			if got, want := symSet(f), map[string]bool{"~ function Foo": true}; !reflect.DeepEqual(got, want) {
				t.Errorf("symbols = %v, want %v", got, want)
			}
		})
	}
}
