package dispatch

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/plan"
	"github.com/jordw/rnav/internal/refs"
)

// isFile reports whether path names an existing regular file (not a directory).
func isFile(path string) bool {
	fi, err := os.Stat(path)
	return err == nil && !fi.IsDir()
}

// runRefs enumerates occurrences of a name, classified. Code occurrences are the
// candidates; comment/string occurrences are filtered (the §4A.2 precision
// filter). --ballot renders the §6.3 vote wire format; --json is for scripts.
//
// Each candidate carries a lexical role — def (the line a symbol of this name is
// declared on), call (the name is followed by an argument list), or ref — and
// where it lives (test / view), so "is this only used in tests?" is answered by
// the listing instead of by opening every file. Roles are lexical guesses, like
// everything in refs: a hint for the reader, never a filter.
func runRefs(args []string) {
	checkFlags("refs", args, []string{"--in"}, []string{"--ballot", "--json", "--in-loop"})
	root := mustWd("refs")
	args, scope := takeScope(root, args)
	args, ballot := takeFlag(args, "--ballot")
	args, asJSON := takeFlag(args, "--json")
	args, inLoop := takeFlag(args, "--in-loop")
	target := ""
	for _, a := range args {
		if target == "" && !strings.HasPrefix(a, "-") {
			target = a
		}
	}
	if target == "" {
		fmt.Fprintln(os.Stderr, "rnav refs: needs a target (file:symbol | symbol)")
		os.Exit(2)
	}
	target = rebaseArg(root, target)
	name := target
	fileNote := ""
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	ensureIndex(od, root)
	if i := strings.LastIndexByte(target, ':'); i >= 0 {
		name = target[i+1:]
		// file:Symbol — the file part can't narrow the hits (refs is lexical: it
		// can't tell which same-named symbol a use binds to), so rather than drop
		// it silently, check that the symbol is defined there and say what the
		// results cover. A non-file prefix is a container (Class:method).
		if file := target[:i]; isFile(filepath.Join(root, file)) {
			if s, _ := od.GetSymbol(ctx, file, name); s == nil {
				fmt.Fprintf(os.Stderr, "rnav refs: no %s defined in %s (`rnav focus %s` outlines it)\n", name, file, file)
				os.Exit(1)
			}
			fileNote = fmt.Sprintf("  note: these are every lexical %s in scope, not only uses of %s's — refs can't bind a use to its definition; --in narrows, the vote decides\n", name, file)
		}
	}

	occ, err := refs.Find(root, name)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav refs:", err)
		os.Exit(1)
	}

	var code []refs.Occurrence
	var nComment, nString int
	for _, o := range occ {
		if !plan.InScope(o.File, root, scope) {
			continue
		}
		switch o.Class {
		case refs.Code:
			code = append(code, o)
		case refs.Comment:
			nComment++
		case refs.String:
			nString++
		}
	}

	// Each hit is annotated with its enclosing symbol so the reader's next command
	// is `focus file:Symbol` rather than a line-numbered peek (see hitSymbol).
	rl := newRoler(ctx, od, name)
	lt := newLoopTagger()
	type row struct {
		o           refs.Occurrence
		sym         string
		role, where string
		loop        *loopHit
	}
	rows := make([]row, 0, len(code))
	counts := map[string]int{}
	nonDef, nonDefTest, nLoop := 0, 0, 0
	for _, o := range code {
		r := row{o: o, role: rl.role(o), where: where(o.File)}
		decl := r.role == "def" || r.role == "decl"
		if !decl {
			r.loop = lt.at(o.File, o.Line, []int{o.Col})
		}
		if r.loop.any() {
			nLoop++
		} else if inLoop {
			continue
		}
		if s := enclosingSymbol(ctx, od, o.File, o.Line); s != nil {
			r.sym = s.Name
		}
		rows = append(rows, r)
		counts[r.role]++
		if r.where != "" {
			counts[r.where]++
		}
		if !decl {
			nonDef++
			if r.where == "test" {
				nonDefTest++
			}
		}
	}

	if asJSON {
		type cand struct {
			File   string   `json:"file"`
			Line   int      `json:"line"`
			Col    int      `json:"col"`
			Symbol string   `json:"symbol,omitempty"`
			Role   string   `json:"role"`
			Where  string   `json:"where,omitempty"`
			Loop   *loopHit `json:"loop,omitempty"`
			Text   string   `json:"text"`
		}
		cands := make([]cand, len(rows))
		for i, r := range rows {
			cands[i] = cand{relPath(r.o.File, root), r.o.Line, r.o.Col, r.sym, r.role, r.where, r.loop, r.o.Text}
		}
		writeJSON(map[string]any{"schema": JSONSchema, "name": name, "candidates": cands,
			"filtered": map[string]int{"comment": nComment, "string": nString}})
		return
	}

	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for i, r := range rows {
		addr := fmt.Sprintf("%s:%d", relPath(r.o.File, root), r.o.Line)
		if r.sym != "" {
			addr += " [" + r.sym + "]"
		}
		addr += r.loop.tag()
		tag := r.role
		if r.where != "" {
			tag += "," + r.where
		}
		if ballot {
			fmt.Fprintf(tw, "[%d] %s\tkind=code role=%s\n", i, addr, tag)
			fmt.Fprintf(tw, "  %s\n", r.o.Text)
		} else {
			fmt.Fprintf(tw, "%s\t%s\t%s\n", addr, tag, r.o.Text)
		}
	}
	tw.Flush()
	decls := ""
	if counts["decl"] > 0 {
		decls = fmt.Sprintf(", %d decl", counts["decl"])
	}
	fmt.Fprintf(os.Stderr, "\n%s: %d code candidates — %d def%s, %d call, %d ref (%d in tests, %d in views); filtered %d comment + %d string by classification\n",
		name, len(rows), counts["def"], decls, counts["call"], counts["ref"], counts["test"], counts["view"], nComment, nString)
	fmt.Fprint(os.Stderr, fileNote)
	if inLoop {
		fmt.Fprintf(os.Stderr, "  --in-loop: only candidates inside a loop; %d others hidden\n", len(code)-nLoop)
	} else if nLoop > 0 {
		fmt.Fprintf(os.Stderr, "  %d inside a loop (--in-loop shows only those)\n", nLoop)
	}
	if nonDef > 0 && nonDef == nonDefTest && !inLoop {
		fmt.Fprintf(os.Stderr, "  every non-definition use of %s is in test code\n", name)
	}
}

