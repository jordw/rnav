// Package dispatch holds rnav's command handlers — the act side of the §4A loop.
// main.go parses args and routes here; each handler reads/edits via the
// internal/* substrate (ondemand, refs, search, plan, edit) and renders to
// stdout/stderr. Handlers exit non-zero on error (CLI-shaped); a later refinement
// can make them return errors for embedding.
package dispatch

import (
	"context"
	"errors"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"text/tabwriter"
	"unicode/utf8"

	"github.com/jordw/rnav/internal/atomic"
	"github.com/jordw/rnav/internal/codeindex"
	"github.com/jordw/rnav/internal/codeindex/ondemand"
	votemask "github.com/jordw/rnav/internal/editcore/rnavcore/mask"
	"github.com/jordw/rnav/internal/langspec"
	"github.com/jordw/rnav/internal/plan"
	"github.com/jordw/rnav/internal/plancache"
	"github.com/jordw/rnav/internal/rpath"
	"github.com/jordw/rnav/internal/search"
)

// Run dispatches a command by name. It returns false if the name has no handler
// (so main can print the not-implemented message).
func Run(name string, args []string) bool {
	switch name {
	case "orient":
		runOrient(args)
	case "focus":
		runFocus(args)
	case "refs":
		runRefs(args)
	case "files":
		runFiles(args)
	case "changed":
		runChanged(args)
	case "plan":
		runPlan(args)
	case "commit":
		runCommit(args)
	case "install":
		runInstall(args)
	case "verify":
		runVerifyCmd(args)
	default:
		return false
	}
	return true
}

// runOrient lists symbols via the symbol layer (index-backed, falling back to
// on-demand structural parsing). With an arg it name-searches; bare, it lists all.
func runOrient(args []string) {
	checkCmdFlags("orient", args)
	address := false
	ballot := false
	pos := ""
	var grep, kind, lang, glob string
	var scopeArgs []string
	valued := map[string]*string{"--grep": &grep, "--kind": &kind, "--lang": &lang, "--glob": &glob}
	for i := 0; i < len(args); i++ {
		a := args[i]
		switch {
		case a == "--address":
			address = true
		case a == "--ballot":
			ballot = true
		case valued[a] != nil || a == "--in":
			if i+1 >= len(args) {
				fmt.Fprintf(os.Stderr, "rnav orient: %s needs a value\n", a)
				os.Exit(2)
			}
			if a == "--in" {
				scopeArgs = append(scopeArgs, a, args[i+1])
			} else {
				*valued[a] = args[i+1]
			}
			i++
		case strings.HasPrefix(a, "-"):
			fmt.Fprintf(os.Stderr, "rnav orient: unknown flag %q (accepts --grep <re>, --kind <k>, --lang <id>, --glob <pat>, --in <scope>, --address, --ballot)\n", a)
			os.Exit(2)
		case pos == "":
			pos = a
		}
	}
	var nameRe *regexp.Regexp
	if grep != "" {
		re, err := regexp.Compile(grep)
		if err != nil {
			fmt.Fprintf(os.Stderr, "rnav orient: --grep: %v\n", err)
			os.Exit(2)
		}
		nameRe = re
	}
	glob = rpath.FromUser(glob) // matched against slash paths
	filtered := nameRe != nil || kind != "" || lang != "" || glob != "" || len(scopeArgs) > 0

	root := mustWd("orient")
	_, scope := takeScope(root, scopeArgs)
	if address {
		pos = rebaseArg(root, pos)
	}
	chdirRoot("orient", root)
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	ensureIndex(od, root)

	if address {
		if pos == "" {
			fmt.Fprintln(os.Stderr, "rnav orient --address: needs a target (symbol | file:symbol)")
			os.Exit(2)
		}
		resolveAddress(ctx, od, root, pos)
		return
	}

	var syms []ondemand.SymbolInfo
	var err error
	if pos != "" && filtered {
		syms, err = od.SearchSymbols(ctx, pos, math.MaxInt32) // filter the full match set, not the first 50
	} else if pos != "" {
		syms, err = od.SearchSymbols(ctx, pos)
	} else {
		syms, err = od.AllSymbols(ctx)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav orient:", err)
		os.Exit(1)
	}
	if filtered {
		kept := syms[:0]
		for _, s := range syms {
			rel := relPath(s.File, root)
			switch {
			case nameRe != nil && !nameRe.MatchString(s.Name):
			case kind != "" && !strings.EqualFold(s.Type, kind):
			case lang != "" && !langIs(s.File, lang):
			case glob != "" && !search.MatchGlob(glob, rel):
			case scope != "" && !plan.InScope(s.File, root, scope):
			default:
				kept = append(kept, s)
			}
		}
		syms = kept
	}

	sort.SliceStable(syms, func(i, j int) bool {
		if pos != "" {
			// Relevance ranking for a name search (the bare listing stays by
			// path): exact name match first, then non-test, then the larger span
			// (a real definition's body over a one-line alias/re-export), then path.
			if ei, ej := syms[i].Name == pos, syms[j].Name == pos; ei != ej {
				return ei
			}
			if ti, tj := isTestish(syms[i]), isTestish(syms[j]); ti != tj {
				return !ti
			}
			si := syms[i].EndLine - syms[i].StartLine
			sj := syms[j].EndLine - syms[j].StartLine
			if si != sj {
				return si > sj
			}
		}
		if syms[i].File != syms[j].File {
			return syms[i].File < syms[j].File
		}
		return syms[i].StartLine < syms[j].StartLine
	})
	// Columns: kind, (receiver-qualified) name, then location LAST. Location is the
	// trailing cell so tabwriter never pads it — a single long path would otherwise
	// stretch every row. Paths are repo-relative to keep the listing compact.
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for i, s := range syms {
		loc := fmt.Sprintf("%s:%d", relPath(s.File, root), s.StartLine)
		if ballot {
			fmt.Fprintf(tw, "[%d]\t%s\t%s\t%s\n", i, s.Type, displayName(s), loc)
		} else {
			fmt.Fprintf(tw, "%s\t%s\t%s\n", s.Type, displayName(s), loc)
		}
	}
	tw.Flush()
	fmt.Fprintf(os.Stderr, "\n%d symbols\n", len(syms))
}

// isTestish reports whether a symbol is test/benchmark scaffolding — ranked
// below real definitions in name searches.
func isTestish(s ondemand.SymbolInfo) bool {
	if strings.HasPrefix(s.Name, "Test") || strings.HasPrefix(s.Name, "Benchmark") ||
		strings.HasPrefix(s.Name, "Example") || strings.HasPrefix(s.Name, "test") {
		return true
	}
	base := strings.ToLower(filepath.Base(s.File))
	return strings.Contains(base, "_test.") || strings.Contains(base, ".test.") ||
		strings.HasPrefix(base, "test_") ||
		strings.Contains(s.File, "/test/") || strings.Contains(s.File, "/tests/")
}

// indexExtractor adapts the ondemand structural parser to the store's symbol
// extractor (ondemand.Parse → []SymbolEntry) for index building.
func indexExtractor() codeindex.SymbolExtractFn {
	return func(path string, data []byte) []codeindex.SymbolEntry {
		if ondemand.FileScoped(path) {
			return nil // YAML/ERB paths only mean something inside their file
		}
		syms := ondemand.Parse(path, data)
		if len(syms) == 0 {
			return nil
		}
		out := make([]codeindex.SymbolEntry, len(syms))
		for i, s := range syms {
			out[i] = codeindex.SymbolEntry{
				Name:      s.Name,
				Kind:      codeindex.ParseKind(s.Type),
				StartLine: s.StartLine,
				EndLine:   s.EndLine,
				StartByte: s.StartByte,
				EndByte:   s.EndByte,
			}
		}
		return out
	}
}

// ensureIndex builds/refreshes the persistent trigram+symbol index so the
// ondemand-backed handlers query it instead of re-parsing on demand. Idempotent
// per process; falls back transparently to live parsing if anything fails.
func ensureIndex(od *ondemand.OnDemand, root string) {
	codeindex.EnsureFreshTrigram(root, od.RnavDir(), indexExtractor())
}

// EnsureIndex builds or refreshes the persistent index of the repo around the
// working directory, exactly as an index-backed command does before it runs,
// and prints nothing. It is the write half of the index for the Rust front end
// (rust/README.md): Rust reads the shared index natively but hands every write
// (full build, tick, patch) to this binary until its own symbol extractor
// matches Go's for every language, so one writer, one lock protocol and one
// set of symbols serve both.
func EnsureIndex() {
	root := mustWd("files")
	ensureIndex(ondemand.NewOnDemand(root), root)
}

// resolveAddress prints the shortest unique, legible handle for a symbol
// (docs/history.md §7): bare name if globally unique, else Receiver.name, else
// path:name. Given an ambiguous bare name it prints one handle per match.
func resolveAddress(ctx context.Context, od *ondemand.OnDemand, root, target string) {
	all, err := od.AllSymbols(ctx)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav orient --address:", err)
		os.Exit(1)
	}
	nameCount := map[string]int{}
	qualCount := map[string]int{}
	for _, s := range all {
		nameCount[s.Name]++
		if s.Receiver != "" {
			qualCount[s.Receiver+"."+s.Name]++
		}
	}

	wantFile, wantName := "", target
	if i := strings.LastIndexByte(target, ':'); i >= 0 {
		wantFile, wantName = target[:i], target[i+1:]
	}
	var matches []ondemand.SymbolInfo
	for _, s := range all {
		if s.Name != wantName {
			continue
		}
		if wantFile != "" && !strings.HasSuffix(s.File, wantFile) {
			continue
		}
		matches = append(matches, s)
	}
	if len(matches) == 0 {
		fmt.Fprintf(os.Stderr, "rnav orient --address: no symbol %q\n", target)
		os.Exit(1)
	}
	for _, s := range matches {
		fmt.Println(addressOf(s, root, nameCount, qualCount))
	}
	if len(matches) > 1 {
		fmt.Fprintf(os.Stderr, "\n%d symbols named %q — handles above disambiguate\n", len(matches), wantName)
	}
}

