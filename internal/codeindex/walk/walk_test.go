package walk

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync/atomic"
	"testing"
)

// mkfile writes body under root/rel, creating intermediate dirs.
func mkfile(t *testing.T, root, rel string, body []byte) {
	t.Helper()
	abs := filepath.Join(root, rel)
	if err := os.MkdirAll(filepath.Dir(abs), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(abs, body, 0o644); err != nil {
		t.Fatal(err)
	}
}

// collect walks root and returns repo-relative paths, sorted.
func collect(t *testing.T, root string) []string {
	t.Helper()
	var rels []string
	if err := RepoFiles(root, func(path string) error {
		rel, _ := filepath.Rel(root, path)
		rels = append(rels, filepath.ToSlash(rel))
		return nil
	}); err != nil {
		t.Fatalf("RepoFiles: %v", err)
	}
	sort.Strings(rels)
	return rels
}

func TestRepoFiles_GitIgnoreAndAlwaysIgnored(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, ".gitignore", []byte("ignored.txt\ntmp/\n"))
	mkfile(t, root, "kept.txt", []byte("hello"))
	mkfile(t, root, "ignored.txt", []byte("nope"))
	mkfile(t, root, "tmp/inside.txt", []byte("also nope"))
	// Always-ignored directories.
	mkfile(t, root, ".git/config", []byte("x"))
	mkfile(t, root, ".rnav/session.json", []byte("x"))
	mkfile(t, root, ".claude/note.md", []byte("x"))
	// Nested subtree.
	mkfile(t, root, "pkg/a.txt", []byte("a"))

	got := collect(t, root)
	want := []string{".gitignore", "kept.txt", "pkg/a.txt"}
	if !equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestRepoFiles_SkipsNestedGitWorktrees(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, "src/a.go", []byte("package a"))
	mkfile(t, root, "worktrees/agent/.git", []byte("gitdir: ../../.git/worktrees/agent\n"))
	mkfile(t, root, "worktrees/agent/src/b.go", []byte("package b"))
	mkfile(t, root, "vendor/repo/.git/config", []byte("x"))
	mkfile(t, root, "vendor/repo/src/c.go", []byte("package c"))

	got := collect(t, root)
	want := []string{"src/a.go"}
	if !equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestRepoFiles_AllowsRootGitFile(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, ".git", []byte("gitdir: ../.git/worktrees/root\n"))
	mkfile(t, root, "src/a.go", []byte("package a"))

	got := collect(t, root)
	want := []string{"src/a.go"}
	if !equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestRepoFiles_MaxSizeExcluded(t *testing.T) {
	root := t.TempDir()
	small := make([]byte, 1024)
	big := make([]byte, (1<<20)+1) // > 1 MiB
	mkfile(t, root, "small.bin", small)
	mkfile(t, root, "big.bin", big)

	got := collect(t, root)
	if len(got) != 1 || got[0] != "small.bin" {
		t.Fatalf("expected only small.bin, got %v", got)
	}
}

func TestRepoFiles_DefaultIgnoreFallback(t *testing.T) {
	// No .gitignore — DefaultIgnore list kicks in.
	root := t.TempDir()
	mkfile(t, root, "src/a.go", []byte("package a"))
	mkfile(t, root, "node_modules/pkg/index.js", []byte("x"))
	mkfile(t, root, "vendor/x.go", []byte("x"))
	mkfile(t, root, "target/out.bin", []byte("x"))

	got := collect(t, root)
	want := []string{"src/a.go"}
	if !equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestRepoFiles_SkipsDirsViaGitignore(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, ".gitignore", []byte("build/\n"))
	mkfile(t, root, "build/artifact.o", []byte("x"))
	mkfile(t, root, "src/a.go", []byte("package a"))

	got := collect(t, root)
	want := []string{".gitignore", "src/a.go"}
	if !equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

// A .gitignore in a subdirectory applies to that subtree, relative to its own
// directory, and a deeper file can re-include what a shallower one ignored.
func TestRepoFiles_NestedGitignore(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, ".gitignore", []byte("*.log\n"))
	mkfile(t, root, "fixtures/.gitignore", []byte("**/bin/\n/out.txt\n!keep.log\n"))
	mkfile(t, root, "fixtures/demo/App.cs", []byte("class App {}"))
	mkfile(t, root, "fixtures/demo/bin/Demo.dll", []byte("x"))
	mkfile(t, root, "fixtures/out.txt", []byte("x"))      // anchored to fixtures/
	mkfile(t, root, "fixtures/demo/out.txt", []byte("x")) // anchored pattern: not this one
	mkfile(t, root, "fixtures/keep.log", []byte("x"))     // re-included by the deeper file
	mkfile(t, root, "fixtures/drop.log", []byte("x"))
	mkfile(t, root, "bin/tool.sh", []byte("x")) // outside fixtures/: its rules don't apply

	got := collect(t, root)
	want := []string{".gitignore", "bin/tool.sh", "fixtures/.gitignore", "fixtures/demo/App.cs",
		"fixtures/demo/out.txt", "fixtures/keep.log"}
	if !equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
	f := NewIgnoreFilter(root)
	if !f.Ignored("fixtures/demo/bin/Demo.dll") || f.Ignored("fixtures/demo/App.cs") {
		t.Fatalf("IgnoreFilter disagrees with the walk on nested .gitignore")
	}
}

func TestIsBinary(t *testing.T) {
	if IsBinary([]byte("package main\n")) {
		t.Error("text reported binary")
	}
	if !IsBinary([]byte("MZ\x90\x00\x03")) {
		t.Error("NUL in header not reported binary")
	}
	late := append([]byte(strings.Repeat("a", 9000)), 0)
	if IsBinary(late) {
		t.Error("NUL past the 8000-byte sniff window reported binary")
	}
}

func TestDirFiles_ScopedWalk(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, ".gitignore", []byte("build/\n"))
	mkfile(t, root, "pkg/a.txt", []byte("a"))
	mkfile(t, root, "pkg/b.txt", []byte("b"))
	mkfile(t, root, "other/c.txt", []byte("c"))
	mkfile(t, root, "pkg/build/out.o", []byte("x"))

	var rels []string
	if err := DirFiles(root, filepath.Join(root, "pkg"), func(path string) error {
		rel, _ := filepath.Rel(root, path)
		rels = append(rels, filepath.ToSlash(rel))
		return nil
	}); err != nil {
		t.Fatalf("DirFiles: %v", err)
	}
	sort.Strings(rels)

	want := []string{"pkg/a.txt", "pkg/b.txt"}
	if !equal(rels, want) {
		t.Fatalf("got %v, want %v", rels, want)
	}
}

