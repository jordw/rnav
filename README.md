# rnav

**Agent-first code navigation and editing.** rnav gets an agent to the exact right
code as cheaply as possible, and makes its edits safe — without doing the agent's
thinking for it.

> **The thesis:** don't make the *tool* smart (a scope/binding graph that
> approximates semantics forever); bet the *agent* is the semantic engine and give
> it cheap retrieval, addressing, labeling, and budgeting over a context too big to
> hold — then get out of the way and let it read and decide. See [DESIGN.md](DESIGN.md).
> (rnav descends from an earlier tool, [`edr`](https://github.com/jordw/edr), which
> took the tool-smart bet; the design rationale throughout DESIGN.md contrasts the two.)

## Status

**The full loop works.** Every corner runs — scope-free, across 14 languages,
test-locked. A persistent trigram + symbol index (under `~/.rnav/repos/`) is the fast
path — built/refreshed by `EnsureFreshTrigram` and queried by the read commands; the
on-demand parser is the freshness fallback when the index is dirty or absent. No
binding/scope graph (deleted — the agent's vote recovers it).

Read / enumerate:

- `orient [name]` — list / search symbols; `orient --address <sym>` for the shortest handle
- `focus <file:symbol | file | file:a-b | symbol>` — read a region
- `refs <symbol> [--ballot]` — reference candidates, classified (code vs comment/string)
- `files <pattern>` — fulltext, or path-glob (auto-detected on `**` / `*/`)

Edit / rename-by-vote:

- `plan rename Old->New` — compile the candidate hunks (comment/string filtered), render the ballot
- `commit rename Old->New <mask> [--verify]` — apply the voted subset via the hash-guarded
  splice; `--verify` builds afterward (catches an incomplete vote)

```
go build -o rnav .
./rnav refs SomeSymbol                       # classified reference candidates
./rnav plan rename Old->New                  # the vote ballot
./rnav commit rename Old->New 1101 --verify  # apply the vote, then build-check
go test ./...
```

The §12 measurement harness and findings live in [`experiments/vote/`](experiments/vote/).

## Install

```
make install            # build → ~/.local/bin, then write the agent instructions
make uninstall          # remove the block, then the binary
make instructions       # refresh just the CLAUDE.md block (after AGENTS.md changes)
```

`make install` drops `rnav` on `PATH` (override with `BIN=...`) and runs `rnav install`,
which writes a hash-versioned managed block — sourced from [AGENTS.md](AGENTS.md) — into
`~/.claude/CLAUDE.md` so an agent session routes file ops through rnav. The block is
re-stamped only when the instructions change; re-running is a no-op. `rnav install
--print` shows the block, `--target <path>` manages a different file, `--uninstall`
removes it.

## The core loop

rnav is one loop — **enumerate → render → vote → act** — and the 8 verbs are sugar over
it (see [DESIGN.md §4A](DESIGN.md), the authoritative shape). The agent touches one edge:
it reads a rendered candidate ballot and emits a positional bit-vector.

**Enumerators** (produce candidates): `orient` (symbols/structure/address) · `files`
(content/path) · `refs` (references — the vote enumerator)
**Acts** (consume a selection): `focus` (read) · `plan` + `commit` (edit; the vote sits
between them)
**Meta:** `index` · `status`

The signature workflow is **rename-by-vote**: `plan rename Old->New` emits ordered
candidate hunks; the agent returns a positional bit-vector (`1` accept · `0` reject ·
`?` unsure, ~1 token/hunk); `commit <handle> <mask>` applies the accepted set. The same
loop generalizes to search/dead-code/lint triage via the *surfaced* vote ([§4A.1](DESIGN.md)).

## Build phases

0. **Gates** — settle the contested claims (vote cost/accuracy, recall residual). See DESIGN.md §12.
1. **Read core** — lexers + structural engine + index + `orient`/`focus`/`files`.
2. **Addressing + refs** — handles, heuristic `refs` + classification filter, `orient --address`.
3. **Edit compiler** — pure planner + hermetic splice (validate-all then write-all).
4. **Commit optimizations** — precise in-process re-index (gated).

See [DESIGN.md §13](DESIGN.md) for the risk-ordered build plan.
