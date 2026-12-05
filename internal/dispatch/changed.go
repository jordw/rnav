package dispatch

import (
	"bytes"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/rpath"
)

// runChanged answers "what did that commit / that teammate / my own session
// change?" at symbol granularity: per file, the symbols added, removed and
// modified between two revisions (or a revision and the working tree). It's the
// catch-up read before a search — a symbol someone deleted shows up here as
// `- function thumbnail_url  was <rev>:path:line`, instead of surfacing later as
// a baffling zero-hit `refs`.
//
//	rnav changed                  HEAD vs the working tree (uncommitted work)
//	rnav changed --since <rev>    <rev> vs the working tree (commits since, plus uncommitted)
//	rnav changed <rev>            one commit: <rev>^..<rev>
//	rnav changed <a>..<b>         between two revisions (<a>...<b>: from their merge base)
func runChanged(args []string) {
	checkFlags("changed", args, []string{"--since", "--in"}, []string{"--json"})
	args, asJSON := takeFlag(args, "--json")
	args, since := takeFlagValue(args, "--since")
	args, scope := takeFlagValue(args, "--in")

	cwd, err := os.Getwd() // changed finds its own git toplevel
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav changed:", err)
		os.Exit(1)
	}
	top, err := gitTop(cwd)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav changed: not a git repository:", err)
		os.Exit(1)
	}
	spec, err := parseChangedSpec(top, since, args)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav changed:", err)
		os.Exit(2)
	}
	files, err := collectChanges(top, spec)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav changed:", err)
		os.Exit(1)
	}

	// Paths print repo-relative and slash-form, like every other command (git
	// already reports them so); focus takes them from any directory. --in is
	// typed, so it is relative to where the agent stands. Resolve symlinks
	// first: git reports the real toplevel (/private/tmp on macOS), Getwd may not.
	base := cwd
	if r, err := filepath.EvalSymlinks(cwd); err == nil {
		base = r
	}
	rel := func(p string) string { return p }
	if scope != "" {
		abs := filepath.Clean(filepath.Join(base, scope))
		if filepath.IsAbs(scope) {
			abs = filepath.Clean(scope)
		}
		in := func(p string) bool {
			if p == "" {
				return false
			}
			r, err := rpath.Rel(abs, filepath.Join(top, p))
			return err == nil && r != ".." && !strings.HasPrefix(r, "../")
		}
		kept := files[:0]
		for _, f := range files {
			if in(f.Path) || in(f.OldPath) {
				kept = append(kept, f)
			}
		}
		files = kept
	}

	if asJSON {
		for _, f := range files {
			writeJSON(changedJSON(f, spec, rel))
		}
		fmt.Fprintf(os.Stderr, "%s%s\n", spec.header(), inNote(scope))
		fmt.Fprintln(os.Stderr, changedSummary(files))
		return
	}

	fmt.Printf("%s%s\n", spec.header(), inNote(scope))
	if len(files) == 0 {
		fmt.Println("no changes")
		return
	}
	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for _, f := range files {
		fmt.Fprintln(tw)
		name := rel(f.Path)
		if f.OldPath != "" && f.OldPath != f.Path {
			name = rel(f.OldPath) + " -> " + name
		}
		stat := fmt.Sprintf("+%d/-%d", f.Added, f.Deleted)
		if f.Binary {
			stat = "binary"
		}
		note := ""
		switch {
		case f.Untracked:
			note = "  (untracked)"
		case !f.Binary && !f.Supported:
			note = "  (no symbol support)"
		case !f.Binary && len(f.Symbols) == 0:
			note = "  (no symbol changes)"
		}
		fmt.Fprintf(tw, "%s %s  %s%s\n", f.Status, name, stat, note)
		for _, s := range f.Symbols {
			switch s.Change {
			case "added":
				fmt.Fprintf(tw, "  + %s\t%s\t\t%s%s\n", s.Kind, s.Name, s.addr(rel(f.Path)), s.movedNote(rel))
			case "modified":
				fmt.Fprintf(tw, "  ~ %s\t%s\t+%d/-%d\t%s\n", s.Kind, s.Name, s.Plus, s.Minus, s.addr(rel(f.Path)))
			case "removed":
				fmt.Fprintf(tw, "  - %s\t%s\t\t%s%s\n", s.Kind, s.Name, s.was(spec, rel(f.oldPath())), s.movedNote(rel))
			}
		}
	}
	tw.Flush()
	fmt.Fprintf(os.Stderr, "\n%s\n", changedSummary(files))
}