// displayName qualifies a method with its receiver/parent type (e.g. Server.Close)
// so same-named symbols are distinguishable in a listing — the receiver is the
// first thing an agent needs to pick the right rename/refs target. Non-methods
// render as their bare name.
func displayName(s ondemand.SymbolInfo) string {
	if s.Receiver != "" {
		return s.Receiver + "." + s.Name
	}
	return s.Name
}

func addressOf(s ondemand.SymbolInfo, root string, nameCount, qualCount map[string]int) string {
	if nameCount[s.Name] == 1 {
		return s.Name // bare name is globally unique and legible
	}
	if s.Receiver != "" {
		if q := s.Receiver + "." + s.Name; qualCount[q] == 1 {
			return q
		}
	}
	return relPath(s.File, root) + ":" + s.Name
}

// relPath is path relative to root in slash form (rpath), or path itself when
// it can't be made relative.
func relPath(path, root string) string {
	if r, err := rpath.Rel(root, path); err == nil {
		return r
	}
	return path
}

// runFocus reads one or more regions via the symbol layer. Targets:
//
//	file:Symbol      → the symbol's body      Symbol  → resolve, then body
//	file:a-b         → that line range        file    → the file's outline
//	file:Sym1-Sym2   → the contiguous span across both symbols
//
// Several targets may be given in one call — disjoint regions batched into one
// read, the thing `sed -n '980,1000p;1030,1080p'` was doing. Each is rendered
// under its own address header; a target that fails to resolve reports and the
// rest still render, with a non-zero exit at the end. --pad N widens every
// target by N lines on each side, for when the unit of thought is a
// neighbourhood rather than a definition.
func runFocus(args []string) {
	checkCmdFlags("focus", args)
	args, padStr := takeFlagValue(args, "--pad")
	pad := 0
	if padStr != "" {
		n, perr := strconv.Atoi(padStr)
		if perr != nil || n < 0 {
			fmt.Fprintf(os.Stderr, "rnav focus: --pad wants a non-negative line count, got %q\n", padStr)
			os.Exit(2)
		}
		pad = n
	}
	var targets []string
	for _, a := range args {
		if strings.HasPrefix(a, "-") {
			fmt.Fprintf(os.Stderr, "rnav focus: unknown flag %q (focus takes one or more targets: file | file:symbol | file:a-b | file:Sym1-Sym2 | symbol | container:member, plus --pad N)\n", a)
			os.Exit(2)
		}
		targets = append(targets, a)
	}
	if len(targets) == 0 {
		fmt.Fprintln(os.Stderr, "rnav focus: needs a target (file | file:symbol | file:a-b | file:Sym1-Sym2 | symbol | container:member)")
		os.Exit(2)
	}
	root := mustWd("focus")
	for i := range targets {
		targets[i] = rebaseArg(root, targets[i])
	}
	chdirRoot("focus", root) // targets are root-relative now; focus opens them by path
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	ensureIndex(od, root)

	failed := 0
	for i, target := range targets {
		if i > 0 {
			fmt.Println() // blank line between batched regions
		}
		if !focusTarget(ctx, od, root, target, pad) {
			failed++
		}
	}
	if failed > 0 {
		if len(targets) > 1 {
			fmt.Fprintf(os.Stderr, "rnav focus: %d of %d targets failed to resolve\n", failed, len(targets))
		}
		os.Exit(1)
	}
}

// focusTarget renders one focus target, reporting its own diagnostics. Returns
// false if the target didn't resolve — the caller keeps going through the rest of
// a batch and exits non-zero at the end, so one bad address in a multi-target
// read doesn't cost you the regions that did resolve.
func focusTarget(ctx context.Context, od *ondemand.OnDemand, root, target string, pad int) bool {
	file, rest, hasColon := cutAddr(target)
	switch {
	case !hasColon:
		// A file path → outline it; otherwise a bare symbol name → resolve it.
		if fi, statErr := os.Stat(target); statErr == nil && !fi.IsDir() {
			focusOutline(ctx, od, target)
			return true
		}
		sym, rerr := od.ResolveSymbol(ctx, target)
		if rerr != nil || sym == nil {
			if ballot := ambiguityBallot(rerr, root); ballot != "" {
				fmt.Fprint(os.Stderr, ballot)
			} else if rerr != nil {
				fmt.Fprintln(os.Stderr, "rnav focus:", rerr)
			} else {
				fmt.Fprintf(os.Stderr, "rnav focus: symbol %q not found\n", target)
			}
			return false
		}
		printSymbol(sym, root, pad)
		return true
	case isLineNumber(rest):
		// file:N — the address every hit prints. Show what the line is in: its
		// enclosing symbol when that is a readable size, else N±10.
		n, _ := strconv.Atoi(rest)
		if s := enclosingSymbol(ctx, od, file, n); s != nil && int(s.EndLine)-int(s.StartLine) < 120 {
			printSymbol(s, root, pad)
			return true
		}
		return focusTarget(ctx, od, root, fmt.Sprintf("%s:%d-%d", file, max(1, n-10), n+10), pad)
	case isLineRange(rest):
		lo, hi := parseLineRange(rest)
		lo, hi = padSpan(lo, hi, pad)
		rng := fmt.Sprintf("%d-%d", lo, hi)
		// Header the range like every other focus form: batched regions are
		// otherwise indistinguishable, and a bare block of numbered lines is
		// what left the reader holding a line number in the first place.
		fmt.Printf("%s:%s\n", file, rng)
		focusLines(file, rng)
		focusRangeHint(ctx, od, root, file, rng)
		return true
	default:
		// file:symbol — unless the pre-colon part isn't a file on disk, in
		// which case it's a container symbol (Class:method, Type:field) and
		// the member is looked up inside the container's span.
		if fi, statErr := os.Stat(file); statErr != nil || fi.IsDir() {
			parent, rerr := od.ResolveSymbol(ctx, file)
			if rerr != nil || parent == nil {
				if ballot := ambiguityBallot(rerr, root); ballot != "" {
					fmt.Fprint(os.Stderr, ballot)
				} else {
					fmt.Fprintf(os.Stderr, "rnav focus: %q is neither a file nor a symbol\n", file)
				}
				return false
			}
			sym := memberSymbol(ctx, od, parent, rest)
			if sym == nil {
				fmt.Fprintf(os.Stderr, "rnav focus: no %q inside %s %s (%s:%d-%d) — `rnav focus %s` outlines it\n",
					rest, parent.Type, displayName(*parent), relPath(parent.File, root), parent.StartLine, parent.EndLine, relPath(parent.File, root))
				return false
			}
			printSymbol(sym, root, pad)
			return true
		}
		sym, gerr := od.GetSymbol(ctx, file, rest)
		if gerr == nil && sym != nil {
			printSymbol(sym, root, pad)
			return true
		}
		// A single symbol lookup is tried first so a hyphenated identifier wins
		// over the range reading; only then is "Sym1-Sym2" considered.
		if s1, s2, ok := symbolRange(ctx, od, file, rest); ok {
			printSymbolSpan(s1, s2, root, pad)
			return true
		}
		if ondemand.FileScoped(file) {
			switch m := pathSymbols(ctx, od, file, rest); len(m) {
			case 0:
			case 1:
				printSymbol(&m[0], root, pad)
				return true
			default:
				fmt.Fprintf(os.Stderr, "rnav focus: %q matches %d addresses in %s — pick one:\n", rest, len(m), file)
				for _, c := range m {
					fmt.Fprintf(os.Stderr, "  rnav focus %s    # %s, line %d\n", shellAddr(relPath(c.File, root), c.Name), c.Type, c.StartLine)
				}
				return false
			}
		}
		if gerr != nil {
			fmt.Fprintln(os.Stderr, "rnav focus:", gerr)
		} else {
			fmt.Fprintf(os.Stderr, "rnav focus: %s not found in %s\n", rest, file)
		}
		return false
	}
}

// pathSymbols resolves a partial address inside a file-scoped outline (YAML,
// ERB), whose names are qualified paths: jobs.deploy.steps[Verify rollout],
// content_for:sidebar. want matches a name exactly or as a trailing path —
// `deploy`, `deploy.steps`, `steps[Verify rollout]`, a bare step label
// `Verify rollout`, or `sidebar` — cut only at a segment boundary (. [ :).
// A bracket label may be quoted the way it reads in YAML (steps["Verify
// rollout"]); the quotes are dropped before matching.
func pathSymbols(ctx context.Context, od *ondemand.OnDemand, file, want string) []ondemand.SymbolInfo {
	syms, err := od.GetSymbolsByFile(ctx, file)
	if err != nil || want == "" {
		return nil
	}
	want = unquoteLabels(want)
	var exact, suffix []ondemand.SymbolInfo
	for _, s := range syms {
		name := s.Name
		switch {
		case name == want:
			exact = append(exact, s)
		case strings.HasSuffix(name, "["+want+"]"):
			suffix = append(suffix, s)
		case strings.HasSuffix(name, want) && len(name) > len(want):
			if b := name[len(name)-len(want)-1]; b == '.' || b == ':' || want[0] == '[' {
				suffix = append(suffix, s)
			}
		}
	}
	if len(exact) > 0 {
		return exact
	}
	return suffix
}

// unquoteLabels rewrites ["label"] and ['label'] segments to [label], the form
// the YAML outliner names items by.
func unquoteLabels(s string) string {
	var b strings.Builder
	for {
		i := strings.IndexByte(s, '[')
		if i < 0 || i+2 >= len(s) || (s[i+1] != '"' && s[i+1] != '\'') {
			b.WriteString(s)
			return b.String()
		}
		q := s[i+1]
		j := strings.Index(s[i+2:], string(q)+"]")
		if j < 0 {
			b.WriteString(s)
			return b.String()
		}
		b.WriteString(s[:i+1])
		b.WriteString(s[i+2 : i+2+j])
		b.WriteByte(']')
		s = s[i+2+j+2:]
	}
}

