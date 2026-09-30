# rnav

rnav is a command-line tool that lets AI coding agents edit code quickly — get to the right spot, change it safely, and move on.

How fast an agent gets work done on a real codebase comes down to two things: how quickly it finds the code that matters, and how reliably it changes it. The usual approach is slow on both counts — reading whole files to locate things eats the agent's context and its turns, and editing by pasting text back invites mistakes that cost still more turns to undo. rnav makes both fast. It hands back compact outlines and exact search hits, so the agent lands on the right code in one shot (and a fraction of the tokens), then applies edits through a reviewable, all-or-nothing process that goes in cleanly the first time.

It covers 14 languages, needs no language server, build step, or configuration, and works just as well typed by hand as driven by an agent.

## The idea

Most code tools try to be the smart one — language servers, type checkers, graphs that model what your code *means*. It's enormous machinery, it's never quite finished, and it falls apart exactly where real code gets interesting: reflection, macros, code generation, dynamic dispatch.

rnav bets the other way. A good coding agent already understands code — reading it and reasoning about it is the thing it does best. So rnav doesn't try to duplicate that. It sticks to what a tool can do perfectly and fast — search text, outline structure, locate symbols, edit files atomically — and leaves the meaning to the agent. Less machinery to run is less for the agent to wait on.

Renaming shows the division of labor. A function is used in 80 places: rnav finds all 80 and lists them, numbered. The agent marks each one keep or skip with a single `1` or `0` — fast to read, fast to answer. rnav applies exactly those edits, stops cold if a file changed since you planned, and runs your build afterward to confirm nothing broke. No reference-graph analysis to wait on — just a complete list, a careful apply, and the whole rename done in one turn.

## Install

```sh
git clone https://github.com/jordw/rnav
cd rnav
make install
```

This builds `rnav` into `~/.local/bin` and adds a short instruction block to `~/.claude/CLAUDE.md`, so a Claude Code session knows to route its file operations through rnav. The block is kept to the essentials so it's cheap to load every session; the rest lives behind `rnav help <topic>` (focus, search, replace, rename, drop, set, changed, verify). To manage a different file, use `rnav install --target <path>`; to preview the block without writing anything, `rnav install --print`; to undo it all, `make uninstall`.

If you just want the binary:

```sh
go build -o rnav .   # needs Go 1.24+
```

## Trying it out

```sh
rnav orient                              # list every symbol in the repo
rnav orient Parse                        # find symbols named like "Parse"
rnav focus internal/plan/plan.go         # outline a file
rnav focus internal/plan/plan.go:Rename  # read one function
rnav focus Rename                        # find a symbol by name and read it
rnav files "TODO"                        # search file contents
rnav refs Rename                         # find where a symbol is used
```

The first command in a new repo builds a small search index under `~/.rnav/`. After that everything is fast, and there's still nothing to set up.

## Reading and searching

- **`orient`** is your map of the codebase. With no argument it lists every symbol; give it a name to search. `rnav orient --address Foo` prints the shortest unambiguous way to refer to a symbol, and you can narrow results with `--grep`, `--kind`, `--lang`, or `--glob`.
- **`focus`** reads code. Point it at a file and you get an outline; at a `file:Symbol` and you get that symbol's source; at a `file:10-25` and you get those lines. A bare symbol name works too, and so does `Class:method` — when the part before the colon isn't a file, it's resolved as a container symbol and the member is found by receiver or nesting.
- **`files`** searches file contents and returns the matching lines. If your pattern looks like a path glob (`**/*.go`), it searches filenames instead.
- **`refs`** finds where a symbol is used, labeling each result as real code versus a mention in a comment or string.
- Both tag hits that run once per item — `[in loop: .each L42]` inside a Ruby block on a core iterating method (`each`, `map`, `times`, …), a `for`/`while` loop, or a JS `.forEach`/`.map` callback. That's the question an N+1 query hunt turns on, and `--in-loop` shows only those hits: `rnav files '.comments' --in-loop`.
- **`changed`** summarizes what changed at the symbol level: per file, which functions, methods and classes were added, removed or modified. With no argument it compares your working tree to `HEAD`; `rnav changed --since <rev>` catches you up on everything since a revision (uncommitted work included), `rnav changed <rev>` reviews a single commit, and `rnav changed a..b` covers a range. Removed symbols say where they used to be (`was <rev>:path:line`), symbols moved between files are linked, and every added or modified line ends in an address you can pass straight to `focus`. Files rnav can't parse are listed with their line counts; `--in <path>` narrows it and `--json` makes it scriptable.