// changeSpec is the pair of trees being compared. head == "" is the working
// tree (index and unstaged edits included — `git diff <base>` semantics — plus
// untracked files).
type changeSpec struct {
	base, head string // what git is handed
	baseLabel  string // how the base is named back to the agent (was <label>:path:line)
	title      string // the header, less the working-tree note
}

func (c changeSpec) worktree() bool { return c.head == "" }

func (c changeSpec) header() string {
	if c.worktree() {
		return c.title + " (working tree: includes uncommitted and untracked changes)"
	}
	return c.title
}

// parseChangedSpec turns the argument forms into the trees to compare.
func parseChangedSpec(top, since string, args []string) (changeSpec, error) {
	var pos []string
	for _, a := range args {
		if strings.HasPrefix(a, "--") {
			return changeSpec{}, fmt.Errorf("unknown flag %s (usage: rnav changed [--since <rev> | <rev> | <a>..<b>] [--in <scope>] [--json])", a)
		}
		pos = append(pos, a)
	}
	if len(pos) > 1 || (since != "" && len(pos) > 0) {
		return changeSpec{}, errors.New("give one of --since <rev>, <rev>, or <a>..<b>")
	}
	verify := func(rev string) error {
		if _, err := git(top, "rev-parse", "--verify", "--quiet", rev+"^{commit}"); err != nil {
			return fmt.Errorf("unknown revision %q", rev)
		}
		return nil
	}
	switch {
	case since != "":
		if err := verify(since); err != nil {
			return changeSpec{}, err
		}
		return changeSpec{base: since, baseLabel: since, title: "changed since " + since}, nil
	case len(pos) == 0:
		if err := verify("HEAD"); err != nil {
			return changeSpec{}, errors.New("no commits yet (HEAD is unborn)")
		}
		return changeSpec{base: "HEAD", baseLabel: "HEAD", title: "changed since HEAD"}, nil
	}
	arg := pos[0]
	if a, b, ok := strings.Cut(arg, "..."); ok {
		a, b = orHEAD(a), orHEAD(b)
		for _, r := range []string{a, b} {
			if err := verify(r); err != nil {
				return changeSpec{}, err
			}
		}
		mb, err := git(top, "merge-base", a, b)
		if err != nil {
			return changeSpec{}, fmt.Errorf("no merge base for %s and %s", a, b)
		}
		m := strings.TrimSpace(string(mb))
		return changeSpec{base: m, head: b, baseLabel: shortRev(top, m), title: "changed " + a + "..." + b}, nil
	}
	if a, b, ok := strings.Cut(arg, ".."); ok {
		a, b = orHEAD(a), orHEAD(b)
		for _, r := range []string{a, b} {
			if err := verify(r); err != nil {
				return changeSpec{}, err
			}
		}
		return changeSpec{base: a, head: b, baseLabel: a, title: "changed " + a + ".." + b}, nil
	}
	if err := verify(arg); err != nil {
		return changeSpec{}, err
	}
	title := "changed in " + arg
	if out, err := git(top, "log", "-1", "--format=%h %s", arg); err == nil {
		title += " (" + strings.TrimSpace(string(out)) + ")"
	}
	base, label := arg+"^", arg+"^"
	if _, err := git(top, "rev-parse", "--verify", "--quiet", arg+"^{commit}^1"); err != nil {
		// A root commit: diff against the empty tree.
		out, err := gitIn(top, "", "hash-object", "-t", "tree", "--stdin")
		if err != nil {
			return changeSpec{}, err
		}
		base, label = strings.TrimSpace(string(out)), "(root)"
	}
	return changeSpec{base: base, head: arg, baseLabel: label, title: title}, nil
}

func orHEAD(r string) string {
	if r == "" {
		return "HEAD"
	}
	return r
}

func shortRev(top, rev string) string {
	if out, err := git(top, "rev-parse", "--short", rev); err == nil {
		return strings.TrimSpace(string(out))
	}
	return rev
}

