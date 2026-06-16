package store

import (
	"os"
	"path/filepath"
	"testing"
)

// Regression tests for PatchDirtyFiles's on-disk-file invalidation
// contract. After any patch:
//
//   - popularity.bin must go: scores are computed against the full
//     index and become stale after remap.
//   - refs.bin must go: ForwardOffsets and InvSymIDs index into the
//     symbol table by ID. PatchDirtyFiles renumbers symbol IDs via
//     rebuildSymbolTable, so the old refgraph's IDs point at
//     different (or out-of-range) symbols afterward.
//   - import_graph.bin must go: its path list is frozen at build
//     time. Deleted files still appear as importers; new files are
//     absent.
//
// None of the three is remapped in place. Invalidation trades
// freshness for correctness — the next `rnav index` rebuilds them.

// seedMinimalIndex writes a near-empty but loadable trigram.idx so
// loadIndexTrigrams returns non-nil and PatchDirtyFiles reaches its
// invalidation block.
func seedMinimalIndex(t *testing.T, rnavDir string) {
	t.Helper()
	if err := os.MkdirAll(rnavDir, 0o700); err != nil {
		t.Fatal(err)
	}
	d := &Snapshot{
		Header: Header{NumFiles: 0, NumTrigrams: 0},
	}
	if err := os.WriteFile(filepath.Join(rnavDir, TrigramFile), d.Marshal(), 0o600); err != nil {
		t.Fatal(err)
	}
}

func TestPatchInvalidates_RefGraph(t *testing.T) {
	root := t.TempDir()
	rnavDir := filepath.Join(root, ".rnav")
	seedMinimalIndex(t, rnavDir)

	rg := BuildRefGraphV2(2, [][]string{{"foo"}, {"bar"}})
	if err := WriteRefGraph(rnavDir, rg); err != nil {
		t.Fatalf("WriteRefGraph: %v", err)
	}
	if !HasRefGraph(rnavDir) {
		t.Fatal("pre-condition: refs.bin not written")
	}

	PatchDirtyFiles(root, rnavDir, nil, nil)

	if HasRefGraph(rnavDir) {
		t.Error("refs.bin must be removed after PatchDirtyFiles; " +
			"symbol IDs renumber and the graph's InvSymIDs now point at wrong symbols")
	}
}

func TestPatchInvalidates_ImportGraph(t *testing.T) {
	root := t.TempDir()
	rnavDir := filepath.Join(root, ".rnav")
	seedMinimalIndex(t, rnavDir)

	ig := BuildImportGraph([]string{"a.go", "b.go"}, [][2]string{{"a.go", "b.go"}})
	if err := WriteImportGraph(rnavDir, ig); err != nil {
		t.Fatalf("WriteImportGraph: %v", err)
	}
	if !HasImportGraph(rnavDir) {
		t.Fatal("pre-condition: import_graph.bin not written")
	}

	PatchDirtyFiles(root, rnavDir, nil, nil)

	if HasImportGraph(rnavDir) {
		t.Error("import_graph.bin must be removed after PatchDirtyFiles; " +
			"its path list is frozen — deleted files stay as phantoms, new files are missing")
	}
}

// Popularity invalidation was already implemented before these changes
// but never had a dedicated regression test. Pin the behavior so it
// doesn't silently regress alongside the other two.
func TestPatchInvalidates_Popularity(t *testing.T) {
	root := t.TempDir()
	rnavDir := filepath.Join(root, ".rnav")
	seedMinimalIndex(t, rnavDir)

	popPath := filepath.Join(rnavDir, PopularityFile)
	if err := os.WriteFile(popPath, []byte("dummy popularity data"), 0o600); err != nil {
		t.Fatal(err)
	}

	PatchDirtyFiles(root, rnavDir, nil, nil)

	if _, err := os.Stat(popPath); !os.IsNotExist(err) {
		t.Errorf("popularity.bin must be removed after PatchDirtyFiles; stat err=%v", err)
	}
}
