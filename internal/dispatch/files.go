package dispatch

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/plan"
	"github.com/jordw/rnav/internal/rpath"
	"github.com/jordw/rnav/internal/search"
)

// runFiles is fulltext search (one or more patterns; a line matching any of
// them is a hit), or a path glob when the single pattern has ** or */.
//
// Matching is literal by default. `--regex` opts into RE2. Several patterns
// are the literal answer to alternation: `rnav files multisearchable PgSearch`.
func runFiles(args []string) {
	checkFlags("files", args, []string{"--context", "--in"}, []string{"--ballot", "--word", "--regex", "--json", "--in-loop"})
	root := mustWd("files")
	args, scope := takeScope(root, args)
	args, ballot := takeFlag(args, "--ballot")
	args, word := takeFlag(args, "--word")
	args, regex := takeFlag(args, "--regex")
	args, asJSON := takeFlag(args, "--json")
	args, inLoop := takeFlag(args, "--in-loop")
	args, contextStr := takeFlagValue(args, "--context")

	contextN := 0
	if contextStr != "" {
		n, cerr := strconv.Atoi(contextStr)
		if cerr != nil || n < 0 {
			fmt.Fprintf(os.Stderr, "rnav files: --context wants a non-negative line count, got %q\n", contextStr)
			os.Exit(2)
		}
		contextN = n
	}
	// `--` is the universal "what follows is data, not a flag", and it is what an
	// agent reaches for the moment a pattern starts with a dash ('->D'). It used
	// to fall through as the pattern itself: rnav searched for "--", found
	// hundreds of hits, and exited 0 — a confident answer to a question nobody
	// asked. Consume it.
	if len(args) > 0 && args[0] == "--" {
		args = args[1:]
	}
	if len(args) == 0 {
		fmt.Fprintln(os.Stderr, "rnav files: needs a pattern (fulltext, or a path glob)")
		os.Exit(2)
	}
	patterns := args

	const cap = 100 // line output is capped; an agent narrows the pattern if truncated

	// A path glob is slash-form; on Windows `internal\**\*.go` means the same.
	if len(patterns) == 1 && !regex && search.IsGlob(rpath.FromUser(patterns[0])) {
		pattern := rpath.FromUser(patterns[0])
		matches, gerr := search.Glob(root, pattern)
		if gerr != nil {
			fmt.Fprintln(os.Stderr, "rnav files:", gerr)
			os.Exit(1)
		}
		if scope != "" {
			kept := matches[:0]
			for _, m := range matches {
				if plan.InScope(m.Path, root, scope) {
					kept = append(kept, m)
				}
			}
			matches = kept
		}
		sort.Slice(matches, func(i, j int) bool { return matches[i].Path < matches[j].Path })
		if asJSON {
			paths := make([]string, len(matches))
			for i, m := range matches {
				paths[i] = relPath(m.Path, root)
			}
			writeJSON(map[string]any{"schema": JSONSchema, "mode": "glob", "pattern": pattern, "files": paths})
			return
		}
		tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
		for i, m := range matches {
			if ballot {
				fmt.Fprintf(tw, "[%d] %s\n", i, relPath(m.Path, root))
			} else {
				fmt.Fprintln(tw, relPath(m.Path, root))
			}
		}
		tw.Flush()
		fmt.Fprintf(os.Stderr, "\n%d files (glob: %q)\n", len(matches), pattern)
		return
	}

	// Fulltext: show matching lines (grep-like file:line: text), capped. Ensure
	// the trigram index so Fulltext can prune reads to candidate files (it stays
	// correct even if the index is stale — see search.Fulltext).
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	ensureIndex(od, root)
	lines, mode := searchLines(root, od.RnavDir(), patterns, regex, word)
	if scope != "" {
		kept := lines[:0]
		for _, l := range lines {
			if plan.InScope(l.Path, root, scope) {
				kept = append(kept, l)
			}
		}
		lines = kept
		mode += ", in " + scope
	}
	label := strings.Join(quoteAll(patterns), " | ")

	// Loop context per hit (see loopTagger): computed only for files with hits.
	lt := newLoopTagger()
	cols := matchColumns(patterns, regex, word)
	loopAt := make([]*loopHit, len(lines))
	for i, l := range lines {
		if inLoop || i < cap || asJSON {
			loopAt[i] = lt.at(l.Path, l.Line, cols(l.Text))
		}
	}
	nAll := len(lines)
	if inLoop {
		kept, keptAt := lines[:0:0], loopAt[:0:0]
		for i, l := range lines {
			if loopAt[i].any() {
				kept, keptAt = append(kept, l), append(keptAt, loopAt[i])
			}
		}
		lines, loopAt = kept, keptAt
		mode += ", in loops"
	}
	// A handful of hits comes with its neighbourhood unasked: the next step after
	// a narrow search is nearly always reading around the hit, and that is one
	// turn an agent no longer spends. --context 0 keeps the one-line form.
	if contextStr == "" && !asJSON && !ballot && len(lines) > 0 && len(lines) <= autoContextMaxHits {
		contextN = autoContextLines
	}
	if contextN > 0 && !asJSON {
		filesContext(ctx, od, root, lines, contextN, label, mode)
		return
	}

	files := map[string]struct{}{}
	for _, l := range lines {
		files[l.Path] = struct{}{}
	}
	if asJSON {
		type hit struct {
			File   string   `json:"file"`
			Line   int      `json:"line"`
			Symbol string   `json:"symbol,omitempty"`
			Loop   *loopHit `json:"loop,omitempty"`
			Text   string   `json:"text"`
		}
		hits := make([]hit, 0, len(lines))
		for i, l := range lines {
			h := hit{File: relPath(l.Path, root), Line: l.Line, Loop: loopAt[i], Text: l.Text}
			if s := enclosingSymbol(ctx, od, l.Path, l.Line); s != nil {
				h.Symbol = s.Name
			}
			hits = append(hits, h)
		}
		writeJSON(map[string]any{"schema": JSONSchema, "mode": mode, "patterns": patterns, "matches": hits, "files": len(files)})
		return
	}
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for i, l := range lines {
		if i >= cap {
			break
		}
		// The address carries its enclosing symbol, so the hit is directly
		// re-openable with `focus` instead of via a raw line number (hitSymbol).
		addr := fmt.Sprintf("%s:%d%s%s", relPath(l.Path, root), l.Line, hitSymbol(ctx, od, l.Path, l.Line), loopAt[i].tag())
		if ballot {
			fmt.Fprintf(tw, "[%d] %s\t%s\n", i, addr, strings.TrimSpace(l.Text))
		} else {
			fmt.Fprintf(tw, "%s\t%s\n", addr, strings.TrimSpace(l.Text))
		}
	}
	tw.Flush()
	more := ""
	if len(lines) > cap {
		more = fmt.Sprintf(" (showing first %d — narrow the pattern for the rest)", cap)
	}
	fmt.Fprintf(os.Stderr, "\n%d matches in %d files (%s: %s)%s\n", len(lines), len(files), mode, label, more)
	if inLoop && nAll > len(lines) {
		fmt.Fprintf(os.Stderr, "  %d more match(es) outside loops hidden by --in-loop\n", nAll-len(lines))
	}
	if nAll == 0 && !regex {
		fmt.Fprint(os.Stderr, regexHint(root, patterns))
	}
}