// fileChange is one changed path. Paths are relative to the git toplevel.
type fileChange struct {
	Status    string // A, M, D, R (T folds into M)
	Path      string // the new path ("" never; for D, the old path)
	OldPath   string // set for renames
	Added     int
	Deleted   int
	Binary    bool
	Untracked bool
	Supported bool // rnav has a symbol parser for this file type
	Symbols   []symChange
}

func (f fileChange) oldPath() string {
	if f.OldPath != "" {
		return f.OldPath
	}
	return f.Path
}

// symChange is one symbol-level change within a file.
type symChange struct {
	Change      string // added | removed | modified
	Kind        string
	Name        string // container-qualified (Server.Start)
	Short       string // the symbol's own name — what `focus file:Name` takes
	Line        int    // new-side start line (0 for removed)
	EndLine     int
	OldLine     int    // old-side start line (0 for added)
	Plus, Minus int    // modified: body lines added / removed
	Moved       string // a removed symbol re-added in another file (or vice versa): that file
	unique      bool
}

func (s symChange) key() string { return s.Kind + "\x00" + s.Name }

func (s symChange) movedNote(rel func(string) string) string {
	switch {
	case s.Moved == "":
		return ""
	case s.Change == "removed":
		return "  (moved to " + rel(s.Moved) + ")"
	default:
		return "  (moved from " + rel(s.Moved) + ")"
	}
}

// addr is the focus address on the new side: file:Name when the name is
// unique in the file, else the symbol's line span (always resolvable).
func (s symChange) addr(file string) string {
	if s.unique {
		return shellAddr(file, s.Short)
	}
	return shellAddr(file, fmt.Sprintf("%d-%d", s.Line, s.EndLine))
}

func (s symChange) was(spec changeSpec, oldFile string) string {
	return "was " + spec.baseLabel + ":" + oldFile + ":" + strconv.Itoa(s.OldLine)
}

// collectChanges lists the changed files between spec.base and spec.head
// (or the working tree) and diffs each at symbol granularity.
func collectChanges(top string, spec changeSpec) ([]fileChange, error) {
	diffArgs := []string{"diff", "--no-ext-diff", "--no-color", "-M", "-z"}
	revs := []string{spec.base}
	if !spec.worktree() {
		revs = append(revs, spec.head)
	}
	out, err := git(top, append(append(append([]string{}, diffArgs...), "--name-status"), append(revs, "--")...)...)
	if err != nil {
		return nil, err
	}
	files := parseNameStatus(out)
	stats, err := git(top, append(append(append([]string{}, diffArgs...), "--numstat"), append(revs, "--")...)...)
	if err != nil {
		return nil, err
	}
	numstat := parseNumstat(stats)
	for i := range files {
		if st, ok := numstat[files[i].Path]; ok {
			files[i].Added, files[i].Deleted, files[i].Binary = st.added, st.deleted, st.binary
		}
	}
	if spec.worktree() {
		out, err := git(top, "ls-files", "--others", "--exclude-standard", "-z")
		if err != nil {
			return nil, err
		}
		for _, p := range splitZ(out) {
			f := fileChange{Status: "A", Path: p, Untracked: true}
			if src, err := os.ReadFile(filepath.Join(top, p)); err == nil {
				if bytes.IndexByte(src, 0) >= 0 {
					f.Binary = true
				} else {
					f.Added = countLines(src)
				}
			}
			files = append(files, f)
		}
		sort.SliceStable(files, func(i, j int) bool { return files[i].Path < files[j].Path })
	}

	for i := range files {
		f := &files[i]
		f.Supported = ondemand.Parseable(f.Path) || (f.OldPath != "" && ondemand.Parseable(f.OldPath))
		if f.Binary || !f.Supported {
			continue
		}
		var oldSrc, newSrc []byte
		if f.Status != "A" {
			if oldSrc, err = git(top, "cat-file", "blob", spec.base+":"+f.oldPath()); err != nil {
				return nil, err
			}
		}
		if f.Status != "D" {
			if spec.worktree() {
				newSrc, err = os.ReadFile(filepath.Join(top, f.Path))
			} else {
				newSrc, err = git(top, "cat-file", "blob", spec.head+":"+f.Path)
			}
			if err != nil {
				return nil, err
			}
		}
		f.Symbols = diffSymbols(f.oldPath(), oldSrc, f.Path, newSrc)
	}
	linkMoves(files)
	return files, nil
}

