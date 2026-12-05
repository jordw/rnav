# Rust spike C: the proved edit core and `commit replace`

Crate: `rust/crates/editcore` (builds standalone; slots into the `rust/`
workspace as a member). Binaries: `rnav-replace` (the replace commands) and
`coredump` (the generated core on a line format). All times are UTC from the
VM clock (`date -u`), 2026-12-05. Host: shared 2-vCPU arm64 VM, 3 GB RAM.

## Answers

1. **leanto emits Rust.** The commit pinned in `spec/lakefile.toml`
   (`e53db8e`) already has `leanto gen --to rs` (added 2026-11-28). The Rust
   edit core is generated from the *unchanged* Lean sources; proofs untouched;
   `gen.sh` regenerates it (the Go regen from the same toolchain reproduced
   the committed `internal/editcore` byte for byte, so the toolchain is the
   one CI uses). No hand port of the core was needed.
2. **Replace path ported** on top of it: conflict-block parser, ReplaceBatch
   and the `--old/--new` Replace, AdaptEOL/LineEnding/WithLineEnding, the
   transaction (per-file flock, hash guard, backup + temp + fsync + chmod +
   rename + dir fsync, rollback), UnifiedDiff / ChangedRuns /
   ChangedLineSpans (LCS, greedy, Myers), the plan/commit output and exit codes
   for heredoc blocks, `--edits @file|@-`, `--old/--new` (`@file`, `@-`, `@@`),
   `--in file:lo-hi` (blocks and `--new`), `--all`, scopes (file, basename,
   suffix, dir, comma lists, absolute, symlinked, cwd-relative from a subdir).
3. **Differential oracle: zero diffs.** 0 diffs on 9,836 compared CLI cases
   (seed 11, k8s + vscode + rnav content) plus ~7,700 in earlier runs, and 0
   diffs on 200,000 core-level cases. Only two diff classes were ever found
   (below); both fixed in minutes.
4. **Benchmark:** Rust is 1.1–2.7× faster on the same algorithms where CPU
   or syscalls dominate (walk + read the repo: 2.7×; LCS-heavy batch plans:
   1.4–1.6×), and level with Go on commits, which are fsync-bound. One case
   is far slower in Rust: leanto's generated splice is quadratic in
   close-gap deletions per file (not used by `replace`; see below).

## Not ported (the bin exits 99 "unsupported", the oracle counts them apart)

- `--in file:Symbol` targets, and any output that names symbols
  (`edit 1: 1× f.go:12 [Func]`, `now: f.go:Func lines a-b`): these need the
  16 hand-written language parsers. The oracle therefore uses only files whose
  extension has no parser (`.txt .md .cfg .json .toml .sh`, none); the bin
  refuses rather than guesses on a parseable file.
- `--verify` (the verify runner, side-effect detection, related tests).
- Known, untested-by-construction paths: transaction failures mid-commit
  (hash changed between read and write, rename failure, rollback) are ported
  but the CLI oracle can't provoke them deterministically; Go's error strings
  for those wrap `*PathError`s, rendered by a small errno-text shim.
- Non-UTF-8 *paths* in `--in` are taken lossily (non-UTF-8 `--old/--new` text
  and file contents are exact bytes).

## Timeline (UTC)

| phase | start | end | notes |
|---|---|---|---|
| read brief, MEMO, spec/README | 17:14 | 17:15 | |
| toolchains: rustup (1.100.1), elan + Lean 4.36.0, Go 1.24.4 (none were installed) | 17:15 | 17:20 | Go was missing on the VM |
| `lake build` spec + leanto exe, `leanto gen --to rs`, Go regen check | 17:17 | 17:22 | lake build 1m23s, leanto exe 1m07s, gen < 5 s |
| read the Go replace path (dispatch, plan, edit, atomic, diff/spans) | 17:20 | 17:24 | |
| write crate: gostr, tabwriter, diff, txn, plan, cli | 17:22 | 17:30 | compiled first try, no warnings |
| oracle harness, first run (296 cases: 3 diffs, 1 class) | 17:30 | 17:33 | |
| fix class 1, 1,483 cases: 0 diffs | 17:33 | 17:34 | |
| harness mutation check (4 seeded bugs, all caught) | 17:34 | 17:35 | |
| core-level differential (tools/coredump), 200k cases: 0 diffs | 17:35 | 17:36 | |
| k8s/vscode corpora, harder generator, exact IsPrint (class 2) | 17:37 | 17:41 | |
| 10k-case run: 0 diffs | 17:41 | 17:43 | |
| benchmark (bench/bench.sh, 20 min incl. building the 32k-file tree) | 17:43 | 18:03 | |
| perf tail: Rust 2.7× *slower* on repo-wide `--old --all`; fixed | 18:03 | 18:08 | scalar newline count in `line_at` → memchr |
| generated-splice micro-benchmark (close-gap quadratic) | 18:06 | 18:08 | |
| re-time plan rows; re-run oracle 3k + core 100k: 0 diffs | 18:09 | 18:15 | |
| log, commit | 18:15 | 18:20 | |

