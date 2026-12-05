package dispatch

import (
	"fmt"
	"os"
	"strings"

	"github.com/jordw/rnav/internal/plan"
	"github.com/jordw/rnav/internal/structedit"
)

const setUsage = "usage: %s set <file> <path> <value> [--string] [--create] | set <file> <path> --delete   (value also via --value <text|@file|@->)"

// runSet is `plan set` (apply=false: print the diff) and `commit set`
// (apply=true: splice it through the hash-guarded transaction). It edits one
// value of a JSON or YAML file by path — the load/set/dump script, minus the
// re-serialization: only the value's bytes change.
func runSet(cmd string, args []string, apply bool) {
	checkCmdFlags(cmd+" set", args)
	args, verify := takeVerify(args)
	hasValueFlag := false
	for _, a := range args {
		if a == "--value" {
			hasValueFlag = true
		}
	}
	args, valueFlag := takeFlagValue(args, "--value")
	args, asString := takeFlag(args, "--string")
	args, del := takeFlag(args, "--delete")
	args, create := takeFlag(args, "--create")
	var pos []string
	for i, a := range args {
		if a == "set" {
			pos = append(append(pos, args[:i]...), args[i+1:]...) // drop the verb
			break
		}
	}
	for _, a := range pos {
		if strings.HasPrefix(a, "--") {
			fmt.Fprintf(os.Stderr, "rnav %s set: unknown flag %s\n"+setUsage+"\n", cmd, a, "rnav "+cmd)
			os.Exit(2)
		}
	}
	if len(pos) < 2 || len(pos) > 3 {
		if len(pos) > 3 {
			fmt.Fprintf(os.Stderr, "rnav %s set: %d arguments after set, want <file> <path> [<value>] — quote a value with spaces\n", cmd, len(pos))
		}
		fmt.Fprintf(os.Stderr, setUsage+"\n", "rnav "+cmd)
		os.Exit(2)
	}
	file, path := pos[0], pos[1]
	var value string
	hasValue := false
	switch {
	case len(pos) == 3 && hasValueFlag:
		fmt.Fprintf(os.Stderr, "rnav %s set: value given twice (positional and --value)\n", cmd)
		os.Exit(2)
	case len(pos) == 3:
		value, hasValue = setValue(cmd, "<value>", pos[2]), true
	case hasValueFlag:
		value, hasValue = setValue(cmd, "--value", valueFlag), true
	}
	if del == hasValue {
		if del {
			fmt.Fprintf(os.Stderr, "rnav %s set: --delete takes no value\n", cmd)
		} else {
			fmt.Fprintf(os.Stderr, "rnav %s set: missing <value> (or --delete)\n", cmd)
		}
		fmt.Fprintf(os.Stderr, setUsage+"\n", "rnav "+cmd)
		os.Exit(2)
	}

	root := mustWd(cmd)
	abs := resolveFile(root, file)
	op := structedit.Op{Path: path, Value: value, String: asString, Delete: del, Create: create}
	pl, r, err := plan.Set(root, abs, op)
	if err != nil {
		fmt.Fprintf(os.Stderr, "rnav %s set: %s: %v\n", cmd, file, err)
		os.Exit(1)
	}
	addr := file + " " + r.Path
	if r.Text == r.Old {
		fmt.Fprintf(os.Stderr, "unchanged: %s is already %s — nothing to write\n", addr, setExcerpt(r.Text))
		return
	}
	what := describeSet(r)
	if !apply {
		fmt.Fprint(os.Stdout, pl.Diffs[abs])
		fmt.Fprintf(os.Stderr, "\nplan set %s — %s. Apply: same command with `commit` in place of `plan` (add --verify)\n", addr, what)
		return
	}
	before := snapshot(pl)
	if _, err := pl.Apply(""); err != nil {
		fmt.Fprintln(os.Stderr, "rnav commit: splice failed (file moved? re-plan):", err)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "set %s — %s\n", addr, what)
	afterCommit(root, before, verify, true)
}

// setValue loads an @file / @- value; text from a file or stdin loses the one
// trailing newline a heredoc or editor adds.
func setValue(cmd, flag, v string) string {
	out := loadArg(cmd, flag, v)
	if strings.HasPrefix(v, "@") && !strings.HasPrefix(v, "@@") {
		out = strings.TrimSuffix(strings.TrimSuffix(out, "\n"), "\r")
	}
	return out
}

func describeSet(r structedit.Result) string {
	switch r.Action {
	case "insert":
		return "inserted " + setExcerpt(strings.TrimLeft(r.Text, ", \n"))
	case "delete":
		return "deleted " + setExcerpt(r.Old)
	}
	return fmt.Sprintf("%s → %s", setExcerpt(r.Old), setExcerpt(r.Text))
}

// setExcerpt is a value's text on one line, capped.
func setExcerpt(s string) string {
	s = strings.Join(strings.Fields(s), " ")
	if len(s) > 60 {
		s = s[:57] + "…"
	}
	if s == "" {
		return "(empty)"
	}
	return s
}