func TestLoadGitIgnore_MissingReturnsNil(t *testing.T) {
	m := LoadGitIgnore(t.TempDir())
	if m != nil {
		t.Fatalf("expected nil for missing .gitignore, got %+v", m)
	}
	// IsIgnored on nil is a no-op.
	if m.IsIgnored("anything", false) {
		t.Fatalf("nil matcher should ignore nothing")
	}
}

func TestGitIgnoreMatcher_Basics(t *testing.T) {
	root := t.TempDir()
	if err := os.WriteFile(filepath.Join(root, ".gitignore"),
		[]byte(strings.Join([]string{
			"*.log",
			"build/",
			"!build/keep.txt",
			"/top.only",
		}, "\n")), 0o644); err != nil {
		t.Fatal(err)
	}
	m := LoadGitIgnore(root)
	if m == nil {
		t.Fatal("matcher nil")
	}
	cases := []struct {
		path  string
		isDir bool
		want  bool
	}{
		{"a.log", false, true},
		{"sub/b.log", false, true},
		{"build", true, true},
		{"build/keep.txt", false, false},
		{"top.only", false, true},
		{"nested/top.only", false, false}, // anchored: only root
		{"readme.md", false, false},
	}
	for _, tc := range cases {
		if got := m.IsIgnored(tc.path, tc.isDir); got != tc.want {
			t.Errorf("IsIgnored(%q, isDir=%v) = %v, want %v", tc.path, tc.isDir, got, tc.want)
		}
	}
}

