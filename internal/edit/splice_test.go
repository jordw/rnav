package edit

import (
	"bytes"
	"fmt"
	"math/rand"
	"slices"
	"sort"
	"strings"
	"testing"
)

// spliceLegacy is the in-memory loop Transaction.Commit ran before the
// generated splice (spliceFile) replaced it, kept to check the two against
// each other and to benchmark them. It is the loop's last form, the
// semantics the Lean model (spliceRef) fixes: the edits are reversed and then
// stable-sorted by descending start, so edits at one offset land in the
// order they were added (sort.Slice is stable only up to 12 edits, so it once
// made that order arbitrary); a whole-line deletion consumes the blank lines
// after it, "\n" or "\r\n", but only up to the next edit's start.
func spliceLegacy(file string, data []byte, edits []pendingEdit) ([]byte, error) {
	edits = append([]pendingEdit(nil), edits...)
	slices.Reverse(edits)
	sort.SliceStable(edits, func(i, j int) bool {
		return edits[i].StartByte > edits[j].StartByte
	})
	for i, e := range edits {
		if int(e.StartByte) > len(data) || int(e.EndByte) > len(data) || e.StartByte > e.EndByte {
			return nil, fmt.Errorf("transaction: span [%d:%d] out of range for %s (len %d)", e.StartByte, e.EndByte, file, len(data))
		}
		if i == 0 {
			continue
		}
		next := edits[i-1]
		if e.EndByte > next.StartByte ||
			(e.StartByte == next.StartByte && (e.EndByte > e.StartByte || next.EndByte > next.StartByte)) {
			return nil, fmt.Errorf("transaction: overlapping edits in %s: [%d:%d] and [%d:%d]; nothing written",
				file, e.StartByte, e.EndByte, next.StartByte, next.EndByte)
		}
	}
	data = append([]byte(nil), data...)
	for i, e := range edits {
		sb, eb := e.StartByte, e.EndByte
		// The gap stops at the next edit's start: past it the bytes are that
		// edit's (already spliced) text, and a blank line inserted there must
		// survive.
		limit := len(data)
		if i > 0 {
			limit = int(edits[i-1].StartByte)
		}
		wholeLines := (sb == 0 || data[sb-1] == '\n') && eb > sb && data[eb-1] == '\n'
		if e.CloseGap && e.Replacement == "" && wholeLines {
			for {
				if int(eb) < limit && data[eb] == '\n' {
					eb++
				} else if int(eb)+1 < limit && data[eb] == '\r' && data[eb+1] == '\n' {
					eb += 2 // a blank CRLF line
				} else {
					break
				}
			}
		}
		data = append(data[:sb], append([]byte(e.Replacement), data[eb:]...)...)
	}
	return data, nil
}

// randomCase builds newline-heavy contents, LF and CRLF, and edits that hit
// the corners: whole-line and mid-line deletions, gap closing up to a
// neighbour (blank lines, or a "\r" and its "\n", on either side of its
// start), insertions at one offset, overlaps and spans out of range.
func randomCase(r *rand.Rand) ([]byte, []pendingEdit) {
	alpha := []byte("ab\n\n\n")
	if r.Intn(2) == 0 {
		alpha = []byte("a\r\n\n\r\n\r")
	}
	data := make([]byte, r.Intn(40))
	for i := range data {
		data[i] = alpha[r.Intn(len(alpha))]
	}
	n := r.Intn(8)
	if r.Intn(10) == 0 {
		n = 13 + r.Intn(10) // past sort.Slice's insertion-sort cutoff
	}
	edits := make([]pendingEdit, n)
	for i := range edits {
		a := r.Intn(len(data) + 2)
		if i > 0 && r.Intn(3) == 0 {
			// just after the one before, inside the blank lines after it
			a = int(edits[i-1].EndByte)
			for k := r.Intn(4); k > 0 && a < len(data) && (data[a] == '\n' || data[a] == '\r'); k-- {
				a++
			}
		}
		b := a + r.Intn(6)
		lineDrop := false
		if r.Intn(3) == 0 {
			b = a
		} else if r.Intn(3) == 0 && a <= len(data) {
			lineDrop = r.Intn(4) != 0
			// whole lines: from a line start through a newline
			for a > 0 && data[a-1] != '\n' {
				a--
			}
			b = a + 1 + r.Intn(4)
			for b < len(data) && data[b-1] != '\n' {
				b++
			}
		}
		repl := []string{"", "", "", "x", "\n", "\n\ny", "z\n", "\r", "\r\n", "\n\r", "\r\n\r", "y\r", "\r\n\r\ny"}[r.Intn(13)]
		edits[i] = pendingEdit{StartByte: uint32(a), EndByte: uint32(b), Replacement: repl, CloseGap: r.Intn(2) == 0}
		if lineDrop { // what AddDelete queues
			edits[i].Replacement, edits[i].CloseGap = "", true
		}
	}
	return data, edits
}

