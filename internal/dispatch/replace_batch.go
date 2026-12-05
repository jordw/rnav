package dispatch

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"sort"
	"strings"
	"time"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/edit"
	"github.com/jordw/rnav/internal/plan"
	"github.com/jordw/rnav/internal/refs"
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

// targetedBlocks handles `replace --in file:Symbol` and `--in file:lo-hi` when
// neither --old nor --new is given. Without it those forms read the missing
// --new as "" and replaced the whole symbol or range with nothing. Edit blocks
// (on stdin or --edits) apply within the target's file, each still matching
// exactly once; with no blocks either, it refuses. ok=false means the target
// isn't a symbol or range, or --old/--new was given: the caller goes on as before.
func targetedBlocks(cmd string, args []string, root, scope string) (file string, edits []plan.Edit, ok bool) {
	if hasValueFlag(args, "--old") || hasValueFlag(args, "--new") {
		return "", nil, false
	}
	if f, _, _, isRange := parseRangeTarget(scope); isRange {
		file = f
	} else if a, isSym := symbolScope(root, scope); isSym {
		file = a.rel
	} else {
		return "", nil, false
	}
	_, v := takeFlagValue(args, "--edits")
	switch {
	case v != "":
		v = loadArg(cmd, "--edits", v)
	case pipedStdin():
		v = loadArg(cmd, "--edits", "@-") // the probe primed stdinArg
	default:
		fmt.Fprintf(os.Stderr, "rnav %s replace: --in %s needs --new <text|@file> (its replacement; --new '' deletes it) or edit blocks on stdin — nothing written\n", cmd, scope)
		os.Exit(2)
	}
	edits, err := plan.ParseEdits(v)
	if err != nil {
		fmt.Fprintf(os.Stderr, "rnav %s replace: %v\n", cmd, err)
		fmt.Fprintln(os.Stderr, "  format: <<<<<<< old / <text> / ======= / <text> / >>>>>>> new, one block per edit")
		os.Exit(2)
	}
	return file, edits, true
}

// hasValueFlag reports whether a value flag was passed at all, so an explicit
// `--new ''` can be told apart from no --new.
func hasValueFlag(args []string, flag string) bool {
	for _, a := range args {
		if a == flag || strings.HasPrefix(a, flag+"=") {
			return true
		}
	}
	return false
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
	for k, r := range res {
		fmt.Fprintf(os.Stderr, "edit %d: %d× %s:%d%s\n", k+1, r.Count, relPath(r.File, root), r.Line, srcSymbol(r.File, r.Src, r.Line))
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
		showChanges(root, before, changed)
	}
	warnGenerated(root, "edited", changed)
	runVerify(root, verify, changed)
}