// shellAddr renders file:name as one shell word, single-quoting it when the
// name carries spaces, brackets or other characters a shell would split or
// glob — a YAML step label is usually prose. Plain addresses print bare.
func shellAddr(file, name string) string {
	addr := file + ":" + name
	if strings.IndexFunc(addr, func(r rune) bool {
		return !(r == '_' || r == '-' || r == '.' || r == '/' || r == ':' || r == '@' ||
			(r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9'))
	}) < 0 {
		return addr
	}
	return "'" + strings.ReplaceAll(addr, "'", `'\''`) + "'"
}

// ambiguityBallot renders an ambiguous symbol resolution as a tiny ballot of
// focus-ready addresses — the reader picks a line and re-runs — instead of a
// bare error. Returns "" when err isn't an ambiguity, so callers fall through
// to their own message. Silently picking one definition is the failure mode
// this replaces: the pick tended to be the least informative candidate (a
// forward declaration, an opaque typedef) and hid that a choice existed.
func ambiguityBallot(err error, root string) string {
	var amb *ondemand.AmbiguousSymbolError
	if !errors.As(err, &amb) {
		return ""
	}
	var b strings.Builder
	fmt.Fprintf(&b, "rnav focus: %q has %d definitions — pick one:\n", amb.Name, len(amb.Candidates))
	for _, c := range amb.Candidates {
		fmt.Fprintf(&b, "  rnav focus %s:%s    # %s, line %d\n", relPath(c.File, root), c.Name, c.Type, c.StartLine)
	}
	return b.String()
}

// memberSymbol resolves the member half of a Container:member focus target. A

// member either declares the container as its Receiver (a Go method, a class
// method) or nests lexically inside the container's span (languages that scope
// members by indentation/braces) — receiver matching covers Go, where methods
// live *outside* the type's span. Same-file candidates win; a repo-wide
// receiver-filtered search catches a method defined beside its type's file.
// Smallest span breaks ties so a member shadows the container body itself.
func memberSymbol(ctx context.Context, od *ondemand.OnDemand, parent *ondemand.SymbolInfo, member string) *ondemand.SymbolInfo {
	var best *ondemand.SymbolInfo
	better := func(s *ondemand.SymbolInfo) {
		if best == nil || (s.EndLine-s.StartLine) < (best.EndLine-best.StartLine) {
			best = s
		}
	}
	if syms, err := od.GetSymbolsByFile(ctx, parent.File); err == nil {
		for i := range syms {
			s := &syms[i]
			if s.Name != member {
				continue
			}
			if s.Receiver == parent.Name ||
				(s.StartLine >= parent.StartLine && s.EndLine <= parent.EndLine) {
				better(s)
			}
		}
	}
	if best != nil {
		return best
	}
	syms, err := od.SearchSymbols(ctx, member)
	if err != nil {
		return nil
	}
	for i := range syms {
		s := &syms[i]
		if s.Name == member && s.Receiver == parent.Name {
			better(s)
		}
	}
	return best
}

func printSymbol(s *ondemand.SymbolInfo, root string, pad int) {
	if pad > 0 {
		// A padded read crosses the symbol's own boundaries, so render it
		// numbered like a range — but keep the symbol in the header, which is
		// still the handle to re-address by once the numbers drift.
		lo, hi := padSpan(int(s.StartLine), int(s.EndLine), pad)
		fmt.Printf("%s:%d-%d  %s %s (±%d lines)\n", relPath(s.File, root), lo, hi, s.Type, displayName(*s), pad)
		focusLines(s.File, fmt.Sprintf("%d-%d", lo, hi))
		return
	}
	fmt.Printf("%s:%d-%d  %s %s\n", relPath(s.File, root), s.StartLine, s.EndLine, s.Type, displayName(*s))
	// The lookup path carries metadata but not Body; render the source from the
	// file by line range (what a read command actually wants).
	body := s.Body
	if strings.TrimSpace(body) == "" {
		body = readLineRange(s.File, int(s.StartLine), int(s.EndLine))
	}
	fmt.Println(strings.TrimSuffix(strings.ReplaceAll(body, "\r\n", "\n"), "\r")) // display only: CRLF files
}

// runPlan compiles a rename intent into a Plan and renders the candidate hunks
// as a ballot (docs/history.md §5/§6): the agent votes a bit-vector, then commits.
func runPlan(args []string) {
	switch firstPositional(args) {
	case "replace":
		runPlanReplace(args)
		return
	case "drop":
		runPlanDrop(args)
		return
	case "set":
		runSet("plan", args, false)
		return
	}
	checkCmdFlags("plan rename", args)
	root := mustWd("plan")
	args, scope := takeScope(root, args)
	args, round := takeFlagValue(args, "--round")
	args, expand := takeFlagValue(args, "--expand")
	args, toNew := takeFlagValue(args, "--to")
	args, _ = takeFlag(args, "--include-text") // accepted for back-compat; text is always included now
	args, substring := takeFlag(args, "--substring")
	oldName, newName := parseRenameIntent("plan", args, toNew)
	pl, err := plan.Rename(root, oldName, newName, scope, round, substring)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav plan:", err)
		os.Exit(1)
	}

	// --expand <ids|all>: re-render the named hunks with the enclosing symbol's
	// full body (the §6.3 expand for hunks the agent voted '?'), then stop.
	if expand != "" {
		renderExpanded(pl, expand, root)
		return
	}

	renderBallot(pl, root)
	warnGenerated(root, "plan touches", planFiles(pl))
	flags := renameFlags(scope, round, substring)
	wider := ""
	if pl.Total > len(pl.Hunks) {
		wider = fmt.Sprintf(" (%d more in wider rounds — re-run with --round wide|widest)", pl.Total-len(pl.Hunks))
	}
	// Record the ballot fingerprint in the per-repo plan cache so commit can
	// verify — with no flag from the agent — that the tree hasn't moved since this
	// vote (docs/history.md §5.2, the safe-by-default stale-plan guard). Best-effort: if
	// it isn't recorded, commit asks for a re-plan, never applies a stale vote.
	recordPlan(root, plancache.Key("rename", oldName, newName, scope, round, substring), pl)
	fmt.Fprintf(os.Stderr,
		"\nplan — %d candidate hunks (rename %s -> %s%s)%s. Vote a bit-vector, then:\n  rnav commit rename %s --to %s%s <mask> --verify\n",
		len(pl.Hunks), oldName, newName, flags, wider, oldName, newName, flags)
}

// renderBallot prints the vote ballot: code candidates first (each on its own
// numbered line), then — since classification ranks but never filters
// (docs/history.md §4A.2) — the comment/string candidates as a labeled tail. The tail
// hunks are still votable by id, but a mask covering only the code prefix
// auto-rejects them (accepted() rejects ids past the mask), so the common vote
// stays short while nothing is dropped: a real code site the classifier
// mistagged (a Rust lifetime, a raw string) is visible here to vote up, and a
// string that's dynamic dispatch (reflection, string-keyed lookup) can be swept
// in the same pass.
func renderBallot(pl *plan.Plan, root string) {
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	tailShown := false
	for _, h := range pl.Hunks {
		if h.Class != "code" && !tailShown {
			tw.Flush()
			fmt.Fprintln(os.Stdout, "— comment/string occurrences (usually skip; vote 1 only for a real code site the classifier mistagged, or a string that's dynamic dispatch):")
			tailShown = true
		}
		file := relPath(h.File, root)
		if h.Class == "code" {
			fmt.Fprintf(tw, "[%d] %s:%d\t%s\n", h.ID, file, h.Line, h.Text)
		} else {
			fmt.Fprintf(tw, "[%d] %s:%d\t%s\t%s\n", h.ID, file, h.Line, h.Class, h.Text)
		}
	}
	tw.Flush()
}

// renderExpanded shows the named hunks with their enclosing symbol's full body
// (docs/history.md §6.3 expand). spec is a comma-list of ids, or "all". This is the
// re-vote material for hunks the agent marked '?': enough context to decide.
func renderExpanded(pl *plan.Plan, spec, root string) {
	want := parseIDs(spec, len(pl.Hunks))
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	for _, h := range pl.Hunks {
		if !want[h.ID] {
			continue
		}
		lo, hi := h.Line-6, h.Line+6 // fallback window
		label := "±6 lines"
		if sym := enclosingSymbol(ctx, od, relPath(h.File, root), h.Line); sym != nil {
			lo, hi = int(sym.StartLine), int(sym.EndLine)
			label = sym.Type + " " + sym.Name
		}
		fmt.Printf("[%d] %s:%d  (in %s)\n", h.ID, relPath(h.File, root), h.Line, label)
		for _, line := range strings.Split(readLineRange(h.File, lo, hi), "\n") {
			fmt.Printf("    %s\n", strings.TrimSuffix(line, "\r"))
		}
		fmt.Println()
	}
}

// enclosingSymbol returns the smallest symbol in file whose line range contains
// line, or nil.
func enclosingSymbol(ctx context.Context, od *ondemand.OnDemand, file string, line int) *ondemand.SymbolInfo {
	syms, err := od.GetSymbolsByFile(ctx, file)
	if err != nil {
		return nil
	}
	var best *ondemand.SymbolInfo
	for i := range syms {
		s := &syms[i]
		if int(s.StartLine) <= line && line <= int(s.EndLine) {
			if best == nil || (s.EndLine-s.StartLine) < (best.EndLine-best.StartLine) {
				best = s
			}
		}
	}
	return best
}

// parseIDs parses a comma-list of hunk ids (or "all") into a set.
func parseIDs(spec string, n int) map[int]bool {
	out := map[int]bool{}
	if spec == "all" {
		for i := 0; i < n; i++ {
			out[i] = true
		}
		return out
	}
	for _, p := range strings.Split(spec, ",") {
		if id, err := strconv.Atoi(strings.TrimSpace(p)); err == nil {
			out[id] = true
		}
	}
	return out
}

// runCommit re-derives the Plan from the intent (pure) and applies the accepted
// hunks via the hash-guarded splice. --verify runs a build afterward.
func runCommit(args []string) {
	switch firstPositional(args) {
	case "replace":
		runCommitReplace(args)
		return
	case "create":
		runCommitCreate(args)
		return
	case "insert":
		runCommitInsert(args)
		return
	case "drop":
		runCommitDrop(args)
		return
	case "set":
		runSet("commit", args, true)
		return
	}
	checkCmdFlags("commit rename", args)
	args, verify := takeVerify(args)
	args, codeOnly := takeFlag(args, "--code")
	force := false
	var rest []string
	for _, a := range args {
		switch a {
		case "--force":
			force = true
			continue
		}
		rest = append(rest, a)
	}
	root := mustWd("commit")
	rest, scope := takeScope(root, rest)
	rest, round := takeFlagValue(rest, "--round")
	rest, toNew := takeFlagValue(rest, "--to")
	rest, _ = takeFlag(rest, "--include-text") // accepted for back-compat; text is always included now
	rest, substring := takeFlag(rest, "--substring")
	oldName, newName := parseRenameIntent("commit", rest, toNew)
	mask := ""
	if len(rest) >= 3 {
		mask = rest[2]
	}
	if len(rest) > 3 {
		fmt.Fprintf(os.Stderr, "rnav commit: unexpected argument %q after the mask\n", rest[3])
		os.Exit(2)
	}
	pl, err := plan.Rename(root, oldName, newName, scope, round, substring)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit:", err)
		os.Exit(1)
	}
	if codeOnly {
		// --code: the one-shot rename. Vote 1 for every code candidate and leave
		// the comment/string tail, derived from the tree right now — so no plan
		// step and no stale-plan guard. Refused when the name has more than one
		// definition: that's where a blind accept renames the wrong symbol.
		if mask != "" {
			fmt.Fprintln(os.Stderr, "rnav commit: --code votes for you; drop the mask (or drop --code and vote)")
			os.Exit(2)
		}
		nCode := 0
		for _, h := range pl.Hunks {
			if h.Class == "code" {
				nCode++
			}
		}
		if nCode == 0 {
			fmt.Fprintf(os.Stderr, "rnav commit: no code occurrences of %s to rename (`rnav plan rename %s --to %s%s` lists any in comments and strings)\n",
				oldName, oldName, newName, renameFlags(scope, round, substring))
			if doubt := doubtfulTail(pl); len(doubt) > 0 {
				fmt.Fprintf(os.Stderr, "  but %s may be mislabelled code (%s): plan and vote it\n", doubtSummary(doubt), doubtReason(doubt))
			}
			os.Exit(1)
		}
		if defs := definitionSites(root, oldName, pl); len(defs) > 1 && !force && !substring {
			renderBallot(pl, root)
			recordPlan(root, plancache.Key("rename", oldName, newName, scope, round, substring), pl)
			fmt.Fprintf(os.Stderr,
				"\nrnav commit: nothing applied — %s has %d definitions (%s), so --code can't tell which one you mean.\n"+
					"  One symbol (prototype + body, interface + implementations)?  rnav commit rename %s --to %s%s --code --force --verify\n"+
					"  Different symbols? vote the ballot above:                   rnav commit rename %s --to %s%s <mask> --verify\n",
				oldName, len(defs), strings.Join(defs, ", "),
				oldName, newName, renameFlags(scope, round, substring), oldName, newName, renameFlags(scope, round, substring))
			os.Exit(1)
		}
		if doubt := doubtfulTail(pl); len(doubt) > 0 {
			// The comment/string split may itself be wrong here; a blind accept
			// would rename half the sites and report success. Make the agent vote.
			renderBallot(pl, root)
			recordPlan(root, plancache.Key("rename", oldName, newName, scope, round, substring), pl)
			fmt.Fprintf(os.Stderr,
				"\nrnav commit: nothing applied — %s may be mislabelled code (%s), so --code won't guess.\n"+
					"  Vote the ballot above (1 renames, 0 skips):  rnav commit rename %s --to %s%s <mask> --verify\n",
				doubtSummary(doubt), doubtReason(doubt), oldName, newName, renameFlags(scope, round, substring))
			os.Exit(1)
		}
		mask = strings.Repeat("1", nCode) // code hunks lead the ballot
	}
	checkMask("commit", mask, pl)
	// Stale-plan guard (safe by default, docs/history.md §5.2): a non-empty mask is a
	// positional vote, so it only aligns if commit's re-derived ballot matches the
	// one the agent voted on. `plan` records that ballot's fingerprint in the
	// per-repo plan cache; require a matching fresh entry before applying a partial
	// vote. --force bypasses; an empty mask (accept-all) is order-independent and
	// needs no guard.
	rnavDir := ondemand.HomeRnavDir(root)
	key := plancache.Key("rename", oldName, newName, scope, round, substring)
	if mask != "" && !force && !codeOnly {
		switch want, ok := plancache.Lookup(rnavDir, key); {
		case !ok:
			fmt.Fprintf(os.Stderr,
				"rnav commit: no fresh plan for this rename — a partial vote needs a matching plan. "+
					"Run `rnav plan rename %s --to %s%s` and re-vote (or --force to skip the freshness check).\n",
				oldName, newName, renameFlags(scope, round, substring))
			os.Exit(1)
		case want != pl.Fingerprint():
			fmt.Fprintf(os.Stderr,
				"rnav commit: stale plan — the tree changed since you planned, so the ballot is no longer the one you voted on. "+
					"Nothing applied. Re-run `rnav plan rename %s --to %s%s` and re-vote.\n",
				oldName, newName, renameFlags(scope, round, substring))
			os.Exit(1)
		}
	}
	before := snapshot(pl)
	n, err := pl.Apply(mask)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved under the plan? re-plan):", err)
		os.Exit(1)
	}
	plancache.Consume(rnavDir, key) // spent ballot; keep the cache clean
	fmt.Fprintf(os.Stderr, "committed %d/%d hunks: rename %s->%s\n", n, len(pl.Hunks), oldName, newName)
	renameSummary(root, oldName, newName, scope, mask, pl, substring)
	afterCommit(root, before, verify, false)
}