## Lines

Rust written by hand for this spike (non-blank, non-comment lines):

| file | code lines | replaces |
|---|---:|---|
| `src/cli.rs` | 851 | dispatch: runPlanReplace, runCommitReplace, runReplaceBatch, batchEdits, targetedBlocks, pipedStdin, loadArg, takeScope/rebaseArg/cutAddr/repoRoot, checkFlagsIn, escapeHint, afterCommit/reportTouched/showChanges, warnGenerated, focusLines, rangeEdit |
| `src/plan.rs` | 409 | plan: ParseEdits, ReplaceBatch, replaceAll, Replace, AdaptEOL, inScope/normScope, UnescapeCandidates, Apply |
| `src/diff.rs` | 388 | edit/diff.go + spans.go |
| `src/txn.rs` | 308 | edit/transaction.go, filelock*.go, eol.go, edit.go |
| `src/gostr.rs` | 316 | Go stdlib: strconv.Quote, strings.TrimSpace, strconv.Atoi, filepath.Clean/Rel/Join, path.Base |
| `src/tabwriter.rs` | 120 | Go stdlib text/tabwriter (the configuration rnav uses) |
| `src/lib.rs`, `src/bin/rnav-replace.rs` | 16 | |
| **total hand-written** | **2,408** | **1,958 Go code lines** (the functions listed, measured by extracting their bodies) + the stdlib pieces |

Not counted above: `walk.rs`/`gitignore.rs`/`gomatch.rs` (513, reused from
spike A unchanged), `isprint_table.rs` (714, generated from Go by
`tools/isprintdump`), the leanto output `leanto/` (2,760 lines: 2,438 of
runtime `rt.rs`, 299 of edit core), test tooling (`difftest/oracle.py` 434,
`difftest/core_diff.py` 60, `src/bin/coredump.rs` 68, `tools/coredump` and
`tools/isprintdump` in Go).

**Rate (measured, this area):**

- Writing: 2,408 Rust lines in ~8 min (17:22–17:30), compiled clean first
  time: ~18,000 lines/hour of raw writing.
- Go read → zero diffs on 1,483 cases: 1,958 Go code lines in ~21 min
  (17:13–17:34): **~5,600 Go lines/hour**.
- Go read → zero diffs on the 10k run, incl. the core-level tools: ~30 min:
  **~4,000 Go lines/hour**.
- Including the perf tail (benchmark found Rust 2.7× slower on one row;
  fixed 18:08): ~55 min of active work (the 20-min benchmark wall excluded):
  **~2,100 Go lines/hour** to "faithful *and* not slower".
- Fidelity tail: 2 diff classes (~1 + ~3 min). Perf tail: 1 class (~5 min).

Caveats that make this area easy and the rate optimistic for the rest: the
edit core was generated (zero porting), the Go here is small pure functions
with byte-exact outputs that a random oracle exercises cheaply, and the
hardest dependency (16 hand-written parsers, 16,450 Go code lines in
`internal/codeindex/ondemand`) was scoped out.

**Estimate for the rest of rnav** (46,886 non-test Go code lines, excluding
generated editcore): at the measured 2,000–4,000 lines/hour, ~12–24 agent-hours
of porting plus oracles, if every area is as oracle-friendly as this one. The
parsers are not: their output (symbol spans) is only testable against the Go
on real corpora, and their fidelity tail is long (per-language edge cases);
budget them at half the rate or worse (~8–16 h for 16k lines). The index
(on-disk format compatibility), git subprocess plumbing (`changed`) and the
verify runner add integration tails a byte-diff oracle covers less well.
Realistic total: ~2–4 agent-days to a faithful port, with the oracle approach
used here per area.

