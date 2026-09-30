package dispatch

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"sort"
	"strings"
	"time"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/plan"
)

// batchEdits returns the edits of a batched replace, if this invocation is one:
// `--edits <v>` (usually @- or @file), or — with no --old/--new at all and stdin
// piped — conflict-marker blocks read straight from stdin, so the common case is
//
//	rnav commit replace --in f.rb --verify <<'EOF'
//	<<<<<<< old
//	…
//	=======
//	…
//	>>>>>>> new
//	EOF
//
// which needs no quoting or escaping of either side, and carries any number of
// dependent edits in one all-or-nothing commit.
func batchEdits(cmd string, args []string, oldS, newS string) ([]plan.Edit, bool) {
	_, v := takeFlagValue(args, "--edits")
	switch {
	case v != "":
		if oldS != "" || newS != "" {
			fmt.Fprintf(os.Stderr, "rnav %s replace: --edits carries its own old/new sections; drop --old/--new\n", cmd)
			os.Exit(2)
		}
		v = loadArg(cmd, "--edits", v)
	case oldS == "" && newS == "" && pipedStdin():
		v = loadArg(cmd, "--edits", "@-") // the probe primed stdinArg
	case oldS == "":
		fmt.Fprintf(os.Stderr, "rnav %s replace: nothing to find — give --old <text>, a range (--in file:lo-hi), or edit blocks on stdin:\n"+
			"  rnav %s replace --in <file> <<'EOF'\n  <<<<<<< old\n  <text>\n  =======\n  <replacement>\n  >>>>>>> new\n  EOF\n", cmd, cmd)
		os.Exit(2)
	default:
		return nil, false
	}
	edits, err := plan.ParseEdits(v)
	if err != nil {
		fmt.Fprintf(os.Stderr, "rnav %s replace: %v\n", cmd, err)
		fmt.Fprintln(os.Stderr, "  format: <<<<<<< old / <text> / ======= / <text> / >>>>>>> new, one block per edit")
		os.Exit(2)
	}
	return edits, true
}

// stdinProbe is how long pipedStdin waits for a pipe's first byte (or EOF).
const stdinProbe = 300 * time.Millisecond

// pipedStdin reports whether stdin carries input for an implicit read, and if
// so reads it into stdinArg. A terminal never does. A regular file (how most
// shells hand over a heredoc) always does. A pipe is the hard case: an agent
// harness typically runs every command with stdin an idle pipe that is never
// written or closed, and a plain read there blocks forever. So a pipe counts
// only if a byte or EOF arrives within stdinProbe — a heredoc or `cat x |` is
// ready at once; the idle harness pipe times out and falls through to the
// usage error. (--edits @- still reads stdin unconditionally: it's explicit.)
func pipedStdin() bool {
	fi, err := os.Stdin.Stat()
	if err != nil || fi.Mode()&os.ModeCharDevice != 0 {
		return false
	}
	if fi.Mode().IsRegular() {
		data, err := io.ReadAll(os.Stdin)
		stdinArg.data, stdinArg.read = string(data), true
		return err == nil && len(data) > 0
	}
	first := make(chan []byte, 1)
	go func() {
		buf := make([]byte, 4096)
		n, _ := os.Stdin.Read(buf)
		first <- buf[:n]
	}()
	select {
	case b := <-first:
		if len(b) == 0 {
			return false // EOF: empty input
		}
		rest, _ := io.ReadAll(os.Stdin)
		stdinArg.data, stdinArg.read = string(b)+string(rest), true
		return true
	case <-time.After(stdinProbe):
		return false // idle pipe; the reader goroutine dies with the process
	}
}

// runReplaceBatch plans (apply=false) or commits a batched replace. Every edit
// must match before anything is written; a miss names the edit and exits 1.
func runReplaceBatch(cmd string, edits []plan.Edit, scope, root string, apply, all bool, verify string) {
	pl, res, err := plan.ReplaceBatch(root, edits, scope)
	var be *plan.BatchError
	if errors.As(err, &be) {
		fmt.Fprintf(os.Stderr, "rnav %s replace: edit %d of %d: no occurrences of %s%s — nothing written\n",
			cmd, be.Index+1, len(edits), excerpt(be.Edit.Old), inNote(be.Scope))
		if be.Index > 0 {
			fmt.Fprintln(os.Stderr, "  (edits apply in order: it is matched against the text the edits before it produced)")
		}
		fmt.Fprint(os.Stderr, escapeHint(root, be.Edit.Old, be.Scope))
		os.Exit(1)
	}
	if err != nil {
		fmt.Fprintf(os.Stderr, "rnav %s: %v\n", cmd, err)
		os.Exit(1)
	}
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	for k, r := range res {
		fmt.Fprintf(os.Stderr, "edit %d: %d× %s:%d%s\n", k+1, r.Count, relPath(r.File, root), r.Line, hitSymbol(ctx, od, r.File, r.Line))
	}
	var multi []string
	for k, r := range res {
		if r.Count > 1 {
			multi = append(multi, fmt.Sprintf("edit %d (%d×)", k+1, r.Count))
		}
	}
	if len(multi) > 0 && !all {
		msg := fmt.Sprintf("%s matched more than one site. Widen its old text until it is unique, or pass --all to replace every match", strings.Join(multi, ", "))
		if apply {
			fmt.Fprintf(os.Stderr, "rnav commit replace: %s — nothing written\n", msg)
			os.Exit(1)
		}
		fmt.Fprintf(os.Stderr, "warning: %s; commit refuses without it\n", msg)
	}
	if !apply {
		for _, h := range pl.Hunks {
			fmt.Fprint(os.Stdout, pl.Diffs[h.File])
		}
		warnGenerated(root, "plan touches", planFiles(pl))
		fmt.Fprintf(os.Stderr, "\nplan — %d edit(s) across %d file(s)%s, all matched. Apply: same command with `commit` in place of `plan` (add --verify)\n",
			len(edits), len(pl.Hunks), inNote(scope))
		return
	}
	before := snapshot(pl)
	if _, err := pl.Apply(""); err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (repo moved? re-plan):", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "replaced: %d edit(s) across %d file(s)%s\n", len(edits), len(pl.Hunks), inNote(scope))
	afterCommit(root, before, verify, true)
}