// runPlanReplace previews a literal find/replace (the `replace` content edit).
func runPlanReplace(args []string) {
	checkCmdFlags("plan replace", args)
	oldS, newS, scope := replaceFlags("plan", args)
	root := mustWd("plan")
	if file, edits, ok := targetedBlocks("plan", args, root, scope); ok {
		_, all := takeFlag(args, "--all")
		runReplaceBatch("plan", edits, file, root, false, all, verifyOff)
		return
	}
	// Range form: `--in file:lo-hi` with no --old → the line range IS the
	// selection (no bytes to reproduce). Falls through to literal otherwise.
	if file, lo, hi, ok := parseRangeTarget(scope); ok && oldS == "" {
		if _, err := plan.ReplaceRange(root, resolveFile(root, file), lo, hi, newS); err != nil {
			fmt.Fprintln(os.Stderr, "rnav plan:", err)
			os.Exit(1)
		}
		fmt.Fprintf(os.Stdout, "replace %s with %d new byte(s); current content:\n", scope, len(newS))
		focusLines(resolveFile(root, file), fmt.Sprintf("%d-%d", lo, hi))
		warnGenerated(root, "plan touches", []string{resolveFile(root, file)})
		fmt.Fprintf(os.Stderr, "\nplan replace %s. Apply:\n  rnav commit replace --in %s --new <…> --verify\n", scope, scope)
		return
	}
	_, all := takeFlag(args, "--all")
	if edits, ok := batchEdits("plan", args, oldS, newS); ok {
		runReplaceBatch("plan", edits, scope, root, false, all, verifyOff)
		return
	}
	pl, err := plan.Replace(root, oldS, newS, scope)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav plan:", err)
		os.Exit(1)
	}
	// A zero-match plan is a failed intent, not a preview of nothing: print it
	// error-shaped and exit non-zero rather than following it with an Apply hint
	// that would look like a successful no-op.
	if len(pl.Hunks) == 0 {
		fmt.Fprintf(os.Stderr, "rnav plan replace: no occurrences of %s%s — nothing to apply\n", excerpt(oldS), inNote(scope))
		fmt.Fprint(os.Stderr, escapeHint(root, oldS, scope))
		os.Exit(1)
	}
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for _, h := range pl.Hunks {
		fmt.Fprintf(tw, "%s:%d\t%s\n", relPath(h.File, root), h.Line, h.Text)
	}
	tw.Flush()
	warnGenerated(root, "plan touches", planFiles(pl))
	allFlag := ""
	if len(pl.Hunks) > 1 {
		allFlag = " --all"
		if !all {
			fmt.Fprintf(os.Stderr, "\nwarning: the old text matches %d sites; commit refuses without --all (or widen --old until it is unique)\n", len(pl.Hunks))
		}
	}
	fmt.Fprintf(os.Stderr, "\nplan — %d occurrence(s) of the old text%s — apply with:\n  rnav commit replace --old <…> --new <…>%s%s --verify\n",
		len(pl.Hunks), inNote(scope), inNote(scope), allFlag)
}

// excerpt renders a value for a diagnostic: its first line, elided when long, so
// a multi-line --old names itself in an error without flooding it.
func excerpt(s string) string {
	line := s
	if i := strings.IndexByte(line, '\n'); i >= 0 {
		line = line[:i] + " …"
	}
	if len(line) > 60 {
		line = line[:60] + "…"
	}
	return strconv.Quote(line)
}

