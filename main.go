// Command rnav is an agent-first code navigation and editing tool.
//
// rnav's job is to get an agent to the exact right code as cheaply as possible
// and make its edits safe, without doing the agent's thinking for it. See
// DESIGN.md for the full spec; the command handlers live in internal/dispatch.
package main

import (
	"embed"
	"fmt"
	"io"
	"os"
	"runtime/pprof"
	"sort"
	"strings"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/cmdspec"
	"github.com/jordw/rnav/internal/dispatch"
)

// agentDoc is the agent cheatsheet, embedded so the installed binary can write
// it into ~/.claude/CLAUDE.md (rnav install) without needing the source tree.
//
//go:embed AGENTS.md
var agentDoc string

// helpDocs holds the per-topic reference (`rnav help <topic>`): the detail the
// installed cheatsheet leaves out so it stays short enough to load every session.
//
//go:embed help/*.md
var helpDocs embed.FS

// helpAliases maps the names an agent reaches for onto the topic that covers them.
var helpAliases = map[string]string{
	"orient": "focus", "read": "focus", "address": "focus", "addresses": "focus",
	"files": "search", "refs": "search", "grep": "search",
	"edit": "replace", "create": "replace", "commit": "replace", "plan": "replace",
	"vote": "rename", "mask": "rename", "ballot": "rename",
	"json": "set", "yaml": "set",
}

func main() {
	dispatch.SetAgentDoc(agentDoc)

	args := os.Args[1:]
	if len(args) == 0 || args[0] == "-h" || args[0] == "--help" {
		printSurface(os.Stdout)
		return
	}
	if args[0] == "help" {
		os.Exit(runHelp(args[1:]))
	}

	// RNAV_CPUPROFILE=<file> profiles one command (written when it returns
	// normally; a handler that exits early leaves no profile).
	if path := os.Getenv("RNAV_CPUPROFILE"); path != "" {
		if f, err := os.Create(path); err == nil && pprof.StartCPUProfile(f) == nil {
			defer pprof.StopCPUProfile()
		}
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
	pprof.StopCPUProfile()

	fmt.Fprintf(os.Stderr, "rnav %s: not implemented yet (see PORTING.md)\n", cmd.Name)
	os.Exit(2)
}

// helpTopics lists the embedded topic names, sorted.
func helpTopics() []string {
	entries, _ := helpDocs.ReadDir("help")
	var names []string
	for _, e := range entries {
		names = append(names, strings.TrimSuffix(e.Name(), ".md"))
	}
	sort.Strings(names)
	return names
}

// runHelp prints `rnav help` (the command surface plus the topic list),
// `rnav help <topic>` (one topic, or an alias of one), or `rnav help all`.
func runHelp(args []string) int {
	if len(args) == 0 {
		printSurface(os.Stdout)
		fmt.Printf("\nTopics (rnav help <topic>, or rnav help all):\n  %s\n", strings.Join(helpTopics(), ", "))
		return 0
	}
	topic := strings.ToLower(args[0])
	if topic == "all" {
		for i, t := range helpTopics() {
			if i > 0 {
				fmt.Println()
			}
			body, _ := helpDocs.ReadFile("help/" + t + ".md")
			fmt.Print(string(body))
		}
		return 0
	}
	if a, ok := helpAliases[topic]; ok {
		topic = a
	}
	body, err := helpDocs.ReadFile("help/" + topic + ".md")
	if err != nil {
		fmt.Fprintf(os.Stderr, "rnav help: no topic %q — topics: %s (or all)\n", args[0], strings.Join(helpTopics(), ", "))
		return 2
	}
	fmt.Print(string(body))
	return 0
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
