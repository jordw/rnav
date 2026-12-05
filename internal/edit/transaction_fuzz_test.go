package edit

import (
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

type fuzzHunk struct {
	start, end int
	repl       string
	order      int // Add order
}

// fuzzHunks decodes plan into up to 16 hunks over a file of n bytes: four
// plan bytes per hunk (start, length, replacement, kind).
func fuzzHunks(plan []byte, n int) []fuzzHunk {
	pieces := []string{"", "x", "YY", "\n", "z\n", "\r\n", "q\r\nr", "é"}
	var hs []fuzzHunk
	for i := 0; i+4 <= len(plan) && len(hs) < 16; i += 4 {
		start := int(plan[i]) % (n + 1)
		length := int(plan[i+1]) % (n - start + 1)
		if plan[i+3]%3 == 0 {
			length = 0 // plenty of pure insertions, to meet at one offset
		}
		repl := pieces[plan[i+2]%8] + pieces[(plan[i+2]>>3)%8]
		hs = append(hs, fuzzHunk{start, start + length, repl, len(hs)})
	}
	return hs
}

// overlaps is the transaction's contract: two spans conflict when they share
// a byte, when an insertion falls strictly inside a span, or when one starts
// where a non-empty one starts. An insertion at a span's end, adjacent spans
// and several insertions at one offset are fine.
func overlaps(a, b fuzzHunk) bool {
	if a.start < b.end && b.start < a.end {
		return true
	}
	return a.start == b.start && (a.end > a.start || b.end > b.start)
}

// spliceModel applies non-overlapping hunks to data front to back, the
// insertions at one offset in Add order, each replacement taking eol.
func spliceModel(data []byte, hs []fuzzHunk, eol string) string {
	sorted := append([]fuzzHunk(nil), hs...)
	sort.SliceStable(sorted, func(i, j int) bool {
		if sorted[i].start != sorted[j].start {
			return sorted[i].start < sorted[j].start
		}
		if (sorted[i].end > sorted[i].start) != (sorted[j].end > sorted[j].start) {
			return sorted[i].end == sorted[i].start // the insertion goes before a span starting there
		}
		return sorted[i].order < sorted[j].order
	})
	var b strings.Builder
	at := 0
	for _, h := range sorted {
		b.Write(data[at:h.start])
		b.WriteString(WithLineEnding(h.repl, eol))
		at = h.end
	}
	b.Write(data[at:])
	return b.String()
}

// FuzzTransactionSplice: random hunks on one file. Non-overlapping ones must
// produce exactly the front-to-back splice (and the same as committing them
// one at a time, last first, when no line ending is involved); an overlapping
// set must be refused with the file untouched.
//
//	go test ./internal/edit -run=x -fuzz=FuzzTransactionSplice
func FuzzTransactionSplice(f *testing.F) {
	f.Add([]byte("aaa bbb ccc"), []byte{0, 3, 1, 1, 8, 3, 2, 1})
	f.Add([]byte("abcdefghij"), []byte{3, 0, 1, 0, 3, 0, 2, 0, 3, 0, 3, 0})   // three inserts at one offset
	f.Add([]byte("abcdefghij"), []byte{0, 4, 1, 1, 2, 4, 2, 1})               // crossing
	f.Add([]byte("abcdefghij"), []byte{2, 2, 1, 1, 2, 0, 2, 0})               // insert at a span's start
	f.Add([]byte("one\r\ntwo\r\nthree\r\n"), []byte{5, 3, 4, 1, 0, 0, 3, 0})  // CRLF file
	f.Add([]byte("one\ntwo\n"), []byte{4, 4, 5, 1, 8, 0, 4, 0})               // at EOF
	f.Add([]byte(""), []byte{0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0}) // empty file
	f.Fuzz(func(t *testing.T, data, plan []byte) {
		if len(data) > 2048 {
			data = data[:2048]
		}
		hs := fuzzHunks(plan, len(data))
		if len(hs) == 0 {
			return
		}
		conflict := false
		for i := range hs {
			for j := i + 1; j < len(hs); j++ {
				conflict = conflict || overlaps(hs[i], hs[j])
			}
		}
		dir := t.TempDir()
		path := filepath.Join(dir, "f.txt")
		if err := os.WriteFile(path, data, 0o644); err != nil {
			t.Fatal(err)
		}
		tx := NewTransaction()
		for _, h := range hs {
			tx.Add(path, uint32(h.start), uint32(h.end), h.repl, HashBytes(data))
		}
		err := tx.Commit()
		got, rerr := os.ReadFile(path)
		if rerr != nil {
			t.Fatal(rerr)
		}
		if conflict {
			if err == nil || !strings.Contains(err.Error(), "overlapping") {
				t.Fatalf("overlapping hunks %+v: err = %v, want a refusal", hs, err)
			}
			if string(got) != string(data) {
				t.Fatalf("refused commit changed the file: %q -> %q", data, got)
			}
			return
		}
		if err != nil {
			t.Fatalf("hunks %+v on %q: %v", hs, data, err)
		}
		if want := spliceModel(data, hs, LineEnding(data)); string(got) != want {
			t.Fatalf("hunks %+v on %q:\n got %q\nwant %q", hs, data, got, want)
		}
		if entries, _ := os.ReadDir(dir); len(entries) != 1 {
			t.Fatalf("leftover files after commit: %v", entries)
		}

		// One at a time, last first (ties: the later-added insertion first, so
		// each lands before the ones after it). Line endings are re-detected per
		// commit, so only compare when no hunk carries a line break.
		for _, h := range hs {
			if strings.ContainsAny(h.repl, "\r\n") {
				return
			}
		}
		seq := filepath.Join(dir, "seq.txt")
		if err := os.WriteFile(seq, data, 0o644); err != nil {
			t.Fatal(err)
		}
		order := append([]fuzzHunk(nil), hs...)
		sort.SliceStable(order, func(i, j int) bool {
			if order[i].start != order[j].start {
				return order[i].start > order[j].start
			}
			if (order[i].end > order[i].start) != (order[j].end > order[j].start) {
				return order[i].end > order[i].start // the span first, then the insertion before it
			}
			return order[i].order > order[j].order
		})
		for _, h := range order {
			one := NewTransaction()
			one.Add(seq, uint32(h.start), uint32(h.end), h.repl, "")
			if err := one.Commit(); err != nil {
				t.Fatalf("single hunk %+v: %v", h, err)
			}
		}
		if seqGot, _ := os.ReadFile(seq); string(seqGot) != string(got) {
			t.Fatalf("hunks %+v on %q: one transaction %q, one at a time %q", hs, data, got, seqGot)
		}
	})
}
