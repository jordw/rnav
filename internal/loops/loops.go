// Package loops finds iteration constructs lexically, so a search hit can say
// whether it runs once or once per item — the question an N+1 hunt turns on.
//
// It is deliberately cheap and binding-free, like the rest of rnav: a single
// string/comment-aware pass per file yields the spans of loop bodies, and a
// hit is "in a loop" when its position falls inside one. Ruby and ERB get the
// full treatment (blocks on iterating methods, for/while/until, `loop do`,
// collection renders); brace languages get for/while/do and iterator calls
// (.forEach/.map/...); Python gets for/while by indentation. Everything else
// reports no loops — a missing tag, never a wrong one we could have avoided.
package loops

import (
	"os"
	"path/filepath"
	"sort"
	"strings"
)

// Loop is one iteration construct. The body runs from the opener (the `do` /
// `{` / `(` of an iterator call, or the loop keyword itself, whose condition is
// re-evaluated per iteration) to the closer. Lines and columns are 1-based;
// columns are byte offsets within the line.
type Loop struct {
	Kind    string // ".each", ".find_each", "loop", "for", "while", ".forEach", ...
	Line    int    // the opener's line — `focus` this to see the loop
	Col     int
	EndLine int
	EndCol  int
}

// Contains reports whether the position (line, col) lies inside the loop body.
// col <= 0 means "somewhere on the line": boundary lines then count only for
// a loop that opens and closes on the same line.
func (l Loop) Contains(line, col int) bool {
	if line < l.Line || line > l.EndLine {
		return false
	}
	if col <= 0 {
		if line == l.Line {
			return l.Line == l.EndLine
		}
		return true
	}
	if line == l.Line && col < l.Col {
		return false
	}
	if line == l.EndLine && col > l.EndCol {
		return false
	}
	return true
}

// Info is the per-file analysis.
type Info struct {
	Loops   []Loop       // sorted by opener position
	Renders map[int]bool // lines of a collection render call (Ruby/ERB)
}

// At returns the innermost loop containing any of the given columns on line
// (a nil/empty cols means position unknown), and how many loops contain it.
func (in *Info) At(line int, cols []int) (*Loop, int) {
	if in == nil {
		return nil, 0
	}
	if len(cols) == 0 {
		cols = []int{0}
	}
	var best *Loop
	depth := 0
	for _, c := range cols {
		var b *Loop
		d := 0
		for i := range in.Loops {
			l := &in.Loops[i]
			if l.Line > line {
				break
			}
			if l.Contains(line, c) {
				d++
				b = l // sorted by opener, so the last container is innermost
			}
		}
		if d > depth {
			best, depth = b, d
		}
	}
	return best, depth
}

// Analyze scans one file's source. The language is chosen by extension.
func Analyze(path string, src []byte) *Info {
	var loops []Loop
	var renders map[int]bool
	switch lang(path) {
	case "ruby":
		loops = scanRuby(src)
		renders = rubyRenders(src)
	case "erb":
		code := erbToRuby(src)
		loops = scanRuby(code)
		renders = erbRenders(src)
	case "brace":
		loops = scanBrace(src)
	case "python":
		loops = scanPython(src)
	}
	sort.SliceStable(loops, func(i, j int) bool {
		if loops[i].Line != loops[j].Line {
			return loops[i].Line < loops[j].Line
		}
		return loops[i].Col < loops[j].Col
	})
	return &Info{Loops: loops, Renders: renders}
}

func lang(path string) string {
	base := filepath.Base(path)
	switch {
	case strings.HasSuffix(base, ".erb"):
		return "erb"
	case base == "Rakefile" || base == "Gemfile" || strings.HasSuffix(base, ".gemspec"):
		return "ruby"
	}
	switch filepath.Ext(base) {
	case ".rb", ".rake", ".jbuilder", ".ru":
		return "ruby"
	case ".py":
		return "python"
	case ".go", ".c", ".h", ".cc", ".cpp", ".hpp", ".cxx", ".java", ".cs", ".kt", ".kts",
		".swift", ".rs", ".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".php", ".scala", ".zig", ".dart":
		return "brace"
	}
	return ""
}

// Cache analyzes each file at most once per run, and only on demand.
type Cache struct {
	files map[string]*Info
}

func NewCache() *Cache { return &Cache{files: map[string]*Info{}} }

// Get returns the analysis of path (nil when unreadable or unsupported).
func (c *Cache) Get(path string) *Info {
	if in, ok := c.files[path]; ok {
		return in
	}
	var in *Info
	if lang(path) != "" {
		if src, err := os.ReadFile(path); err == nil {
			in = Analyze(path, src)
		}
	}
	c.files[path] = in
	return in
}

// lineTable maps byte offsets to 1-based (line, col).
type lineTable []int

func newLineTable(src []byte) lineTable {
	t := lineTable{0}
	for i, b := range src {
		if b == '\n' {
			t = append(t, i+1)
		}
	}
	return t
}

func (t lineTable) pos(off int) (int, int) {
	i := sort.Search(len(t), func(i int) bool { return t[i] > off }) - 1
	if i < 0 {
		i = 0
	}
	return i + 1, off - t[i] + 1
}
