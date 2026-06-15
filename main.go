// Command rnav is an agent-first code navigation and editing tool.
//
// rnav's job is to get an agent to the exact right code as cheaply as possible
// and make its edits safe, without doing the agent's thinking for it. See
// DESIGN.md for the full spec.
//
// The v1 command surface is locked (DESIGN.md §5). Handlers are stubbed pending
// the Phase 1 read core (DESIGN.md §13, PORTING.md); invoking a command today
// prints its place in the surface and exits non-zero.
package main

import (
	"context"
	"fmt"
	"hash/fnv"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/cmdspec"
	"github.com/jordw/rnav/internal/codeindex"
	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/plan"
	"github.com/jordw/rnav/internal/refs"
	"github.com/jordw/rnav/internal/search"
)

func main() {
	args := os.Args[1:]
	if len(args) == 0 || args[0] == "-h" || args[0] == "--help" || args[0] == "help" {
		printSurface(os.Stdout)
		return
	}

	cmd := cmdspec.Lookup(args[0])
	if cmd == nil {
		fmt.Fprintf(os.Stderr, "rnav: unknown command %q\n\n", args[0])
		printSurface(os.Stderr)
		os.Exit(2)
	}

	switch cmd.Name {
	case "orient":
		runOrient(args[1:])
		return
	case "focus":
		runFocus(args[1:])
		return
	case "refs":
		runRefs(args[1:])
		return
	case "files":
		runFiles(args[1:])
		return
	case "plan":
		runPlan(args[1:])
		return
	case "commit":
		runCommit(args[1:])
		return
	}

	// Remaining read core not yet wired — see PORTING.md.
	fmt.Fprintf(os.Stderr, "rnav %s: not implemented yet (Phase 1 — see PORTING.md)\n", cmd.Name)
	os.Exit(2)
}

// runOrient lists symbols via the on-demand structural parser (no persistent
// index, no scope). With an arg it name-searches; bare, it lists all symbols.
func runOrient(args []string) {
	address := false
	pos := ""
	for _, a := range args {
		switch {
		case a == "--address":
			address = true
		case pos == "" && !strings.HasPrefix(a, "-"):
			pos = a
		}
	}

	root, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav orient:", err)
		os.Exit(1)
	}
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
	if pos != "" {
		syms, err = od.SearchSymbols(ctx, pos)
	} else {
		syms, err = od.AllSymbols(ctx)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav orient:", err)
		os.Exit(1)
	}

	sort.Slice(syms, func(i, j int) bool {
		if syms[i].File != syms[j].File {
			return syms[i].File < syms[j].File
		}
		return syms[i].StartLine < syms[j].StartLine
	})
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for _, s := range syms {
		fmt.Fprintf(tw, "%s:%d\t%s\t%s\n", s.File, s.StartLine, s.Type, s.Name)
	}
	tw.Flush()
	fmt.Fprintf(os.Stderr, "\n%d symbols\n", len(syms))
}

// indexExtractor adapts the ondemand structural parser to the store's symbol
// extractor (ondemand.Parse → []SymbolEntry) for index building.
func indexExtractor() codeindex.SymbolExtractFn {
	return func(path string, data []byte) []codeindex.SymbolEntry {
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
	codeindex.EnsureFreshTrigram(root, od.EdrDir(), indexExtractor())
}

// resolveAddress prints the shortest unique, legible handle for a symbol
// (DESIGN.md §7): bare name if globally unique, else Receiver.name, else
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

func relPath(path, root string) string {
	if r, err := filepath.Rel(root, path); err == nil {
		return r
	}
	return path
}

// runFocus reads a region via the on-demand parser. Targets:
//
//	file:Symbol  → the symbol's body          Symbol  → resolve, then body
//	file:a-b     → that line range            file    → the file's outline
func runFocus(args []string) {
	if len(args) == 0 {
		fmt.Fprintln(os.Stderr, "rnav focus: needs a target (file | file:symbol | file:a-b | symbol)")
		os.Exit(2)
	}
	target := args[0]
	root, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav focus:", err)
		os.Exit(1)
	}
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	ensureIndex(od, root)

	file, rest, hasColon := strings.Cut(target, ":")
	switch {
	case !hasColon:
		// A file path → outline it; otherwise a bare symbol name → resolve it.
		if fi, statErr := os.Stat(target); statErr == nil && !fi.IsDir() {
			focusOutline(ctx, od, target)
			return
		}
		sym, rerr := od.ResolveSymbol(ctx, target)
		if rerr != nil || sym == nil {
			fmt.Fprintf(os.Stderr, "rnav focus: symbol %q not found\n", target)
			os.Exit(1)
		}
		printSymbol(sym)
	case isLineRange(rest):
		focusLines(file, rest)
	default:
		sym, gerr := od.GetSymbol(ctx, file, rest)
		if gerr != nil || sym == nil {
			fmt.Fprintf(os.Stderr, "rnav focus: %s not found in %s\n", rest, file)
			os.Exit(1)
		}
		printSymbol(sym)
	}
}