// reportTouched prints, after a commit, the symbols the edit landed in with
// their *new* line ranges — so the next focus/range edit needn't re-look them
// up (line numbers drift after an edit; this hands back the fresh ones).
// reportTouched prints, per edited file, a fresh address for each symbol an
// edit landed in — the innermost symbol at each changed region, each listed
// once, in file order — so the agent's next focus needs no re-lookup. Regions
// come from a line diff (edit.ChangedLineSpans), not one first-to-last span, so
// an edit at the top of a file and one at the bottom name their own symbols
// rather than the first few symbols in between. Past the caps it says how many
// it left out instead of truncating silently.
func reportTouched(root string, before map[string][]byte, changed []string) {
	const perFile, total = 6, 12
	shown, omitted := 0, 0
	for _, f := range changed {
		after, err := os.ReadFile(f)
		if err != nil {
			continue
		}
		rel := relPath(f, root)
		syms := ondemand.Parse(f, after)
		spans := edit.ChangedLineSpans(before[f], after)
		if len(syms) == 0 && len(spans) > 0 {
			// No symbols to name (prose, config): one covering range says it.
			fmt.Fprintf(os.Stderr, "  now: %s:%d-%d\n", rel, spans[0].Lo, spans[len(spans)-1].Hi)
			shown++
			continue
		}
		var lines []string
		seen := map[string]bool{}
		for _, sp := range spans {
			var hits []ondemand.SymbolInfo
			for _, s := range syms {
				if int(s.StartLine) <= sp.Hi && sp.Lo <= int(s.EndLine) {
					hits = append(hits, s)
				}
			}
			// Innermost only: the edited method, not the class that spans the file.
			hits = innermost(hits)
			if len(hits) == 0 {
				lines = append(lines, fmt.Sprintf("  now: %s:%d-%d", rel, sp.Lo, sp.Hi))
				continue
			}
			for _, s := range hits {
				key := fmt.Sprintf("%s@%d", s.Name, s.StartLine)
				if seen[key] {
					continue
				}
				seen[key] = true
				lines = append(lines, fmt.Sprintf("  now: %s  lines %d-%d", shellAddr(rel, s.Name), s.StartLine, s.EndLine))
			}
		}
		for i, l := range lines {
			if i == perFile || shown == total {
				omitted += len(lines) - i
				break
			}
			fmt.Fprintln(os.Stderr, l)
			shown++
		}
	}
	if omitted > 0 {
		fmt.Fprintf(os.Stderr, "  … %d more edited symbol(s) not listed\n", omitted)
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

// srcSymbol names the innermost symbol enclosing line in src, as " [Name]".
// It parses the text the line number was counted in: within a batch, an edit's
// line is relative to the content after the edits before it, so looking it up
// in the on-disk file's index lands on whatever symbol those earlier edits
// pushed there.
func srcSymbol(file string, src []byte, line int) string {
	var hits []ondemand.SymbolInfo
	for _, s := range ondemand.Parse(file, src) {
		if int(s.StartLine) <= line && line <= int(s.EndLine) {
			hits = append(hits, s)
		}
	}
	if hits = innermost(hits); len(hits) == 0 {
		return ""
	}
	return " [" + hits[0].Name + "]"
}

// showChanges prints the edit itself — only the removed and added lines, under
// a file:line header — so the agent sees what landed without a `git diff`.
// Capped: a large edit prints its head and says how much is left.
func showChanges(root string, before map[string][]byte, changed []string) {
	const maxLines, maxRun = 30, 4
	printed, hidden := 0, 0
	emit := func(line string) {
		if printed >= maxLines {
			hidden++
			return
		}
		fmt.Fprintln(os.Stderr, line)
		printed++
	}
	for _, f := range changed {
		after, err := os.ReadFile(f)
		if err != nil {
			continue
		}
		rel := relPath(f, root)
		runs, ok := edit.ChangedRuns(before[f], after)
		if !ok {
			emit(fmt.Sprintf("  %s: large change (git diff %s)", rel, rel))
			continue
		}
		for _, r := range runs {
			emit(fmt.Sprintf("  %s:%d", rel, r.At))
			// A long run that only adds (or only removes) is text the agent just
			// wrote (or chose to delete): its first line and a count say enough.
			// Runs that replace lines are shown in full: that is what to check.
			switch {
			case len(r.Removed) == 0 && len(r.Added) > maxRun:
				emit("    +" + r.Added[0])
				emit(fmt.Sprintf("    … %d more lines added", len(r.Added)-1))
			case len(r.Added) == 0 && len(r.Removed) > maxRun:
				emit("    -" + r.Removed[0])
				emit(fmt.Sprintf("    … %d more lines removed", len(r.Removed)-1))
			default:
				for _, l := range r.Removed {
					emit("    -" + l)
				}
				for _, l := range r.Added {
					emit("    +" + l)
				}
			}
		}
	}
	if hidden > 0 {
		fmt.Fprintf(os.Stderr, "  … %d more diff lines (git diff for the rest)\n", hidden)
	}
}

// renameSummary says where a committed rename landed and what of the old name
// is left — the two things an agent otherwise checks with git diff and grep.
func renameSummary(root, oldName, newName, scope, mask string, pl *plan.Plan, substring bool) {
	perFile := map[string]int{}
	var order []string
	renamedLines := map[string]bool{}
	for i, h := range pl.Hunks {
		if mask != "" && (i >= len(mask) || mask[i] != '1') {
			continue
		}
		renamedLines[fmt.Sprintf("%s:%d", h.File, h.Line)] = true
		if perFile[h.File] == 0 {
			order = append(order, h.File)
		}
		perFile[h.File]++
	}
	sort.Strings(order)
	parts := make([]string, 0, len(order))
	n := 0
	for i, f := range order {
		n += perFile[f]
		if i < 8 {
			parts = append(parts, fmt.Sprintf("%s %d", relPath(f, root), perFile[f]))
		}
	}
	if len(order) > 8 {
		parts = append(parts, fmt.Sprintf("+%d more files", len(order)-8))
	}
	fmt.Fprintf(os.Stderr, "  renamed %d site(s) in %d file(s): %s\n", n, len(order), strings.Join(parts, ", "))
	if substring {
		return // case variants: no single old token to count
	}
	occ, err := refs.Find(root, oldName)
	if err != nil {
		return
	}
	var code, doubt []refs.Occurrence
	other := 0
	for _, o := range occ {
		if !plan.InScope(o.File, root, scope) {
			continue
		}
		if o.Class == refs.Code {
			code = append(code, o)
		} else {
			other++
			// A comment/string hit on a line just renamed, or in a string that
			// never closes, may be code the classifier misread: never let the
			// summary call the rename complete over it.
			if o.Suspect || renamedLines[fmt.Sprintf("%s:%d", o.File, o.Line)] {
				doubt = append(doubt, o)
			}
		}
	}
	defer func() {
		if len(doubt) == 0 {
			return
		}
		fmt.Fprintf(os.Stderr, "  check: %d of the comment/string occurrence(s) of %s share a renamed line or sit in a string that never closes — the classifier may have misread code:\n", len(doubt), oldName)
		for i, o := range doubt {
			if i == 5 {
				fmt.Fprintf(os.Stderr, "    … %d more (rnav plan rename %s --to %s)\n", len(doubt)-5, oldName, newName)
				break
			}
			fmt.Fprintf(os.Stderr, "    %s:%d  %s  %s\n", relPath(o.File, root), o.Line, o.Class, strings.TrimSpace(o.Text))
		}
	}()
	tail := ""
	if other > 0 {
		tail = fmt.Sprintf("; %d in comments/strings, unchanged", other)
	}
	if len(code) == 0 {
		if len(doubt) > 0 {
			fmt.Fprintf(os.Stderr, "  left: no occurrences of %s the classifier calls code%s\n", oldName, tail)
			return
		}
		fmt.Fprintf(os.Stderr, "  left: no code occurrences of %s%s\n", oldName, tail)
		return
	}
	fmt.Fprintf(os.Stderr, "  left: %d code occurrence(s) of %s not renamed%s:\n", len(code), oldName, tail)
	for i, o := range code {
		if i == 5 {
			fmt.Fprintf(os.Stderr, "    … %d more (rnav refs %s)\n", len(code)-5, oldName)
			break
		}
		fmt.Fprintf(os.Stderr, "    %s:%d  %s\n", relPath(o.File, root), o.Line, strings.TrimSpace(o.Text))
	}
}