// runPlanDrop previews a deletion. Two forms: `drop --in file:lo-hi` previews
// a range-addressed deletion, and `drop --match <text>` renders a voted
// deletion sweep — one candidate hunk per occurrence's enclosing line (extended
// to its statement/block when the line leaves brackets open), the same ballot
// contract as rename.
func runPlanDrop(args []string) {
	checkCmdFlags("plan drop", args)
	root := mustWd("plan")
	args, match := takeFlagValue(args, "--match")
	args, scope := takeScope(root, args)
	if match != "" {
		m := loadArg("plan", "--match", match)
		pl, err := plan.DropMatch(root, m, scope)
		if err != nil {
			fmt.Fprintln(os.Stderr, "rnav plan:", err)
			os.Exit(1)
		}
		if len(pl.Hunks) == 0 {
			fmt.Fprintf(os.Stderr, "rnav plan drop: no occurrences of %q%s — nothing to drop\n", m, inNote(scope))
			os.Exit(1)
		}
		renderBallot(pl, root)
		warnGenerated(root, "plan touches", planFiles(pl))
		// Same stale-plan guard as rename (docs/history.md §5.2): record the ballot
		// fingerprint so a partial-vote commit refuses if the tree moved.
		recordPlan(root, plancache.Key("drop", m, "", scope, "", false), pl)
		fmt.Fprintf(os.Stderr,
			"\nplan — %d candidate hunks (drop --match %q%s). Accepting a hunk deletes its whole line(s). Vote a bit-vector, then:\n  rnav commit drop --match %q%s <mask> --verify\n",
			len(pl.Hunks), m, inNote(scope), m, inNote(scope))
		return
	}
	file, lo, hi, ok := parseRangeTarget(scope)
	if !ok {
		fmt.Fprintln(os.Stderr, "rnav plan drop: needs --in <file:lo-hi> or --match <text>")
		os.Exit(2)
	}
	if _, err := plan.Drop(root, resolveFile(root, file), lo, hi); err != nil {
		fmt.Fprintln(os.Stderr, "rnav plan:", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stdout, "drop %s — %d line(s) to remove:\n", scope, hi-lo+1)
	focusLines(resolveFile(root, file), fmt.Sprintf("%d-%d", lo, hi))
	warnGenerated(root, "plan touches", []string{resolveFile(root, file)})
	fmt.Fprintf(os.Stderr, "\nplan drop %s. Apply:\n  rnav commit drop --in %s --verify\n", scope, scope)
}

// runCommitDrop applies a deletion via the hash-guarded splice: range-addressed
// (`--in file:lo-hi`, applies unconditionally — the caller named the exact
// lines) or a voted sweep (`--match <text> <mask>`, bound to its plan
// fingerprint exactly like a rename vote).
func runCommitDrop(args []string) {
	checkCmdFlags("commit drop", args)
	args, verify := takeVerify(args)
	args, force := takeFlag(args, "--force")
	root := mustWd("commit")
	args, match := takeFlagValue(args, "--match")
	args, scope := takeScope(root, args)
	if match != "" {
		m := loadArg("commit", "--match", match)
		pl, err := plan.DropMatch(root, m, scope)
		if err != nil {
			fmt.Fprintln(os.Stderr, "rnav commit:", err)
			os.Exit(1)
		}
		mask := ""
		if len(args) >= 2 {
			mask = args[1]
		}
		checkMask("commit", mask, pl)
		rnavDir := ondemand.HomeRnavDir(root)
		key := plancache.Key("drop", m, "", scope, "", false)
		if mask != "" && !force {
			switch want, ok := plancache.Lookup(rnavDir, key); {
			case !ok:
				fmt.Fprintf(os.Stderr,
					"rnav commit: no fresh plan for this drop — a partial vote needs a matching plan. "+
						"Run `rnav plan drop --match %q%s` and re-vote (or --force to skip the freshness check).\n",
					m, inNote(scope))
				os.Exit(1)
			case want != pl.Fingerprint():
				fmt.Fprintf(os.Stderr,
					"rnav commit: stale plan — the tree changed since you planned, so the ballot is no longer the one you voted on. "+
						"Nothing applied. Re-run `rnav plan drop --match %q%s` and re-vote.\n",
					m, inNote(scope))
				os.Exit(1)
			}
		}
		before := snapshot(pl)
		n, err := pl.Apply(mask)
		if err != nil {
			fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved under the plan? re-plan):", err)
			os.Exit(1)
		}
		plancache.Consume(rnavDir, key)
		fmt.Fprintf(os.Stderr, "dropped %d/%d hunks: drop --match %q\n", n, len(pl.Hunks), m)
		afterCommit(root, before, verify, true)
		return
	}
	file, lo, hi, ok := parseRangeTarget(scope)
	if !ok {
		fmt.Fprintln(os.Stderr, "rnav commit drop: needs --in <file:lo-hi> or --match <text>")
		os.Exit(2)
	}
	pl, err := plan.Drop(root, resolveFile(root, file), lo, hi)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit:", err)
		os.Exit(1)
	}
	before := snapshot(pl)
	if _, err := pl.Apply(""); err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved? re-plan):", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "dropped %s (%d line(s))\n", scope, hi-lo+1)
	afterCommit(root, before, verify, true)
}

// parseRangeTarget splits a "file:lo-hi" target into its file path and inclusive
// line range. ok is false when the string is not a line-range address (no colon,
// or the tail is not "<int>-<int>") — callers then treat it as a plain file scope.
func parseRangeTarget(s string) (file string, lo, hi int, ok bool) {
	i := strings.LastIndexByte(s, ':')
	if i < 0 {
		return "", 0, 0, false
	}
	a, b, found := strings.Cut(s[i+1:], "-")
	if !found {
		return "", 0, 0, false
	}
	lo, ea := strconv.Atoi(a)
	hi, eb := strconv.Atoi(b)
	if ea != nil || eb != nil {
		return "", 0, 0, false
	}
	return s[:i], lo, hi, true
}

// resolveFile makes a possibly-relative target absolute against the repo root,
// so plan/commit address the same file regardless of the caller's cwd.
func resolveFile(root, file string) string {
	if filepath.IsAbs(file) {
		return file
	}
	return filepath.Join(root, file)
}

// runCommitReplace applies a literal find/replace, all-accept (no vote — the
// agent named exactly what to change), then optionally builds.
func runCommitReplace(args []string) {
	checkCmdFlags("commit replace", args)
	args, verify := takeVerify(args)
	oldS, newS, scope := replaceFlags("commit", args)
	root := mustWd("commit")
	if file, edits, ok := targetedBlocks("commit", args, root, scope); ok {
		_, all := takeFlag(args, "--all")
		runReplaceBatch("commit", edits, file, root, true, all, verify)
		return
	}
	// Symbol form (`--in file:Symbol`): replace the symbol, or a literal inside it.
	if a, ok := symbolScope(root, scope); ok {
		_, all := takeFlag(args, "--all")
		commitSymbolReplace(root, a, oldS, newS, verify, all)
		return
	}
	// Range form (`--in file:lo-hi`, no --old) replaces a line span directly.
	if file, lo, hi, ok := parseRangeTarget(scope); ok && oldS == "" {
		pl, err := plan.ReplaceRange(root, resolveFile(root, file), lo, hi, newS)
		if err != nil {
			fmt.Fprintln(os.Stderr, "rnav commit:", err)
			os.Exit(1)
		}
		before := snapshot(pl)
		if _, err := pl.Apply(""); err != nil {
			fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved? re-plan):", err)
			os.Exit(1)
		}
		fmt.Fprintf(os.Stderr, "replaced %s (%d line(s))\n", scope, hi-lo+1)
		afterCommit(root, before, verify, true)
		return
	}
	_, all := takeFlag(args, "--all")
	if edits, ok := batchEdits("commit", args, oldS, newS); ok {
		runReplaceBatch("commit", edits, scope, root, true, all, verify)
		return
	}
	pl, err := plan.Replace(root, oldS, newS, scope)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit:", err)
		os.Exit(1)
	}
	// Refuse the no-op rather than reporting "replaced 0 occurrence(s)", which
	// reads identically to success and is where a quoting bug (\\n vs \n) hides.
	if len(pl.Hunks) == 0 {
		fmt.Fprintf(os.Stderr, "rnav commit replace: no occurrences of %s%s — nothing changed\n", excerpt(oldS), inNote(scope))
		fmt.Fprint(os.Stderr, escapeHint(root, oldS, scope))
		os.Exit(1)
	}
	// Refuse an ambiguous literal: an agent naming one site whose text also occurs
	// elsewhere would otherwise rewrite every copy and learn it only from the count.
	if len(pl.Hunks) > 1 && !all {
		fmt.Fprintf(os.Stderr, "rnav commit replace: the old text matches %d sites — nothing written. Widen --old until it is unique, narrow --in, or pass --all to replace every one:\n", len(pl.Hunks))
		for i, h := range pl.Hunks {
			if i == 10 {
				fmt.Fprintf(os.Stderr, "  … %d more\n", len(pl.Hunks)-i)
				break
			}
			fmt.Fprintf(os.Stderr, "  %s:%d  %s\n", relPath(h.File, root), h.Line, h.Text)
		}
		os.Exit(1)
	}
	before := snapshot(pl)
	n, err := pl.Apply("") // empty mask = accept all
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved? re-plan):", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "replaced %d occurrence(s)%s\n", n, inNote(scope))
	afterCommit(root, before, verify, true)
}

// runCommitCreate writes a new file atomically (creating parent dirs).
func runCommitCreate(args []string) {
	checkCmdFlags("commit create", args)
	args, verify := takeVerify(args)
	args, content := takeFlagValue(args, "--content")
	// args is now [create, <path>]
	if len(args) < 2 {
		fmt.Fprintln(os.Stderr, "rnav commit: usage: commit create <path> --content <text|@file>")
		os.Exit(2)
	}
	path := args[1]
	root := mustWd("commit")
	abs := path
	if !filepath.IsAbs(path) {
		cwd, err := os.Getwd()
		if err != nil {
			fmt.Fprintln(os.Stderr, "rnav commit:", err)
			os.Exit(1)
		}
		abs = filepath.Join(cwd, path) // a new file: relative to where the caller stands
	}
	body := []byte(loadArg("commit", "--content", content))
	if err := atomic.WriteFile(abs, body); err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit:", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "created %s (%d bytes)\n", path, len(body))
	runVerify(root, verify, []string{abs})
}

