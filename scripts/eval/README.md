# rnav eval corpus

A build-based rename-correctness corpus for rnav, spanning all 14 languages.
Ported from edr's `scripts/eval/` and rewritten to drive **`rnav` only** — so it
is self-contained and carries no `edr` dependency.

## What's here

| path | what |
|---|---|
| `repos.json` | the real-repo corpus — one large codebase per language (linux, vscode, kubernetes, pytorch, rails, tokio, react, spring, laravel, vapor, roslyn, kotlin, neovim, zig) + `rnav` self-host |
| `fixtures/` | 213 self-contained mini-projects (tracked in-repo, ~2.3M) — each exercises a specific rename hazard: macros, fn-pointers, overloads, enums, re-exports, duck typing, … |
| `tuples/correctness/<lang>.txt` | rename targets, one per line: `label\|repo\|file:Symbol\|new_name\|build_cmd` |
| `setup.sh` | shallow-clone the real repos into an ephemeral `/tmp` corpus dir |
| `rename_correctness.sh` | the oracle — apply each rename in a disposable copy, score build + round-trip |

The big real repos are **stress tests**, not per-commit CI. The fixtures are
fast and toolchain-light; the giants need each language's toolchain and tens of
GB of clones.

## Running it

```sh
# fixtures only (no clones needed) — whichever toolchains you have installed:
./rename_correctness.sh

# add real repos (clones into $RNAV_EVAL_CORPUS, default /tmp/rnav-eval-corpus):
./setup.sh tokio react           # a subset
./setup.sh                       # everything in repos.json
EVAL_LANGS='go rust ts' ./rename_correctness.sh

# rnav self-host (no setup, no toolchain beyond Go) — the quick sanity run:
EVAL_LANGS=go ./rename_correctness.sh
```

The corpus clones live under `/tmp` on purpose: throwaway, never polluting your
project tree. macOS reaps `/tmp` after ~3 days idle and a restart may clear it —
just re-run `setup.sh`. Override the location with `RNAV_EVAL_CORPUS=/path`.

## The three oracles

Each target is renamed **accept-all** (the agent's "every site is real" vote) in
a disposable git worktree at HEAD (the live tree is never touched). A fixture
rename is scoped with `rnav --in <fixture-dir>` so one fixture's names can't
collide with another's; an rnav self-host rename is scoped to `--in internal` so
it can't rewrite this corpus's own tuple files. Then it's scored:

- **build** — run the tuple's `build_cmd`. A FAIL is definitive: the rename
  missed a reference or hit a wrong one. A PASS is strong but not conclusive — a
  *globally-consistent over-rename* also builds (DESIGN.md §10.2).
- **rg** — word-bounded ripgrep delta on the old name (FN/FP cross-check;
  informational, since rnav deliberately leaves comment/string occurrences).
- **rt** — round-trip idempotency: rename `New→Old` again and require the tree to
  be byte-identical to the start. Compiler-independent; catches span drift or
  comment mangling that still compiles.

Accept-all equals the scope-correct rename only for **unambiguous** names — which
is why corpus targets are unique symbols or live in a self-contained fixture. For
genuinely ambiguous targets the agent's *vote* is what carries intent; that path
is measured by `experiments/vote/`, not here.

## Getting off edr

This corpus is the replacement for edr-as-oracle. With it in place:

1. `rename_correctness.sh` is the build-based oracle the design calls the
   trustworthy one (§12.0) — no `edr` binary involved.
2. The only remaining edr tie is `experiments/vote/`, which still shells out to
   `edr refs-to` as a scope oracle. Re-point it at this build oracle (apply the
   voted mask → compile) and the edr dependency is gone — then `experiments/vote/`
   can be deleted once §12.0 is retired, and the edr repo with it.

Provenance: `fixtures/` and the per-language target tuples were authored for edr;
they are lifted verbatim except the harness (rnav-driven) and the Go targets
(rnav self-host).