## Diff classes found

| # | found | class | cause | fix | time |
|---|---|---|---|---|---|
| 1 | 17:33, run 1 (3 of 296 cases) | Rust aborted (exit -6) where Go succeeded | `std::env::args()` panics on non-UTF-8 argv; Go args are bytes (`--old $'\xff'`) | args as raw bytes end to end (`args_os`); `--old/--new/@path` exact bytes | ~1 min |
| 2 | 17:38, by inspection while hardening the generator (would have shown as `stderr:` diffs on unassigned or rare code points in an excerpt) | `strconv.Quote` escaping | Rust std has no general category; the first `IsPrint` was a range approximation | `tools/isprintdump` dumps Go's `strconv.IsPrint` ranges into a table | ~3 min |

Harness sensitivity check (17:35): four seeded bugs, each caught in 400
cases: no CRLF conversion of inserted text (10 diffs), tabwriter padding 1
not 2 (16), AdaptEOL off (6), diff context 2 not 3 (12).

Go behaviours matched, not fixed (worth knowing):

- A batched replace writes a whole-file hunk, and Transaction converts every
  hunk's line endings to the file's dominant one (`WithLineEnding`), so a
  batch edit to a mixed-ending file also normalises *untouched* lines (CRLF →
  LF in a mostly-LF file, or bare LF → CRLF). eol.go's comment says a file's
  existing line endings are never converted; for whole-file hunks they are.
- `runReplaceBatch` prints "rnav commit replace: … — nothing written" for a
  multi-match refusal even under `plan` (it only refuses under commit, so
  this is consistent, just hard-coded).
- `plan replace --in file:Sym --old … --new …` does not resolve the symbol
  (only commit does): the scope `file:Sym` matches no file and the plan says
  "no occurrences".

## leanto's Rust backend: what it took, what it costs

- What it took: `./gen.sh` (= `lake exe leanto gen RnavCore --to rs --out
  leanto --no-codecs`). Nothing in `spec/` changed. Generated crate:
  `rnav_core` (edition 2024), `rt.rs` runtime 2,438 lines, the three modules
  299 lines. The bridging code in `txn.rs` (Vec ↔ `List`, `Nat`, error
  rendering) is ~30 lines, like Go's `spliceFile`.
- Dependencies: the generated `Cargo.toml` makes `num-bigint`,
  `num-integer`, `num-traits` default (`bigint` feature, Lean `Nat` is
  unbounded). `--no-default-features` does **not** compile (18 errors: the
  generated modules call `Nat` APIs that only exist under `bigint`) — a leanto
  bug; rnav never needs Nats past u64.
- Representation: `List<T>` is `Arc<VecDeque<T>>`; `Nat` an enum of `u64` /
  `Arc<BigUint>`. Splicing copies the file into a `VecDeque` and back
  (O(n), fine).
- Performance trap: the generated `fwd` loop (Splice.lean's list recursion
  turned into a loop) computes `next_start(…, x.clone().skip(i + 1))` per
  edit; `skip` on a shared `Arc` copies the rest of the edit list, so one
  file with *k* edits costs O(k²) edit clones. Go's generated code slices
  (`x[i+1:]`, O(1)). See the benchmark row with ~5.6k edits in one file.

## Benchmark

`bench/bench.sh` on a copy of kubernetes with every file renamed `*.txt`
(32,084 files; no parser applies, so both binaries print the same report);
warm page cache; wall clock, median of 7 (min in brackets); 2-vCPU shared
VM, load ~1, run-to-run noise ±10–25% (commit rows much more).

| case | Go | Rust | Rust speedup |
|---|---:|---:|---:|
| `plan replace --old ZZZ --new y` (no match: walk + read all 32k files) | 1051 (752) | 388 (368) | **2.7×** |
| `plan replace --old kubernetes --new kubernetez --all` (130k hunks, tabwriter) | 3101 (3056) | 2827 (2785) | 1.10× |
| `plan replace --all`, 3 blocks over whole k8s (thousands of whole-file LCS diffs) | 8333 (7982) | 5362 (5274) | 1.55× |
| `plan replace --in types.go.txt`, 200 blocks in one 7.8k-line file (LCS) | 7314 (6589) | 5085 (4864) | 1.44× |
| `commit replace --all`, 3 blocks over whole k8s (thousands of files written + fsynced) | 38595 (30406) | 46105 (30192) | ~1.0× (I/O-bound, min equal) |
| `commit --old '\t' --new '    ' --all` in one file (5.6k edits, one splice) | 870 (631) | 676 (653) | ~1.0–1.3× |
| `commit replace`, 200 blocks in one file | 7716 (6980) | 5272 (4971) | 1.40× |