// searchLines runs the fulltext search for every pattern and merges the hits
// (a line matching several patterns is reported once), in file/line order.
func searchLines(root, rnavDir string, patterns []string, regex, word bool) ([]search.LineMatch, string) {
	mode := "fulltext"
	var all []search.LineMatch
	if regex {
		mode = "regex"
		for _, p := range patterns {
			if word {
				p = `\b(?:` + p + `)\b`
			}
			re, err := regexp.Compile(p)
			if err != nil {
				fmt.Fprintf(os.Stderr, "rnav files: --regex: %v\n", err)
				os.Exit(2)
			}
			lines, ferr := search.Regex(root, re)
			if ferr != nil {
				fmt.Fprintln(os.Stderr, "rnav files:", ferr)
				os.Exit(1)
			}
			all = append(all, lines...)
		}
	} else {
		for _, p := range patterns {
			lines, ferr := search.Fulltext(root, rnavDir, p)
			if ferr != nil {
				fmt.Fprintln(os.Stderr, "rnav files:", ferr)
				os.Exit(1)
			}
			if word {
				lines = wordOnly(lines, p)
			}
			all = append(all, lines...)
		}
	}
	if word {
		mode += ", word-bounded"
	}
	if len(patterns) > 1 {
		mode += ", any of"
	}
	sort.SliceStable(all, func(i, j int) bool {
		if all[i].Path != all[j].Path {
			return all[i].Path < all[j].Path
		}
		return all[i].Line < all[j].Line
	})
	out := all[:0]
	for i, l := range all {
		if i > 0 && l.Path == all[i-1].Path && l.Line == all[i-1].Line {
			continue
		}
		out = append(out, l)
	}
	return out, mode
}

