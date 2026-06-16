# rnav

rnav is a command-line tool that helps AI coding agents read and edit code without drowning in it.

When an agent works on a codebase, most of its effort goes into two things: *finding* the right code and *changing it safely*. If it does that by reading whole files into its context, it burns through its limited memory fast — and edits made by pasting text around are easy to get subtly wrong. rnav handles both jobs. It returns compact outlines and targeted search results instead of raw file dumps, and it makes edits through a careful, reviewable, all-or-nothing process.

It works across 14 languages, needs no language server or build step, and has nothing to configure. You can run it by hand, but it's built for an agent to drive.

## The idea

Plenty of tools try to make *themselves* understand your code — language servers, type checkers, symbol graphs. That's a lot of machinery, it's never quite finished, and it tends to be wrong exactly where code gets interesting: reflection, macros, dynamic dispatch, re-exports.

rnav makes the opposite bet. A modern coding agent can already read code and reason about it — that's the whole point of it. So rnav doesn't try to be the clever one. It does the things a tool can do quickly and reliably — search text, outline structure, point at symbols, edit files atomically — and leaves the understanding to the agent.

Renaming is the clearest example. Say a function is used in 80 places. rnav finds every one and lists them, numbered. The agent marks each as keep-or-skip with a single character — `1` or `0`. rnav makes exactly the accepted edits, refuses if a file changed underneath it, and runs your build to confirm nothing broke. There's no clever cross-reference analysis — just a fast, complete list and a careful apply. The agent's judgment fills in the part a tool would get wrong.

## Install

```sh
git clone https://github.com/jordw/rnav
cd rnav
make install
```

This builds `rnav` into `~/.local/bin` and adds a short instruction block to `~/.claude/CLAUDE.md`, so a Claude Code session knows to route its file operations through rnav. To manage a different file, use `rnav install --target <path>`; to preview the block without writing anything, `rnav install --print`; to undo it all, `make uninstall`.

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
- **`focus`** reads code. Point it at a file and you get an outline; at a `file:Symbol` and you get that symbol's source; at a `file:10-25` and you get those lines. A bare symbol name works too.
- **`files`** searches file contents and returns the matching lines. If your pattern looks like a path glob (`**/*.go`), it searches filenames instead.
- **`refs`** finds where a symbol is used, labeling each result as real code versus a mention in a comment or string.

## Making changes

Edits happen in two steps. `plan` shows you exactly what would change and touches nothing. `commit` applies it — but only if the files haven't changed since you planned, so you can't accidentally clobber work done in the meantime.

**Renaming** is the headline feature:

```sh
rnav plan   rename OldName --to NewName
rnav commit rename OldName --to NewName 1101 --verify
```

`plan` prints a numbered list of everywhere the name appears in code. You give `commit` a string of 1s and 0s — one per item — to say which ones to change. (Leave it off to accept them all.) `--verify` runs your build afterward to catch anything that broke. Two options widen the net:

- `--include-text` also lists the name where it shows up in comments and strings, so you can clean those up in the same pass.
- `--substring` matches the name *inside* larger identifiers and across capitalization — handy for renaming a whole concept that appears as `fooBar`, `FooBar`, and `FOO_BAR`. Because it matches broadly, you skim the list and skip anything it shouldn't touch.

**Smaller edits** skip the review and just apply:

```sh
rnav commit replace --in file.go --old 'x' --new 'y'   # find and replace, scoped to a file
rnav commit replace --in file.go:20-25 --new '...'     # rewrite specific lines
rnav commit drop    --in file.go:20-25                 # delete specific lines
rnav commit create  path/new.go --content '...'        # create a file
```

For anything multi-line, `--old`, `--new`, and `--content` can read their value from a file with `@path` instead of the command line.

It's worth wiring up **verify**. `--verify` looks for a `.rnav/verify` script in your repo, then a `$RNAV_VERIFY_CMD` environment variable, and falls back to `go vet` for Go projects. Point it at your test command and rnav will run it after every edit.

## How it keeps edits safe

There's only one way rnav changes a file, and it's deliberately boring. It works out the exact byte ranges to edit, records a checksum of each file, and writes the changes only if every checksum still matches — otherwise it stops and asks you to re-plan. It keeps backups while it works, and verifies the result by reading it back (and building, if you asked). One honest caveat: edits across several files are safe file-by-file but not one atomic transaction, so a crash mid-write could leave some files changed and others not.

## What it supports

C, C++, C#, Go, Java, Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift, TypeScript/JavaScript, and Zig. rnav reads structure with hand-written parsers and deliberately stops short of deep type analysis — that's the part the agent handles.

## Status

rnav works and is well-tested across all 14 languages — it's built by using it to build itself. But it's an experiment by one person, not a finished product.

It also isn't trying to be a language server, a type checker, or a refactoring engine you'd run unattended in CI. It finds and edits; the agent supplies the understanding. Where that trade-off has real limits — names that only appear through reflection or macros, atomicity across many files — they're written up plainly in [DESIGN.md](DESIGN.md) rather than papered over.

## Going deeper

- **[DESIGN.md](DESIGN.md)** — the full design and the reasoning behind it.
- **[AGENTS.md](AGENTS.md)** — the cheat sheet rnav hands to an agent.
- **[experiments/vote/](experiments/vote/)** — the measurements the design rests on.

## License

There isn't one yet, which means rnav is "all rights reserved" by default. If you'd like to use it, open an issue and we'll sort it out.