func printSymbol(s *ondemand.SymbolInfo) {
	fmt.Printf("%s:%d-%d  %s %s\n", s.File, s.StartLine, s.EndLine, s.Type, s.Name)
	// The lookup path carries metadata but not Body; render the source from the
	// file by line range (what a read command actually wants).
	body := s.Body
	if strings.TrimSpace(body) == "" {
		body = readLineRange(s.File, int(s.StartLine), int(s.EndLine))
	}
	fmt.Println(body)
}

// runPlan compiles a rename intent into a Plan and renders the candidate hunks
// as a ballot (DESIGN.md §5/§6): the agent votes a bit-vector, then commits.
func runPlan(args []string) {
	args, scope := takeFlagValue(args, "--in")
	args, round := takeFlagValue(args, "--round")
	args, expand := takeFlagValue(args, "--expand")
	oldName, newName := parseRenameIntent("plan", args)
	root, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav plan:", err)
		os.Exit(1)
	}
	pl, err := plan.Rename(root, oldName, newName, scope, round)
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

	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for _, h := range pl.Hunks {
		fmt.Fprintf(tw, "[%d] %s:%d\t%s\n", h.ID, h.File, h.Line, h.Text)
	}
	tw.Flush()
	flags := renameFlags(scope, round)
	wider := ""
	if pl.Total > len(pl.Hunks) {
		wider = fmt.Sprintf(" (%d more in wider rounds — re-run with --round wide|widest)", pl.Total-len(pl.Hunks))
	}
	fmt.Fprintf(os.Stderr,
		"\nplan %s — %d candidate hunks (rename %s->%s%s)%s. Vote a bit-vector, then:\n  rnav commit rename %s->%s%s <mask> [--verify]\n",
		handle(pl.Intent), len(pl.Hunks), oldName, newName, flags, wider, oldName, newName, flags)
}

// renderExpanded shows the named hunks with their enclosing symbol's full body
// (DESIGN.md §6.3 expand). spec is a comma-list of ids, or "all". This is the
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
		fmt.Printf("[%d] %s:%d  (in %s)\n", h.ID, h.File, h.Line, label)
		for _, line := range strings.Split(readLineRange(h.File, lo, hi), "\n") {
			fmt.Printf("    %s\n", line)
		}
		fmt.Println()
	}
}

// enclosingSymbol returns the smallest symbol in file whose line range contains
// line, or nil. (GetSymbolsByFile + containment — robust where GetContainerAt
// isn't.)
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
	verify := false
	var rest []string
	for _, a := range args {
		if a == "--verify" {
			verify = true
			continue
		}
		rest = append(rest, a)
	}
	rest, scope := takeFlagValue(rest, "--in")
	rest, round := takeFlagValue(rest, "--round")
	oldName, newName := parseRenameIntent("commit", rest)
	mask := ""
	if len(rest) >= 3 {
		mask = rest[2]
	}
	root, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit:", err)
		os.Exit(1)
	}
	pl, err := plan.Rename(root, oldName, newName, scope, round)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit:", err)
		os.Exit(1)
	}
	n, err := pl.Apply(mask)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved under the plan? re-plan):", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "committed %d/%d hunks: rename %s->%s\n", n, len(pl.Hunks), oldName, newName)
	if verify {
		runVerify(root)
	}
}

// parseRenameIntent extracts Old/New from `<cmd> rename Old->New ...`.
func parseRenameIntent(cmd string, args []string) (oldName, newName string) {
	if len(args) < 2 || args[0] != "rename" {
		fmt.Fprintf(os.Stderr, "rnav %s: usage: %s rename Old->New%s\n", cmd, cmd,
			map[string]string{"commit": " <mask> [--verify]"}[cmd])
		os.Exit(2)
	}
	o, n, err := plan.ParseRename(args[1])
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav "+cmd+":", err)
		os.Exit(2)
	}
	return o, n
}

// takeFlagValue removes `--flag value` from args and returns the remaining args
// plus the value ("" if absent).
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

// renameFlags renders the --in/--round flags back into the commit hint so the
// agent commits with the same scope the plan used (ids only align if so).
func renameFlags(scope, round string) string {
	s := ""
	if scope != "" {
		s += " --in " + scope
	}
	if round != "" {
		s += " --round " + round
	}
	return s
}

func handle(intent string) string {
	h := fnv.New32a()
	h.Write([]byte(intent))
	return fmt.Sprintf("%06x", h.Sum32())
}

// runVerify runs the cheapest real correctness signal after a splice
// (DESIGN.md §5): a build. The build-based check §12.0 identified as the
// trustworthy accuracy oracle, here applied inline.
func runVerify(root string) {
	if _, err := os.Stat(filepath.Join(root, "go.mod")); err != nil {
		fmt.Fprintln(os.Stderr, "verify: no go.mod — build check skipped")
		return
	}
	c := exec.Command("go", "build", "./...")
	c.Dir = root
	if out, err := c.CombinedOutput(); err != nil {
		fmt.Fprintf(os.Stderr, "verify: BUILD FAILED\n%s", out)
		os.Exit(1)
	}
	fmt.Fprintln(os.Stderr, "verify: build OK")
}