// replaceFlags pulls --old/--new/--in (each value may be @file, @- for stdin)
// from a replace command's args. cmd labels diagnostics ("plan" / "commit").
func replaceFlags(cmd string, args []string) (oldS, newS, scope string) {
	args, scope = takeScope(mustWd(cmd), args)
	args, o := takeFlagValue(args, "--old")
	_, n := takeFlagValue(args, "--new")
	return loadArg(cmd, "--old", o), loadArg(cmd, "--new", n), scope
}

// stdinArg caches the stdin payload so `--old @- --new @-` can't silently hand
// the same drained pipe to both (the second read would come back empty).
var stdinArg struct {
	data string
	read bool
}

// loadArg resolves a flag value that may reference a file: `@path` loads the
// file, `@-` reads stdin (a heredoc, which is the ergonomic way to pass
// multi-line C with embedded quotes and Unicode), and `@@x` is a literal `@x`.
//
// An unreadable @file is a hard error, never a fallback to the literal text.
// Returning the literal made a typo'd or missing path indistinguishable from a
// successful no-op — `plan --old @/tmp/gone.txt` reported "0 occurrence(s)" and
// then printed the commit command, as if the repo simply didn't contain the
// text. "Couldn't read your input" and "input read, no matches" are different
// answers and must not print the same way.
func loadArg(cmd, flag, v string) string {
	switch {
	case strings.HasPrefix(v, "@@"):
		return v[1:] // escaped: literal value that starts with '@'
	case v == "@-":
		if stdinArg.read {
			return stdinArg.data // same payload, not a drained second read
		}
		data, err := io.ReadAll(os.Stdin)
		if err != nil {
			fmt.Fprintf(os.Stderr, "rnav %s: %s @- could not read stdin: %v\n", cmd, flag, err)
			os.Exit(2)
		}
		stdinArg.data, stdinArg.read = string(data), true
		return stdinArg.data
	case strings.HasPrefix(v, "@"):
		data, err := os.ReadFile(v[1:])
		if err != nil {
			fmt.Fprintf(os.Stderr, "rnav %s: %s %s could not be read: %v\n", cmd, flag, v, err)
			fmt.Fprintf(os.Stderr, "  (@path loads a file, @- reads stdin, @@%s passes a literal %q)\n", v[1:], v)
			os.Exit(2)
		}
		return string(data)
	}
	return v
}

// firstPositional returns the first non-flag arg (the intent verb), or "".
func firstPositional(args []string) string {
	for _, a := range args {
		if !strings.HasPrefix(a, "-") {
			return a
		}
	}
	return ""
}

// mustWd returns the repo root every command works against: the nearest
// ancestor of the working directory that holds a .git entry (a directory, or
// the file a worktree/submodule carries), else the working directory itself.
// Rooting at the repo — not the cwd — is what keeps a rename's ballot total when
// rnav runs from a subdirectory; a cwd-rooted walk would silently drop every
// site outside it. Paths the caller types are still cwd-relative (rebaseArg).
func mustWd(cmd string) string {
	cwd, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav "+cmd+":", err)
		os.Exit(1)
	}
	return repoRoot(cwd)
}

// repoRoot walks up from dir to the nearest directory containing .git.
func repoRoot(dir string) string {
	for d := dir; ; {
		if _, err := os.Lstat(filepath.Join(d, ".git")); err == nil {
			return d
		}
		parent := filepath.Dir(d)
		if parent == d {
			return dir
		}
		d = parent
	}
}

// rebaseArg turns a path the caller typed relative to the working directory
// into one relative to the repo root (mustWd), in slash form. It accepts a bare
// path or an address with a `:suffix` (file:Symbol, file:10-20), relative or
// absolute, and on Windows with backslashes (`internal\plan`, `C:\repo\x.go:Sym`
// — the drive letter's colon is not the address separator). Anything that
// doesn't name an existing path under the root — a symbol name, a glob, a path
// outside the repo — comes back unchanged.
func rebaseArg(root, arg string) string {
	if arg == "" {
		return arg
	}
	cwd, err := os.Getwd()
	if err != nil {
		return arg
	}
	return rebaseArgFrom(root, cwd, arg)
}

func rebaseArgFrom(root, cwd, arg string) string {
	rebase := func(p string) (string, bool) {
		p = rpath.FromUser(p)
		abs := p
		if !filepath.IsAbs(p) {
			abs = filepath.Join(cwd, p)
		}
		if _, err := os.Lstat(abs); err != nil {
			return "", false
		}
		rel, err := rpath.Rel(root, abs)
		if err != nil || rel == ".." || strings.HasPrefix(rel, "../") {
			return "", false
		}
		return rel, true
	}
	if r, ok := rebase(arg); ok {
		return r
	}
	if file, rest, ok := cutAddr(arg); ok && file != "" {
		if r, ok := rebase(file); ok {
			return r + ":" + rest
		}
	}
	return arg
}

// cutAddr splits an address at the colon that ends its file part — file:Symbol,
// file:N, file:a-b — stepping over a Windows drive letter, so an absolute path
// outside the repo (C:\other\x.go:Sym, C:/other/x.go:Sym) keeps its drive.
// found is false when there is no address part.
func cutAddr(s string) (file, rest string, found bool) {
	skip := 0
	if len(s) >= 3 && s[1] == ':' && (s[2] == '\\' || s[2] == '/') &&
		('a' <= s[0] && s[0] <= 'z' || 'A' <= s[0] && s[0] <= 'Z') {
		skip = 2
	}
	i := strings.IndexByte(s[skip:], ':')
	if i < 0 {
		return s, "", false
	}
	return s[:skip+i], s[skip+i+1:], true
}

// chdirRoot moves into the repo root once a command's path arguments have been
// rebased (rebaseArg), so handlers that open those paths directly see them
// relative to the root they were rebased onto.
func chdirRoot(cmd, root string) {
	if err := os.Chdir(root); err != nil {
		fmt.Fprintln(os.Stderr, "rnav "+cmd+":", err)
		os.Exit(1)
	}
}

// takeScope pulls the --in value and rebases it onto the repo root.
// takeScope takes --in: repeatable, and each value may be a comma-separated
// list (--in pkg/a,pkg/b), so several scopes don't have to be space-separated
// — where the second would read as a search pattern. The result joins the
// rebased scopes with commas; plan.InScope matches any of them.
func takeScope(root string, args []string) ([]string, string) {
	var scopes []string
	args, vals := takeFlagValues(args, "--in")
	for _, v := range vals {
		for _, s := range strings.Split(v, ",") {
			if s = strings.TrimSpace(s); s != "" {
				scopes = append(scopes, rebaseArg(root, s))
			}
		}
	}
	return args, strings.Join(scopes, ",")
}

func inNote(scope string) string {
	if scope == "" {
		return ""
	}
	return " --in " + scope
}

// parseRenameIntent extracts Old/New from either form:
//
//	rename Old --to New     (shell-safe; preferred)
//	rename Old->New         (must be quoted in a shell — '>' is redirection)
func parseRenameIntent(cmd string, args []string, toNew string) (oldName, newName string) {
	usage := func() {
		fmt.Fprintf(os.Stderr, "rnav %s: usage: %s rename Old --to New%s  (or quoted 'Old->New')\n",
			cmd, cmd, map[string]string{"commit": " <mask> [--verify]"}[cmd])
		os.Exit(2)
	}
	if len(args) < 2 || args[0] != "rename" {
		usage()
	}
	if toNew != "" { // rename Old --to New
		return args[1], toNew
	}
	o, n, err := plan.ParseRename(args[1]) // rename Old->New
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav "+cmd+":", err)
		usage()
	}
	return o, n
}

// takeFlagValue removes `--flag value` from args and returns the remaining args
// plus the value ("" if absent).
// takeFlagValues is takeFlagValue for a repeatable flag: all its values, in order.
func takeFlagValues(args []string, flag string) (rest []string, values []string) {
	for i := 0; i < len(args); i++ {
		if args[i] == flag && i+1 < len(args) {
			values = append(values, args[i+1])
			i++
			continue
		}
		rest = append(rest, args[i])
	}
	return rest, values
}

func takeFlagValue(args []string, flag string) (rest []string, value string) {
	for i := 0; i < len(args); i++ {
		if args[i] == flag && i+1 < len(args) {
			value = args[i+1]
			i++ // skip the value
			continue
		}
		rest = append(rest, args[i])
	}
	return rest, value
}

// takeFlag removes a boolean --flag from args and reports whether it was present.
func takeFlag(args []string, flag string) (rest []string, present bool) {
	for _, a := range args {
		if a == flag {
			present = true
			continue
		}
		rest = append(rest, a)
	}
	return rest, present
}

// renameFlags renders the --in/--round flags back into the commit hint so the
// agent commits with the same scope the plan used (ids only align if so).
func renameFlags(scope, round string, substring bool) string {
	s := ""
	if scope != "" {
		s += " --in " + scope
	}
	if round != "" {
		s += " --round " + round
	}
	if substring {
		s += " --substring"
	}
	return s
}

