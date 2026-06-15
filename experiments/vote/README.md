# vote — the §12.0/§12.1 measurement harness

Throwaway harness that prices rnav's central bet (DESIGN.md §6, §11.1): that an agent's
positional `1/0/?` vote over rendered candidate hunks can recover a scope-correct rename
site-set cheaply, replacing edr's binding graph. It is **not** an rnav command — it shells
out to the `edr` *binary* (as a scope oracle) and to `git grep` (the widest round), neither
of which the product runtime depends on. Delete it once the gates are retired.

```
go build -o /tmp/vote ./experiments/vote
```

## Subcommands

- `prepare <file:symbol>` — render the widest-round candidates in the §6.3 wire format
  (blind: no oracle shown), for a voter to read and emit a bit-vector.
- `score <file:symbol> <bitstring>` — grade a bit-vector against edr's scope oracle
  (precision / recall / recall-residual / output-token cost).
- `survey` — deterministic widest-round *volume* at file/dir/repo scope (no voter, no
  oracle), reading `file:symbol` targets from stdin. Measures input cost / §12.1 residual (b).
- `recall` — overlay edr's oracle on each scope to measure *completeness* (does cheap
  locality still contain the real sites?), targets from stdin.

`prepare`/`score`/`recall` require `edr` + `git` on PATH; `survey` requires only `git`.
Flags (`-root`, `-ctx`, `-hot`) precede the subcommand.

## Findings to date (see DESIGN.md §10.1–10.2 for the canonical writeup)

Across ~85 real rename targets in Go / TypeScript / Ruby, oracle = `edr refs-to`:

- **Widest-round recall = 100%** — every scope-correct site is a textual token occurrence;
  0 misses across all three languages. The result the scope-graph deletion rests on.
- **Lexical beats scope on TS barrels** — edr missed the real re-exports and hallucinated 7
  refs in unrelated projects; the lexical round was exactly right. The feared aliasing cases
  are *precision* problems (vote's job), not recall problems.
- **Locality ≠ recall filter** — same-dir scope retains only 0.45–0.81 of the oracle (0.03 on
  `Rel`). Use locality for ordering, not membership.
- **Raw candidate precision ~0.75**, with the noise almost all comments / strings /
  non-source — removable by classification at zero recall cost (→ ~90% target, unbuilt).

## Two load-bearing caveats

1. **The oracle (edr) is itself unreliable** on common names — it conflated same-named
   symbols across unrelated fixtures every run. So `recall = 1.0` here means "rnav ≥ edr,"
   **not** certified completeness. Trustworthy §12.0/§12.1 numbers need a **build-based
   oracle** (apply the rename, compile), not edr. This is the next harness step.
2. **Untested:** true token-hidden dispatch (`send(:x)`, reflection, macros) — absent from the
   fixture corpus; and the *surfaced*-vote / triage bet (§4A.1). Vote accuracy *at scale with
   a real model* (the §12.0 pass bar) is also not yet run — only one hand-voted target.