// roler assigns lexical roles, caching each file's lines and its symbols.
type roler struct {
	ctx   context.Context
	od    *ondemand.OnDemand
	name  string
	lines map[string][]string
	defs  map[string]map[int]string // file → line → "def" | "decl" for symbols named `name`
}

func newRoler(ctx context.Context, od *ondemand.OnDemand, name string) *roler {
	return &roler{ctx: ctx, od: od, name: name, lines: map[string][]string{}, defs: map[string]map[int]string{}}
}

func (r *roler) fileLines(file string) []string {
	if ls, ok := r.lines[file]; ok {
		return ls
	}
	data, _ := os.ReadFile(file)
	ls := strings.Split(string(data), "\n")
	r.lines[file] = ls
	return ls
}

// defLines finds, per symbol named r.name in file, the first line of its span
// that mentions the name — its declaration line (past any decorators/doc).
// A "declared" symbol (Ruby's `has_many :photos` convention — lexical, and
// sometimes a reference in disguise) is a "decl", never overriding a "def".
func (r *roler) defLines(file string) map[int]string {
	if d, ok := r.defs[file]; ok {
		return d
	}
	d := map[int]string{}
	syms, _ := r.od.GetSymbolsByFile(r.ctx, file)
	ls := r.fileLines(file)
	for _, s := range syms {
		if s.Name != r.name {
			continue
		}
		for ln := int(s.StartLine); ln <= int(s.EndLine) && ln <= len(ls); ln++ {
			if strings.Contains(ls[ln-1], r.name) {
				if s.Type != "declared" {
					d[ln] = "def"
				} else if d[ln] == "" {
					d[ln] = "decl"
				}
				break
			}
		}
	}
	r.defs[file] = d
	return d
}

func (r *roler) role(o refs.Occurrence) string {
	if role := r.defLines(o.File)[o.Line]; role != "" {
		return role
	}
	ls := r.fileLines(o.File)
	if o.Line >= 1 && o.Line <= len(ls) {
		line := ls[o.Line-1]
		if at := o.Col - 1 + len(r.name); at >= 0 && at <= len(line) {
			if rest := strings.TrimLeft(line[at:], " \t"); strings.HasPrefix(rest, "(") {
				return "call"
			}
		}
	}
	return "ref"
}

// where labels a file as test or view code ("" for everything else).
func where(file string) string {
	f := filepath.ToSlash(file)
	if isTestFile(f) || strings.HasPrefix(f, "test/") || strings.HasPrefix(f, "spec/") ||
		strings.Contains(f, "/test/") || strings.Contains(f, "/spec/") || strings.Contains(f, "__tests__/") {
		return "test"
	}
	switch filepath.Ext(f) {
	case ".erb", ".haml", ".slim", ".html", ".vue", ".svelte", ".hbs", ".mustache", ".jinja", ".j2":
		return "view"
	}
	return ""
}

// definitionSites lists the code hunks of a rename plan that sit on a
// definition of name (repo-relative file:line), the way `refs` tags them —
// one per file stem (dir + name without extension), since a header and its
// source (compute.h / compute.c, Foo.hpp / Foo.cpp) hold one symbol's
// declaration and body. More than one site means more than one symbol.
func definitionSites(root, name string, pl *plan.Plan) []string {
	ctx := context.Background()
	rl := newRoler(ctx, ondemand.NewOnDemand(root), name)
	var defs []string
	stems := map[string]bool{}
	for _, h := range pl.Hunks {
		if h.Class != "code" || rl.defLines(h.File)[h.Line] != "def" {
			continue
		}
		rel := relPath(h.File, root)
		stem := strings.TrimSuffix(rel, filepath.Ext(rel))
		if stems[stem] {
			continue
		}
		stems[stem] = true
		defs = append(defs, fmt.Sprintf("%s:%d", rel, h.Line))
	}
	return defs
}
