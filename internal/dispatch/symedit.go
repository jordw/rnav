package dispatch

// Symbol-addressed edits: replace a whole symbol, scope a literal replace to
// one symbol, or insert code next to one — without quoting the code that is
// already there. An agent names `file:Symbol` (or `file:N`, or a bare file)
// the way every read and every hit already prints it.

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"regexp"
	"strings"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/plan"
)

// editAddr is a resolved edit target: a file, a line in it, or a symbol in it.
type editAddr struct {
	file string // absolute
	rel  string // repo-relative, for messages
	line int    // file:N
	sym  *ondemand.SymbolInfo
}

func (a editAddr) String() string {
	switch {
	case a.sym != nil:
		return shellAddr(a.rel, a.sym.Name)
	case a.line > 0:
		return fmt.Sprintf("%s:%d", a.rel, a.line)
	}
	return a.rel
}

// resolveEditAddr resolves file, file:N or file:Symbol (repo-relative or
// absolute). An ambiguous symbol name prints the candidates.
func resolveEditAddr(root, addr string) (editAddr, error) {
	file, rest, _ := strings.Cut(addr, ":")
	a := editAddr{file: resolveFile(root, file)}
	a.rel = relPath(a.file, root)
	if fi, err := os.Stat(a.file); err != nil || fi.IsDir() {
		return a, fmt.Errorf("%s is not a file", file)
	}
	switch {
	case rest == "":
		return a, nil
	case isLineNumber(rest):
		fmt.Sscanf(rest, "%d", &a.line)
		return a, nil
	}
	od := ondemand.NewOnDemand(root)
	s, err := od.GetSymbol(context.Background(), a.file, rest)
	if err != nil || s == nil {
		if ballot := ambiguityBallot(err, root); ballot != "" {
			return a, fmt.Errorf("%q names more than one symbol in %s:\n%s", rest, a.rel, ballot)
		}
		return a, fmt.Errorf("no symbol %q in %s (`rnav focus %s` outlines it)", rest, a.rel, a.rel)
	}
	a.sym = s
	return a, nil
}

// symbolScope reports whether a replace scope is file:Symbol (not a file, a
// directory, a line or a line range) and resolves it.
func symbolScope(root, scope string) (editAddr, bool) {
	file, rest, ok := strings.Cut(scope, ":")
	if !ok || rest == "" || strings.Contains(scope, ",") || isLineNumber(rest) || isLineRange(rest) {
		return editAddr{}, false
	}
	if fi, err := os.Stat(resolveFile(root, file)); err != nil || fi.IsDir() {
		return editAddr{}, false
	}
	a, err := resolveEditAddr(root, scope)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit replace:", err)
		os.Exit(1)
	}
	return a, true
}

// commitSymbolReplace handles `commit replace --in file:Symbol`: with no
// --old, the symbol's lines are replaced by --new; with --old, the literal
// must match exactly once inside the symbol, so it only has to be unique there.
//
// The symbol's leading block — the doc comment, decorators and attributes
// directly above it — stays, unless --new itself starts with such a line:
// then --new brings its own and the old block is replaced too, so a rewrite
// that includes the doc comment never duplicates it.
func commitSymbolReplace(root string, a editAddr, oldS, newS, verify string, all bool) {
	if oldS == "" {
		start := int(a.sym.StartLine)
		if startsWithLeadingLine(newS) {
			data, err := os.ReadFile(a.file)
			if err != nil {
				fmt.Fprintln(os.Stderr, "rnav commit:", err)
				os.Exit(1)
			}
			start = leadingStart(splitLines(data), start)
		}
		pl, err := plan.ReplaceRange(root, a.file, start, int(a.sym.EndLine), newS)
		if err != nil {
			fmt.Fprintln(os.Stderr, "rnav commit:", err)
			os.Exit(1)
		}
		before := snapshot(pl)
		if _, err := pl.Apply(""); err != nil {
			fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved? re-plan):", err)
			os.Exit(1)
		}
		fmt.Fprintf(os.Stderr, "replaced %s (was lines %d-%d)\n", a, start, a.sym.EndLine)
		afterCommit(root, before, verify, true)
		return
	}
	pl, err := plan.Replace(root, oldS, newS, a.rel)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit:", err)
		os.Exit(1)
	}
	kept := pl.Hunks[:0]
	for _, h := range pl.Hunks {
		if h.Offset >= int(a.sym.StartByte) && h.Offset+h.Len <= int(a.sym.EndByte) {
			h.ID = len(kept)
			kept = append(kept, h)
		}
	}
	pl.Hunks = kept
	switch {
	case len(kept) == 0:
		fmt.Fprintf(os.Stderr, "rnav commit replace: no occurrences of %s in %s — nothing changed\n", excerpt(oldS), a)
		os.Exit(1)
	case len(kept) > 1 && !all:
		fmt.Fprintf(os.Stderr, "rnav commit replace: the old text matches %d sites in %s — nothing written. Widen --old, or pass --all:\n", len(kept), a)
		for _, h := range kept {
			fmt.Fprintf(os.Stderr, "  %s:%d  %s\n", a.rel, h.Line, h.Text)
		}
		os.Exit(1)
	}
	before := snapshot(pl)
	n, err := pl.Apply("")
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved? re-plan):", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "replaced %d occurrence(s) in %s\n", n, a)
	afterCommit(root, before, verify, true)
}

