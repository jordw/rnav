// Package cmdspec is the canonical command registry for rnav.
//
// Every command, flag, and category lives here; the CLI, dispatch routing, and
// help surface all derive from this registry. The v2 verb surface is 8 verbs
// organized by the core loop (DESIGN.md §4A: enumerate → render → vote → act):
//
//   - Enumerators (CategoryRead): orient, files, refs — produce candidates.
//   - Acts: focus (read, CategoryRead); plan + commit (edit, CategoryEdit).
//   - Meta: index, status.
//
// rnav is one-shot and stateless: a Plan is a value the agent hands back to
// commit; there is no server-side staging buffer. Folded/deferred since v1
// (DESIGN.md §5): `anchor` → `orient --address`; `emit` → deferred.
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
		Summary:  "Repo / directory overview, symbol listing, and address resolution.",
		Flags: []Flag{
			{"grep", "<re>", "filter symbols by name (regex)"},
			{"body", "<str>", "filter symbols whose body contains the string"},
			{"glob", "<pat>", "restrict to files matching the glob"},
			{"lang", "<id>", "restrict to one language"},
			{"kind", "<k>", "restrict to one symbol kind"},
			{"address", "", "resolve the target to its shortest unique handle (former anchor; §7)"},
			{"ballot", "", "number the results for triage (surfaced vote, §4A.1)"},
			{"budget", "<n>", "cap output size (tokens)"},
		},
	},
	{
		Name:     "focus",
		Category: CategoryRead,
		Args:     "<target>...",
		Summary:  "Read one or more regions (handle | file | file:symbol | file:a-b | file:Sym1-Sym2) with anticipatory context.",
		Flags: []Flag{
			{"pad", "<n>", "widen the region by n lines each side (read a neighbourhood, not a definition)"},
			{"sig", "", "signatures only"},
			{"skeleton", "", "collapsed block bodies"},
			{"budget", "<n>", "cap output size (tokens)"},
		},
	},
	{
		Name:     "files",
		Category: CategoryRead,
		Args:     "<pattern>...",
		Summary:  "Fulltext search (several patterns = any of them), or path-glob (auto-detected when the pattern has ** or */).",
		Flags: []Flag{
			{"context", "<n>", "print ±n lines around each hit, merged per file, symbols named"},
			{"word", "", "only word-bounded hits"},
			{"regex", "", "treat the pattern(s) as Go regular expressions (RE2); default is literal"},
			{"ballot", "", "number the results for triage (surfaced vote, §4A.1)"},
			{"in-loop", "", "only hits inside a loop, iterating block, or collection render (N+1 hunting)"},
			{"json", "", "machine-readable output: one JSON object per hit"},
		},
	},
	{
		Name:     "refs",
		Category: CategoryRead,
		Args:     "<target>",
		Summary:  "Candidate reference hunks for the acceptance vote (DESIGN.md §6.3).",
		Flags: []Flag{
			{"round", "<tight|wide|widest>", "pin one widening round (default: auto-widen)"},
			{"ballot", "", "render candidates in the §6.3 vote wire format (surfaced vote, §4A.1)"},
			{"in-loop", "", "only candidates inside a loop, iterating block, or collection render (N+1 hunting)"},
			{"json", "", "machine-readable output: one JSON object per candidate"},
			{"budget", "<n>", "cap output size (tokens)"},
		},
	},
	{
		Name:     "changed",
		Category: CategoryRead,
		Args:     "[<rev> | <a>..<b> | --since <rev>]",
		Summary:  "Symbols added / removed / modified per file: working tree vs HEAD (default), since <rev> (incl. uncommitted), one commit, or a range.",
		Flags: []Flag{
			{"since", "<rev>", "compare <rev> to the working tree (commits since it, plus uncommitted and untracked changes)"},
			{"in", "<scope>", "only files under this path"},
			{"json", "", "machine-readable output: one JSON object per changed file"},
		},
	},

	{
		Name:     "route",
		Category: CategoryRead,
		Args:     "[VERB] <url-path | controller#action>",
		Summary:  "Framework routes (Rails config/routes.rb): URL → route line → controller action address, or handler → its routes; bare lists the table.",
		Flags: []Flag{
			{"json", "", "machine-readable output"},
		},
	},

	// --- Edit (one-shot plan -> commit; no CLI buffer) ---
	{
		Name:     "plan",
		Category: CategoryEdit,
		Args:     "rename Old --to New | replace --old X --new Y | drop --in file:lo-hi | drop --match X | set <file> <path> <value>",
		Summary:  "Compile (repo, intent) -> Plan; mutates nothing; prints the candidate hunks.",
		Flags: []Flag{
			{"in", "<target>", "scope the intent to a file/dir, or a line range (file:lo-hi) for replace/drop"},
			{"to", "<name>", "rename: the new name"},
			{"old", "<text|@file|@->", "replace: the text to find (literal); omit for a range replace"},
			{"new", "<text|@file|@->", "replace: the replacement text (@- reads stdin; @@x is a literal @x)"},
			{"edits", "<@file|@->", "replace: several <<<<<<< old / ======= / >>>>>>> new blocks, applied in order, all-or-nothing (stdin is read by default when --old/--new are absent)"},
			{"round", "<tight|wide|widest>", "rename: locality round (default widest)"},
			{"expand", "<ids|all>", "rename: re-render hunks with their enclosing symbol"},
			{"substring", "", "rename: match the token inside larger identifiers, case-variant aware (old→new, Old→New, OLD→NEW); voted"},
			{"value", "<text|@file|@->", "set: the value (instead of the positional <value>); parsed as a JSON/YAML scalar or flow literal"},
			{"string", "", "set: write the value as a string whatever it looks like (42 → \"42\")"},
			{"create", "", "set: also create missing intermediate maps (a missing final key is always inserted)"},
			{"delete", "", "set: remove the key or list item at the path"},
		},
	},
	{
		Name:     "commit",
		Category: CategoryEdit,
		Args:     "rename … <mask> | replace … | drop --in file:lo-hi | drop --match X <mask> | set <file> <path> <value> | create <path>",
		Summary:  "Re-derive the Plan, validate-all then write-all (DESIGN.md §5.2). rename takes a vote mask; replace/drop/set/create apply all.",
		Flags: []Flag{
			{"verify", "", "run the build check after the splice (.rnav/verify script, else $RNAV_VERIFY_CMD, else `go vet ./...`); exits 3 if none is configured"},
			{"verify=related", "", "as --verify, with $RNAV_RELATED_TESTS set to the tests mapped from the changed files"},
			{"edits", "<@file|@->", "replace: batched conflict-marker edits (see plan)"},
			{"force", "", "rename: skip the stale-plan freshness check (commit a partial vote with no matching plan on record)"},
			{"content", "<text|@file>", "create: the new file's contents"},
			{"value", "<text|@file|@->", "set: the value (see plan)"},
			{"string", "", "set: write the value as a string"},
			{"create", "", "set: also create missing intermediate maps"},
			{"delete", "", "set: remove the key or list item at the path"},
			{"dry-run", "", "show what would change without writing"},
		},
	},
	// emit (Plan → unified-diff artifact) is DEFERRED in v2 (DESIGN.md §5): it
	// touches no loop edge and is never an apply path. Revive only on interop demand.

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
	{
		Name:     "install",
		Category: CategoryMeta,
		Args:     "",
		Summary:  "Write rnav's agent instructions into ~/.claude/CLAUDE.md (a hash-versioned managed block).",
		Flags: []Flag{
			{"target", "<path>", "file to manage (default: ~/.claude/CLAUDE.md)"},
			{"uninstall", "", "remove the managed block instead of writing it"},
			{"print", "", "print the block to stdout; write nothing"},
			{"dry-run", "", "report what would change without writing"},
		},
	},
	{
		Name:     "verify",
		Category: CategoryMeta,
		Args:     "[changed files]",
		Summary:  "Run the build check --verify uses; --detect shows what it would run, --save [cmd] confirms one into .rnav/verify.",
		Flags: []Flag{
			{"detect", "", "print the configured check and the one detected from the project layout"},
			{"save", "", "write .rnav/verify from the given command, or the detected one"},
			{"related", "", "set $RNAV_RELATED_TESTS from the given changed files"},
		},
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
