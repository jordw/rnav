# vote — the §12.0 acceptance-vote harness

Prices rnav's central bet (DESIGN.md §6, §11.1): that an agent's positional `1/0/?` vote
over rendered candidate hunks can recover a scope-correct rename site-set cheaply, replacing
edr's binding graph. It is **not** an rnav command — it shells out to `git` (the widest
round + a disposable worktree) and the project's **build** (the oracle). It no longer
depends on `edr`.

```
go build -o /tmp/vote ./experiments/vote
```

## The oracle is the build (was: edr)

The old harness graded a vote against `edr refs-to`'s scope-correct site-set. But that oracle
was itself unreliable on common names (it conflated same-named symbols across unrelated
fixtures), so `recall = 1.0` only ever meant "rnav ≥ edr," not certified correctness
(DESIGN.md §10.2). The trustworthy oracle is the one §12.0 calls for: **apply the voted
subset as a rename and compile.** `score` now does exactly that — and it's the same signal
`commit --verify` runs in production.

- A clean build ⇒ the voted set was **complete + consistent** (no missed site → undefined, no
  wrong site → type error).
- A break ⇒ the vote dropped a real site or accepted a wrong one.

The build scores *consistency*, not *intent* (a globally-consistent over-rename also builds —
DESIGN.md §10.2); the vote is what carries which symbol was meant.

## Subcommands

- `prepare <file:symbol>` — render the widest-round candidates (every word-bounded `git grep`
  occurrence, deliberately noisy) in the §6.3 wire format for a voter to read and emit a
  bit-vector.
- `score <file:symbol> <bitstring>` — apply the accepted (`1`) sites as a rename in a throwaway
  worktree and build it. Emits the build result (`PASS`/`FAIL` + first error) and the cost
  metrics (accept count, output tokens, tokens/hunk, q-rate). `0` and `?` both reject.
- `survey` — deterministic widest-round *volume* at file/dir/repo scope (no voter, no oracle),
  reading `file:symbol` targets from stdin. Measures input cost / §12.1 residual (b).

All subcommands need `git`. `score` also needs the project's build command: an executable
`.rnav/verify`, else `$RNAV_VERIFY_CMD`, else `go build ./...` for a Go module. Flags
(`-root`, `-ctx`, `-hot`) precede the subcommand.

> Removed: the `recall` subcommand, which overlaid edr's oracle to measure locality
> completeness. It intrinsically needs a ground-truth site-set, so it could not be re-pointed
> at the build oracle — and its §12.1 question (does the widest round still contain every real
> site?) is now answered by the corpus's accept-all build run (`scripts/eval/`).

## Findings to date (see DESIGN.md §10.1–10.2 for the canonical writeup)

Across ~85 real rename targets in Go / TypeScript / Ruby (measured against `edr refs-to`,
before the re-point):

- **Widest-round recall = 100%** — every scope-correct site is a textual token occurrence;
  0 misses across all three languages. The result the scope-graph deletion rests on.
- **Lexical beats scope on TS barrels** — edr missed the real re-exports and hallucinated 7
  refs in unrelated projects; the lexical round was exactly right. The feared aliasing cases
  are *precision* problems (vote's job), not recall problems.
- **Locality ≠ recall filter** — same-dir scope retains only 0.45–0.81 of the oracle (0.03 on
  `Rel`). Use locality for ordering, not membership.
- **Raw candidate precision ~0.75**, with the noise almost all comments / strings /
  non-source — removable by classification at zero recall cost (→ ~90% target, unbuilt).

## Still open

**Vote accuracy at scale with a real model** (the §12.0 pass bar) is not yet run — only
hand-voted targets. With the build oracle now in place and the `scripts/eval/` corpus
providing targets, the experiment is: `prepare` a target → a model emits the vote → `score`
builds it → tally build-pass rate and `?`/expand cost across the corpus. Also still untested:
token-hidden dispatch (`send(:x)`, reflection, macros) and the surfaced-vote / triage bet
(§4A.1).
