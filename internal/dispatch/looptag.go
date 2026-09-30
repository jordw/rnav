package dispatch

import (
	"fmt"
	"os"
	"regexp"
	"strings"

	"github.com/jordw/rnav/internal/loops"
	"github.com/jordw/rnav/internal/search"
)

// loopTagger answers "does this hit run once, or once per item?" for files and
// refs — the question an N+1 hunt turns on. Each hit file is analyzed at most
// once per run, and only files that have hits are read. The collection-partial
// index (which partials some view renders with collection:) is built lazily,
// only when a hit lands in a partial.
type loopTagger struct {
	root, rnavDir string
	cache         *loops.Cache
	partials      map[string]bool // partial keys rendered per element; nil until built
}

func newLoopTagger(root, rnavDir string) *loopTagger {
	return &loopTagger{root: root, rnavDir: rnavDir, cache: loops.NewCache()}
}

// loopHit is the loop context of one hit.
type loopHit struct {
	Kind              string `json:"kind,omitempty"`  // innermost loop: ".each", "for", ...
	Line              int    `json:"line,omitempty"`  // its opener line (focus it)
	Depth             int    `json:"depth,omitempty"` // loops enclosing the hit
	CollectionRender  bool   `json:"collection_render,omitempty"`
	CollectionPartial bool   `json:"collection_partial,omitempty"`
}

func (h *loopHit) any() bool {
	return h != nil && (h.Depth > 0 || h.CollectionRender || h.CollectionPartial)
}

// tag is the address-column annotation: " [in loop: .each L42]", "" if none.
func (h *loopHit) tag() string {
	if !h.any() {
		return ""
	}
	var parts []string
	if h.Depth > 0 {
		s := fmt.Sprintf("in loop: %s L%d", h.Kind, h.Line)
		if h.Depth > 1 {
			s += fmt.Sprintf(", %d deep", h.Depth)
		}
		parts = append(parts, s)
	}
	if h.CollectionRender {
		parts = append(parts, "collection render")
	}
	if h.CollectionPartial {
		parts = append(parts, "in collection partial")
	}
	return " [" + strings.Join(parts, "; ") + "]"
}

// at returns the loop context of a hit at line with the given match columns
// (nil/empty cols: position on the line unknown). nil when there is none.
func (t *loopTagger) at(file string, line int, cols []int) *loopHit {
	var h loopHit
	if in := t.cache.Get(file); in != nil {
		if l, d := in.At(line, cols); l != nil {
			h.Kind, h.Line, h.Depth = l.Kind, l.Line, d
		}
		h.CollectionRender = in.Renders[line]
	}
	if key := loops.PartialKey(file); key != "" && where(file) == "view" {
		h.CollectionPartial = t.collectionPartials()[key]
	}
	if !h.any() {
		return nil
	}
	return &h
}

// collectionPartials finds every partial some Ruby/ERB file renders per
// element (`render partial: 'x', collection: …`, `render @photos`), keyed
// like loops.PartialKey. One indexed fulltext pass over "render".
func (t *loopTagger) collectionPartials() map[string]bool {
	if t.partials != nil {
		return t.partials
	}
	t.partials = map[string]bool{}
	hits, err := search.Fulltext(t.root, t.rnavDir, "render")
	if err != nil {
		return t.partials
	}
	fileLines := map[string][]string{}
	for _, h := range hits {
		if !rubyish(h.Path) {
			continue
		}
		stmt := h.Text
		if t := strings.TrimRight(stmt, " \t\r"); strings.HasSuffix(t, ",") || strings.HasSuffix(t, "(") {
			ls, ok := fileLines[h.Path]
			if !ok {
				data, _ := os.ReadFile(h.Path)
				ls = strings.Split(string(data), "\n")
				fileLines[h.Path] = ls
			}
			if h.Line-1 < len(ls) {
				stmt = loops.RenderStatement(ls, h.Line-1)
			}
		}
		for _, k := range loops.CollectionTargets(h.Path, stmt) {
			t.partials[k] = true
		}
	}
	return t.partials
}

func rubyish(path string) bool {
	return strings.HasSuffix(path, ".rb") || strings.HasSuffix(path, ".erb") ||
		strings.HasSuffix(path, ".haml") || strings.HasSuffix(path, ".slim")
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