Before the perf fix, the 130k-hunk row was Rust 8447 ms vs Go 3177 ms (Rust
2.7× *slower*): `line_at` counted newlines with an iterator filter that does
not vectorise, while Go's `bytes.Count` is SIMD; with ~130k hits each
re-counting from the start of its file that dominated. `memchr_iter` fixed it
(5 minutes). Lesson for a port: Go's stdlib byte routines are assembly;
idiomatic-looking Rust iterators are not automatically as fast.

Reading: the commit path is I/O-bound (per-file backup + temp write + 2
fsyncs + rename + dir fsync; both implementations do the same syscalls), so
Rust buys nothing there. The plan path is CPU-bound in the O(m·n) LCS
(`UnifiedDiff`, ≤10⁶ cells per file) and the walk; Rust's flat `u32` table vs
Go's `[][]int` gives 1.4–1.6×. The ~2× target is met only on the walk-and-read
row; on algorithm-bound rows it is ~1.5×. A better algorithm (Myers for the
preview diff, which spans.go already has) would beat either language.

Generated-splice micro-benchmark (`coredump`, one file, k edits, median of 5,
ms, includes process start and hex parsing):

| k | plain edits Go | plain edits Rust | close-gap deletes Go | close-gap deletes Rust |
|---:|---:|---:|---:|---:|
| 1,000 | 2.4 | 5.2 | 1.9 | 15.7 |
| 5,000 | 6.6 | 4.9 | 6.0 | 355 |
| 20,000 | 27.7 | 20.5 | 21.8 | **5,808** |
| 50,000 | 59.9 | 51.4 | 51.6 | **36,145** |

Quadratic as predicted: `fwd` evaluates `x.clone().skip(i + 1)` only when an
edit closes a gap, and `skip` copies the rest of the shared list. `replace`
never sets close-gap; `drop --match` (a voted sweep of whole-line deletions)
would hit it. The fix belongs in leanto's Rust backend (a cursor/slice view
for list suffixes, as the Go backend does with `x[i+1:]`); generated code is
never edited by hand.

## Crates used

| crate | why |
|---|---|
| `num-bigint`, `num-integer`, `num-traits` | pulled in by the leanto-generated `rnav_core` (Lean `Nat`); not optional today (see above) |
| `sha2` | FileHash and the lock-file key (Go: crypto/sha256) |
| `memchr` | `bytes.Index`/`Contains` (SIMD substring search; Go's is vectorised too) |

std only otherwise: flock via `File::lock` (Rust ≥ 1.89), uid from
`/proc/self`, temp names from `RandomState`, the stdin probe with a thread and
`recv_timeout`.

## Workspace leftovers

`spec/.lake/` (gitignored) holds the Lean build and lake's checkout of leanto
at `spec/.lake/packages/leanto`. That checkout is a plain clone of upstream
leanto, detached at the pinned commit `e53db8e` (lake-manifest.json), with a
clean tree, no branches, no stash and no local commits: its 277 commits are
upstream history. The spike made no change to leanto. The two leanto
problems above (forced bigint crates; quadratic close-gap splice) are
described here only and were not attempted. Deleting `spec/.lake` loses
nothing: `lake build` restores it in ~2.5 min.

## Reproduce

```sh
cd rust/crates/editcore && cargo build --release
go build -o /tmp/rnav-go . && go build -o /tmp/coredump-go ./tools/coredump    # from the repo root
python3 difftest/core_diff.py /tmp/coredump-go target/release/coredump -n 200000
python3 difftest/oracle.py --go /tmp/rnav-go --rust target/release/rnav-replace \
  --corpus <k8s> <vscode> ../../../internal -n 10000 --seed 11 --scratch /tmp/dt
bench/bench.sh /tmp/rnav-go $PWD/target/release/rnav-replace <k8s> /tmp/bench 7
./gen.sh --check      # regenerate leanto/ from spec/ (needs elan) and diff
```
