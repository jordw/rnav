package edit

import (
	"bytes"
	"strings"
)

// LineSpan is an inclusive, 1-based line range in the new text.
type LineSpan struct{ Lo, Hi int }

// maxSpanD bounds the Myers search in ChangedLineSpans: past this many line
// inserts+deletes the edit is a rewrite, and one covering span says as much.
const maxSpanD = 400

// ChangedLineSpans returns the regions of after that differ from before, as
// line spans in after, in order. A pure deletion is reported as the one line
// where it happened. Unlike a single first-to-last-change span, separate edits
// stay separate — an edit at the top of a file and one at the bottom are two
// spans, not the whole file. Past maxSpanD changed lines it falls back to that
// single covering span.
func ChangedLineSpans(before, after []byte) []LineSpan {
	if bytes.Equal(before, after) {
		return nil
	}
	a, b := splitKeep(before), splitKeep(after)
	p := 0
	for p < len(a) && p < len(b) && bytes.Equal(a[p], b[p]) {
		p++
	}
	s := 0
	for s < len(a)-p && s < len(b)-p && bytes.Equal(a[len(a)-1-s], b[len(b)-1-s]) {
		s++
	}
	A, B := a[p:len(a)-s], b[p:len(b)-s]
	clamp := func(l int) int {
		if l > len(b) {
			l = len(b)
		}
		if l < 1 {
			l = 1
		}
		return l
	}
	matched, ok := myersMatches(A, B)
	if !ok {
		lo := clamp(p + 1)
		hi := len(b) - s
		if hi < lo {
			hi = lo
		}
		return []LineSpan{{lo, hi}}
	}
	// Walk the matched pairs; the gaps between them are the changed regions.
	var spans []LineSpan
	add := func(lo, hi int) {
		lo, hi = clamp(lo), clamp(hi)
		if hi < lo {
			hi = lo
		}
		if n := len(spans); n > 0 && lo <= spans[n-1].Hi+1 {
			if hi > spans[n-1].Hi {
				spans[n-1].Hi = hi
			}
			return
		}
		spans = append(spans, LineSpan{lo, hi})
	}
	x, y := 0, 0
	for _, m := range append(matched, [2]int{len(A), len(B)}) {
		if m[0] > x || m[1] > y {
			if m[1] > y { // lines inserted or changed: B[y:m[1]]
				add(p+y+1, p+m[1])
			} else { // pure deletion before B[y]
				add(p+y+1, p+y+1)
			}
		}
		x, y = m[0]+1, m[1]+1
	}
	return spans
}

// Run is one contiguous change between two versions of a file: the lines
// removed and the lines added in their place, at new-side line At (1-based).
type Run struct {
	At             int
	Removed, Added []string
}

// ChangedRuns is ChangedLineSpans with the content: each changed region's
// removed and added lines, from the same Myers matching (so it lines up where
// a greedy LCS can pair unrelated lines in a large file). ok is false when the
// edit is too large to match; the caller should point at git diff instead.
func ChangedRuns(before, after []byte) (runs []Run, ok bool) {
	if bytes.Equal(before, after) {
		return nil, true
	}
	a, b := splitKeep(before), splitKeep(after)
	p := 0
	for p < len(a) && p < len(b) && bytes.Equal(a[p], b[p]) {
		p++
	}
	s := 0
	for s < len(a)-p && s < len(b)-p && bytes.Equal(a[len(a)-1-s], b[len(b)-1-s]) {
		s++
	}
	A, B := a[p:len(a)-s], b[p:len(b)-s]
	matched, ok := myersMatches(A, B)
	if !ok {
		return nil, false
	}
	text := func(ls [][]byte) []string {
		out := make([]string, len(ls))
		for i, l := range ls {
			out[i] = strings.TrimRight(string(l), "\r\n")
		}
		return out
	}
	x, y := 0, 0
	for _, m := range append(matched, [2]int{len(A), len(B)}) {
		if m[0] > x || m[1] > y {
			runs = append(runs, Run{At: p + y + 1, Removed: text(A[x:m[0]]), Added: text(B[y:m[1]])})
		}
		x, y = m[0]+1, m[1]+1
	}
	return runs, true
}

// splitKeep splits into lines, each keeping its '\n' (a final unterminated
// line is kept too), so a changed line ending is a changed line.
func splitKeep(b []byte) [][]byte {
	var out [][]byte
	for len(b) > 0 {
		i := bytes.IndexByte(b, '\n')
		if i < 0 {
			out = append(out, b)
			break
		}
		out = append(out, b[:i+1])
		b = b[i+1:]
	}
	return out
}

// myersMatches returns the matched (a-index, b-index) line pairs of a shortest
// edit script (Myers 1986), in order; ok is false past maxSpanD edits.
func myersMatches(A, B [][]byte) ([][2]int, bool) {
	n, m := len(A), len(B)
	max := n + m
	if max == 0 {
		return nil, true
	}
	off := max + 1
	v := make([]int, 2*max+3)
	// trace[d] holds v[k] for k in [-d-1, d+1] as it was entering step d.
	var trace [][]int
	for d := 0; d <= max; d++ {
		if d > maxSpanD {
			return nil, false
		}
		trace = append(trace, append([]int(nil), v[off-d-1:off+d+2]...))
		for k := -d; k <= d; k += 2 {
			var x int
			if k == -d || (k != d && v[off+k-1] < v[off+k+1]) {
				x = v[off+k+1]
			} else {
				x = v[off+k-1] + 1
			}
			y := x - k
			for x < n && y < m && bytes.Equal(A[x], B[y]) {
				x++
				y++
			}
			v[off+k] = x
			if x >= n && y >= m {
				return backtrack(A, B, trace, d), true
			}
		}
	}
	return nil, false
}

func backtrack(A, B [][]byte, trace [][]int, D int) [][2]int {
	var rev [][2]int
	x, y := len(A), len(B)
	for d := D; d > 0; d-- {
		tv := trace[d]
		at := func(k int) int { return tv[k+d+1] } // tv covers k in [-d-1, d+1]
		k := x - y
		var prevK int
		if k == -d || (k != d && at(k-1) < at(k+1)) {
			prevK = k + 1
		} else {
			prevK = k - 1
		}
		prevX := at(prevK)
		prevY := prevX - prevK
		for x > prevX && y > prevY {
			x--
			y--
			rev = append(rev, [2]int{x, y})
		}
		x, y = prevX, prevY
	}
	for x > 0 && y > 0 {
		x--
		y--
		rev = append(rev, [2]int{x, y})
	}
	for i, j := 0, len(rev)-1; i < j; i, j = i+1, j-1 {
		rev[i], rev[j] = rev[j], rev[i]
	}
	return rev
}
