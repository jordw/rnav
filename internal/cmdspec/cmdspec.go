// Package cmdspec is the canonical command registry for rnav.
//
// Every command, flag, and category lives here; the CLI, dispatch routing, and
// help surface all derive from this registry. The v1 verb surface is LOCKED
// (see DESIGN.md §5): rnav is one-shot and stateless — pure Read queries, an
// Edit story that is a `plan -> commit` compiler, and two Meta commands. There
// is no server-side staging buffer and no write category beyond plan/commit/emit.
package cmdspec

// Category groups commands by mutation semantics.
type Category int

const (
	// CategoryRead commands are pure functions of the repo (DESIGN.md §5).
	CategoryRead Category = iota
	// CategoryEdit commands form the one-shot plan -> commit pipeline.
	CategoryEdit
	// CategoryMeta commands manage the derived index.
	CategoryMeta
)

func (c Category) String() string {
	switch c {
	case CategoryRead:
		return "read"
	case CategoryEdit:
		return "edit"
	case CategoryMeta:
		return "meta"
	default:
		return "unknown"
	}
}

// Flag describes a single command-line flag. Arg is the value placeholder
// (the empty string marks a boolean flag).
type Flag struct {
	Name string
	Arg  string
	Help string
}

// Command is one entry in the locked v1 surface.
type Command struct {
	Name     string
	Category Category
	Args     string
	Summary  string
	Flags    []Flag
}

// Registry is the locked v1 command surface (DESIGN.md §5). Order is the
// display order within each category.
var Registry = []Command{
	// --- Read (pure) ---
	{
		Name:     "orient",
		Category: CategoryRead,
		Args:     "[path]",
		Summary:  "Repo / directory overview and symbol listing.",
		Flags: []Flag{
			{"grep", "<re>", "filter symbols by name (regex)"},
			{"body", "<str>", "filter symbols whose body contains the string"},
			{"glob", "<pat>", "restrict to files matching the glob"},
			{"lang", "<id>", "restrict to one language"},
			{"kind", "<k>", "restrict to one symbol kind"},
			{"budget", "<n>", "cap output size (tokens)"},
		},
	},
	{
		Name:     "focus",
		Category: CategoryRead,
		Args:     "<target>",
		Summary:  "Read a region (handle | file | file:symbol | file:a-b) with anticipatory context.",
		Flags: []Flag{
			{"sig", "", "signatures only"},
			{"skeleton", "", "collapsed block bodies"},
			{"expand", "<what>", "include dependency signatures (e.g. deps)"},
			{"budget", "<n>", "cap output size (tokens)"},
		},
	},
	{
		Name:     "files",
		Category: CategoryRead,
		Args:     "<pattern>",
		Summary:  "Fulltext search, or path-glob (auto-detected when the pattern has ** or */).",
	},
	{
		Name:     "refs",
		Category: CategoryRead,
		Args:     "<target>",
		Summary:  "Candidate reference hunks for the acceptance vote (DESIGN.md §6.3).",
		Flags: []Flag{
			{"round", "<tight|wide|widest>", "pin one widening round (default: auto-widen)"},
			{"budget", "<n>", "cap output size (tokens)"},
		},
	},
	{
		Name:     "anchor",
		Category: CategoryRead,
		Args:     "<target>",
		Summary:  "Resolve a symbol to its shortest unique, legible address (DESIGN.md §7).",
	},

	// --- Edit (one-shot plan -> commit; no CLI buffer) ---
	{
		Name:     "plan",
		Category: CategoryEdit,
		Args:     "<intent>",
		Summary:  "Compile (repo, intent) -> Plan; mutates nothing; prints a diff + a plan handle.",
		Flags: []Flag{
			{"in", "<target>", "scope the intent to a symbol/region"},
			{"files", "<glob>", "scope the intent to files matching the glob"},
		},
	},
	{
		Name:     "commit",
		Category: CategoryEdit,
		Args:     "<handle> [accept_mask]",
		Summary:  "Re-derive the Plan, check the repo guard, validate-all then write-all (DESIGN.md §5.2).",
		Flags: []Flag{
			{"verify", "", "build/typecheck after the splice"},
			{"dry-run", "", "show what would change without writing"},
		},
	},
	{
		Name:     "emit",
		Category: CategoryEdit,
		Args:     "<handle>",
		Summary:  "Render the Plan as a unified-diff artifact (review/interop only — never an apply path).",
		Flags: []Flag{
			{"o", "<file>", "write the diff to a file"},
		},
	},

	// --- Meta ---
	{
		Name:     "index",
		Category: CategoryMeta,
		Args:     "",
		Summary:  "Rebuild the derived index (full, or touched-file reparse).",
	},
	{
		Name:     "status",
		Category: CategoryMeta,
		Args:     "",
		Summary:  "Index freshness and external-change detection.",
	},
}

// Lookup returns the command with the given name, or nil if none matches.
func Lookup(name string) *Command {
	for i := range Registry {
		if Registry[i].Name == name {
			return &Registry[i]
		}
	}
	return nil
}