// linkMoves pairs a symbol removed from one file with the same (kind,
// qualified name) added in another — code moved between files, which a
// reviewer reads as one change, not a deletion plus an unrelated addition.
// Only unambiguous pairs (exactly one of each) are linked.
func linkMoves(files []fileChange) {
	type loc struct{ f, s int }
	added, removed := map[string][]loc{}, map[string][]loc{}
	for fi, f := range files {
		for si, s := range f.Symbols {
			switch s.Change {
			case "added":
				added[s.key()] = append(added[s.key()], loc{fi, si})
			case "removed":
				removed[s.key()] = append(removed[s.key()], loc{fi, si})
			}
		}
	}
	for k, rs := range removed {
		as := added[k]
		if len(rs) != 1 || len(as) != 1 || rs[0].f == as[0].f {
			continue
		}
		r, a := rs[0], as[0]
		files[r.f].Symbols[r.s].Moved = files[a.f].Path
		files[a.f].Symbols[a.s].Moved = files[r.f].oldPath()
	}
}

// parseNameStatus reads `git diff --name-status -M -z`: STATUS\0path\0, or
// Rnnn\0old\0new\0 for a rename (Cnnn for a copy).
func parseNameStatus(out []byte) []fileChange {
	toks := splitZ(out)
	var files []fileChange
	for i := 0; i < len(toks); {
		st := toks[i]
		if st == "" {
			i++
			continue
		}
		if (st[0] == 'R' || st[0] == 'C') && i+2 < len(toks) {
			files = append(files, fileChange{Status: st[:1], OldPath: toks[i+1], Path: toks[i+2]})
			i += 3
			continue
		}
		if i+1 >= len(toks) {
			break
		}
		s := st[:1]
		if s == "T" {
			s = "M"
		}
		files = append(files, fileChange{Status: s, Path: toks[i+1]})
		i += 2
	}
	return files
}

type numstatEntry struct {
	added, deleted int
	binary         bool
}

// parseNumstat reads `git diff --numstat -M -z`: "a\td\tpath\0", or for a
// rename "a\td\t\0old\0new\0". Binary files report "-\t-". Keyed by new path.
func parseNumstat(out []byte) map[string]numstatEntry {
	toks := splitZ(out)
	m := map[string]numstatEntry{}
	for i := 0; i < len(toks); i++ {
		parts := strings.SplitN(toks[i], "\t", 3)
		if len(parts) != 3 {
			continue
		}
		e := numstatEntry{binary: parts[0] == "-"}
		e.added, _ = strconv.Atoi(parts[0])
		e.deleted, _ = strconv.Atoi(parts[1])
		path := parts[2]
		if path == "" && i+2 < len(toks) {
			path = toks[i+2]
			i += 2
		}
		m[path] = e
	}
	return m
}

func splitZ(b []byte) []string {
	s := strings.TrimRight(string(b), "\x00")
	if s == "" {
		return nil
	}
	return strings.Split(s, "\x00")
}

func countLines(b []byte) int {
	if len(b) == 0 {
		return 0
	}
	n := bytes.Count(b, []byte{'\n'})
	if b[len(b)-1] != '\n' {
		n++
	}
	return n
}

// symRec is one parsed symbol with its match key and comparable text.
type symRec struct {
	s    ondemand.SymbolInfo
	qual string
	key  string
	own  []string // the symbol's own lines: nested symbols cut out, blank lines dropped
}