// runCommitInsert: `commit insert --after|--before <addr> --content <text|@file>`.
//
//	--after  file:Symbol   below the symbol, one blank line between
//	--before file:Symbol   above it — and above its doc comment and attributes
//	--after  file:N        below line N      (--before: above it)
//	--after  file          at the end of the file (--before: at the start)
func runCommitInsert(args []string) {
	checkCmdFlags("commit insert", args)
	args, verify := takeVerify(args)
	args, after := takeFlagValue(args, "--after")
	args, beforeAddr := takeFlagValue(args, "--before")
	_, content := takeFlagValue(args, "--content")
	content = loadArg("commit", "--content", content)
	if (after == "") == (beforeAddr == "") {
		fmt.Fprintln(os.Stderr, "rnav commit insert: give exactly one of --after <addr> or --before <addr> (file, file:N or file:Symbol)")
		os.Exit(2)
	}
	if content == "" {
		fmt.Fprintln(os.Stderr, "rnav commit insert: --content is empty")
		os.Exit(2)
	}
	addr, isAfter := after, true
	if addr == "" {
		addr, isAfter = beforeAddr, false
	}
	root := mustWd("commit")
	a, err := resolveEditAddr(root, rebaseArg(root, addr))
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit insert:", err)
		os.Exit(1)
	}
	data, err := os.ReadFile(a.file)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit insert:", err)
		os.Exit(1)
	}
	off, text := insertPoint(data, a, isAfter, content)
	pl, err := plan.Insert(root, a.file, off, text)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit insert:", err)
		os.Exit(1)
	}
	snap := snapshot(pl)
	if _, err := pl.Apply(""); err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved? re-plan):", err)
		os.Exit(1)
	}
	where := "after"
	if !isAfter {
		where = "before"
	}
	fmt.Fprintf(os.Stderr, "inserted %d line(s) %s %s\n", strings.Count(strings.TrimRight(content, "\n"), "\n")+1, where, a)
	afterCommit(root, snap, verify, true)
}

// insertPoint returns the byte offset to insert at and the text to insert
// (content plus the newlines that separate it from its neighbours).
func insertPoint(data []byte, a editAddr, after bool, content string) (int, string) {
	if !strings.HasSuffix(content, "\n") {
		content += "\n"
	}
	lines := splitLines(data)
	lineStart := func(n int) int { // byte offset of 1-based line n (len(data) past the end)
		off := 0
		for i := 0; i < n-1 && i < len(lines); i++ {
			off += len(lines[i])
		}
		return off
	}
	terminated := len(data) == 0 || data[len(data)-1] == '\n'
	switch {
	case a.sym != nil && after:
		off := lineStart(int(a.sym.EndLine) + 1)
		if off == len(data) && !terminated {
			return off, "\n\n" + content
		}
		return off, "\n" + content
	case a.sym != nil:
		return lineStart(leadingStart(lines, int(a.sym.StartLine))), content + "\n"
	case a.line > 0 && after:
		off := lineStart(a.line + 1)
		if off == len(data) && !terminated {
			return off, "\n" + content
		}
		return off, content
	case a.line > 0:
		return lineStart(a.line), content
	case after: // end of file, a blank line after existing text
		sep := ""
		if !terminated {
			sep = "\n"
		}
		if len(data) > 0 && len(bytes.TrimSpace(lines[len(lines)-1])) > 0 {
			sep += "\n"
		}
		return len(data), sep + content
	default:
		return 0, content
	}
}

// commentLine matches a line that belongs to the declaration below it: a
// comment, a doc comment, a decorator or an attribute. Preprocessor lines are
// not part of the symbol, so they end the walk.
var (
	commentLine = regexp.MustCompile(`^\s*(//|/\*|\*|--|;|@|#\[|#!\[|#)`)
	preproc     = regexp.MustCompile(`^\s*#\s*(include|define|undef|if|ifdef|ifndef|elif|else|endif|pragma|import|error|line)\b`)
)

// splitLines splits data into lines, each keeping its "\n" (none after the last).
func splitLines(data []byte) [][]byte {
	lines := bytes.SplitAfter(data, []byte("\n"))
	if n := len(lines); n > 0 && len(lines[n-1]) == 0 {
		lines = lines[:n-1]
	}
	return lines
}

// startsWithLeadingLine reports whether text's first non-blank line is a
// comment, doc comment, decorator or attribute (what leadingStart walks over).
func startsWithLeadingLine(text string) bool {
	for _, l := range strings.Split(text, "\n") {
		if strings.TrimSpace(l) == "" {
			continue
		}
		return commentLine.MatchString(l) && !preproc.MatchString(l)
	}
	return false
}

// leadingStart walks up from a symbol's first line over its doc comment and
// attributes and returns the line to insert above.
func leadingStart(lines [][]byte, start int) int {
	l := start
	for l > 1 {
		prev := lines[l-2]
		if !commentLine.Match(prev) || preproc.Match(prev) {
			break
		}
		l--
	}
	return l
}