// wordOnly keeps only the lines where the pattern occurs on a word boundary.
// `refs` is name-based and bounded; `files` is literal and unbounded; between
// them there was no cell for "bounded, but not a symbol" — which is what a
// struct-member sweep needs ('->D' without also taking '->Data'). A boundary is
// required only on the sides where the pattern itself ends in a word character,
// so a pattern like "->D" constrains its right edge and leaves its left alone.
func wordOnly(lines []search.LineMatch, pattern string) []search.LineMatch {
	if pattern == "" {
		return lines
	}
	isWord := func(c byte) bool {
		return c == '_' || (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
	}
	boundLeft, boundRight := isWord(pattern[0]), isWord(pattern[len(pattern)-1])
	var keep []search.LineMatch
	for _, l := range lines {
		for i := 0; i <= len(l.Text)-len(pattern); {
			j := strings.Index(l.Text[i:], pattern)
			if j < 0 {
				break
			}
			at := i + j
			end := at + len(pattern)
			okLeft := !boundLeft || at == 0 || !isWord(l.Text[at-1])
			okRight := !boundRight || end == len(l.Text) || !isWord(l.Text[end])
			if okLeft && okRight {
				keep = append(keep, l)
				break
			}
			i = at + 1
		}
	}
	return keep
}

func readLineRange(file string, lo, hi int) string {
	data, err := os.ReadFile(file)
	if err != nil {
		return ""
	}
	lines := strings.Split(string(data), "\n")
	if lo < 1 {
		lo = 1
	}
	if hi > len(lines) {
		hi = len(lines)
	}
	if lo > hi {
		return ""
	}
	return strings.Join(lines[lo-1:hi], "\n")
}

// outlineFloor is the file length below which `focus <file>` prints the source
// instead of the outline. A 47-line header's outline never repays the extra
// round trip it costs to then read the declarations.
const outlineFloor = 100

// lineCount reports the number of real lines in a file (a trailing newline does
// not add a phantom last line). ok is false if the file can't be read or is empty.
func lineCount(file string) (int, bool) {
	data, err := os.ReadFile(file)
	if err != nil || len(data) == 0 {
		return 0, false
	}
	n := strings.Count(string(data), "\n")
	if !strings.HasSuffix(string(data), "\n") {
		n++
	}
	return n, true
}

func focusOutline(ctx context.Context, od *ondemand.OnDemand, file string) {

	syms, err := od.GetSymbolsByFile(ctx, file)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav focus:", err)
		os.Exit(1)
	}
	// A file rnav can't outline usefully answered with an empty list, and the
	// only follow-up to an empty list is a raw line read — which is how a
	// Makefile or a README pushed the agent back out to `sed -n '1,70p'`. Two
	// cases, one remedy: no symbols at all (build files, docs, config), or a
	// file short enough that the outline is strictly less informative than the
	// code it summarises. Render the source; one call, one answer.
	if n, ok := lineCount(file); ok && (len(syms) == 0 || n <= outlineFloor) {
		focusLines(file, fmt.Sprintf("1-%d", n))
		why := fmt.Sprintf("%d symbols", len(syms))
		if len(syms) == 0 {
			why = "no symbols indexed"
		}
		fmt.Fprintf(os.Stderr, "\n%s — %d lines, %s; showed source\n", file, n, why)
		if ondemand.FileScoped(file) && len(syms) > 0 {
			// A YAML/ERB address is a synthesized path the source never spells
			// out (jobs.deploy.steps[Verify rollout]); list them so the next
			// read or edit can use one instead of the line numbers above.
			fmt.Fprintf(os.Stderr, "addresses (rnav focus %s):\n", shellAddr(file, "<name>"))
			tw := tabwriter.NewWriter(os.Stderr, 0, 4, 2, ' ', 0)
			for _, s := range syms {
				fmt.Fprintf(tw, "  %d\t%s\t%s\n", s.StartLine, s.Type, s.Name)
			}
			tw.Flush()
		}
		return
	}
	// Show the one-line signature (params, return, receiver) rather than a bare
	// name, so the outline answers "what's the shape of this file" in one call
	// instead of forcing a follow-up `focus file:Symbol` per symbol.
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	scoped := ondemand.FileScoped(file)
	for _, s := range syms {
		sig := s.Name // a file-scoped name is the address; its source line is just `key:`
		if !scoped {
			sig = oneLine(ondemand.ExtractSignatureCtx(ctx, s))
		}
		fmt.Fprintf(tw, "%d\t%s\t%s\n", s.StartLine, s.Type, sig)
	}
	tw.Flush()
	fmt.Fprintf(os.Stderr, "\n%s — %d symbols\n", file, len(syms))
}

// oneLine collapses a (possibly multi-line) signature to its first line, trimmed,
// so each symbol occupies exactly one outline row.
func oneLine(s string) string {
	if i := strings.IndexByte(s, '\n'); i >= 0 {
		s = s[:i]
	}
	return strings.TrimSpace(s)
}

// isLineRange reports whether s looks like "a-b" (two line numbers).
// isLineNumber reports whether s is a bare line number (file:N). No
// identifier starts with a digit, so it can't shadow a symbol.
func isLineNumber(s string) bool {
	n, err := strconv.Atoi(s)
	return err == nil && n > 0
}

func isLineRange(s string) bool {
	a, b, ok := strings.Cut(s, "-")
	if !ok {
		return false
	}
	_, ea := strconv.Atoi(a)
	_, eb := strconv.Atoi(b)
	return ea == nil && eb == nil
}

// focusRangeHint nudges the reader off volatile line addresses: it names the
// symbol enclosing the range and prints the durable handle to re-address by.
// Line numbers drift the moment you edit above them; `file:Symbol` re-resolves
// by identity and survives (docs/history.md §7). Uses enclosingSymbol, not
// GetContainerAt: containers are only classes/structs/enums, so a container
// lookup finds nothing for a free function — which silently disabled this hint
// across every C and Go file, exactly where the drift bites. Best-effort —
// silent if no symbol encloses the range (top-of-file imports, prose, data).
func focusRangeHint(ctx context.Context, od *ondemand.OnDemand, root, file, rng string) {
	a, _, _ := strings.Cut(rng, "-")
	lo, err := strconv.Atoi(a)
	if err != nil {
		return
	}
	sym := enclosingSymbol(ctx, od, file, lo)
	if sym == nil {
		return
	}
	fmt.Fprintf(os.Stderr, "hint: these lines are inside %s %s — address as %s to survive edits (line numbers drift)\n",
		sym.Type, sym.Name, shellAddr(relPath(sym.File, root), sym.Name))
}

func focusLines(file, rng string) {
	a, b, _ := strings.Cut(rng, "-")
	lo, _ := strconv.Atoi(a)
	hi, _ := strconv.Atoi(b)
	data, err := os.ReadFile(file)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav focus:", err)
		os.Exit(1)
	}
	lines := strings.Split(string(data), "\n")
	if lo < 1 {
		lo = 1
	}
	if hi > len(lines) {
		hi = len(lines)
	}
	for i := lo; i <= hi; i++ {
		// A CRLF file's lines keep their \r in the file; the display drops it.
		fmt.Printf("%d\t%s\n", i, strings.TrimSuffix(lines[i-1], "\r"))
	}
}

// hitSymbol names the symbol enclosing a search hit, formatted for the address
// column. A hit otherwise hands the reader a bare line number, and the shortest
// path from a line number to surrounding context is a raw `sed` — so search
// output leaks the loop back into the shell. The enclosing symbol is something
// the tool already knows (it drives `plan --expand`); surfacing it next to the
// hit makes the obvious next command `rnav focus file:Symbol`. Empty when no
// symbol encloses the line — top-of-file imports, and prose or data files, which
// have no addresses at all.
func hitSymbol(ctx context.Context, od *ondemand.OnDemand, file string, line int) string {
	sym := enclosingSymbol(ctx, od, file, line)
	if sym == nil {
		return ""
	}
	return " [" + sym.Name + "]"
}

// padSpan widens a line span by n lines on each side, clamped at line 1. The
// upper end is left unclamped — focusLines clamps it to end-of-file.
func padSpan(lo, hi, n int) (int, int) {
	lo -= n
	if lo < 1 {
		lo = 1
	}
	return lo, hi + n
}

// parseLineRange splits an already-validated "a-b" (see isLineRange).
func parseLineRange(rng string) (lo, hi int) {
	a, b, _ := strings.Cut(rng, "-")
	lo, _ = strconv.Atoi(a)
	hi, _ = strconv.Atoi(b)
	return lo, hi
}

// symbolRange resolves "Sym1-Sym2" against file, returning the endpoint symbols
// ordered by line. Reports false unless both halves name a symbol in the file,
// so a hyphenated identifier (Clojure, Lisp, CSS custom properties) that failed
// a direct lookup falls through to the normal not-found error instead of being
// silently mis-split.
func symbolRange(ctx context.Context, od *ondemand.OnDemand, file, spec string) (*ondemand.SymbolInfo, *ondemand.SymbolInfo, bool) {
	a, b, ok := strings.Cut(spec, "-")
	if !ok {
		return nil, nil, false
	}
	s1, e1 := od.GetSymbol(ctx, file, a)
	s2, e2 := od.GetSymbol(ctx, file, b)
	if e1 != nil || e2 != nil || s1 == nil || s2 == nil {
		return nil, nil, false
	}
	if s1.StartLine > s2.StartLine {
		s1, s2 = s2, s1
	}
	return s1, s2, true
}

// printSymbolSpan reads the contiguous region two symbols span — the "read this
// whole region" case, where the train of thought is several adjacent symbols and
// `file:Symbol` is too narrow. Rendered numbered (the span crosses symbol
// boundaries, so line numbers are the only honest framing) under a header naming
// both endpoints, which stay valid as addresses after the numbers drift.
func printSymbolSpan(s1, s2 *ondemand.SymbolInfo, root string, pad int) {
	lo, hi := padSpan(int(s1.StartLine), int(s2.EndLine), pad)
	fmt.Printf("%s:%d-%d  %s %s … %s %s\n", relPath(s1.File, root), lo, hi,
		s1.Type, displayName(*s1), s2.Type, displayName(*s2))
	focusLines(s1.File, fmt.Sprintf("%d-%d", lo, hi))
}

// window is an inclusive line region.
type window struct{ lo, hi int }

// mergeWindows expands each hit line into a ±n window and merges overlapping or
// touching ones, so a run of hits inside one function reads as a single region
// instead of reprinting the same lines once per hit.
func mergeWindows(hits []int, n int) []window {
	var out []window
	for _, h := range hits {
		lo, hi := padSpan(h, h, n)
		if len(out) > 0 && lo <= out[len(out)-1].hi+1 {
			if hi > out[len(out)-1].hi {
				out[len(out)-1].hi = hi
			}
			continue
		}
		out = append(out, window{lo, hi})
	}
	return out
}