// symbolRecs parses src and prepares each symbol for matching. A container's
// comparable text excludes its nested symbols, so editing one method reports
// that method as modified, not also its class.
func symbolRecs(path string, src []byte) []symRec {
	if src == nil {
		return nil
	}
	syms := ondemand.ParseBytes(path, src)
	lines := strings.Split(string(src), "\n")
	scoped := ondemand.FileScoped(path)
	recs := make([]symRec, 0, len(syms))
	for i, s := range syms {
		lo, hi := int(s.StartLine), int(s.EndLine)
		if lo < 1 || hi < lo {
			continue
		}
		if hi > len(lines) {
			hi = len(lines)
		}
		cut := make([]bool, hi-lo+1)
		for j, c := range syms {
			if j == i {
				continue
			}
			cl, ch := int(c.StartLine), int(c.EndLine)
			if cl < lo || ch > hi || (cl == lo && ch == hi) || cl < 1 {
				continue
			}
			for k := cl; k <= ch; k++ {
				cut[k-lo] = true
			}
		}
		var own []string
		for k := lo; k <= hi; k++ {
			if cut[k-lo] {
				continue
			}
			if l := strings.TrimRight(lines[k-1], " \t\r"); l != "" {
				own = append(own, l)
			}
		}
		qual := s.Name
		if !scoped {
			qual = qualifiedName(syms, i)
		}
		recs = append(recs, symRec{s: s, qual: qual, key: s.Type + "\x00" + qual, own: own})
	}
	return recs
}

// qualifiedName joins the symbol's container chain (Outer.Inner.name); a
// top-level method with a receiver (Go) is qualified by it.
func qualifiedName(syms []ondemand.SymbolInfo, i int) string {
	names := []string{syms[i].Name}
	for cur, depth := syms[i].ParentIndex, 0; cur >= 0 && cur < len(syms) && cur != i && depth < 16; depth++ {
		names = append([]string{syms[cur].Name}, names...)
		cur = syms[cur].ParentIndex
	}
	if len(names) == 1 && syms[i].Receiver != "" {
		names = append([]string{syms[i].Receiver}, names...)
	}
	return strings.Join(names, ".")
}

// diffSymbols matches old and new symbols by (kind, qualified name) — in order,
// so overloads pair up positionally — and classifies each as added, removed,
// or modified (own text differs; a pure line shift compares equal).
func diffSymbols(oldPath string, oldSrc []byte, newPath string, newSrc []byte) []symChange {
	olds := symbolRecs(oldPath, oldSrc)
	news := symbolRecs(newPath, newSrc)

	byKey := map[string][]int{}
	for i, r := range olds {
		byKey[r.key] = append(byKey[r.key], i)
	}
	nameCount := map[string]int{}
	for _, r := range news {
		nameCount[r.s.Name]++
	}
	used := make([]bool, len(olds))
	var added, modified, removed []symChange
	for _, r := range news {
		sc := symChange{
			Kind: r.s.Type, Name: r.qual, Short: r.s.Name,
			Line: int(r.s.StartLine), EndLine: int(r.s.EndLine),
			unique: nameCount[r.s.Name] == 1,
		}
		if q := byKey[r.key]; len(q) > 0 {
			o := olds[q[0]]
			byKey[r.key] = q[1:]
			used[q[0]] = true
			sc.OldLine = int(o.s.StartLine)
			if !equalLines(o.own, r.own) {
				sc.Change = "modified"
				sc.Plus, sc.Minus = lineDiff(o.own, r.own)
				modified = append(modified, sc)
			}
			continue
		}
		sc.Change = "added"
		added = append(added, sc)
	}
	for i, o := range olds {
		if used[i] {
			continue
		}
		removed = append(removed, symChange{
			Change: "removed", Kind: o.s.Type, Name: o.qual, Short: o.s.Name,
			OldLine: int(o.s.StartLine),
		})
	}
	return append(append(added, modified...), removed...)
}