func equal(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func TestIsAlwaysIgnoredPath(t *testing.T) {
	cases := []struct {
		rel  string
		want bool
	}{
		// Bare segments at top level — the user's reported case.
		{".claude/worktrees/agent-a04ff5ea/AGENTS.md", true},
		{".git/index", true},
		{".rnav/sessions/abc.json", true},

		// Mid-path segments — a nested .git (worktree under a non-ignored
		// dir) should still be caught.
		{"vendor/somepkg/.git/HEAD", true},
		{"foo/.claude/bar.txt", true},

		// Dot-prefixed names that are NOT in alwaysIgnore — should pass through.
		// Catching these would over-prune .gitignore, .github/, .vscode/ etc.,
		// which the gitignore policy handles separately.
		{".github/workflows/ci.yml", false},
		{".gitignore", false},
		{".vscode/settings.json", false},

		// Substring near-misses must not match.
		{"docs/.claudeignore", false},
		{"foo/agitated/bar.go", false},
		{"my.git.backup/file", false},

		// Normal paths.
		{"internal/walk/walk.go", false},
		{"cmd/commands.go", false},
		{"", false},
	}
	for _, c := range cases {
		got := IsAlwaysIgnoredPath(c.rel)
		if got != c.want {
			t.Errorf("IsAlwaysIgnoredPath(%q) = %v, want %v", c.rel, got, c.want)
		}
	}
}

// TestRepoFiles_CancelOnError pins the cancel-on-error contract:
// returning an error from fn must propagate as the walk's return
// value and must stop the walk best-effort. The bound on fn-call count
// is the number of paths already buffered in the producer→consumer
// channel when cancel flips, not the full file count — so we lay out
// many files across many subtrees and assert the count stays well
// below the total.
func TestRepoFiles_CancelOnError(t *testing.T) {
	root := t.TempDir()
	// 8 subtrees x 50 files each = 400 files. The walker fans out per
	// top-level dir, so multiple producers are running concurrently.
	const subtrees, perTree = 8, 50
	for i := 0; i < subtrees; i++ {
		for j := 0; j < perTree; j++ {
			mkfile(t, root, fmt.Sprintf("sub%d/file%d.txt", i, j), []byte("x"))
		}
	}

	var calls atomic.Int64
	want := errors.New("stop")
	const stopAt = 3
	got := RepoFiles(root, func(path string) error {
		n := calls.Add(1)
		if n == stopAt {
			return want
		}
		return nil
	})

	if got != want {
		t.Fatalf("RepoFiles err = %v, want %v", got, want)
	}
	total := calls.Load()
	// Bound is loose: stopAt + the producer→consumer channel buffer
	// (256 in walk.go) + the per-subtree in-flight paths. Using a
	// generous cap so flaky scheduling doesn't false-fail.
	if total > int64(subtrees*perTree)/2 {
		t.Errorf("fn called %d times (out of %d total files); cancel did not stop the walk early enough", total, subtrees*perTree)
	}
}

func TestIgnoreFilter(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, ".gitignore", []byte("/tmp/*\n/log/*\nbuild/\n!log/.keep\n"))

	f := NewIgnoreFilter(root)
	cases := []struct {
		rel  string
		want bool
	}{
		{"real.go", false},
		{"pkg/util.go", false},
		{"tmp/cache/junk.txt", true},          // ancestor tmp/cache pruned by /tmp/*
		{"tmp/x.txt", true},                   // /tmp/* directly
		{"log/test.log", true},                // /log/*
		{"log/.keep", false},                  // negated re-include
		{"build/out.o", true},       // build/ dir-only
		{"src/build/keep.go", true}, // build/ unanchored: matches a "build" segment at any depth
		{".git/config", true},       // always-ignored
		{".rnav/index", true},        // always-ignored
	}
	for _, c := range cases {
		if got := f.Ignored(c.rel); got != c.want {
			t.Errorf("Ignored(%q) = %v, want %v", c.rel, got, c.want)
		}
	}
}

func TestIgnoreFilter_NoGitignore(t *testing.T) {
	root := t.TempDir() // no .gitignore -> DefaultIgnore segments
	f := NewIgnoreFilter(root)
	if !f.Ignored("node_modules/react/index.js") {
		t.Error("expected node_modules to be ignored via DefaultIgnore")
	}
	if f.Ignored("src/app.go") {
		t.Error("did not expect src/app.go to be ignored")
	}
}

// Symlinked files are skipped at the root and in subtrees (ripgrep's default):
// the target is listed under its own path, so a link would double every hit,
// and an edit through the link path would replace the link with a copy.
func TestRepoFiles_SkipsSymlinkedFiles(t *testing.T) {
	root := t.TempDir()
	mkfile(t, root, "a.go", []byte("package a"))
	mkfile(t, root, "pkg/b.go", []byte("package pkg"))
	if err := os.Symlink("a.go", filepath.Join(root, "link.go")); err != nil {
		t.Skip("symlinks unsupported:", err)
	}
	if err := os.Symlink("b.go", filepath.Join(root, "pkg", "blink.go")); err != nil {
		t.Fatal(err)
	}
	got := collect(t, root)
	want := []string{"a.go", "pkg/b.go"}
	if !equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

// TestMatchPatternStarStopsAtSlash: a .gitignore '*' never crosses '/',
// whatever the OS separator (filepath.Match on Windows lets it).
func TestMatchPatternStarStopsAtSlash(t *testing.T) {
	if matchPattern("build/a/b.go", "build/*.go", true) {
		t.Error("build/*.go matched build/a/b.go")
	}
	if !matchPattern("build/b.go", "build/*.go", true) {
		t.Error("build/*.go did not match build/b.go")
	}
}

// TestIgnoreFilterBackslashInput: Ignored takes OS-separated paths too.
func TestIgnoreFilterBackslashInput(t *testing.T) {
	root := t.TempDir()
	if err := os.WriteFile(filepath.Join(root, ".gitignore"), []byte("gen/\r\n*.log\r\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	f := NewIgnoreFilter(root)
	for _, rel := range []string{filepath.Join("gen", "x.go"), "gen/x.go", "a/b.log"} {
		if !f.Ignored(rel) {
			t.Errorf("%q not ignored (CRLF .gitignore)", rel)
		}
	}
	if f.Ignored(filepath.Join("src", "x.go")) {
		t.Error("src/x.go ignored")
	}
}
