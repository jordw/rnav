# rnav — Design

This describes rnav 1.0 as shipped. What 1.x keeps stable is in
[STABILITY.md](STABILITY.md); the `--json` schemas are in
[docs/json.md](docs/json.md). The decisions and invariants behind each
component (the index, the walk cache, the edit engine, paths and
platforms, the parsers) are in [docs/design/](docs/design/README.md). The pre-1.0 design spec — the bets, the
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
| `query <Name>` (or bare `Name`) | name-first lexical search and single-shot `--rename` or `--set-arg`/`--insert-arg`/`--drop-arg` edits |
| `inspect <Name>...` | list code, comment, and string occurrences with nearby declaration source |
| `changed` | symbols added, removed and modified between revisions or against the working tree |
| `plan …` | preview an edit: the ballot for a rename or `drop --match`, the diff for `replace`, `drop`, `set`, `argument`, or `transform` |
| `commit …` | apply an edit, all-or-nothing |
| `batch --json` | versioned JSON protocol for the Python SDK and scripts |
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
  replacement plus the source hashes) in the per-repo plan cache.
- **`commit` re-derives the plan** from the same arguments. rnav is stateless:
  there is no staging buffer or plan handle. A partial vote mask is applied
  only if the re-derived ballot has the fingerprint `plan` recorded, so a mask
  can never land on a ballot it wasn't voted on; otherwise commit refuses
  ("stale plan") and asks for a re-plan.
- **Validation covers the full edit.** The transaction
  (`crates/rnav/src/edit/txn.rs`) reads every file, checks every hunk's
  expected content hash, computes every new file, and only then writes, each
  file by temp-file and rename, with a backup of each original. A file that
  changed at the final hash check or a failed write triggers rollback by
  renaming backups over unchanged destinations. Recovery failures leave backups
  for manual restoration. Overlapping hunks are refused. A crash can leave
  some files written and others unchanged. There is no journal. Inserted text
  takes the file's line ending (CRLF files stay CRLF).
- **The pure core is proved.** The vote-mask rules, the in-memory splice and
  the plan fingerprint's preimage are generated from a Lean model with
  machine-checked proofs ([spec/README.md](spec/README.md)); file I/O,
  hashing, locks and rollback are hand-written around the generated calls.
- **`--verify` runs the project's check** after the splice: `.rnav/verify`,
  else `$RNAV_VERIFY_CMD`. Its failures are printed as addresses. It checks
  consistency, not intent, and never undoes the edit.

## The index

The index is derived data; the files are the only source of truth. It lives
outside the repo, under `~/.rnav/repos/<hash>_<name>/` (or `$RNAV_HOME`, or
`<repo>/.rnav/` when the home directory isn't writable), and holds a trigram
index for fulltext search and a symbol table for name lookup, plus, on file
systems whose directory timestamps can be trusted, a snapshot of the repo walk
so a search need not walk the tree. The first command in a repo builds it;
later commands patch it for files whose size or mtime changed. Everything works
without it: a missing or unreadable index means live parsing, never a wrong
answer.

The on-disk format is internal. Every reader accepts exactly one format
version, and the index directory is stamped with that version and the symbol
extractors' version, so an index written by any other rnav is rebuilt, never
misread.

## Code map

A Cargo workspace; `crates/rnav` is the binary.

| Path | Does |
|---|---|
| `crates/rnav/src/main.rs`, `front.rs`, `cmdspec.rs` | entry point, dispatch, the command registry (names, summaries, advertised flags), help, version |
| `crates/rnav/src/install.rs` | `rnav install`: the cheatsheet (`AGENTS.md` and `help/*.md`, embedded by `build.rs`) as a managed block |
| `crates/rnav/src/readcmd.rs`, `symstore.rs`, `signature.rs` | `orient` and `focus`: symbol lookup, address resolution, outlines |
| `crates/rnav/src/files.rs`, `symbols.rs`, `loops.rs` | `files`: fulltext and glob search, `[Symbol]` and loop annotations |
| `crates/rnav/src/refscmd.rs`, `selection.rs` | `refs` and language-neutral lexical filters (`--receiver`, `--in`) |
| `crates/rnav/src/ops.rs`, `batch.rs`, `query.rs`, `transform.rs`, `argument.rs` | typed selection/edit engine, `batch --json`, name-first `query`, `inspect`/`transform`, `argument` |
| `crates/rnav/src/changed.rs`, `verify.rs` | `changed`; `--verify` and `rnav verify` |
| `crates/rnav/src/index.rs`, `extract.rs`, `trigram.rs` | the on-disk index: reader, writer, staleness, the symbol extractor |
| `crates/rnav/src/walk.rs`, `walkcache.rs`, `gitignore.rs` | the repo walk, its snapshot, ignore rules |
| `crates/rnav/src/edit/` | the edit planners (`plan.rs`), the transactional splice and atomic replacement (`txn.rs`), diffs, the `plan`/`commit` commands |
| `crates/rnav/src/structedit.rs` | JSON/YAML `set` edits |
| `crates/rnav/src/pathrules.rs`, `bstr.rs`, `fsx.rs` | slash-form repo-relative paths on every OS, paths as bytes, the per-OS file system calls |
| `crates/parsers` | the hand-written per-language symbol extractors |
| `crates/refs` | lexing and comment/string classification |
| `crates/editcore` | the edit core generated from `spec/` (`leanto/`, never edited by hand) |
| `golden/`, `harness/` | the golden transcripts and the harnesses that check against them ([CONTRIBUTING.md](CONTRIBUTING.md)) |
| `spec/` | the Lean model and proofs of the edit core |
| `experiments/` | measurement harnesses |

## Non-goals

- Not a semantic analyzer, type checker or language server. No binding
  resolution: the agent supplies comprehension.
- Not a refactoring engine for unattended use. Every multi-site edit is a
  ballot an agent votes on.
- No framework knowledge (Rails routes, DI containers): `files` finds what code
  references by string.
