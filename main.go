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
	"io"
	"os"
	"sort"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/cmdspec"
	"github.com/jordw/rnav/internal/codeindex/ondemand"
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
	}

	// Remaining read core not yet wired — see PORTING.md.
	fmt.Fprintf(os.Stderr, "rnav %s: not implemented yet (Phase 1 — see PORTING.md)\n", cmd.Name)
	os.Exit(2)
}

// runOrient lists symbols via the on-demand structural parser (no persistent
// index, no scope). With an arg it name-searches; bare, it lists all symbols.
func runOrient(args []string) {
	root, err := os.Getwd()
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav orient:", err)
		os.Exit(1)
	}
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()

	var syms []ondemand.SymbolInfo
	if len(args) > 0 && args[0] != "" && args[0][0] != '-' {
		syms, err = od.SearchSymbols(ctx, args[0])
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
