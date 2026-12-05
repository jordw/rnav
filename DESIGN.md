# rnav — Design

This describes rnav 1.0 as shipped. What 1.x keeps stable is in
[STABILITY.md](STABILITY.md); the `--json` schemas are in
[docs/json.md](docs/json.md). The pre-1.0 design spec — the bets, the
measurements behind them, and the phase plan rnav was built from — is kept in
[docs/history.md](docs/history.md). Code comments cite its sections as `§N`.

## What rnav is

rnav is a command-line tool that AI coding agents use to read and edit code.
Its job is to get an agent to the exact right code as cheaply as possible, and
to make its edits safe, without doing the agent's thinking for it.

The bet: **the agent is the semantic engine.** Code tooling usually tries to
understand code (scope graphs, type checkers, language servers) so the caller
needn't. rnav doesn't. It supplies cheap retrieval, addressing, labelling and
safe splicing, and the agent reads and decides. Two consequences shape it:

- **Finishable only.** rnav keeps code it can finish and guarantee: lexers and
  light structural extraction (symbols, their spans, containers, signatures)
  for 16 languages, written by hand with no parser generator or language
  server. There is no binding graph and no import resolution. When a question
  needs binding semantics ("which of these 80 `Save` calls are this `Save`?"),
  rnav lists the candidates and the agent votes.
- **Pure planning, dumb applying.** Deciding what to change is a pure function
  of the repo and the intent; applying is a hash-guarded splice that refuses if
  any file moved.

## The loop

Every operation is one loop: **enumerate → render → vote → act**.

- **Enumerate** finds candidates with total recall: every textual occurrence of
  a name, every line matching a pattern, every symbol matching a filter.
- **Render** numbers them, names each one's enclosing symbol, and orders them.
  Classification (code vs comment vs string, per language) **ranks, never
  filters**: a comment or string occurrence goes to a labelled tail rather than
  disappearing, so a classifier mistake can mis-rank a site but never silently
  drop it.
- **Vote** is the agent's one-token-per-candidate answer: a mask of `1`
  (change), `0` (skip) and `?` (unsure, skipped; `plan --expand` shows chosen
  sites inside their whole enclosing symbol to settle them).
- **Act** applies the accepted set: read it, rename it, delete it.

Rename and `drop --match` use the loop with a vote; `files` and `refs` stop at
render (their `--ballot` numbering lets an agent pick from the list); `replace`,
`insert`, `create` and `set` are single-site acts with nothing to vote on.

## Command surface

| Command | Role |
|---|---|
| `orient [name]` | find symbols by name, kind, language, path; `--address` prints a symbol's shortest unique address |
| `focus <target>...` | read: a file's outline (or source, if short), a symbol, lines, a span |
| `files <pattern>...` | literal (or `--regex`) fulltext search, or a path glob; hits carry their enclosing symbol and loop context |
| `refs <Symbol>` | a name's code uses, each tagged `def`/`decl`/`call`/`ref`; comment/string mentions counted |
| `changed` | symbols added, removed and modified between revisions or against the working tree |
| `plan …` | preview an edit: the ballot for a rename or `drop --match`, the diff for anything else |
| `commit …` | apply an edit, all-or-nothing |
| `install`, `verify`, `version` | write the agent cheatsheet, run the build check, print the version |

`rnav help` lists every flag; `rnav help <topic>` documents an area in depth.

## Addressing

Every hit prints as an address, `path:line [Symbol]`, and every address is a
valid `focus` target. Targets are `file`, `file:Symbol`, `Class:method`, a bare `Symbol`, `file:N`, `file:a-b` and `file:Sym1-Sym2`.
A bare name that matches several symbols is refused with the candidates
listed. Edits take the same addresses (`--in file:Symbol`, `--in file:a-b`),
so the agent never has to quote code it only wants to replace.

Paths are always printed repo-relative and slash-form, whatever the current
directory or OS; paths the agent types are relative to where it stands, and
repo-relative paths are accepted from anywhere.

## The edit model

- **`plan` is pure.** It computes the plan from the current tree and the
  intent, prints it, and writes nothing to the repo. For a voted edit it records
  the ballot's fingerprint (a hash of every hunk's file, offset, length and
  replacement) in the per-repo plan cache.
- **`commit` re-derives the plan** from the same arguments. rnav is stateless:
  there is no staging buffer or plan handle. A partial vote mask is applied
  only if the re-derived ballot has the fingerprint `plan` recorded, so a mask
  can never land on a ballot it wasn't voted on; otherwise commit refuses
  ("stale plan") and asks for a re-plan.
- **The splice is all-or-nothing across files.** `internal/edit.Transaction`
  reads every file, checks every hunk's expected content hash, computes every
  new file, and only then writes, each file by temp-file and rename, with a
  backup of each original. A file that changed between the check and its write,
  or any failed write, rolls back every file already written. Overlapping
  hunks are refused. The one gap: a crash (not an error) in the middle of the
  writes can leave some files written and others not, with backups beside
  them; there is no journal. Inserted text takes the file's line ending (CRLF files
  stay CRLF).
- **`--verify` runs the project's check** after the splice: `.rnav/verify`,
  else `$RNAV_VERIFY_CMD`, else `go vet ./...` in a Go module. Its failures are
  printed as addresses. It checks consistency, not intent, and never undoes the
  edit.

## The index

The index is derived data; the files are the only source of truth. It lives
outside the repo, under `~/.rnav/repos/<hash>_<name>/` (or `$RNAV_HOME`, or
`<repo>/.rnav/` when the home directory isn't writable), and holds a trigram
index for fulltext search and a symbol table for name lookup. The first command
in a repo builds it; later commands patch it for files whose size or mtime
changed. Everything works without it: a missing or unreadable index means live
parsing, never a wrong answer.

The on-disk format is internal. Every reader accepts exactly one format
version, and the index directory is stamped with that version and the symbol
extractors' version, so an index written by any other rnav is rebuilt, never
misread.

## Code map

| Package | Does |
|---|---|
| `main.go` | entry point, help, version |
| `internal/cmdspec` | the command registry: names, summaries, advertised flags |
| `internal/dispatch` | the command handlers and their flag tables |
| `internal/codeindex/ondemand` | per-language symbol extraction, symbol lookup |
| `internal/codeindex/store`, `walk`, `staleness` | the on-disk index, the repo walk, change detection |
| `internal/lexkit`, `internal/refs`, `internal/loops` | lexing, comment/string classification, loop context |
| `internal/search` | fulltext and glob search |
| `internal/plan`, `internal/plancache` | the pure edit planner and the plan fingerprint cache |
| `internal/edit`, `internal/atomic` | the transactional splice, atomic file replacement |
| `internal/structedit` | JSON/YAML `set` edits |
| `internal/rpath` | slash-form repo-relative paths on every OS |
| `experiments/` | measurement harnesses (their own module) |

## Non-goals

- Not a semantic analyzer, type checker or language server. No binding
  resolution: the agent supplies comprehension.
- Not a refactoring engine for unattended use. Every multi-site edit is a
  ballot an agent votes on.
- No framework knowledge (Rails routes, DI containers): `files` finds what code
  references by string.
