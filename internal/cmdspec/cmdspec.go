// Package cmdspec is the canonical command registry for rnav.
//
// Every command, flag, and category lives here; the CLI, dispatch routing, and
// help surface all derive from this registry. Summaries are user-facing: write
// them in the plain language of README.md and AGENTS.md.
//
//   - Read (CategoryRead): orient, files, refs, changed find things; focus reads them.
//   - Edit (CategoryEdit): plan previews an edit; commit applies it.
//   - Meta: install, verify, version.
//
// rnav is one-shot and stateless: commit re-derives the edit from the same
// arguments; there is no server-side staging buffer.
package cmdspec

// Category groups commands by mutation semantics.
type Category int

const (
	// CategoryRead commands are pure functions of the repo (docs/history.md §5).
	CategoryRead Category = iota
	// CategoryEdit commands form the one-shot plan -> commit pipeline.
	CategoryEdit
	// CategoryMeta commands set rnav up and report on it.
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

// Command is one entry in the command surface.
type Command struct {
	Name     string
	Category Category
	Args     string
	Summary  string
	Flags    []Flag
}

// Registry is the rnav 1.x command surface: its command and flag names are
// part of the compatibility promise (STABILITY.md), and dispatch's flagSpecs
// must accept exactly the flags listed here (dispatch/flags_test.go). Order is the
// display order within each category.
var Registry = []Command{
	// --- Read (pure) ---
	{
		Name:     "orient",
		Category: CategoryRead,
		Args:     "[name]",
		Summary:  "Find symbols by name (filter with --kind, --lang, --glob, --in, --grep), or overview the repo or a directory.",
		Flags: []Flag{
			{"grep", "<re>", "filter symbols by name (regex)"},
			{"glob", "<pat>", "restrict to files matching the glob"},
			{"in", "<scope>", "restrict to a file or directory (repeatable, or comma-separated)"},
			{"lang", "<id>", "restrict to one language"},
			{"kind", "<k>", "restrict to one symbol kind"},
			{"address", "", "print the shortest address that names the target uniquely"},
			{"ballot", "", "number the results, so you can pick some by number"},
		},
	},
	{
		Name:     "focus",
		Category: CategoryRead,
		Args:     "<target>...",
		Summary:  "Read code: a file's outline (or its source, if short), a symbol (file:Symbol, Class:method or a bare Symbol), lines (file:a-b) or a span (file:Sym1-Sym2). Several targets in one call.",
		Flags: []Flag{
			{"pad", "<n>", "widen the region by n lines each side (read a neighbourhood, not a definition)"},
		},
	},
	{
		Name:     "files",
		Category: CategoryRead,
		Args:     "<pattern>...",
		Summary:  "Search file contents for literal text (several patterns match any of them; --regex for a regex), or list paths matching a glob (when the pattern has ** or */).",
		Flags: []Flag{
			{"context", "<n>", "print ±n lines around each hit, merged per file, symbols named"},
			{"in", "<scope>", "only files under this path"},
			{"word", "", "only word-bounded hits"},
			{"regex", "", "treat the pattern(s) as Go regular expressions (RE2); default is literal"},
			{"ballot", "", "number the results, so you can pick some by number"},
			{"in-loop", "", "only hits inside a loop or iterating block (N+1 hunting)"},
			{"json", "", "machine-readable output: one JSON object listing every hit (https://github.com/jordw/rnav/blob/main/docs/json.md)"},
		},
	},
	{
		Name:     "refs",
		Category: CategoryRead,
		Args:     "<Symbol>",
		Summary:  "List the code uses of a name, each tagged def, call or ref; mentions in comments and strings are counted, not listed.",
		Flags: []Flag{
			{"in", "<scope>", "only files under this path"},
			{"ballot", "", "number the uses, so you can pick some by number"},
			{"in-loop", "", "only uses inside a loop or iterating block (N+1 hunting)"},
			{"json", "", "machine-readable output: one JSON object listing every use (https://github.com/jordw/rnav/blob/main/docs/json.md)"},
		},
	},
	{
		Name:     "changed",
		Category: CategoryRead,
		Args:     "[<rev> | <a>..<b> | --since <rev>]",
		Summary:  "Symbols added, removed or modified per file: working tree vs HEAD (default), since <rev> (including uncommitted changes), one commit, or a range.",
		Flags: []Flag{
			{"since", "<rev>", "compare <rev> to the working tree (commits since it, plus uncommitted and untracked changes)"},
			{"in", "<scope>", "only files under this path"},
			{"json", "", "machine-readable output: one JSON object per changed file, one per line (https://github.com/jordw/rnav/blob/main/docs/json.md)"},
		},
	},

	// --- Edit (one-shot plan -> commit; no CLI buffer) ---
	{
		Name:     "plan",
		Category: CategoryEdit,
		Args:     "rename Old --to New | replace --old X --new Y | drop --in file:lo-hi | drop --match X | set <file> <path> <value>",
		Summary:  "Preview an edit without changing any file: the numbered list of sites a rename or drop --match will vote on, or what a replace, drop or set would change.",
		Flags: []Flag{
			{"in", "<target>", "scope the intent to a file/dir, or a line range (file:lo-hi) for replace/drop"},
			{"to", "<name>", "rename: the new name"},
			{"old", "<text|@file|@->", "replace: the text to find (literal); omit for a range replace"},
			{"new", "<text|@file|@->", "replace: the replacement text (@- reads stdin; @@x is a literal @x)"},
			{"edits", "<@file|@->", "replace: several <<<<<<< old / ======= / >>>>>>> new blocks, applied in order, all-or-nothing (stdin is read by default when --old/--new are absent)"},
			{"all", "", "replace: allow the old text to match more than one site"},
			{"match", "<text>", "drop: delete every line containing this literal text; voted"},
			{"round", "<tight|wide|widest>", "rename: how far from the definition to look (default widest: the whole repo)"},
			{"expand", "<ids|all>", "rename: show the listed sites with their whole enclosing symbol, to decide the ones you were unsure of"},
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
		Args:     "rename … <mask> | replace … | insert --after|--before <addr> | drop --in file:lo-hi | drop --match X <mask> | set <file> <path> <value> | create <path>",
		Summary:  "Apply an edit, all-or-nothing; it stops if a file changed since rnav read it (or, for a vote, since the plan). rename and drop --match take a vote mask (1 change, 0 skip, ? unsure); replace, insert, drop --in, set and create apply directly.",
		Flags: []Flag{
			{"verify", "", "run the build check after the splice (.rnav/verify script, else $RNAV_VERIFY_CMD, else `go vet ./...`); exits 3 if none is configured"},
			{"verify=related", "", "as --verify, with $RNAV_RELATED_TESTS set to the tests mapped from the changed files"},
			{"in", "<target>", "as for plan: the scope, or the file, file:Symbol or file:lo-hi to edit"},
			{"to", "<name>", "rename: the new name"},
			{"round", "<tight|wide|widest>", "rename: the round the plan was made with"},
			{"substring", "", "rename: as planned with --substring"},
			{"old", "<text|@file|@->", "replace: the text to find (see plan)"},
			{"new", "<text|@file|@->", "replace: the replacement text (see plan)"},
			{"edits", "<@file|@->", "replace: batched conflict-marker edits (see plan)"},
			{"match", "<text>", "drop: the text the plan matched"},
			{"code", "", "rename: rename every code occurrence in one call, no plan or mask (refused when the name is ambiguous)"},
			{"all", "", "replace: allow the old text to match more than one site"},
			{"force", "", "rename/drop: apply a vote with no matching plan on record; rename --code: accept a name with several definitions as one symbol"},
			{"content", "<text|@file>", "create: the new file's contents; insert: the text to insert"},
			{"after", "<addr>", "insert: below file:Symbol (a blank line between), below file:N, or at the end of file"},
			{"before", "<addr>", "insert: above file:Symbol (and its doc comment), above file:N, or at the start of file"},
			{"value", "<text|@file|@->", "set: the value (see plan)"},
			{"string", "", "set: write the value as a string"},
			{"create", "", "set: also create missing intermediate maps"},
			{"delete", "", "set: remove the key or list item at the path"},
		},
	},
	// --- Meta ---
	{
		Name:     "install",
		Category: CategoryMeta,
		Args:     "",
		Summary:  "Write rnav's agent cheatsheet into ~/.claude/CLAUDE.md as a managed block, replaced in place when a new rnav changes it.",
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
		Summary:  "Run the build check that --verify uses. --detect shows what it would run; --save [cmd] stores one in .rnav/verify.",
		Flags: []Flag{
			{"detect", "", "print the configured check and the one detected from the project layout"},
			{"save", "", "write .rnav/verify from the given command, or the detected one"},
			{"related", "", "set $RNAV_RELATED_TESTS from the given changed files"},
		},
	},
	{
		Name:     "version",
		Category: CategoryMeta,
		Args:     "",
		Summary:  "Print rnav's version (also --version).",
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
