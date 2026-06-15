# rnav

**Agent-first code navigation and editing.** rnav gets an agent to the exact right
code as cheaply as possible, and makes its edits safe — without doing the agent's
thinking for it.

> Successor to [`edr`](https://github.com/jordw/edr). The thesis inverts edr's:
> edr made the *tool* smart (a scope/binding graph) so the agent could stay dumb;
> rnav bets the *agent* is the semantic engine and supplies cheap retrieval,
> addressing, labeling, and budgeting over a context too big to hold — then gets
> out of the way. See [DESIGN.md](DESIGN.md).

## Status

Early scaffold (read core not yet ported). The command surface is defined in
`internal/cmdspec` ([DESIGN.md §4A/§5](DESIGN.md)); handlers are stubbed pending the
Phase 1 read core. The port plan from edr lives in [PORTING.md](PORTING.md); the §12
measurement harness and findings live in [`experiments/vote/`](experiments/vote/).

```
go build -o rnav .   # pure Go, no C compiler needed
./rnav --help        # the command surface
go test ./...
```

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
