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

Early scaffold. The v1 command surface is **locked** (`internal/cmdspec`,
[DESIGN.md §5](DESIGN.md)); handlers are stubbed pending the Phase 1 read core.
The port plan from edr lives in [PORTING.md](PORTING.md).

```
go build -o rnav .   # pure Go, no C compiler needed
./rnav --help        # the locked v1 surface
go test ./...
```

## Command surface (v1, locked)

**Read (pure):** `orient` · `focus` · `files` · `refs` · `anchor`
**Edit (`plan -> commit`):** `plan` · `commit` · `emit`
**Meta:** `index` · `status`

The signature workflow is **rename-by-vote**: `plan rename Old->New` emits ordered
candidate hunks; the agent returns a positional bit-vector (`1` accept · `0` reject
· `?` unsure, ~1 token/hunk); `commit <handle> <mask>` applies the accepted set.
See [DESIGN.md §6](DESIGN.md).

## Build phases

0. **Gates** — settle the contested claims (vote cost/accuracy, recall residual). See DESIGN.md §12.
1. **Read core** — lexers + structural engine + index + `orient`/`focus`/`files`.
2. **Addressing + refs** — handles, heuristic `refs` + capped filter, `anchor`.
3. **Edit compiler** — pure planner + hermetic splice + `emit` diff artifact.
4. **Commit optimizations** — precise in-process re-index (gated).

See [DESIGN.md §13](DESIGN.md) for the risk-ordered build plan.
