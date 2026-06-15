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
	"fmt"
	"io"
	"os"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/cmdspec"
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

	// Phase 1 read core not yet ported — see PORTING.md.
	fmt.Fprintf(os.Stderr, "rnav %s: not implemented yet (Phase 1 — see PORTING.md)\n", cmd.Name)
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
