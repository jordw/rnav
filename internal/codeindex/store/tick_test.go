package store

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/jordw/rnav/internal/codeindex/staleness"
)

// TestStaleness_WalkTTLCatchesExternalEdits is the regression for the
// invisible-external-edit bug: Staleness gated the whole tick on .git/index
// mtime, so an edit made outside rnav (another tool, an editor, a second
// agent) — which moves neither .git/index nor the dirty tracker — kept the
// symbol index stale until the next unrelated git operation, and in a repo
// with no .git at all, forever. The walk-stamp TTL bounds that window: within
// walkTTL the fast path holds (cheap command bursts), past it one command
// re-walks and reconciles.
func TestStaleness_WalkTTLCatchesExternalEdits(t *testing.T) {
	root := t.TempDir() // deliberately NOT a git repo
	rnavDir := filepath.Join(root, ".rnav")
	if err := os.MkdirAll(rnavDir, 0o755); err != nil {
		t.Fatal(err)
	}
	file := filepath.Join(root, "a.go")
	if err := os.WriteFile(file, []byte("package a\nfunc oldName() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	walkFn := func(rootArg string, fn func(string) error) error {
		return filepath.Walk(rootArg, func(p string, info os.FileInfo, err error) error {
			if err != nil || info.IsDir() {
				return nil
			}
			rel, relErr := filepath.Rel(rootArg, p)
			if relErr != nil {
				return nil
			}
			for _, seg := range strings.Split(rel, string(filepath.Separator)) {
				if seg == ".rnav" || seg == ".git" {
					return nil
				}
			}
			return fn(p)
		})
	}
	extract := func(absPath string, data []byte) []SymbolEntry {
		var out []SymbolEntry
		for _, p := range bytes.Split(data, []byte("func "))[1:] {
			end := bytes.IndexByte(p, '(')
			if end < 0 {
				continue
			}
			out = append(out, SymbolEntry{
				Name: string(bytes.TrimSpace(p[:end])), Kind: KindFunction,
				StartLine: 1, EndLine: 2, EndByte: uint32(len(data)),
			})
		}
		return out
	}

	if err := BuildFullFromWalk(root, rnavDir, walkFn, nil, extract); err != nil {
		t.Fatal(err)
	}

	// External edit: rewrite the file without telling rnav (no dirty-tracker
	// mark, no git). The recorded mtime must differ, so backdate the file's
	// pre-edit stat by keeping content-length different.
	if err := os.WriteFile(file, []byte("package a\nfunc renamedName() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	// Within the TTL the fast path holds: stamp the walk clock as "just ran"
	// and confirm the tick skips (the documented bounded-staleness window).
	stampWalk(rnavDir)
	IncrementalTick(root, rnavDir, walkFn, extract)
	if d := loadIndex(rnavDir); len(QuerySymbolsByName(d, "oldName")) != 1 {
		t.Fatalf("inside walkTTL the tick should fast-path (index unchanged)")
	}

	// Past the TTL the tick must reconcile — this is the bug: without the
	// walk stamp, no git operation means Staleness never trips here.
	old := time.Now().Add(-walkTTL - time.Second)
	if err := os.Chtimes(filepath.Join(rnavDir, walkStampFile), old, old); err != nil {
		t.Fatal(err)
	}
	IncrementalTick(root, rnavDir, walkFn, extract)
	d := loadIndex(rnavDir)
	if got := QuerySymbolsByName(d, "oldName"); len(got) != 0 {
		t.Errorf("external edit invisible: oldName still has %d matches after TTL-expired tick", len(got))
	}
	if got := QuerySymbolsByName(d, "renamedName"); len(got) != 1 {
		t.Errorf("renamedName matches = %d, want 1 after TTL-expired tick", len(got))
	}

	// The reconciling tick restamps the clock: an immediate follow-up command
	// fast-paths again.
	if Staleness(root, rnavDir) {
		t.Error("tick did not restart the walk-TTL clock")
	}
}

// On a large index a few changed files stay pending in the dirty tracker
// instead of rewriting the index; past the cap they are patched in.
func TestIncrementalTick_DefersSmallPatchOnLargeIndex(t *testing.T) {
	root, rnavDir := t.TempDir(), t.TempDir()
	write := func(rel, body string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(root, rel), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("a.go", "package a\nfunc Alpha() {}\n")
	write("b.go", "package a\nfunc Beta() {}\n")
	walkAll := func(root string, fn func(string) error) error {
		for _, n := range []string{"a.go", "b.go"} {
			if err := fn(filepath.Join(root, n)); err != nil {
				return err
			}
		}
		return nil
	}
	if err := BuildFullFromWalk(root, rnavDir, walkAll, nil, nil); err != nil {
		t.Fatal(err)
	}
	oldMin, oldMax := deferPatchMinBytes, deferPatchMaxFiles
	defer func() { deferPatchMinBytes, deferPatchMaxFiles = oldMin, oldMax }()
	deferPatchMinBytes, deferPatchMaxFiles = 0, 1 // every index is "large"; cap of one file

	idx := filepath.Join(rnavDir, TrigramFile)
	before, _ := os.ReadFile(idx)
	time.Sleep(10 * time.Millisecond)
	write("a.go", "package a\nfunc AlphaRenamed() {}\n")
	_ = os.Remove(filepath.Join(rnavDir, walkStampFile)) // force a reconcile
	IncrementalTick(root, rnavDir, walkAll, nil)
	tr := staleness.OpenTracker(rnavDir, DirtyTrackerName)
	if got := tr.Dirty(); len(got) != 1 || got[0] != "a.go" {
		t.Fatalf("want a.go pending, got %v", got)
	}
	after, _ := os.ReadFile(idx)
	if string(before[headerSize:]) != string(after[headerSize:]) {
		t.Fatal("index body rewritten for a deferred change")
	}

	// A second changed file exceeds the cap: patch both, clear the tracker.
	write("b.go", "package a\nfunc BetaRenamed() {}\n")
	_ = os.Remove(filepath.Join(rnavDir, walkStampFile))
	IncrementalTick(root, rnavDir, walkAll, nil)
	if got := tr.Dirty(); len(got) != 0 {
		t.Fatalf("want tracker cleared after patch, got %v", got)
	}
	if d := StatChanges(root, rnavDir); d != nil && len(d.Modified) > 0 {
		t.Fatalf("index still stale after patch: %v", d.Modified)
	}
}
