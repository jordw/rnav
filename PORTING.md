# Porting rnav from edr

The carry-over manifest from [DESIGN.md §9.1](DESIGN.md). **Copy** = lift mostly
verbatim (rewire the module path `github.com/jordw/edr` → `github.com/jordw/rnav`,
prune `scope` coupling); **Rewrite** = same role, new implementation; **Delete** =
absent in rnav; **New** = no edr ancestor.

Source repo: `../edr` (`github.com/jordw/edr`).

> **Spec vs. source self-sufficiency.** The *design* is now self-contained in this repo
> ([DESIGN.md](DESIGN.md) — §4A is the authoritative shape); you do **not** need the edr
> repo to understand or design rnav. But the **copy** rows below are a physical source
> port — they still require the edr *source tree* present at port-time (or vendored in).
> The runtime has no edr dependency; only the §12 harness (`experiments/vote/`) shells out
> to the `edr` *binary* as a measurement oracle, and that is throwaway.

| edr path | action | status | notes |
|---|---|---|---|
| `internal/lexkit` | copy | ✔ | ported verbatim (823 LOC, stdlib-only); builds + tests green |
| `internal/atomic`, `internal/status`, `internal/langspec` | copy | ✔ | scope-free leaf deps of ondemand; ported, green |
| `internal/codeindex/walk` | copy | ✔ | ported, green |
| `internal/codeindex/staleness` | copy (trim) | ✔ | ported full + green; dirty-tracker trim (§11.4) deferred |
| `internal/codeindex/ondemand` (parsers, signatures, langs) | copy + extend | ◑ | ported (28 src files); `orient`/`focus` run on-demand across all 14 langs, scope-free. Tests ported + green (79 test fns; dropped `imports_validate_test.go` = edr-repo-specific import-graph, and `ondemand_stale_test.go` = stubbed index path). TODO: add import-span + alias-edge extractors (§4.1) |
| `internal/codeindex` (root facade) | rewrite | ✔ | real re-export facade over `store` + staleness/walk; `EnsureFreshTrigram` builds-if-missing then incrementally ticks. WIRED: orient/focus build + use the index (`~/.rnav/repos/<hash>_<base>/` — renamed from `.edr` to avoid colliding with edr). First run builds (trigram.idx + refs.bin), reuse ~30x faster, results identical to on-demand |
| `internal/codeindex/store` (trigram + symbol index) | copy | ◑ | **straight-ports** (earlier "rewrite" call was wrong — untested). The trigram/symbol files compile + pass tests as-is once the scope-layer files are dropped: `store.go`/`binwire.go`/`reconcile.go`/`imports_*.go`/`scope_reporter.go` (the scope.bin persistence) and their tests. 20 src files ported + green. **Not yet wired** into the facade — `codeindex.go` still stubs the persistent path (on-demand is 10–50ms at edr scale). Wiring = the speed integration: swap the stub facade for store re-exports + add `EnsureFreshTrigram`. |
| lexical import-gate | **new** | ☐ | universal; trigram over extracted import spans, on-demand (§6.1) — replaces `ReadImportGraph` |
| `internal/edit` (Transaction, diff) | copy | ✔ | ported + green; the ONLY mutation path. TODO: validate-all pre-check on `commit` |
| `internal/output` | copy (slim) | ◑ | minimal `Rel`/`RelFor`/`SetRoot` path helpers ported (what `edit` needs). Budgeted JSON+body + vote/anticipatory renderers built fresh against the v2 surface, not ported |
| `internal/cmdspec` | rewrite | ◑ | v2 8-verb surface done (`cmdspec.go`, §4A/§5); `anchor` folded, `emit` deferred — no flag/alias plumbing yet |
| `internal/dispatch` | rewrite | ◑ | built fresh (not ported) in `main.go` + `internal/{refs,search,plan}`: orient/focus/refs/files/orient --address + plan/commit all wired through the §4A loop. TODO: factor handlers out of main.go into a dispatch package |
| `internal/plan` (planner) | **new** | ✔ | pure `(repo,intent)->Plan` rename compiler over `refs`; `Apply` via the hash-guarded `edit.Transaction`. Tested incl. TOCTOU guard |
| `cmd/` (Cobra) | copy (slim) | ☐ | rewire to the v1 registry (current `main.go` is a stdlib stub) |
| `internal/codeindex/store/imports_<lang>.go` (15) | **delete** | ✔ | replaced by the universal lexical import-gate; never copied |
| `internal/scope` (~30k, 14 builders + builtins + namespace) | **delete (100%)** | ✔ | the binding graph; no slice survives |
| semantic write dispatch, cross-file rename, move/insert verbs | delete | ✔ | replaced by planner → vote → commit |
| `internal/session` checkpoint/undo/build-state | delete | ☐ | git is undo; keep delta-read dedup only |
| Python in-process binding | copy (defer) | ☐ | over the same dispatch core; the stateful `Plan` path is deferred (§5.1, §12.7) |

Legend: ☐ not started · ◑ in progress · ✔ done (incl. "decided not to carry").

## Phase 0 gates (do before deleting 30k LOC / building the edit half)

Per [DESIGN.md §12](DESIGN.md), retire the contested claims first:

- **12.0** — acceptance-vote cost + accuracy experiment (≤1.3 tokens/hunk, ≥0.98 precision/recall, `?` < 10%).
- **12.1** — recall residual after widening + the **input-token cost** of the widest round on hot names.
- **12.3** — incremental-index feasibility (bounded reparse + cross-file invalidation).
- **12.6** — multi-line C++ templates/macros via replace-identity on a real corpus.

(12.2 is decided — lexical import-gate, no resolvers.)
