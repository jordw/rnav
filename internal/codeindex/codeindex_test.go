package codeindex

import (
	"os"
	"path/filepath"
	"sync"
	"sync/atomic"
	"testing"
)

// TestEnsureFreshTrigram_FirstBuildRunsOnce verifies the per-rnavDir sync.Once
// orchestration: many goroutines racing on the first build for the same rnavDir
// trigger exactly one full build (the extractor sees each source file once, not
// once-per-goroutine), and the index exists afterwards. Run with -race to also
// catch data races on the trigramOnce map.
func TestEnsureFreshTrigram_FirstBuildRunsOnce(t *testing.T) {
	root := t.TempDir()
	rnavDir := filepath.Join(t.TempDir(), "index")
	if err := os.MkdirAll(rnavDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "a.go"), []byte("package p\nfunc F() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	var extractorCalls int64
	extractor := func(path string, data []byte) []SymbolEntry {
		atomic.AddInt64(&extractorCalls, 1)
		return []SymbolEntry{{Name: "F", StartLine: 2, EndLine: 2}}
	}

	const goroutines = 16
	var wg sync.WaitGroup
	wg.Add(goroutines)
	for i := 0; i < goroutines; i++ {
		go func() {
			defer wg.Done()
			EnsureFreshTrigram(root, rnavDir, extractor)
		}()
	}
	wg.Wait()

	if !HasSymbolIndex(rnavDir) {
		t.Fatal("expected a symbol index to exist after EnsureFreshTrigram")
	}
	// One source file, one full build → the extractor runs exactly once.
	// More than that means the Once gate let a second build through.
	if got := atomic.LoadInt64(&extractorCalls); got != 1 {
		t.Errorf("extractor called %d times across %d racing callers; want exactly 1 (single build)", got, goroutines)
	}
}

// TestEnsureFreshTrigram_DistinctDirsBuildIndependently confirms the once-gate
// is keyed per rnavDir, not global: two different index dirs each get built.
func TestEnsureFreshTrigram_DistinctDirsBuildIndependently(t *testing.T) {
	root := t.TempDir()
	if err := os.WriteFile(filepath.Join(root, "a.go"), []byte("package p\nfunc F() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	extractor := func(path string, data []byte) []SymbolEntry {
		return []SymbolEntry{{Name: "F", StartLine: 2, EndLine: 2}}
	}

	for _, name := range []string{"idxA", "idxB"} {
		rnavDir := filepath.Join(t.TempDir(), name)
		if err := os.MkdirAll(rnavDir, 0o755); err != nil {
			t.Fatal(err)
		}
		EnsureFreshTrigram(root, rnavDir, extractor)
		if !HasSymbolIndex(rnavDir) {
			t.Errorf("%s: expected an index after build", name)
		}
	}
}