## Making changes

Edits happen in two steps. `plan` shows you exactly what would change and touches nothing. `commit` re-derives the plan from the current tree and applies your vote — but a positional vote (a partial keep/skip mask) only applies if the tree hasn't moved since you planned. `plan` records a fingerprint of the ballot it showed you; if a new occurrence appeared or a file shifted before `commit`, the fingerprints won't match and commit refuses and asks you to re-plan, rather than silently applying your vote to the wrong sites. You don't pass anything for this — it's automatic.

**Renaming** is the headline feature:

```sh
rnav plan   rename OldName --to NewName
rnav commit rename OldName --to NewName 1101 --verify
```

`plan` prints a numbered list of everywhere the name appears — code candidates first, then any comment/string occurrences as a labeled tail. Each line brackets the occurrence it stands for (`return «Foo»() + Foo()`), so two hits on one line are two distinct votes. You give `commit` a string of 1s and 0s — one per item — to say which ones to change (leave it off to accept them all). The mask must vote on every code candidate; a mask that's too short, too long, or has any other character is refused before anything is written. A mask covering just the code candidates automatically skips the tail, so the common case stays short; but nothing is hidden, so if you want to rename the name where it appears in a comment or string too (or a real code site the classifier mislabeled), you can vote that item up in the same pass. `commit` confirms nothing moved since you planned before applying a partial vote (see "How it keeps edits safe" below). `--verify` runs your build afterward to catch anything that broke.

- `--substring` matches the name *inside* larger identifiers and across capitalization — handy for renaming a whole concept that appears as `fooBar`, `FooBar`, and `FOO_BAR`. Because it matches broadly, you skim the list and skip anything it shouldn't touch.

**Smaller edits** skip the review and just apply:

```sh
rnav commit replace --in file.go --old 'x' --new 'y'   # find and replace, scoped to a file
rnav commit replace --in file.go:20-25 --new '...'     # rewrite specific lines
rnav commit drop    --in file.go:20-25                 # delete specific lines
rnav commit create  path/new.go --content '...'        # create a file
```

A literal `replace` has to match exactly one place. If `--old` also appears somewhere else, commit lists the matches and writes nothing; widen the text until it's unique, or pass `--all` to change every match.

For several edits at once, or any text with quotes and `$` in it, pipe
conflict-marker blocks through a heredoc. Nothing needs escaping, the blocks
apply in order, and either every one of them matches or nothing is written:

```sh
rnav commit replace --in deploy.yml --verify <<'EOF'
<<<<<<< old
      run: make
=======
      run: make build
>>>>>>> new
EOF
```

**Config values** in JSON and YAML files can be changed by path. You don't need
a script that loads the file, changes a key and dumps it back, which rewrites
every line in the process. `set` splices only the value's bytes, so
indentation, key order, quoting and comments are unchanged. `plan set` shows the
diff.

```sh
rnav plan   set cf.json DistributionConfig.HttpVersion http2and3
rnav commit set deploy.yml on.push.branches '[master]'
rnav commit set deploy.yml 'jobs.deploy.steps[Verify rollout].run' 'make verify'
rnav commit set deploy.yml env.LEGACY_FLAG --delete
```

Paths use dotted keys, `[n]` indices, and quoted keys for names that contain
dots or spaces (`a."b.c"` or `a["b.c"]`). YAML list items can also be picked by
their `name:`, the same address `focus` shows. Values are read as JSON/YAML
literals, so `true`, `42` and `[a, b]` keep their types. Pass `--string` to
store the value as a string instead. If the last key in the path is missing, it
is added after its siblings at their indentation. `--create` also adds any
missing parent maps. Any other missing segment is an error that lists the keys
available at that point.

