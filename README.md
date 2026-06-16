# rnav

**Agent-first code navigation and editing.** A small, fast CLI that gets a coding
agent to the exact right code as cheaply as possible — and makes its edits safe —
without trying to do the agent's thinking for it.

rnav gives an agent cheap retrieval (search, symbol outlines, references), stable
addressing, and reviewable, hash-guarded edits across **14 languages** — with no
language server, no build step, and no project configuration.

> [!NOTE]
> rnav is an experimental, single-author tool, developed by dogfooding it on its
> own source. It works and is test-locked, but it is not a polished product — see
> [Status](#status).

## Why

Most "smart" code tools try to make the *tool* understand your code — a
scope/binding graph, a type system, a language server. That machinery is expensive
to build, never finished, and wrong exactly at the edges that matter (dynamic
dispatch, macros, reflection, re-exports).

rnav takes the opposite bet: **the agent is already the semantic engine.** So the
tool's job shrinks to what it can do perfectly and cheaply — find text, outline
structure, address symbols, apply edits atomically — and hands judgment back to the
agent. The agent reads and decides; rnav addresses and applies.

The hard case makes this concrete. Renaming a symbol across a repo becomes a
**vote**: rnav lists every candidate occurrence, classified as code vs.
comment/string; the agent marks each keep-or-skip with a single token; rnav applies
the accepted set behind a hash guard and runs a build to check. No binding graph
required — the agent's vote recovers correctness, and a noisy candidate costs one
character to reject.

## Install

```sh
git clone https://github.com/jordw/rnav
cd rnav
make install        # build → ~/.local/bin, then register the agent instructions
```

`make install` puts `rnav` on your `PATH` and writes a managed instruction block
into `~/.claude/CLAUDE.md`, so an agent session (e.g. Claude Code) routes its file
operations through rnav. Override the install dir with `BIN=...`; `rnav install
--print` shows the block without writing it, `--target <path>` manages a different
file, and `make uninstall` removes everything.

Just want the binary, no agent integration?

```sh
go build -o rnav .   # requires Go 1.24+
```

## Quick start

```sh
rnav orient                         # every symbol in the repo
rnav orient Parse                   # symbols whose name matches "Parse"
rnav focus internal/plan/plan.go         # a file's outline (symbols + lines)
rnav focus internal/plan/plan.go:Rename  # one symbol's source
rnav focus Rename                        # resolve a bare name, then read it
rnav files "TODO"                        # full-text search → matching file:line: text
rnav refs Rename                    # references to a symbol, classified
```

The first command in a repo builds a trigram + symbol index under `~/.rnav/repos/`;
later commands reuse it. There's no daemon and no setup.

## Reading & searching

| Command | What it does |
|---|---|
| `orient [name]` | List or search symbols across the repo. `--address <sym>` prints the shortest unique handle; filter with `--grep <re>`, `--kind <k>`, `--lang <id>`, `--glob <pat>`. |
| `focus <target>` | Read a region. Target is `file`, `file:Symbol`, `file:10-25`, or a bare symbol name. |
| `files <pattern>` | Full-text search returning matching lines, or a path glob when the pattern has `**` / `*/`. |
| `refs <symbol>` | Reference candidates, each tagged `code` / `comment` / `string`. |

## Editing

Every edit is a two-step **plan → commit**. `plan` compiles a preview and mutates
nothing; `commit` applies it behind a per-file hash guard that refuses if the file
changed since you planned.

### Rename by vote

```sh
rnav plan   rename OldName --to NewName               # ballot of candidate hunks
rnav commit rename OldName --to NewName 1101 --verify # apply the voted subset, then build-check
```

`plan` lists every code occurrence as a numbered ballot. You return a positional
bit-vector — `1` keep, `0` skip — so the easy bulk is nearly free and noise costs
one character to reject. `commit` applies the accepted set; a blank mask accepts
all. Always pass `--verify`: it runs your build check afterward, the cheapest real
signal that the rename is complete and consistent.

Two flags widen what a rename can reach:

- **`--include-text`** — also put comment and string occurrences on the ballot
  (class-tagged), so you can retire a name from code *and* prose in one reviewed
  pass instead of a separate, unguarded find/replace.
- **`--substring`** — match the token *inside* larger identifiers, case-aware
  (`old→new`, `Old→New`, `OLD→NEW`). One voted pass covers a concept that spans
  `fooDir`, `FooBar`, and `FOO_HOME`. Recall is broad on purpose, so you vote — a
  coincidental substring is rejected on the ballot.

### Direct edits

No vote; applied all-at-once, still hash-guarded:

```sh
rnav commit replace --in file.go --old 'x' --new 'y'   # literal find/replace, scoped
rnav commit replace --in file.go:20-25 --new '...'     # replace a line range
rnav commit drop    --in file.go:20-25                 # delete a line range
rnav commit create  path/new.go --content '...'        # new file (makes parent dirs)
```

`--old`, `--new`, and `--content` accept `@path` to load the value from a file —
handy for multi-line content that would fight shell quoting.

### Verify

`--verify` runs a build check after the splice: a `.rnav/verify` script if the repo
provides one, else `$RNAV_VERIFY_CMD`, else `go vet ./...` for a Go module. Point it
at your real build/test command to make `--verify` catch runtime breaks, not just
compile errors.

## How it works

rnav is one loop — **enumerate → render → vote → act**:

```
query → ENUMERATE → candidates → RENDER → ballot → VOTE (you) → ACT → result
```

The agent's entire surface against rnav is a single edge: it reads a rendered ballot
and emits a positional bit-vector. Enumerating, classifying, splicing, and verifying
are all the tool's job. Renames, searches, and dead-code triage are the same loop
with a different enumerator and a different act.

**Addressing.** Symbols resolve to the shortest form that is both unique and legible
— a bare name (`Rename`) when unique, else qualified (`plan.Rename`), else a short
hash handle. `file:Symbol` always works as the explicit form. Handles survive body
edits and line drift, and fail loud — never silently wrong — when stale.

**Safety.** Every mutation goes through one path: a pure planner produces hunks, and
a dumb applier splices them behind a per-file hash guard with backup-based recovery,
validating all hunks before writing any. The planner is golden-testable; results are
verified by re-reading and (optionally) building. It is per-file atomic, not
crash-atomic across files — see [DESIGN.md](DESIGN.md).

## Languages

C, C++, C#, Go, Java, Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift,
TypeScript/JavaScript, and Zig (~22 file extensions). rnav uses hand-written lexers
plus light structural extraction — there is deliberately no per-language binding or
scope resolution. That's the agent's job.

## Status

The read/navigation core and the plan → commit edit model work and are test-locked
across all 14 languages. rnav is developed by using it on itself.

What's intentionally **not** here: a binding/scope graph, a type checker, or a
language server. rnav is not a deterministic standalone refactoring engine for CI —
it's a tool for an agent that supplies the semantics. The honest open risks
(selection recall on token-hidden dispatch like reflection and macros; multi-file
crash-atomicity) are documented rather than hidden — see [DESIGN.md](DESIGN.md) §11.

## Documentation

- **[DESIGN.md](DESIGN.md)** — the full design: the loop, the edit model, the
  quality model, known risks, and open questions.
- **[AGENTS.md](AGENTS.md)** — the agent cheatsheet that `rnav install` registers.
- **[experiments/vote/](experiments/vote/)** — the measurement harness behind the
  design claims.

## License

No license is set yet, so rnav is "all rights reserved" by default. If you'd like to
use it, please open an issue.
