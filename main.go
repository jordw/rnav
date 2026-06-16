// Command rnav is an agent-first code navigation and editing tool.
//
// rnav's job is to get an agent to the exact right code as cheaply as possible
// and make its edits safe, without doing the agent's thinking for it. See
// DESIGN.md for the full spec; the command handlers live in internal/dispatch.
package main

import (
	_ "embed"
	"fmt"
	"io"
	"os"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/cmdspec"
	"github.com/jordw/rnav/internal/dispatch"
)

// agentDoc is the agent cheatsheet, embedded so the installed binary can write
// it into ~/.claude/CLAUDE.md (rnav install) without needing the source tree.
//
//go:embed AGENTS.md
var agentDoc string

func main() {
	dispatch.SetAgentDoc(agentDoc)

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

	if dispatch.Run(cmd.Name, args[1:]) {
		return
	}

	fmt.Fprintf(os.Stderr, "rnav %s: not implemented yet (see PORTING.md)\n", cmd.Name)
	os.Exit(2)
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
