package store

import (
	"bytes"
	"io/fs"
	"math/rand"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// dupExtractTrigrams is ExtractTrigrams as it was before the dedup fix: it
// pushed a bitset byte to dirty once per newly set bit, then emitted every
// set bit of the byte once per push, so a trigram came out up to 8 times.
// Kept as the reference the fixed version's postings must match.
func dupExtractTrigrams(data []byte) []Trigram {
	if len(data) < 3 {
		return nil
	}
	seen := make([]byte, (1<<24)/8)
	var dirty []uint32
	for i := 0; i <= len(data)-3; i++ {
		t := uint32(lowerASCII(data[i]))<<16 | uint32(lowerASCII(data[i+1]))<<8 | uint32(lowerASCII(data[i+2]))
		idx, bit := t/8, byte(1<<(t%8))
		if seen[idx]&bit == 0 {
			seen[idx] |= bit
			dirty = append(dirty, idx)
		}
	}
	var out []Trigram
	for _, idx := range dirty {
		for b := seen[idx]; b != 0; b &= b - 1 {
			out = append(out, trigramFromUint(idx*8+uint32(bitIndex(b&-b))))
		}
	}
	return out
}

func lowerASCII(b byte) byte {
	if b >= 'A' && b <= 'Z' {
		return b | 0x20
	}
	return b
}

// trigramCorpus is the repo's own Go source plus inputs that pack many
// trigrams into one bitset byte (the case that used to emit duplicates).
func trigramCorpus(tb testing.TB) [][]byte {
	tb.Helper()
	var docs [][]byte
	_ = filepath.WalkDir("../../..", func(p string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() && (d.Name() == ".git" || d.Name() == ".rnav") {
			return filepath.SkipDir
		}
		if !d.IsDir() && strings.HasSuffix(p, ".go") {
			if b, err := os.ReadFile(p); err == nil {
				docs = append(docs, b)
			}
		}
		return nil
	})
	if len(docs) == 0 {
		tb.Fatal("empty corpus")
	}
	rng := rand.New(rand.NewSource(1))
	random := make([]byte, 64<<10)
	rng.Read(random)
	docs = append(docs,
		[]byte("abaabbabcabdabeabfabgabh ABAABBABC"), // ab? shares a bitset byte
		[]byte("xx"), []byte("xxx"), []byte(strings.Repeat("aaaa", 100)),
		random)
	return docs
}

func TestExtractTrigrams_NoDuplicates(t *testing.T) {
	for i, doc := range trigramCorpus(t) {
		got := ExtractTrigrams(doc)
		want := map[Trigram]bool{}
		for j := 0; j+3 <= len(doc); j++ {
			want[Trigram{lowerASCII(doc[j]), lowerASCII(doc[j+1]), lowerASCII(doc[j+2])}] = true
		}
		seen := map[Trigram]bool{}
		for _, tr := range got {
			if seen[tr] {
				t.Fatalf("doc %d: trigram %q emitted twice", i, tr[:])
			}
			seen[tr] = true
			if !want[tr] {
				t.Fatalf("doc %d: trigram %q not in the input", i, tr[:])
			}
		}
		if len(seen) != len(want) {
			t.Fatalf("doc %d: %d trigrams, want %d", i, len(seen), len(want))
		}
	}
}

// The index built from deduplicated extraction is byte-identical to the one
// built from the old duplicate-emitting extraction.
func TestExtractTrigrams_PostingsUnchanged(t *testing.T) {
	docs := trigramCorpus(t)
	build := func(extract func([]byte) []Trigram) ([]byte, []TrigramEntry, int) {
		m := map[Trigram][]uint32{}
		n := 0
		for id, doc := range docs {
			for _, tr := range extract(doc) {
				m[tr] = append(m[tr], uint32(id))
				n++
			}
		}
		p, e := BuildPostings(m)
		return p, e, n
	}
	gotP, gotE, gotN := build(ExtractTrigrams)
	wantP, wantE, wantN := build(dupExtractTrigrams)
	if !bytes.Equal(gotP, wantP) {
		t.Fatal("postings differ")
	}
	if len(gotE) != len(wantE) {
		t.Fatalf("%d trigram entries, want %d", len(gotE), len(wantE))
	}
	for i := range gotE {
		if gotE[i] != wantE[i] {
			t.Fatalf("entry %d = %+v, want %+v", i, gotE[i], wantE[i])
		}
	}
	t.Logf("emitted %d trigrams (old extraction: %d)", gotN, wantN)
}

func BenchmarkExtractTrigrams(b *testing.B) {
	docs := trigramCorpus(b)
	var size int64
	for _, d := range docs {
		size += int64(len(d))
	}
	b.SetBytes(size)
	b.ReportAllocs()
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		for _, d := range docs {
			ExtractTrigrams(d)
		}
	}
}

// BenchmarkExtractAndInvert is the cold-build core: extract every file's
// trigrams, invert them into the trigram->file map, encode the postings.
func BenchmarkExtractAndInvert(b *testing.B) {
	docs := trigramCorpus(b)
	b.ReportAllocs()
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		m := map[Trigram][]uint32{}
		for id, d := range docs {
			for _, tr := range ExtractTrigrams(d) {
				m[tr] = append(m[tr], uint32(id))
			}
		}
		BuildPostings(m)
	}
}
