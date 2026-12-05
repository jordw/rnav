package store

import (
	"encoding/binary"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestReaders_CorruptHeader_NoPanic confirms that the four trigram-index
// readers fail with an error rather than panic when the header offsets are
// corrupt. Specifically: the readers compute byte-table sizes by subtracting
// two offset fields, so a corrupt header where (e.g.) symbolOff > fileSize
// or postingOff < fileTableOff can underflow uint64 to a huge value, then
// make([]byte, …) panics or OOMs. validateHeaderLayout catches every such
// case before any arithmetic runs.
//
// mustFail names the readers whose parse path actually consumes the
// corrupted field; readers that ignore the field are not required to
// error (and shouldn't, since the rest of the file is intact).
// All readers are still wrapped in runNoPanic, so a regression that
// reintroduces a panic anywhere fails the test loudly.
func TestReaders_CorruptHeader_NoPanic(t *testing.T) {
	good := goodIndexBytes(t)

	cases := []struct {
		name     string
		mutate   func(b []byte)
		mustFail map[string]bool
	}{
		{
			name: "fileTableOff_gt_postingOff",
			mutate: func(b []byte) {
				binary.LittleEndian.PutUint64(b[28:36], 1<<40)
			},
			// fileTableOff is read by every reader.
			mustFail: map[string]bool{"LoadSymbolIndex": true, "LoadFileTable": true, "Unmarshal": true, "UnmarshalTrigrams": true},
		},
		{
			name: "postingOff_beyond_eof",
			mutate: func(b []byte) {
				binary.LittleEndian.PutUint64(b[36:44], uint64(len(b)+1<<20))
			},
			mustFail: map[string]bool{"LoadSymbolIndex": true, "LoadFileTable": true, "Unmarshal": true, "UnmarshalTrigrams": true},
		},
		{
			name: "symbolOff_beyond_eof",
			mutate: func(b []byte) {
				binary.LittleEndian.PutUint64(b[48:56], uint64(len(b)+1<<20))
			},
			// LoadFileTable ignores symbolOff. The other three derive byte
			// ranges from it, so they must reject.
			mustFail: map[string]bool{"LoadSymbolIndex": true, "Unmarshal": true, "UnmarshalTrigrams": true},
		},
		{
			name: "numNameKeys_huge",
			mutate: func(b []byte) {
				binary.LittleEndian.PutUint32(b[64:68], 1<<30)
			},
			// LoadFileTable and UnmarshalTrigrams skip the symbol/namePost
			// section entirely, so they're insensitive to a corrupt count.
			mustFail: map[string]bool{"LoadSymbolIndex": true, "Unmarshal": true},
		},
		{
			name: "numTrigrams_huge",
			mutate: func(b []byte) {
				binary.LittleEndian.PutUint32(b[16:20], 1<<30)
			},
			// LoadSymbolIndex and LoadFileTable don't read trigrams.
			// Unmarshal and UnmarshalTrigrams compute trigramTableSize
			// from this count and would underflow without validation.
			mustFail: map[string]bool{"Unmarshal": true, "UnmarshalTrigrams": true},
		},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			data := append([]byte(nil), good...)
			tc.mutate(data)
			dir := t.TempDir()
			if err := os.WriteFile(filepath.Join(dir, TrigramFile), data, 0o644); err != nil {
				t.Fatalf("write corrupt index: %v", err)
			}

			check := func(label string, err error) {
				if tc.mustFail[label] && err == nil {
					t.Errorf("%s returned nil err on %s; expected error to prevent panic", label, tc.name)
				}
			}

			runNoPanic(t, "LoadSymbolIndex", func() {
				_, _, _, _, err := LoadSymbolIndex(dir)
				check("LoadSymbolIndex", err)
			})
			runNoPanic(t, "LoadFileTable", func() {
				_, err := LoadFileTable(dir)
				check("LoadFileTable", err)
			})
			runNoPanic(t, "Unmarshal", func() {
				_, err := Unmarshal(data)
				check("Unmarshal", err)
			})
			runNoPanic(t, "UnmarshalTrigrams", func() {
				_, err := UnmarshalTrigrams(data)
				check("UnmarshalTrigrams", err)
			})
		})
	}
}

// runNoPanic wraps fn so a panic becomes a test failure, not a crash that
// kills the entire test binary.
func runNoPanic(t *testing.T, label string, fn func()) {
	t.Helper()
	defer func() {
		if r := recover(); r != nil {
			t.Errorf("%s panicked on corrupt header: %v", label, r)
		}
	}()
	fn()
}

// goodIndexBytes builds a minimal v3 index containing a single file and a
// single symbol so all offset fields are populated. Returned bytes pass
// validateHeaderLayout — corruption is layered on top per-test.
func goodIndexBytes(t *testing.T) []byte {
	t.Helper()
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "a.go"), []byte("package a\nfunc Foo(){}\n"), 0o644); err != nil {
		t.Fatalf("seed file: %v", err)
	}
	walk := func(_ string, fn func(string) error) error {
		return fn(filepath.Join(dir, "a.go"))
	}
	extractor := SymbolExtractFn(func(path string, data []byte) []SymbolEntry {
		return []SymbolEntry{{Name: "Foo", Kind: KindFunction, StartLine: 2, EndLine: 2, StartByte: 10, EndByte: 21}}
	})
	if err := BuildFullFromWalk(dir, dir, walk, nil, extractor); err != nil {
		t.Fatalf("seed index: %v", err)
	}
	data, err := os.ReadFile(filepath.Join(dir, TrigramFile))
	if err != nil {
		t.Fatalf("read seed index: %v", err)
	}
	if !strings.Contains(string(data[:8]), "RNAVTRI") {
		t.Fatalf("seed index missing magic header")
	}
	return data
}

// A corrupt posting count can't make DecodePosting allocate past what the
// posting bytes could hold (every varint is at least one byte).
func TestDecodePosting_CorruptCountIsBounded(t *testing.T) {
	got := DecodePosting([]byte{1, 1, 1}, 0, 1<<31)
	if len(got) != 3 || cap(got) > 3 {
		t.Fatalf("DecodePosting = %v (cap %d), want 3 ids, cap 3", got, cap(got))
	}
}
