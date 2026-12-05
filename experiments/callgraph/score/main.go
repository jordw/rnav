// score measures how well a purely lexical call graph — callee name looked up
// in rnav's symbol index, candidates ranked by locality — finds the function a
// call really reaches.
//
//	score truth <repo> <truth.jsonl>   Go: grade against ../gotruth's answer key
//	score proxy <repo> [n]             any language: how many definitions each
//	                                   call-shaped name in n sampled bodies has
package main

import (
	"bufio"
	"context"
	"encoding/json"
	"fmt"
	"math/rand"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"sort"
	"strings"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

func main() {
	if len(os.Args) < 3 {
		fmt.Fprintln(os.Stderr, "usage: score truth <repo> <truth.jsonl> | score proxy <repo> [n]")
		os.Exit(2)
	}
	root, _ := filepath.Abs(os.Args[2])
	od := ondemand.NewOnDemand(root)
	defer od.Close()
	syms, err := od.AllSymbols(context.Background())
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	idx := map[string][]ondemand.SymbolInfo{}
	for i := range syms {
		if r, err := filepath.Rel(root, syms[i].File); err == nil && filepath.IsAbs(syms[i].File) {
			syms[i].File = r
		}
	}
	for _, s := range syms {
		if callable(s.Type) {
			idx[s.Name] = append(idx[s.Name], s)
		}
	}
	g := &graph{root: root, od: od, idx: idx, src: map[string]string{}, recvs: map[string]map[uint32]string{}}
	switch os.Args[1] {
	case "truth":
		g.truth(os.Args[3])
	case "proxy":
		n := 300
		if len(os.Args) > 3 {
			fmt.Sscan(os.Args[3], &n)
		}
		g.proxy(syms, n)
	}
}

func callable(t string) bool {
	switch t {
	case "function", "method", "constructor", "func", "fn", "macro":
		return true
	}
	return false
}

type graph struct {
	root  string
	od    *ondemand.OnDemand
	recvs map[string]map[uint32]string // file → start line → receiver (the index drops them)
	idx   map[string][]ondemand.SymbolInfo
	src   map[string]string
}

func (g *graph) receiver(s ondemand.SymbolInfo) string {
	if s.Receiver != "" || s.Type != "method" {
		return s.Receiver
	}
	m, ok := g.recvs[s.File]
	if !ok {
		m = map[uint32]string{}
		fs, _ := g.od.GetSymbolsByFile(context.Background(), s.File)
		for _, x := range fs {
			m[x.StartLine] = x.Receiver
		}
		g.recvs[s.File] = m
	}
	return m[s.StartLine]
}

func (g *graph) file(rel string) string {
	if s, ok := g.src[rel]; ok {
		return s
	}
	b, _ := os.ReadFile(filepath.Join(g.root, rel))
	g.src[rel] = string(b)
	return g.src[rel]
}

// rank orders a name's definitions closest-first, as a callees view would:
// same file, then a package qualifier naming the definition's directory, then
// the same directory, then directories the caller's file names in an import,
// then the rest by shared path prefix.
//
// variant 1 adds the package filter: a qualifier that names an import keeps
// only definitions in that import's directory (none, for a package outside the
// repo). variant 2 also puts first the definitions whose receiver is the type
// the qualifier was declared with nearby ("f *FileStore", "x := &Foo{").
func (g *graph) rank(cands []ondemand.SymbolInfo, caller string, line int, qual string, variant int) []ondemand.SymbolInfo {
	dir := path.Dir(caller)
	q := qual
	if i := strings.LastIndexAny(q, ".>:"); i >= 0 {
		q = q[i+1:]
	}
	text := g.file(caller)
	if variant >= 1 && qual != "" && !strings.ContainsAny(qual, ".()[]") {
		if ip, ok := imports(text)[qual]; ok {
			tail := pathTail(ip)
			var kept []ondemand.SymbolInfo
			for _, s := range cands {
				if s.Type != "method" && strings.HasSuffix(path.Dir(s.File), tail) {
					kept = append(kept, s)
				}
			}
			cands = kept
		}
	}
	var recv map[string]bool
	if variant >= 2 && q != "" {
		recv = declaredTypes(text, line, q)
	}
	tier := func(s ondemand.SymbolInfo) int {
		d := path.Dir(s.File)
		switch {
		case recv != nil && recv[strings.ToLower(g.receiver(s))]:
			return -1
		case s.File == caller:
			return 0
		case q != "" && q == path.Base(d):
			return 1
		case d == dir:
			return 2
		case imported(text, d):
			return 3
		}
		return 4
	}
	type keyed struct {
		s          ondemand.SymbolInfo
		tier, pref int
	}
	ks := make([]keyed, len(cands))
	for i, s := range cands {
		ks[i] = keyed{s, tier(s), sharedPrefix(dir, path.Dir(s.File))}
	}
	sort.SliceStable(ks, func(i, j int) bool {
		if ks[i].tier != ks[j].tier {
			return ks[i].tier < ks[j].tier
		}
		if ks[i].pref != ks[j].pref {
			return ks[i].pref > ks[j].pref
		}
		return len(ks[i].s.File) < len(ks[j].s.File)
	})
	out := make([]ondemand.SymbolInfo, len(ks))
	for i, k := range ks {
		out[i] = k.s
	}
	return out
}

func pathTail(p string) string {
	segs := strings.Split(p, "/")
	if len(segs) > 2 {
		segs = segs[len(segs)-2:]
	}
	return strings.Join(segs, "/")
}

var importRe = regexp.MustCompile(`(?m)^\s*(?:import\s+)?(?:([A-Za-z_]\w*)\s+)?"([^"\s]+)"\s*$`)

// imports maps each name a Go file imports under to its import path.
func imports(text string) map[string]string {
	m := map[string]string{}
	for _, sm := range importRe.FindAllStringSubmatch(text, -1) {
		name := sm[1]
		if name == "" {
			name = path.Base(sm[2])
			if v := strings.TrimPrefix(name, "v"); v != name && v != "" && strings.Trim(v, "0123456789") == "" {
				// "k8s.io/foo/v2" imports as foo
				name = path.Base(path.Dir(sm[2]))
			}
		}
		m[name] = sm[2]
	}
	return m
}

var reCache = map[string]*regexp.Regexp{}

// declaredTypes finds, in the 300 lines before line, the types variable q was
// declared with: "q *pkg.T", "q T", "q := &T{", "q := NewT(", "T q" — lower-cased.
func declaredTypes(text string, line int, q string) map[string]bool {
	end, n := 0, 0
	for end < len(text) && n < line {
		if text[end] == '\n' {
			n++
		}
		end++
	}
	start, n := end, 0
	for start > 0 && n < 300 {
		start--
		if text[start] == '\n' {
			n++
		}
	}
	re := reCache[q]
	if re == nil {
		qq := regexp.QuoteMeta(q)
		re = regexp.MustCompile(`\b` + qq + `\s*(?::=|=|:|,[^)\n]*?)?\s*[&*]?(?:\[\])?(?:\w+\.)*(\w+)|\b(\w+)(?:<[^>\n]*>)?\s+` + qq + `\b`)
		reCache[q] = re
	}
	m := map[string]bool{}
	for _, sm := range re.FindAllStringSubmatch(text[start:end], -1) {
		for _, t := range sm[1:] {
			if t == "" {
				continue
			}
			t = strings.ToLower(t)
			m[t] = true
			m[strings.TrimPrefix(t, "new")] = true
		}
	}
	delete(m, "")
	return m
}

// imported: the caller's text mentions the definition directory's last two
// segments the way an import would ("core/v1", "core.v1").
func imported(text, dir string) bool {
	segs := strings.Split(dir, "/")
	if len(segs) < 2 {
		return false
	}
	tail := segs[len(segs)-2:]
	return strings.Contains(text, strings.Join(tail, "/")+`"`) || strings.Contains(text, strings.Join(tail, "."))
}

func sharedPrefix(a, b string) int {
	as, bs := strings.Split(a, "/"), strings.Split(b, "/")
	n := 0
	for n < len(as) && n < len(bs) && as[n] == bs[n] {
		n++
	}
	return n
}

type call struct {
	File    string `json:"file"`
	Line    int    `json:"line"`
	Name    string `json:"name"`
	Kind    string `json:"kind"`
	Qual    string `json:"qual"`
	DefFile string `json:"def_file"`
	DefLine int    `json:"def_line"`
}

func bucket(n int) string {
	switch {
	case n == 0:
		return "0"
	case n == 1:
		return "1"
	case n <= 3:
		return "2-3"
	case n <= 10:
		return "4-10"
	}
	return "11+"
}

var buckets = []string{"0", "1", "2-3", "4-10", "11+"}

type tally map[string]int

func pct(a, b int) string {
	if b == 0 {
		return "   -"
	}
	return fmt.Sprintf("%3.0f%%", 100*float64(a)/float64(b))
}

func (g *graph) truth(truthPath string) {
	f, err := os.Open(truthPath)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	type variantTally = map[string]tally
	byV := []variantTally{{}, {}, {}}
	sc := bufio.NewScanner(f)
	sc.Buffer(make([]byte, 1<<20), 1<<20)
	for sc.Scan() {
		var c call
		if json.Unmarshal(sc.Bytes(), &c) != nil {
			continue
		}
		for v, byKind := range byV {
			t := byKind[c.Kind]
			if t == nil {
				t = tally{}
				byKind[c.Kind] = t
			}
			ranked := g.rank(g.idx[c.Name], c.File, c.Line, c.Qual, v)
			cands := ranked
			t["n"]++
			t["b:"+bucket(len(cands))]++
			if c.Kind != "func" && c.Kind != "method" {
				// No single right answer: an interface call reaches its
				// implementations, an external call nothing in the repo.
				continue
			}
			pos := -1
			for i, s := range ranked {
				if s.File == c.DefFile && int(s.StartLine) <= c.DefLine && c.DefLine <= int(s.EndLine) {
					pos = i
					break
				}
			}
			b := bucket(len(cands))
			switch {
			case pos < 0:
				t["miss"]++
				t["miss:"+b]++
				if v == 2 && t["miss"] <= 5 {
					fmt.Fprintf(os.Stderr, "miss: %s:%d %s.%s → %s:%d (%d cands)\n", c.File, c.Line, c.Qual, c.Name, c.DefFile, c.DefLine, len(cands))
					if len(cands) > 0 {
						fmt.Fprintf(os.Stderr, "   e.g. %q %d-%d\n", cands[0].File, cands[0].StartLine, cands[0].EndLine)
					}
				}
			default:
				t["found"]++
				t["found:"+b]++
				if pos == 0 {
					t["top1"]++
					t["top1:"+b]++
				}
				if pos < 3 {
					t["top3"]++
					t["top3:"+b]++
				}
			}
		}
	}
	for v, byKind := range byV {
		fmt.Printf("\n=== variant %d: %s\n", v, []string{"locality ranking", "+ package filter", "+ package filter + declared receiver"}[v])
		for _, k := range []string{"func", "method", "iface", "external"} {
			t := byKind[k]
			if t == nil {
				continue
			}
			fmt.Printf("\n%s calls: %d\n", k, t["n"])
			fmt.Printf("  definitions with that name:")
			for _, b := range buckets {
				fmt.Printf("  %s: %s", b, pct(t["b:"+b], t["n"]))
			}
			fmt.Println()
			if k != "func" && k != "method" {
				continue
			}
			fmt.Printf("  right one listed %s   ranked first %s   in top 3 %s\n",
				pct(t["found"], t["n"]), pct(t["top1"], t["n"]), pct(t["top3"], t["n"]))
			for _, b := range buckets[1:] {
				if n := t["b:"+b]; n > 0 {
					fmt.Printf("    %-5s defs (%5d calls): listed %s  first %s  top3 %s\n", b, n,
						pct(t["found:"+b], n), pct(t["top1:"+b], n), pct(t["top3:"+b], n))
				}
			}
		}
	}
}

// proxy samples function bodies, finds call-shaped names (ident followed by
// "(", outside comments and strings, not a keyword), and buckets how many
// definitions each has. No answer key: this is the ambiguity a callees view
// would face.
func (g *graph) proxy(syms []ondemand.SymbolInfo, n int) {
	var bodies []ondemand.SymbolInfo
	for _, s := range syms {
		if callable(s.Type) && s.EndLine > s.StartLine+2 && !testy(s.File) {
			bodies = append(bodies, s)
		}
	}
	r := rand.New(rand.NewSource(1))
	r.Shuffle(len(bodies), func(i, j int) { bodies[i], bodies[j] = bodies[j], bodies[i] })
	if len(bodies) > n {
		bodies = bodies[:n]
	}
	t := tally{}
	selT := tally{}
	for _, s := range bodies {
		src := g.file(s.File)
		if int(s.EndByte) > len(src) || s.StartByte >= s.EndByte {
			continue
		}
		body := maskCode(src[s.StartByte:s.EndByte], s.File)
		for _, cs := range callNames(body) {
			if cs.name == s.Name && cs.off < 200 || keyword[cs.name] {
				continue
			}
			k := len(g.idx[cs.name])
			t["n"]++
			t["b:"+bucket(k)]++
			if cs.selector {
				selT["n"]++
				selT["b:"+bucket(k)]++
			}
		}
	}
	fmt.Printf("%d bodies, %d calls (%d through a selector)\n", len(bodies), t["n"], selT["n"])
	for _, row := range []struct {
		label string
		t     tally
	}{{"all", t}, {"selector", selT}} {
		fmt.Printf("  %-9s", row.label)
		for _, b := range buckets {
			fmt.Printf("  %s: %s", b, pct(row.t["b:"+b], row.t["n"]))
		}
		fmt.Println()
	}
}

func testy(p string) bool {
	l := strings.ToLower(p)
	return strings.Contains(l, "test") || strings.Contains(l, "/vendor/") || strings.HasPrefix(l, "vendor/") || strings.Contains(l, "third_party")
}

type callSite struct {
	name     string
	off      int
	selector bool
}

func identByte(c byte) bool {
	return c == '_' || c == '$' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9'
}

func callNames(b string) []callSite {
	var out []callSite
	for i := 0; i < len(b); {
		if !identByte(b[i]) || b[i] >= '0' && b[i] <= '9' {
			i++
			continue
		}
		j := i
		for j < len(b) && identByte(b[j]) {
			j++
		}
		k := j
		for k < len(b) && (b[k] == ' ' || b[k] == '\t') {
			k++
		}
		if k < len(b) && b[k] == '(' {
			sel := i > 0 && (b[i-1] == '.' || i > 1 && (b[i-2:i] == "->" || b[i-2:i] == "::"))
			// skip the definition keyword's own name: "func X(", "def X(", "fn X("
			prev := strings.TrimRight(b[max(0, i-10):i], " \t")
			if !(strings.HasSuffix(prev, "func") || strings.HasSuffix(prev, "def") || strings.HasSuffix(prev, "fn") || strings.HasSuffix(prev, "function")) {
				out = append(out, callSite{b[i:j], i, sel})
			}
		}
		i = j
	}
	return out
}

var keyword = map[string]bool{}

func init() {
	for _, k := range strings.Fields(`if for while switch return sizeof typeof catch function func def fn match
	elif when unless until new delete throw assert print super this self and or not in is await yield
	lambda with except case do else defined alignof offsetof decltype static_assert typeid
	int char long short unsigned signed float double bool void auto var let const
	make len cap append copy panic recover string byte rune uint8 uint16 uint32 uint64 int8 int16 int32 int64 float32 float64
	Some Ok Err None vec println format write writeln assert_eq unreachable todo matches
	isinstance range list dict set tuple str getattr setattr hasattr`) {
		keyword[k] = true
	}
}

// maskCode blanks comments and string literals (C-like or # comments).
func maskCode(s, file string) string {
	hash := strings.HasSuffix(file, ".py") || strings.HasSuffix(file, ".rb")
	b := []byte(s)
	for i := 0; i < len(b); {
		switch {
		case !hash && i+1 < len(b) && b[i] == '/' && b[i+1] == '/', hash && b[i] == '#':
			for i < len(b) && b[i] != '\n' {
				b[i] = ' '
				i++
			}
		case !hash && i+1 < len(b) && b[i] == '/' && b[i+1] == '*':
			for i < len(b) && !(i+1 < len(b) && b[i] == '*' && b[i+1] == '/') {
				b[i] = ' '
				i++
			}
			if i+1 < len(b) {
				b[i], b[i+1] = ' ', ' '
				i += 2
			}
		case b[i] == '"' || b[i] == '`' || b[i] == '\'' && !strings.HasSuffix(file, ".rs"):
			q := b[i]
			b[i] = ' '
			i++
			for i < len(b) && b[i] != q && (b[i] != '\n' || q == '`') {
				if b[i] == '\\' && i+1 < len(b) {
					b[i] = ' '
					i++
				}
				b[i] = ' '
				i++
			}
			if i < len(b) {
				b[i] = ' '
				i++
			}
		default:
			i++
		}
	}
	return string(b)
}
