package plan

import (
	"fmt"
	"sort"

	"github.com/jordw/rnav/internal/edit"
	"github.com/jordw/rnav/internal/lexkit"
	"github.com/jordw/rnav/internal/refs"
)

// maxStatementLines caps downward statement extension in DropMatch. A match
// whose brackets don't balance within this many lines falls back to a
// single-line hunk — the ballot still shows it, and --verify is the backstop
// if that single line was a fragment.
const maxStatementLines = 120

// DropMatch compiles a voted deletion sweep: every occurrence of match (a
// literal substring, like replace's --old — not word-bounded) becomes a
// candidate Hunk deleting the enclosing line, extended downward to the end of
// its statement or block when the line leaves brackets open (a call spanning
// lines, a def whose body the deletion must take along). The ballot contract
// is rename's (docs/history.md §4A.2): classification ranks — code first,
// comment/string occurrences to the votable tail — and never filters.
// Overlapping candidate regions merge into one hunk: one bit cannot delete
// half a region, so the region is the unit of the vote.
func DropMatch(root, match, scope string) (*Plan, error) {
	if match == "" {
		return nil, fmt.Errorf("drop: --match must be non-empty")
	}
	occ, err := refs.FindSubstring(root, match)
	if err != nil {
		return nil, err
	}
	type span struct {
		start, end int // byte span covering whole lines
		lo, hi     int // inclusive line range, for rendering
		class      string
		text       string // the matched line, for the ballot
	}
	byFile := map[string][]span{}
	contents := map[string][]byte{}
	for _, o := range occ {
		if !inScope(o.File, root, scope) {
			continue
		}
		data, ok := contents[o.File]
		if !ok {
			d, rerr := readSource(o.File)
			if rerr != nil {
				continue
			}
			data, contents[o.File] = d, d
		}
		hi := extendStatement(data, o.Line)
		start, end, ok := rangeSpan(data, o.Line, hi)
		if !ok || !holdsAt(data, o.Byte, match) {
			continue // the occurrence came from an older reading of the file
		}
		byFile[o.File] = append(byFile[o.File], span{start, end, o.Line, hi, classLabel(o.Class), o.Text})
	}

	paths := make([]string, 0, len(byFile))
	for p := range byFile {
		paths = append(paths, p)
	}
	sort.Strings(paths)

	var hunks []Hunk
	for _, path := range paths {
		spans := byFile[path]
		sort.Slice(spans, func(i, j int) bool { return spans[i].start < spans[j].start })
		// Merge overlapping regions (two matches in one statement, two matches
		// on one line): keep the first line's text, widen the span, and let the
		// best class win so a merged code+comment region still ranks as code.
		merged := []span{spans[0]}
		for _, sp := range spans[1:] {
			last := &merged[len(merged)-1]
			if sp.start < last.end {
				if sp.end > last.end {
					last.end, last.hi = sp.end, sp.hi
				}
				if classRank(sp.class) < classRank(last.class) {
					last.class = sp.class
				}
				continue
			}
			merged = append(merged, sp)
		}
		fh := edit.HashBytes(contents[path]) // the bytes the spans were taken from
		for _, sp := range merged {
			text := sp.text
			if sp.hi > sp.lo {
				text = fmt.Sprintf("%s … (+%d lines)", sp.text, sp.hi-sp.lo)
			}
			hunks = append(hunks, Hunk{
				File:     path,
				Offset:   sp.start,
				Len:      sp.end - sp.start,
				Repl:     "",
				FileHash: fh,
				Line:     sp.lo,
				Text:     text,
				Class:    sp.class,
				CloseGap: true,
			})
		}
	}
	sortHunksCodeFirst(hunks)
	for i := range hunks {
		hunks[i].ID = i
	}
	return &Plan{Intent: fmt.Sprintf("drop match %q", match), Hunks: hunks, Total: len(hunks)}, nil
}

// extendStatement returns the last line (>= lo) of the statement opening on
// line lo: scanning downward from the start of line lo with string/comment
// awareness, it stops at the first top-level newline (or EOF) where every
// bracket opened since the scan began is closed again. A line that is already
// balanced — including one that only *closes* brackets opened earlier — stays
// a single line. Falls back to lo when balance is never reached within
// maxStatementLines (or by EOF), so a pathological match degrades to a
// visible single-line hunk rather than a runaway region.
func extendStatement(data []byte, lo int) int {
	start, _, ok := rangeSpan(data, lo, lo)
	if !ok {
		return lo
	}
	s := lexkit.New(data[start:])
	depth, topNewlines := 0, 0
	for !s.EOF() {
		if lexkit.CFamilyStrings(&s) {
			continue
		}
		switch s.Peek() {
		case '(', '[', '{':
			depth++
		case ')', ']', '}':
			depth--
		case '\n':
			if depth <= 0 {
				return lineAt(data, start+s.Pos)
			}
			topNewlines++
			if topNewlines >= maxStatementLines {
				return lo
			}
		}
		s.Next()
	}
	if depth <= 0 {
		return lineCount(data)
	}
	return lo
}