func equalLines(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

// lineDiff counts lines added and removed going from a to b (LCS-based, the
// same numbers a unified diff would show). Very large bodies fall back to the
// changed middle's raw sizes rather than a quadratic table.
func lineDiff(a, b []string) (plus, minus int) {
	for len(a) > 0 && len(b) > 0 && a[0] == b[0] {
		a, b = a[1:], b[1:]
	}
	for len(a) > 0 && len(b) > 0 && a[len(a)-1] == b[len(b)-1] {
		a, b = a[:len(a)-1], b[:len(b)-1]
	}
	n, m := len(a), len(b)
	if n == 0 || m == 0 || n*m > 4_000_000 {
		return m, n
	}
	prev := make([]int, m+1)
	cur := make([]int, m+1)
	for i := 1; i <= n; i++ {
		for j := 1; j <= m; j++ {
			switch {
			case a[i-1] == b[j-1]:
				cur[j] = prev[j-1] + 1
			case prev[j] >= cur[j-1]:
				cur[j] = prev[j]
			default:
				cur[j] = cur[j-1]
			}
		}
		prev, cur = cur, prev
	}
	lcs := prev[m]
	return m - lcs, n - lcs
}

func changedSummary(files []fileChange) string {
	var a, r, m int
	for _, f := range files {
		for _, s := range f.Symbols {
			switch s.Change {
			case "added":
				a++
			case "removed":
				r++
			case "modified":
				m++
			}
		}
	}
	return fmt.Sprintf("%d files changed; symbols: %d added, %d removed, %d modified", len(files), a, r, m)
}

type changedFileJSON struct {
	Schema    int              `json:"schema"`
	Status    string           `json:"status"`
	File      string           `json:"file"`
	OldFile   string           `json:"old_file,omitempty"`
	Added     int              `json:"lines_added"`
	Deleted   int              `json:"lines_deleted"`
	Binary    bool             `json:"binary,omitempty"`
	Untracked bool             `json:"untracked,omitempty"`
	Supported bool             `json:"symbols_supported"`
	Symbols   []changedSymJSON `json:"symbols"`
}

type changedSymJSON struct {
	Change  string `json:"change"`
	Kind    string `json:"kind"`
	Name    string `json:"name"`
	Address string `json:"address,omitempty"`
	Line    int    `json:"line,omitempty"`
	OldLine int    `json:"old_line,omitempty"`
	Was     string `json:"was,omitempty"`
	Moved   string `json:"moved,omitempty"` // removed: moved to this file; added: moved from it
	Plus    int    `json:"lines_added,omitempty"`
	Minus   int    `json:"lines_deleted,omitempty"`
}

func changedJSON(f fileChange, spec changeSpec, rel func(string) string) changedFileJSON {
	j := changedFileJSON{
		Schema: JSONSchema,
		Status: f.Status, File: rel(f.Path), Added: f.Added, Deleted: f.Deleted,
		Binary: f.Binary, Untracked: f.Untracked, Supported: f.Supported,
		Symbols: []changedSymJSON{},
	}
	if f.OldPath != "" && f.OldPath != f.Path {
		j.OldFile = rel(f.OldPath)
	}
	for _, s := range f.Symbols {
		sj := changedSymJSON{Change: s.Change, Kind: s.Kind, Name: s.Name, OldLine: s.OldLine}
		if s.Moved != "" {
			sj.Moved = rel(s.Moved)
		}
		if s.Change == "removed" {
			sj.Was = strings.TrimPrefix(s.was(spec, rel(f.oldPath())), "was ")
		} else {
			sj.Address, sj.Line = s.addr(rel(f.Path)), s.Line
		}
		if s.Change == "modified" {
			sj.Plus, sj.Minus = s.Plus, s.Minus
		}
		j.Symbols = append(j.Symbols, sj)
	}
	return j
}

// git runs a git command in dir and returns stdout; a failure carries git's
// stderr so a bad revision reads as git's own message.
func git(dir string, args ...string) ([]byte, error) {
	return gitIn(dir, "", args...)
}

func gitIn(dir, stdin string, args ...string) ([]byte, error) {
	cmd := exec.Command("git", append([]string{"-c", "core.quotepath=off"}, args...)...)
	cmd.Dir = dir
	cmd.Stdin = strings.NewReader(stdin)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		if msg := strings.TrimSpace(stderr.String()); msg != "" {
			return nil, fmt.Errorf("git %s: %s", args[0], msg)
		}
		return nil, fmt.Errorf("git %s: %w", args[0], err)
	}
	return out, nil
}

// gitTop is the repository toplevel containing dir.
func gitTop(dir string) (string, error) {
	out, err := git(dir, "rev-parse", "--show-toplevel")
	if err != nil {
		return "", err
	}
	// git prints C:/x/y on Windows; keep the OS form like every other path.
	return filepath.Clean(strings.TrimSpace(string(out))), nil
}