// escapeHint explains a zero-match whose old text carries shell escapes. An
// agent that writes --old "say \"hi\"" inside single quotes hands rnav literal
// backslashes; the text isn't in the repo, and "no occurrences" reads as "not in
// the codebase". If the unescaped text *does* occur, say so outright.
func escapeHint(root, old, scope string) string {
	cands := plan.UnescapeCandidates(old)
	if len(cands) == 0 {
		return ""
	}
	for _, un := range cands {
		if pl, err := plan.Replace(root, un, "", scope); err == nil && len(pl.Hunks) > 0 {
			return fmt.Sprintf("  hint: the old text has backslash escapes (\\\" \\$ \\n …), matched literally. With them undone it occurs %d time(s):\n"+
				"    %s\n  Pass text through a heredoc so nothing needs escaping: rnav commit replace --in <file> <<'EOF' with <<<<<<< old / ======= / >>>>>>> new blocks.\n",
				len(pl.Hunks), strings.SplitN(un, "\n", 2)[0])
		}
	}
	return "  hint: the old text contains backslashes, which are matched literally — if they were shell escaping, pass the text via a heredoc (--edits @-).\n"
}

// snapshot captures each file a plan will touch, before it is applied, so the
// post-commit report can say where the edited code now lives.
func snapshot(pl *plan.Plan) map[string][]byte {
	out := map[string][]byte{}
	for _, h := range pl.Hunks {
		if _, ok := out[h.File]; ok {
			continue
		}
		if data, err := os.ReadFile(h.File); err == nil {
			out[h.File] = data
		}
	}
	return out
}

// changedFiles lists the snapshotted files whose content differs now — a
// partial vote leaves some planned files untouched.
func changedFiles(before map[string][]byte) []string {
	var files []string
	for f, old := range before {
		if now, err := os.ReadFile(f); err == nil && !bytes.Equal(now, old) {
			files = append(files, f)
		}
	}
	sort.Strings(files)
	return files
}

// afterCommit is the shared tail of every commit: report where the edited code
// now lives (report=false for a rename, whose sites are the ballot itself),
// then run the build check against the files that actually changed.
func afterCommit(root string, before map[string][]byte, verify string, report bool) {
	changed := changedFiles(before)
	if report {
		reportTouched(root, before, changed)
	}
	warnGenerated(root, "edited", changed)
	runVerify(root, verify, changed)
}

// reportTouched prints, after a commit, the symbols the edit landed in with
// their *new* line ranges — so the next focus/range edit needn't re-look them
// up (line numbers drift after an edit; this hands back the fresh ones).
func reportTouched(root string, before map[string][]byte, changed []string) {
	const perFile, total = 4, 8
	shown := 0
	for _, f := range changed {
		after, err := os.ReadFile(f)
		if err != nil {
			continue
		}
		lo, hi, ok := changedLines(before[f], after)
		if !ok {
			continue
		}
		var hits []ondemand.SymbolInfo
		for _, s := range ondemand.Parse(f, after) {
			if int(s.StartLine) <= hi && lo <= int(s.EndLine) {
				hits = append(hits, s)
			}
		}
		// Innermost only: the edited method, not the class that spans the file.
		hits = innermost(hits)
		rel := relPath(f, root)
		if len(hits) == 0 {
			fmt.Fprintf(os.Stderr, "  now: %s:%d-%d\n", rel, lo, hi)
			continue
		}
		for i, s := range hits {
			if i == perFile || shown == total {
				break
			}
			fmt.Fprintf(os.Stderr, "  now: %s  lines %d-%d\n", shellAddr(rel, s.Name), s.StartLine, s.EndLine)
			shown++
		}
	}
}

// innermost drops each symbol that contains another one in the list.
func innermost(syms []ondemand.SymbolInfo) []ondemand.SymbolInfo {
	var out []ondemand.SymbolInfo
	for i, s := range syms {
		outer := false
		for j, t := range syms {
			if i != j && s.StartLine <= t.StartLine && t.EndLine <= s.EndLine &&
				(s.StartLine != t.StartLine || s.EndLine != t.EndLine || i < j) {
				outer = true
				break
			}
		}
		if !outer {
			out = append(out, s)
		}
	}
	return out
}

// changedLines returns the 1-based line span of after that differs from before
// (common prefix and suffix trimmed). ok is false when nothing changed.
func changedLines(before, after []byte) (lo, hi int, ok bool) {
	if bytes.Equal(before, after) {
		return 0, 0, false
	}
	p := 0
	for p < len(before) && p < len(after) && before[p] == after[p] {
		p++
	}
	s := 0
	for s < len(before)-p && s < len(after)-p && before[len(before)-1-s] == after[len(after)-1-s] {
		s++
	}
	end := len(after) - s
	if end < p {
		end = p
	}
	lo = 1 + bytes.Count(after[:p], []byte{'\n'})
	hi = 1 + bytes.Count(after[:end], []byte{'\n'})
	if end > p && after[end-1] == '\n' {
		hi-- // the change ends with a line break: its last line is the one before
	}
	if hi < lo {
		hi = lo
	}
	return lo, hi, true
}