// regexSyntax spots a literal pattern that was written as a regex — grep's
// \| alternation, .*, anchors, classes. A zero-hit literal search for one reads
// as "not in the codebase", the worst wrong answer, so say what happened.
var regexSyntax = regexp.MustCompile(`\\[|()bswd]|\.\*|\.\+|^\^|\$$|\[[^\]]+\]|\([^)]*\|[^)]*\)`)

// regexHint explains a zero-hit literal search whose pattern looks like a
// regex, and reports what --regex would have found.
func regexHint(root string, patterns []string) string {
	var b strings.Builder
	for _, p := range patterns {
		if !regexSyntax.MatchString(p) {
			continue
		}
		// grep BRE → RE2: \| \( \) are the operators there, plain chars here.
		re := strings.NewReplacer(`\|`, `|`, `\(`, `(`, `\)`, `)`).Replace(p)
		n := -1
		if rx, err := regexp.Compile(re); err == nil {
			if lines, err := search.Regex(root, rx); err == nil {
				n = len(lines)
			}
		}
		fmt.Fprintf(&b, "  note: files matches literally, and %q looks like a regex.", p)
		switch {
		case n > 0:
			fmt.Fprintf(&b, " As a regex it matches %d line(s): rnav files --regex %s\n", n, shellQuote(re))
		case n == 0:
			fmt.Fprintf(&b, " As a regex it matches nothing either.\n")
		default:
			fmt.Fprintf(&b, " Use --regex for a pattern.\n")
		}
		if strings.Contains(p, `\|`) {
			fmt.Fprintf(&b, "  for alternatives, pass each as its own pattern: rnav files %s\n",
				strings.Join(quoteAll(strings.Split(p, `\|`)), " "))
		}
	}
	return b.String()
}

func quoteAll(ss []string) []string {
	out := make([]string, len(ss))
	for i, s := range ss {
		out[i] = shellQuote(s)
	}
	return out
}

// shellQuote single-quotes s for a copy-pasteable command when it needs it.
func shellQuote(s string) string {
	if s != "" && !strings.ContainsAny(s, " \t\n'\"\\$`|&;<>()*?[]{}!#~") {
		return s
	}
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}

// JSONSchema is the version of every --json output (docs/json.md): a top-level
// "schema" field on each object written, including each line of changed's
// line-delimited output. It changes only for an incompatible change (a field
// removed, renamed or retyped, or a meaning changed); new fields may appear
// within a schema version, so readers must ignore fields they don't know.
const JSONSchema = 1

func writeJSON(v any) {
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(v); err != nil {
		fmt.Fprintln(os.Stderr, "rnav: json:", err)
		os.Exit(1)
	}
}

// Searches with at most autoContextMaxHits hits print autoContextLines of
// context around each (unless --context is given).
const (
	autoContextMaxHits = 8
	autoContextLines   = 3
)
