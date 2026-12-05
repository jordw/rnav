package codeindex

import (
	"encoding/binary"
	"os"
	"path/filepath"
	"sync/atomic"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/store"
)

// An index written by another rnav — a different on-disk format version, or
// the same format filled by different extractors — is rebuilt, never read.
func TestEnsureFreshTrigram_ForeignIndexIsRebuilt(t *testing.T) {
	root := t.TempDir()
	if err := os.WriteFile(filepath.Join(root, "a.go"), []byte("package p\nfunc F() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	var calls int64
	extractor := func(path string, data []byte) []SymbolEntry {
		atomic.AddInt64(&calls, 1)
		return []SymbolEntry{{Name: "F", StartLine: 2, EndLine: 2}}
	}
	rnavDir := t.TempDir()
	idx := filepath.Join(rnavDir, store.TrigramFile)
	stamp := filepath.Join(rnavDir, "extractor-version")
	build := func() {
		trigramOnce.Delete(rnavDir) // a fresh process
		EnsureFreshTrigram(root, rnavDir, extractor)
	}

	build()
	if calls != 1 || !HasSymbolIndex(rnavDir) {
		t.Fatalf("first build: calls=%d, index=%v", calls, HasSymbolIndex(rnavDir))
	}
	build() // same rnav, nothing changed: reused, not re-extracted
	if calls != 1 {
		t.Fatalf("unchanged index re-extracted (calls=%d)", calls)
	}

	// Another format version on disk (a newer rnav wrote it): every reader
	// refuses it, and the next run rebuilds.
	data, err := os.ReadFile(idx)
	if err != nil {
		t.Fatal(err)
	}
	binary.LittleEndian.PutUint32(data[8:12], store.FormatVersion+1)
	if err := os.WriteFile(idx, data, 0o644); err != nil {
		t.Fatal(err)
	}
	if HasSymbolIndex(rnavDir) {
		t.Error("HasSymbolIndex accepted a foreign format version")
	}
	if _, err := store.ReadHeader(rnavDir); err == nil {
		t.Error("ReadHeader accepted a foreign format version")
	}
	if _, err := store.ReadHeaderBytes(data); err == nil {
		t.Error("ReadHeaderBytes accepted a foreign format version")
	}
	if _, _, _, _, err := store.LoadSymbolIndex(rnavDir); err == nil {
		t.Error("LoadSymbolIndex accepted a foreign format version")
	}
	if _, err := store.LoadFileTable(rnavDir); err == nil {
		t.Error("LoadFileTable accepted a foreign format version")
	}
	if _, err := store.Unmarshal(data); err == nil {
		t.Error("Unmarshal accepted a foreign format version")
	}
	if _, err := store.UnmarshalTrigrams(data); err == nil {
		t.Error("UnmarshalTrigrams accepted a foreign format version")
	}
	build()
	if calls != 2 || !HasSymbolIndex(rnavDir) {
		t.Fatalf("foreign format: calls=%d (want 2, a rebuild), index=%v", calls, HasSymbolIndex(rnavDir))
	}

	// Same format, but another rnav's extractors (or a pre-1.0 stamp): rebuilt.
	for _, s := range []string{"3", "format 3 extractor 999\n"} {
		if err := os.WriteFile(stamp, []byte(s), 0o644); err != nil {
			t.Fatal(err)
		}
		before := calls
		build()
		if calls != before+1 {
			t.Errorf("stamp %q: extractor ran %d times, want a rebuild", s, calls-before)
		}
		if got, _ := os.ReadFile(stamp); string(got) != indexStamp() {
			t.Errorf("stamp after rebuild = %q, want %q", got, indexStamp())
		}
	}
}
