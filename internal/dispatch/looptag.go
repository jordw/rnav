package dispatch

import (
	"fmt"
	"regexp"

	"github.com/jordw/rnav/internal/loops"
)

// loopTagger answers "does this hit run once, or once per item?" for files and
// refs — the question an N+1 hunt turns on. Each hit file is analyzed at most
// once per run, and only files that have hits are read.
type loopTagger struct {
	cache *loops.Cache
}

func newLoopTagger() *loopTagger {
	return &loopTagger{cache: loops.NewCache()}
}

// loopHit is the loop context of one hit.
type loopHit struct {
	Kind  string `json:"kind,omitempty"`  // innermost loop: ".each", "for", ...
	Line  int    `json:"line,omitempty"`  // its opener line (focus it)
	Depth int    `json:"depth,omitempty"` // loops enclosing the hit
}

func (h *loopHit) any() bool {
	return h != nil && h.Depth > 0
}

// tag is the address-column annotation: " [in loop: .each L42]", "" if none.
func (h *loopHit) tag() string {
	if !h.any() {
		return ""
	}
	s := fmt.Sprintf("in loop: %s L%d", h.Kind, h.Line)
	if h.Depth > 1 {
		s += fmt.Sprintf(", %d deep", h.Depth)
	}
	return " [" + s + "]"
}

// at returns the loop context of a hit at line with the given match columns
// (nil/empty cols: position on the line unknown). nil when there is none.
func (t *loopTagger) at(file string, line int, cols []int) *loopHit {
	in := t.cache.Get(file)
	if in == nil {
		return nil
	}
	l, d := in.At(line, cols)
	if l == nil {
		return nil
	}
	return &loopHit{Kind: l.Kind, Line: l.Line, Depth: d}
}

// matchColumns returns the 1-based byte columns where any pattern matches
// text — the positions `files` reports a line for — so a hit on a loop's
// header line can be told apart from its receiver (`@photos.each do`).
func matchColumns(patterns []string, regex, word bool) func(text string) []int {
	var res []*regexp.Regexp
	for _, p := range patterns {
		expr := p
		if !regex {
			expr = regexp.QuoteMeta(p)
		}
		if word {
			expr = `\b(?:` + expr + `)\b`
		}
		if re, err := regexp.Compile(expr); err == nil {
			res = append(res, re)
		}
	}
	return func(text string) []int {
		var cols []int
		for _, re := range res {
			for _, m := range re.FindAllStringIndex(text, -1) {
				cols = append(cols, m[0]+1)
			}
		}
		return cols
	}
}
