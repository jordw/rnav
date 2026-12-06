# Should rnav be rewritten in Rust?

**Recommendation: no full rewrite, and no partial port.** The time agents wait
for is in rnav's algorithms, not in Go. A one-to-two-week set of Go changes
(below) makes searches on large repos 4–200× faster. A Rust rewrite with
today's algorithms would make the same commands roughly 1.1–1.7× faster, after about
5–6 engineer-months of work and a high risk of parser regressions. Rust's
measured advantage on equally tuned code is real but modest (1.2–3× on
CPU-bound inner loops, ~1 ms of process startup). It doesn't justify losing
the single zero-dependency, trivially cross-compiled Go binary.

Revisit if, after the Go fixes, a profile is dominated by CPU-bound parsing or
indexing that is already algorithmically tight. Today nothing is.

---

## 1. What Rust would actually buy (measured)

**Setup.** 2 vCPU arm64 Linux VM, 3 GB RAM, warm page cache, Go 1.24.4,
Rust 1.100 (release build, LTO). Numbers are medians of 3–10 runs. The host is
shared and noisy (±20–40% between identical runs), so read only differences of
about 1.5× or more as signal. A typical owner laptop with 8–12 cores would
shrink the parallel parts, but not the per-query O(repo) work described below.

Repos: rnav itself (826 files), kubernetes (32,084 files, Go), vscode (22,305
files, TS), all shallow clones (deleted afterwards).

### 1.1 Where the time goes today

Warm commands, with the index already built (`tm.py`: wall clock, median of 5):

| command | rnav | kubernetes | vscode |
|---|---:|---:|---:|
| `focus file:Symbol` | 1.4 ms | 3.0 ms | 1.9 ms |
| `orient <name>` | 2.1 ms | 51 ms | 61 ms |
| `files <literal>` | 11–13 ms | **400–530 ms** | **410–450 ms** |
| `files --regex` | – | **860 ms** | – |
| `refs <name>` | 18 ms | **470–560 ms** | **990 ms** |
| `plan rename` | 17 ms | **473 ms** | **693 ms** |
| `changed --since HEAD~20` | 94 ms | – | – |
| cold first run (index build) | 0.32 s | **8.9 s, 922 MB RSS** | **9.4 s, 1.15 GB RSS** |

Process startup: rnav exits in 1.4 ms (minimum), a trivial Rust binary in
0.6 ms, `/bin/true` in 0.4 ms. Rust would save about 0.8 ms per call, which is
noise next to an agent turn.

CPU profiles (`RNAV_CPUPROFILE`) of the slow rows on kubernetes:

- **`files` / `refs` / `plan rename` (warm).** 50–56% of CPU is
  `walk.RepoFiles`, a full directory walk on every query. Of that, the
  gitignore matching (`filepath.Match` once per pattern per ancestor per file)
  is ~30% and readdir/lstat/stat syscalls ~35%. `ContentFilter` then `os.Stat`s
  every indexed non-candidate file (another 10–20%), and the staleness tick
  stats every indexed file (~14%). The actual search, comment/string
  classification, loop tagging and parsing together are under 15%. Every one
  of these queries does O(repo) syscalls even when the trigram index has
  already narrowed the answer to a handful of files.
- **Cold index build.** `ExtractTrigrams` 24%, `map[Trigram][]uint32`
  inversion (`mapassign` plus map probing) ~22%, `buildFullFromWalk` itself
  15%, `BuildPostings` 7%, all 16-language parsing **only ~10%**, walk 6%,
  `ReadFile` 4%. GC mark work is ~2%.
- **`changed`.** 20 ms of CPU in a 200 ms wall: it waits on `git` subprocesses.
- **GC.** `GOGC=off` saves 10–20% wall on warm queries at 4–7× RSS. The GC is
  not the problem.
- **Parsers.** The Go parser benchmark runs at 230 MB/s. Parsing is not hot on
  any measured command.

### 1.2 Spike: the two hot components, Go vs Rust on identical inputs

The profile chose the spike. It ported the **repo walk with gitignore** (the
warm-query hot spot) and the **cold-index core** (trigram extraction plus
posting-list inversion) to std-only Rust, and benchmarked each against rnav's
own Go code and a Go-tuned variant with the same optimizations. Parity was
checked before any timing:

