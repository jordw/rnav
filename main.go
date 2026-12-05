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
	"runtime/debug"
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

// version is the release version, set at build time with
// -ldflags "-X main.version=<v>" (the Makefile passes `git describe`). Empty
// means a plain `go build`/`go install`: versionString then reads the module
// version and VCS stamp from the binary's build info.
var version = ""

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
	if args[0] == "version" || args[0] == "--version" {
		fmt.Println(versionString(version, readBuildInfo))
		return
	}

	// RNAV_CPUPROFILE=<file> profiles one command (written when it returns
	// normally; a handler that exits early leaves no profile).
	if path := os.Getenv("RNAV_CPUPROFILE"); path != "" {
		if f, err := os.Create(path); err == nil && pprof.StartCPUProfile(f) == nil {
			defer pprof.StopCPUProfile()
		}
	}

	if len(args) == 2 && (args[1] == "--help" || args[1] == "-h") {
		os.Exit(runHelp(args[:1])) // rnav <command> --help
	}

	// The Rust front end's index writes (rust/README.md): `rnav-go
	// __ensure-index` with RNAV_FROM_RS=1. Without that variable this stays an
	// unknown command, as before.
	if len(args) == 1 && args[0] == ensureIndexCmd && os.Getenv(fromRustEnv) == "1" {
		dispatch.EnsureIndex()
		return
	}

	cmd := cmdspec.Lookup(args[0])
	if cmd == nil {
		fmt.Fprintf(os.Stderr, "rnav: unknown command %q\n\n", args[0])
		printSurface(os.Stderr)
		os.Exit(2)
	}

	if !dispatch.Run(cmd.Name, args[1:]) {
		// A registry entry with no handler is a bug in rnav itself.
		pprof.StopCPUProfile()
		fmt.Fprintf(os.Stderr, "rnav %s: no handler for this command (an rnav bug)\n", cmd.Name)
		os.Exit(2)
	}
}

// The hidden entry the Rust front end calls for index writes (see main).
const (
	ensureIndexCmd = "__ensure-index"
	fromRustEnv    = "RNAV_FROM_RS"
)

func readBuildInfo() (*debug.BuildInfo, bool) { return debug.ReadBuildInfo() }

// versionString renders `rnav version`: the -ldflags version if set, else the
// module version (go install …@v1.2.3), else the VCS revision the binary was
// built from, marked -dirty when the tree had uncommitted changes.
func versionString(ldflags string, info func() (*debug.BuildInfo, bool)) string {
	if ldflags != "" {
		return "rnav " + ldflags
	}
	bi, ok := info()
	if !ok {
		return "rnav (unknown version)"
	}
	v := bi.Main.Version
	if v == "(devel)" {
		v = ""
	}
	var rev, dirty string
	for _, s := range bi.Settings {
		switch s.Key {
		case "vcs.revision":
			rev = s.Value
			if len(rev) > 12 {
				rev = rev[:12]
			}
		case "vcs.modified":
			if s.Value == "true" {
				dirty = "-dirty"
			}
		}
	}
	switch {
	case v != "":
		return "rnav " + v
	case rev != "":
		return "rnav devel " + rev + dirty
	default:
		return "rnav (devel, unknown revision)"
	}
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
		fmt.Println("rnav help <command> lists the command's flags.")
		return 0
	}
	topic := strings.ToLower(args[0])
	// A command name prints its usage and flags, then the topic that covers it.
	cmd := cmdspec.Lookup(topic)
	if cmd != nil {
		printCommandHelp(os.Stdout, cmd)
	}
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
		if cmd != nil {
			return 0
		}
		fmt.Fprintf(os.Stderr, "rnav help: no topic %q — topics: %s (or all; or a command name)\n", args[0], strings.Join(helpTopics(), ", "))
		return 2
	}
	if cmd != nil {
		fmt.Println()
	}
	fmt.Print(string(body))
	return 0
}

// printCommandHelp prints one command's usage, summary and flags: the flags
// it accepts, exactly (dispatch's flag table is tested against this list).
func printCommandHelp(w io.Writer, cmd *cmdspec.Command) {
	usage := "rnav " + cmd.Name
	if cmd.Args != "" {
		usage += " " + cmd.Args
	}
	fmt.Fprintf(w, "%s\n\n%s\n", usage, cmd.Summary)
	if len(cmd.Flags) == 0 {
		return
	}
	fmt.Fprintln(w, "\nFlags:")
	tw := tabwriter.NewWriter(w, 0, 4, 2, ' ', 0)
	for _, f := range cmd.Flags {
		name := "--" + f.Name
		if f.Arg != "" {
			name += " " + f.Arg
		}
		fmt.Fprintf(tw, "  %s\t%s\n", name, f.Help)
	}
	tw.Flush()
}

func printSurface(w io.Writer) {
	fmt.Fprintln(w, "rnav — agent-first code navigation and editing")
	fmt.Fprintln(w, "\nUsage: rnav <command> [args] [flags]")

	cats := []struct {
		cat   cmdspec.Category
		title string
	}{
		{cmdspec.CategoryRead, "Read (changes nothing)"},
		{cmdspec.CategoryEdit, "Edit (plan previews, commit applies)"},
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