**Sweeping deletions** get the same ballot treatment as a rename. `drop --match`
lists every occurrence of a literal text — each hunk is the occurrence's whole
line, extended to the end of its statement when the line leaves brackets open —
and you vote which ones to delete:

```sh
rnav plan   drop --match 'debugPrint('        # numbered ballot of deletion candidates
rnav commit drop --match 'debugPrint(' 1101 --verify
```

Occurrences in comments and strings rank into the labeled tail, overlapping
regions merge into a single hunk, and a partial vote is bound to the ballot you
saw — if the tree changed since `plan`, commit refuses and asks you to re-plan.


For anything multi-line, `--old`, `--new`, `--content`, and `set`'s `--value` can read their value from a file with `@path` instead of the command line.

It's worth wiring up **verify**. `--verify` looks for a `.rnav/verify` script in your repo, then a `$RNAV_VERIFY_CMD` environment variable, and falls back to `go vet` for Go projects. With none of those, it exits 3 (the edit is applied but nothing checked it) and suggests the command it detected (Rails, rspec, npm, cargo, pytest, `make test`, …). `rnav verify --save` confirms that suggestion into `.rnav/verify`. `--verify=related` passes just the tests mapped from the files you changed, so verifying every edit stays cheap on a big suite.

When verify fails, rnav reads the log for you: every file:line in your own code that the output points at is printed as a `file:Symbol` address with its source line, so the next step is a `focus`, not scrolling. Verify also compares the git working tree before and after the check and warns if the check itself rewrote tracked files — a test run re-dumping `db/structure.sql`, a formatter — so those writes don't slip into a commit. Edits to generated files (lock files, schema dumps, `DO NOT EDIT` headers) get a warning at plan and commit time.

You can run rnav from any directory in a repo. Every command covers the whole enclosing git repository, so a rename started in a subdirectory still finds every site. Paths you type are relative to where you stand. A typo'd flag is an error rather than being ignored.

## How it keeps edits safe

There's only one way rnav changes a file, and it's deliberately boring. It works out the exact byte ranges to edit, records a checksum of each file, and writes the changes only if every checksum still matches — otherwise it stops and asks you to re-plan. It keeps backups while it works, and verifies the result by reading it back (and building, if you asked). One honest caveat: edits across several files are safe file-by-file but not one atomic transaction, so a crash mid-write could leave some files changed and others not.

## What it supports

C, C++, C#, Go, Java, Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift, TypeScript/JavaScript, and Zig. rnav reads structure with hand-written parsers and deliberately stops short of deep type analysis — that's the part the agent handles.

YAML and ERB files get lighter structural outlines, so config and templates have durable addresses too: `deploy.yml:jobs.deploy.steps[Verify rollout]`, `show.html.erb:content_for:sidebar`. These names only mean something inside their file, so they're used for reading and editing a file, not for repo-wide symbol search.

rnav is framework-agnostic by design: it understands languages, not libraries built on them. Where a language has a general convention, rnav uses it: in Ruby, a class-body call whose leading arguments are symbols (`has_many :photos`, `delegate :url, to: :image`, `const :id, Integer`) usually declares those names, so they're indexed as `declared` symbols — `orient` and `focus` find them, and `refs` tags the line `decl` rather than `def`, because the same shape is sometimes a reference (`before_action :authenticate`). Templates referenced by a string (`render 'shared/photo'`) and routes are found with `files`, the same way in every framework.

## Status

rnav works and is well-tested across all 14 languages — it's built by using it to build itself. But it's an experiment by one person, not a finished product.

It also isn't trying to be a language server, a type checker, or a refactoring engine you'd run unattended in CI. It finds and edits; the agent supplies the understanding. Where that trade-off has real limits — names that only appear through reflection or macros, atomicity across many files — they're written up plainly in [DESIGN.md](DESIGN.md) rather than papered over.

## Going deeper

- **[DESIGN.md](DESIGN.md)** — the full design and the reasoning behind it.
- **[AGENTS.md](AGENTS.md)** — the cheat sheet rnav hands to an agent.
- **[experiments/vote/](experiments/vote/)** — the measurements the design rests on.

## License

rnav is released under the [MIT License](LICENSE).