- All walk variants list byte-identical file sets on all three repos.
- All index variants produce the same posting digest (FNV over the encoded
  postings and the trigram table).

**Walk** (`walk.RepoFiles`; median ms over 10 runs per variant, two
interleaved rounds):

| variant | kubernetes | vscode | rnav |
|---|---:|---:|---:|
| Go, rnav today | 371–614 | 363–429 | 8.5–9.2 |
| Go, tuned (pre-classified patterns, no `filepath.Rel`, no channel) | 220–268 | 180–229 | 6.7–7.4 |
| Rust, faithful port (same algorithm as rnav) | 262–271 | 213–216 | 6.4–7.0 |
| Rust, same tuning as Go-tuned | 198–217 | 125–132 | 5.7–6.4 |
| Rust `ignore` crate (ripgrep's walker; different algorithm, same file count) | 116–146 | 58–70 | 4.2–4.4 |

The walk is syscall-bound. With the same algorithm, Rust is 1.0–1.7× faster
than tuned Go (the faithful Rust port is slower than tuned Go on kubernetes). The `ignore` crate is 2–3× faster again because of its design:
compiled glob sets, and a matcher stack carried down the tree instead of
re-matching every ancestor's `.gitignore` for every file. That design can be
written in Go.

**Cold-index core**, per build in ms; parallel read+extract, then
inversion+encoding:

| variant | k8s extract | k8s invert | k8s total | vscode total | peak RSS (k8s) |
|---|---:|---:|---:|---:|---:|
| Go, rnav today (`ExtractTrigrams` + map + `BuildPostings`) | 1642 | 7428 | **9070** | 7723 | 811 MB |
| Go, dedup fix (see 1.3) + map | 1062 | 2509 | 3571 | 4047 | 525 MB |
| Go, dedup fix + counting-sort inversion | 1002 | 1360 | **2362** | 3135 | 531 MB |
| Rust, map inversion | 679 | 1605 | 2284 | 1976 | 397 MB |
| Rust, counting-sort inversion | 814 | 452 | **1266** | 1214 | 489 MB |

The algorithm fixes are worth **3.8×** in Go. Rust then adds a further
**1.9×** on this purely CPU- and memory-bound loop (bounds checks, `calloc`'d
zero pages, a tighter inner loop). This is the best case for Rust anywhere in
rnav, and it applies to a one-time cost per repo: incremental ticks patch
afterwards.

**Index-driven search** (Go only; the "don't walk" alternative). This reads
only the trigram candidates instead of walking the repo and stat-ing every
file. Hits were identical on kubernetes and vscode:

| query | `search.Fulltext` today | index-driven |
|---|---:|---:|
| k8s `func (kl *Kubelet)` | 443 ms | **2.1 ms** |
| k8s `NewForConfigOrDie` | 444 ms | **9.3 ms** |
| k8s `TODO` (7,485 hits) | 554 ms | 124 ms |
| vscode `IEditorService` | 583 ms | 142 ms |
| vscode `createDecorator` | 576 ms | 177 ms |
| rnav `Transaction` | 12.9 ms | 0.4 ms |

That is 4–200× from an algorithm change, against 1.0–1.7× from Rust on the
same walk.

### 1.3 Two bugs the spike surfaced (both pre-existing, both on main)

1. **`store.ExtractTrigrams` emits duplicates.** It appends a bitset byte
   index to `dirty` once per newly set bit. It then emits every set bit of
   that byte once per `dirty` entry, so a trigram can come out up to 8 times.
   On kubernetes that is 58.5M emitted trigrams for 30.3M unique ones.
   `BuildPostings` dedups, so the index is correct, but the duplicates cost
   ~35% of extraction, ~2/3 of the map inversion and ~290 MB of RSS. The fix
   is one condition: push `idx` only when the byte goes from 0 to non-zero.
   See `_gobench/extract.go`.
2. **The incremental tick misses new directories whose parent holds no
   indexed files.** `CheckWithDirMtimes` looks for new files only in
   directories that already contain indexed files.

   Repro: index a repo containing `a/b/x.go` (so `a/` holds only
   subdirectories). Add `a/new1/y.go` defining `InSiblingNewDir`, wait past
   the 3 s walk TTL, then run `rnav orient InSiblingNewDir`. It reports 0
   symbols, still after a second tick. A fresh index finds it, and so does
   `files`, because of the per-query walk.

   It also happened live here: symbols in `experiments/rust/_gobench/*.go`
   were invisible to `orient`/`focus` until a full rebuild. Any index-driven
   search (fix 1 below) has to fix this first, because today the per-query
   walk is what hides it.

## 2. What a rewrite would cost

**Size.** About 32k LOC of Go source and 14.8k LOC of tests:

| area | src LOC | test LOC | port risk |
|---|---:|---:|---|
| parsers: `ondemand` + `lexkit` + `loops` + `langspec` | 17.8k | 7.0k | **high**: 16 hand-written heuristic parsers, quirk-for-quirk |
| index: `store` + `staleness` + `walk` + `codeindex` | 3.9k | 3.3k | medium: custom binary format, locks, mmap |
| edit engine: `plan` + `plancache` + `edit` + `atomic` | 2.3k | 2.0k | medium-high: guarded transactions, ballot fingerprints |
| `structedit` (format-preserving JSON/YAML) | 1.6k | 0.2k | high: thin tests, subtle formatting |
| `dispatch` / CLI / `refs` / `search` / `output` / help | 6.0k | 2.2k | medium: output formats are an agent-facing contract |

**Estimate.** About 5–6 engineer-months for a faithful port by a human, or
6–10 calendar weeks agent-driven but review-bound, plus a freeze or dual
maintenance while it happens. The codebase is moving: 21 commits and +2.6k
lines in the last month, mostly parser quirks (TS destructuring, decorated
members, JSX contexts). Port order, if it were ever done: lexkit → parsers
(language by language, behind a differential oracle) → index/store → refs and
search → plan/edit engine → structedit → CLI.

**Fidelity is the cost, not typing.** Getting identical file sets out of a
200-line walk meant porting Go's `filepath.Match` byte for byte: `[^…]`
negation, `*` that never crosses `/`, bad pattern treated as no match, UTF-8
decoding of `?` and classes. It also meant matching `bufio.Scanner` line
splitting and `strings.TrimSpace`. Every observable behaviour (sort orders, map
iteration feeding output order, `filepath` semantics, regexp dialect) is part
of rnav's contract with agents. A 15k-LOC heuristic parser layer has hundreds
of these.

**tree-sitter.** It would replace the parsers rather than port them, and it
changes behaviour everywhere: symbol boundaries, error recovery, the Ruby DSL
`declared` symbols, decorated members. Every golden would move. It adds a C
toolchain and ~16 grammar crates, grows the binary by several MB, and ends
"zero-dependency". It is also typically several times slower than rnav's
230 MB/s structural scanners, because it builds a full concrete syntax tree
(not measured here). It solves a problem rnav does not have.

**The zero-dependency property doesn't survive in Rust.** Its std lacks
things rnav uses from Go's stdlib:

| rnav uses (Go stdlib) | Rust std equivalent |
|---|---|
| `regexp` (`files --regex`, verify-failure parsing, loop tags) | none; needs the `regex` crate or a hand-written engine |
| `crypto/sha256` (index dir key, fingerprints) | none; needs `sha2` |
| `syscall.Mmap` (index query) | none; needs `memmap2`/`libc`/`windows-sys`, or per-OS unsafe FFI |
| `encoding/json` (`--json`) | none; needs `serde_json` or a hand-written encoder |
| `runtime/pprof` | none |
| file locking | `File::lock` (stable since 1.89): fine |

A realistic Rust rnav has 4–6 crates. That is ordinary in Rust, but it is a
stated property lost.

**Windows.** In Go it is `GOOS=windows go build` from any host, no toolchain;
the repo already has `lock_windows.go`/`tick_lock_windows.go`, and the
in-flight Windows work stays cheap. In Rust you need the MSVC or mingw linker
(or `cargo-xwin` to cross-build), `windows-sys` for mmap and locks, and the
same slash-versus-backslash discipline rnav already needs. It is workable
either way; Go is simpler.

**A conformance oracle for a port, if one were ever needed.**

- The Go unit tests (385 `Test` funcs in 76 files) are almost all in-process
  calls into internal APIs. They can't run against a Rust binary; they would
  have to be rewritten, or converted to data.
- The parser ground-truth tables (`parse_groundtruth*_test.go`) convert most
  easily.
- `scripts/eval/rename_correctness.sh` (213 fixtures plus 14 real repos)
  drives the CLI through `EVAL_TOOL`. It is a ready black-box oracle for
  rename.
- The strongest oracle would be a differential harness. Run both binaries
  over a command corpus on the eval repos: `orient` on every file outline,
  `focus` on every symbol, `files`/`refs` on sampled identifiers, `plan` on
  sampled renames. Diff stdout, exit codes and written bytes. The spike's
  parity checks (identical file lists, identical posting digests) are that
  harness in miniature.

## 3. Alternatives, ranked by payoff per effort

1. **Stop walking the repo per query** (`files`, `refs`, `plan rename/drop`,
   `replace`). Enumerate from the index: trigram candidates plus the
   dirty-tracker set plus the stat-moved files the tick already finds.
   - Prerequisite: fix the new-directory staleness bug (1.3 #2) and make the
     tick record every added or changed file in the tracker.
   - Measured: k8s/vscode searches drop from 440–580 ms to 2–180 ms.
   - Effort: 3–5 days with tests.
2. **Fix the duplicate emission in `ExtractTrigrams`.** One line plus a test.
   The cold-index core (extract plus inversion) is 2.5× faster and RSS falls
   from 811 to 525 MB on k8s.
   Effort: about 1 hour.
3. **Counting-sort inversion instead of `map[Trigram][]uint32`** in
   `buildFullFromWalk` and in the patch path (`rebuildTrigramMap`). With fix 2
   the cold-index core is 3.8× faster than today. Effort: about 1 day.
4. **Walk: pre-classify gitignore patterns** (measured 1.7×). Optionally go to
   an `ignore`-crate-style matcher stack (another ~2× by analogy). Effort: 1–3
   days. This matters less once fix 1 removes the walk from the query path.
5. **Cheap knobs.** `debug.SetGCPercent(200–400)` for this short-lived CLI
   (10–20% on warm queries).

After 1–3, kubernetes-scale `files`/`refs` should land around 0.1 s, bounded
by the staleness stat scan, which is syscall-bound in any language. A cold
build would take about 3–4 s (the core at 2.4 s plus parsing and the walk).

**Partial port?** The only place Rust clearly wins over tuned Go is the
cold-index core: 1.9× on a one-time, roughly 2 s cost after the Go fixes.
Shipping it means either cgo (which loses free cross-compilation, the static
binary and easy Windows builds) or a second binary. Neither is worth about 1 s
once per repo. **No.**

## 4. The spike (this directory)

| path | what |
|---|---|
| `src/gomatch.rs` | Go's `path/filepath.Match`, byte for byte; its unit tests are Go's own cases |
| `src/gitignore.rs`, `src/walk.rs` | port of `internal/codeindex/walk` (faithful, plus a `--compiled` variant) |
| `src/trigram.rs` | `ExtractTrigrams` (deduplicating) plus map and counting-sort inversion, same encoding as `BuildPostings` |
| `src/main.rs` (`spike`) | benchmark driver: `spike walk <root> [--compiled] [--list]`, `spike index <root> [--counting]` |
| `src/bin/walk_ignore.rs` | reference: ripgrep's `ignore` crate (feature `ignore-crate`; the only dependency, optional) |
| `_gobench/` | Go side: rnav's own code (`walk`, `index`, `fulltext`) plus Go-tuned variants (`walkfast`, `--fixed`, `--counting`, index-driven fulltext). The leading `_` keeps it out of `./...`, so `go build/vet/test ./...` are unaffected (checked). |
| `bench.sh` | `experiments/rust/bench.sh <repo>...`: builds both sides, checks parity, prints every number above |

The spike took about half a day. It is std-only Rust apart from the optional
`ignore` reference, and has no effect on the Go build.