// runFiles searches file content (fulltext) or matches file paths (glob,
// auto-detected when the pattern has ** or */) — DESIGN.md §5.
func runFiles(args []string) {
	if len(args) == 0 {
		fmt.Fprintln(os.Stderr, "rnav files: needs a pattern (fulltext, or a path glob)")
		os.Exit(2)
	}
	pattern := args[0]
	root, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav files:", err)
		os.Exit(1)
	}

	glob := search.IsGlob(pattern)
	var matches []search.FileMatch
	if glob {
		matches, err = search.Glob(root, pattern)
	} else {
		matches, err = search.Fulltext(root, pattern)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav files:", err)
		os.Exit(1)
	}
	sort.Slice(matches, func(i, j int) bool { return matches[i].Path < matches[j].Path })

	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for _, m := range matches {
		if glob {
			fmt.Fprintf(tw, "%s\n", m.Path)
		} else {
			fmt.Fprintf(tw, "%s\t%d\n", m.Path, m.Count)
		}
	}
	tw.Flush()
	mode := "fulltext"
	if glob {
		mode = "glob"
	}
	fmt.Fprintf(os.Stderr, "\n%d files (%s: %q)\n", len(matches), mode, pattern)
}

// runRefs enumerates occurrences of a name, classified. Code occurrences are the
// candidates; comment/string occurrences are filtered (the §4A.2 precision
// filter). --ballot renders the §6.3 vote wire format.
func runRefs(args []string) {
	ballot := false
	target := ""
	for _, a := range args {
		switch {
		case a == "--ballot":
			ballot = true
		case target == "" && !strings.HasPrefix(a, "-"):
			target = a
		}
	}
	if target == "" {
		fmt.Fprintln(os.Stderr, "rnav refs: needs a target (file:symbol | symbol)")
		os.Exit(2)
	}
	name := target
	if i := strings.LastIndexByte(target, ':'); i >= 0 {
		name = target[i+1:]
	}

	root, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav refs:", err)
		os.Exit(1)
	}
	occ, err := refs.Find(root, name)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav refs:", err)
		os.Exit(1)
	}

	var code []refs.Occurrence
	var nComment, nString int
	for _, o := range occ {
		switch o.Class {
		case refs.Code:
			code = append(code, o)
		case refs.Comment:
			nComment++
		case refs.String:
			nString++
		}
	}

	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	if ballot {
		for i, o := range code {
			fmt.Fprintf(tw, "[%d] %s:%d\tkind=code\n", i, o.File, o.Line)
			fmt.Fprintf(tw, "  %s\n", o.Text)
		}
	} else {
		for _, o := range code {
			fmt.Fprintf(tw, "%s:%d\t%s\n", o.File, o.Line, o.Text)
		}
	}
	tw.Flush()
	fmt.Fprintf(os.Stderr, "\n%s: %d code candidates (filtered %d comment + %d string by classification)\n",
		name, len(code), nComment, nString)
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

func focusOutline(ctx context.Context, od *ondemand.OnDemand, file string) {
	syms, err := od.GetSymbolsByFile(ctx, file)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav focus:", err)
		os.Exit(1)
	}
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for _, s := range syms {
		fmt.Fprintf(tw, "%d\t%s\t%s\n", s.StartLine, s.Type, s.Name)
	}
	tw.Flush()
	fmt.Fprintf(os.Stderr, "\n%s — %d symbols\n", file, len(syms))
}

// isLineRange reports whether s looks like "a-b" (two line numbers).
func isLineRange(s string) bool {
	a, b, ok := strings.Cut(s, "-")
	if !ok {
		return false
	}
	_, ea := strconv.Atoi(a)
	_, eb := strconv.Atoi(b)
	return ea == nil && eb == nil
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
		fmt.Printf("%d\t%s\n", i, lines[i-1])
	}
}

func printSurface(w io.Writer) {
	fmt.Fprintln(w, "rnav — agent-first code navigation and editing (see DESIGN.md)")
	fmt.Fprintln(w, "\nUsage: rnav <command> [args] [flags]")

	cats := []struct {
		cat   cmdspec.Category
		title string
	}{
		{cmdspec.CategoryRead, "Read (pure)"},
		{cmdspec.CategoryEdit, "Edit (plan -> commit)"},
		{cmdspec.CategoryMeta, "Meta"},
	}

	tw := tabwriter.NewWriter(w, 0, 4, 2, ' ', 0)
	for _, c := range cats {
		fmt.Fprintf(tw, "\n%s\n", c.title)
		for _, cmd := range cmdspec.Registry {
			if cmd.Category != c.cat {
				continue
			}
			usage := cmd.Name
			if cmd.Args != "" {
				usage += " " + cmd.Args
			}
			fmt.Fprintf(tw, "  %s\t%s\n", usage, cmd.Summary)
		}
	}
	tw.Flush()
}