// TestSplice_MatchesLegacyLoop checks the generated splice against the Go
// loop on random inputs: the same bytes, or the same error.
func TestSplice_MatchesLegacyLoop(t *testing.T) {
	r := rand.New(rand.NewSource(1))
	ok, refused, stopped, ordered := 0, 0, 0, 0
	for i := 0; i < 200000; i++ {
		data, edits := randomCase(r)
		want, werr := spliceLegacy("f", data, edits)
		got, gerr := spliceFile("f", append([]byte(nil), data...), append([]pendingEdit(nil), edits...))
		if fmt.Sprint(werr) != fmt.Sprint(gerr) || !bytes.Equal(want, got) {
			t.Fatalf("data %q edits %+v:\n legacy %q, %v\n splice %q, %v", data, edits, want, werr, got, gerr)
		}
		if werr == nil {
			ok++
			s, o := corners(data, edits)
			stopped += s
			ordered += o
		} else {
			refused++
		}
	}
	if ok < 20000 || refused < 20000 {
		t.Fatalf("unbalanced cases: %d applied, %d refused", ok, refused)
	}
	if stopped < 2000 || ordered < 2000 {
		t.Fatalf("too few corners: %d gaps stopped by the next edit, %d with insertions at one offset", stopped, ordered)
	}
}

// corners says whether an applied case hits the two rules the loop's last
// form fixed: a closing deletion whose blank lines run into the next edit's
// start (the gap must stop there), and two different insertions at one
// offset (they must land in the order added).
func corners(data []byte, edits []pendingEdit) (stopped, ordered int) {
	for i, e := range edits {
		for j, f := range edits {
			if i == j {
				continue
			}
			if e.StartByte == f.StartByte && i < j && e.Replacement != f.Replacement {
				ordered = 1
			}
			sb, eb := int(e.StartByte), int(e.EndByte)
			if e.CloseGap && e.Replacement == "" && eb > sb && (sb == 0 || data[sb-1] == '\n') && data[eb-1] == '\n' &&
				int(f.StartByte) >= eb && int(f.StartByte) < len(data) && data[f.StartByte] == '\n' &&
				!bytes.ContainsFunc(data[eb:f.StartByte], func(r rune) bool { return r != '\n' && r != '\r' }) {
				stopped = 1
			}
		}
	}
	return stopped, ordered
}

// benchCase is a large file (n lines) with one edit on every step-th line:
// renames, whole-line drops and insertions.
func benchCase(lines, step int) ([]byte, []pendingEdit) {
	var b strings.Builder
	for i := 0; i < lines; i++ {
		fmt.Fprintf(&b, "\tfoo := computeSomething(%d, bar) // line %d\n", i, i)
	}
	data := []byte(b.String())
	var edits []pendingEdit
	off := 0
	for i := 0; i < lines; i++ {
		lineLen := bytes.IndexByte(data[off:], '\n') + 1
		if i%step == 0 {
			switch (i / step) % 3 {
			case 0: // rename foo -> fooBar
				edits = append(edits, pendingEdit{StartByte: uint32(off + 1), EndByte: uint32(off + 4), Replacement: "fooBar"})
			case 1: // drop the line
				edits = append(edits, pendingEdit{StartByte: uint32(off), EndByte: uint32(off + lineLen), CloseGap: true})
			case 2: // insert a line before it
				edits = append(edits, pendingEdit{StartByte: uint32(off), EndByte: uint32(off), Replacement: "\t// inserted\n"})
			}
		}
		off += lineLen
	}
	return data, edits
}

func benchSplice(b *testing.B, f func(string, []byte, []pendingEdit) ([]byte, error), lines, step int) {
	data, edits := benchCase(lines, step)
	b.SetBytes(int64(len(data)))
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		if _, err := f("f", append([]byte(nil), data...), append([]pendingEdit(nil), edits...)); err != nil {
			b.Fatal(err)
		}
	}
}

// BenchmarkSplice compares the old loop with the generated splice on a
// 100,000-line file (~5 MB): 10, 1,000 and 10,000 hunks. The old loop copies the rest of the file
// for every hunk (quadratic); the generated splice makes one pass.
func BenchmarkSplice(b *testing.B) {
	for _, c := range []struct {
		name string
		step int
	}{{"hunks=10", 10000}, {"hunks=1000", 100}, {"hunks=10000", 10}} {
		b.Run("legacy/"+c.name, func(b *testing.B) { benchSplice(b, spliceLegacy, 100000, c.step) })
		b.Run("generated/"+c.name, func(b *testing.B) { benchSplice(b, spliceFile, 100000, c.step) })
	}
}