// spanSymbols names the distinct symbols a line region overlaps, in file order —
// the region's durable handles, so even a neighbourhood read ends in addresses
// rather than in the line numbers it was printed with.
func spanSymbols(ctx context.Context, od *ondemand.OnDemand, file string, lo, hi int) []string {
	syms, err := od.GetSymbolsByFile(ctx, file)
	if err != nil {
		return nil
	}
	sort.SliceStable(syms, func(i, j int) bool { return syms[i].StartLine < syms[j].StartLine })
	var out []string
	seen := map[string]bool{}
	for _, s := range syms {
		if int(s.StartLine) > hi || int(s.EndLine) < lo || seen[s.Name] {
			continue
		}
		seen[s.Name] = true
		out = append(out, s.Name)
	}
	return out
}

// fileLineCount counts lines in path (0 if unreadable) so a padded region's
// header doesn't advertise a range that runs past end-of-file.
func fileLineCount(path string) int {
	data, err := os.ReadFile(path)
	if err != nil {
		return 0
	}
	return len(strings.Split(string(data), "\n"))
}

// filesContext prints a neighbourhood around each fulltext hit instead of the
// bare matching line — "show me the 30 lines around this match", which spans
// several symbols and one train of thought, and is otherwise the last thing
// driving an agent back to `sed`. Windows merge per file, and each region is
// headed by the symbols it covers.
func filesContext(ctx context.Context, od *ondemand.OnDemand, root string, lines []search.LineMatch, n int, pattern, mode string) {
	const regionCap = 20 // neighbourhoods are big; cap regions, and say so

	byFile := map[string][]int{}
	var order []string
	for _, l := range lines {
		if _, seen := byFile[l.Path]; !seen {
			order = append(order, l.Path)
		}
		byFile[l.Path] = append(byFile[l.Path], l.Line)
	}

	shown, suppressed := 0, 0
	for _, path := range order {
		hits := byFile[path]
		sort.Ints(hits)
		nl := fileLineCount(path)
		for _, w := range mergeWindows(hits, n) {
			if shown >= regionCap {
				suppressed++
				continue
			}
			shown++
			hi := w.hi
			if nl > 0 && hi > nl {
				hi = nl
			}
			label := ""
			if names := spanSymbols(ctx, od, path, w.lo, hi); len(names) > 0 {
				label = "  [" + strings.Join(names, ", ") + "]"
			}
			fmt.Printf("\n%s:%d-%d%s\n", relPath(path, root), w.lo, hi, label)
			focusLines(path, fmt.Sprintf("%d-%d", w.lo, hi))
		}
	}
	more := ""
	if suppressed > 0 {
		more = fmt.Sprintf(" — %d more region(s) suppressed, narrow the pattern", suppressed)
	}
	fmt.Fprintf(os.Stderr, "\n%d regions (±%d lines), %d matches in %d files (%s: %q)%s\n",
		shown, n, len(lines), len(order), mode, pattern, more)
}

// checkFlags exits 2 on any argument that looks like a flag but is not one of
// this command's own. valueFlags take the next argument as their value (which
// is skipped, so `--old -x` is fine); `--verify` and `--verify=…` are always
// allowed; `--` ends flag parsing. Unknown flags used to fall through silently:
// a typo'd `--verfy` applied the edit, skipped the build check and exited 0.
func checkFlags(cmd string, args []string, valueFlags, boolFlags []string) {
	checkFlagsIn(cmd, args, valueFlags, boolFlags, false)
}

// checkFlagsIn is checkFlags; with dashArgs a lone "-x" is a positional
// argument and only "--x" is checked.
func checkFlagsIn(cmd string, args []string, valueFlags, boolFlags []string, dashArgs bool) {
	isIn := func(a string, set []string) bool {
		for _, s := range set {
			if a == s {
				return true
			}
		}
		return false
	}
	for i := 0; i < len(args); i++ {
		a := args[i]
		switch {
		case a == "--":
			return
		case isIn(a, valueFlags):
			i++
		case isIn(a, boolFlags), strings.HasPrefix(a, "--verify=") && isIn("--verify", boolFlags):
		case dashArgs && !strings.HasPrefix(a, "--"):
		case len(a) > 1 && a[0] == '-':
			known := append(append([]string{}, valueFlags...), boolFlags...)
			hint := ""
			if cmd == "files" {
				hint = "; to search for text that starts with '-', put it after --: rnav files -- " + a
			}
			fmt.Fprintf(os.Stderr, "rnav %s: unknown flag %q (accepts %s)%s\n", cmd, a, strings.Join(known, ", "), hint)
			os.Exit(2)
		}
	}
}

// checkMask validates a positional vote against the ballot it votes on: only
// '1' (apply), '0' (skip) and '?' (unsure — skipped at commit, §6.3); no longer
// than the ballot; and covering every code candidate. A short mask still
// auto-rejects the comment/string tail, but one that stops inside the code
// candidates is almost always a miscount, and used to skip real sites silently.
// It exits 2 on a refused mask. The rules are votemask.CheckMask, generated
// from spec/RnavCore/Mask.lean (proved in spec/Proofs/Mask.lean).
func checkMask(cmd, mask string, pl *plan.Plan) {
	if msg := maskProblem(mask, pl); msg != "" {
		fmt.Fprintf(os.Stderr, "rnav %s: %s\n", cmd, msg)
		os.Exit(2)
	}
}

// maskProblem is checkMask's verdict: "" for a mask that may be applied to
// pl, else why not. The decision is votemask.CheckMask's (generated, proved);
// this only words it.
func maskProblem(mask string, pl *plan.Plan) string {
	classes := make([]string, len(pl.Hunks))
	for i, h := range pl.Hunks {
		classes[i] = h.Class
	}
	res := votemask.CheckMask([]byte(mask), classes)
	if res.IsNone() {
		return ""
	}
	switch e := res.Value().(type) {
	case votemask.MaskErrorBadChar:
		i := e.Pos.Int()
		c, _ := utf8.DecodeRuneInString(mask[i:])
		return fmt.Sprintf("mask %q has %q at position %d — a mask is one of 0, 1 or ? per candidate. Nothing applied.", mask, c, i)
	case votemask.MaskErrorTooLong:
		return fmt.Sprintf("mask has %s votes but the ballot has %s candidates — it was voted on a different ballot. Nothing applied; re-run plan and re-vote.", e.Votes, e.Cands)
	case votemask.MaskErrorShortOfCode:
		return fmt.Sprintf("mask has %s votes but there are %s code candidates — vote every code candidate (0 to skip one); only the comment/string tail may be left off. Nothing applied.", e.Votes, e.NCode)
	}
	return fmt.Sprintf("mask %q refused. Nothing applied.", mask)
}

// langIs reports whether file is in language id (by ID or display name, any
// case: go, typescript, "C++", ...).
func langIs(file, id string) bool {
	c := langspec.ByPath(file)
	return c != nil && (strings.EqualFold(c.ID, id) || strings.EqualFold(c.DisplayName, id))
}

// doubtfulTail returns the comment/string hunks whose class the classifier may
// have got wrong: on the same line as a code hunk (a quote or comment marker
// misread mid-line splits the line), or inside a string/comment that never
// closed. --code refuses to decide those for the agent.
func doubtfulTail(pl *plan.Plan) []plan.Hunk {
	// lastCode is the offset of the last code occurrence on each file:line.
	// A misread string or comment start hides the code *after* it, so a
	// comment occurrence past every code occurrence on its line (the common
	// `x := f() // f again`) cannot be hiding one; anything else on a line
	// with code is in doubt.
	lastCode := map[string]int{}
	for _, h := range pl.Hunks {
		if h.Class == "code" {
			k := fmt.Sprintf("%s:%d", h.File, h.Line)
			if off, ok := lastCode[k]; !ok || h.Offset > off {
				lastCode[k] = h.Offset
			}
		}
	}
	var out []plan.Hunk
	for _, h := range pl.Hunks {
		if h.Class == "code" {
			continue
		}
		if h.Suspect {
			out = append(out, h)
			continue
		}
		off, sameLine := lastCode[fmt.Sprintf("%s:%d", h.File, h.Line)]
		if sameLine && !(h.Class == "comment" && h.Offset > off) {
			out = append(out, h)
		}
	}
	return out
}

// doubtSummary names the doubtful ballot entries: "[3] [5] (2 comment/string occurrences)".
func doubtSummary(doubt []plan.Hunk) string {
	ids := make([]string, 0, len(doubt))
	for i, h := range doubt {
		if i == 8 {
			ids = append(ids, "…")
			break
		}
		ids = append(ids, fmt.Sprintf("[%d]", h.ID))
	}
	noun := "occurrence"
	if len(doubt) > 1 {
		noun += "s"
	}
	return fmt.Sprintf("%d comment/string %s, %s,", len(doubt), noun, strings.Join(ids, " "))
}

// doubtReason says why the classifier's split is in doubt.
func doubtReason(doubt []plan.Hunk) string {
	open, shared := false, false
	for _, h := range doubt {
		if h.Suspect {
			open = true
		} else {
			shared = true
		}
	}
	switch {
	case open && shared:
		return "on a line that also has a code occurrence, or inside a string/comment that never closes"
	case open:
		return "inside a string/comment that never closes"
	default:
		return "on a line that also has a code occurrence"
	}
}

// recordPlan caches pl's ballot fingerprint under key so a later partial-vote
// commit can check the tree hasn't moved. If the cache can't be written, say so
// now: otherwise commit's "no fresh plan" is a mystery, and re-planning fails
// the same way.
func recordPlan(root, key string, pl *plan.Plan) {
	fp := pl.Fingerprint()
	if fp == "" {
		return
	}
	dir := ondemand.HomeRnavDir(root)
	if err := plancache.Write(dir, key, fp); err != nil {
		fmt.Fprintf(os.Stderr, "warning: couldn't record this plan in %s (%v): a partial-vote commit won't find it and will say \"no fresh plan\". "+
			"Make that dir writable or set RNAV_HOME to one that is (or commit with --force to skip the freshness check).\n", dir, err)
	}
}
