package dispatch

import "testing"

import "github.com/jordw/rnav/internal/search"

// The case that drove --word: a struct-member sweep wants '->D' but not
// '->Data', while the leading '-' must not itself demand a boundary.
func TestWordOnly(t *testing.T) {
	cases := []struct {
		pattern string
		text    string
		keep    bool
	}{
		{"->D", "x->D = 1;", true},
		{"->D", "x->Data = 1;", false},
		{"->D", "x->Data; y->D;", true}, // later occurrence rescues the line
		{"takeFlag", "args, ok := takeFlag(args, f)", true},
		{"takeFlag", "args, v := takeFlagValue(args, f)", false},
		{"NB", "#define NB 32", true},
		{"NB", "#define NBANDS 32", false},
		{"NB", "xNB", false},
	}
	for _, c := range cases {
		got := wordOnly([]search.LineMatch{{Path: "f", Line: 1, Text: c.text}}, c.pattern)
		if (len(got) == 1) != c.keep {
			t.Errorf("wordOnly(%q, %q): kept=%v, want %v", c.pattern, c.text, len(got) == 1, c.keep)
		}
	}
}
