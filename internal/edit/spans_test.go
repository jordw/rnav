package edit

import (
	"reflect"
	"strings"
	"testing"
)

func TestChangedLineSpans(t *testing.T) {
	base := "a\nb\nc\nd\ne\nf\ng\n"
	for _, c := range []struct {
		name, after string
		want        []LineSpan
	}{
		{"unchanged", base, nil},
		{"one line", "a\nB\nc\nd\ne\nf\ng\n", []LineSpan{{2, 2}}},
		{"two separate edits", "A\nb\nc\nd\ne\nf\nG\n", []LineSpan{{1, 1}, {7, 7}}},
		{"insert", "a\nb\nx\ny\nc\nd\ne\nf\ng\n", []LineSpan{{3, 4}}},
		{"delete", "a\nb\nd\ne\nf\ng\n", []LineSpan{{3, 3}}},
		{"adjacent merge", "a\nB\nC\nd\ne\nf\ng\n", []LineSpan{{2, 3}}},
		{"append", base + "h\n", []LineSpan{{8, 8}}},
		{"final newline dropped", strings.TrimSuffix(base, "\n"), []LineSpan{{7, 7}}},
	} {
		if got := ChangedLineSpans([]byte(base), []byte(c.after)); !reflect.DeepEqual(got, c.want) {
			t.Errorf("%s: got %v, want %v", c.name, got, c.want)
		}
	}
}

// Repeated lines (the `}` of every Go function) must not smear two edits into
// one span, which is what a greedy alignment does.
func TestChangedLineSpans_RepeatedLines(t *testing.T) {
	var b strings.Builder
	for i := 0; i < 50; i++ {
		b.WriteString("func f() {\n\treturn\n}\n")
	}
	before := b.String()
	lines := strings.SplitAfter(before, "\n")
	lines[1] = "\treturn 1\n"
	lines[148] = "\treturn 2\n"
	after := strings.Join(lines, "")
	want := []LineSpan{{2, 2}, {149, 149}}
	if got := ChangedLineSpans([]byte(before), []byte(after)); !reflect.DeepEqual(got, want) {
		t.Errorf("got %v, want %v", got, want)
	}
}

func TestChangedLineSpans_RewriteFallsBack(t *testing.T) {
	var before, after strings.Builder
	for i := 0; i < maxSpanD+10; i++ {
		before.WriteString("x\n")
		after.WriteString("y\n")
	}
	got := ChangedLineSpans([]byte(before.String()), []byte(after.String()))
	if len(got) != 1 || got[0].Lo != 1 || got[0].Hi != maxSpanD+10 {
		t.Errorf("got %v, want one covering span", got)
	}
}
