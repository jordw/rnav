# Rust spike A: workspace, differential harness, `files` end to end

Owner area: `rust/Cargo.toml` (workspace, `members = ["crates/*"]`) and
`rust/crates/rnav` (binary `rnav-rs` in the spike, `rnav` since step 0). Oracle: the Go `rnav` built from this
repo. Bar: byte-identical stdout, stderr and exit code.

Host: shared 2-vCPU arm64 VM, 3 GB RAM, Go 1.24.4, Rust 1.100.1 (release,
LTO, codegen-units 1, panic=abort). Timestamps are the VM's `date -u`.

## Timeline (UTC, 2026-12-05)

| phase | start | end | what |
|---|---|---|---|
| setup | 17:14 | 17:17 | install Go + rustup, shallow-clone kubernetes and vscode, build Go rnav |
| read Go | 17:14 | 17:18 | files.go, dispatch helpers, search, codeindex/store/staleness/walk, loops, rnavdir |
| port | 17:18 | 17:22 | workspace + crate; 8 new modules; first clean `cargo build` |
| oracle + harness | 17:22 | 17:27 | `tools/rsoracle` (symbol/loop sidecar, `-index` mode), `scripts/rsdiff`, `scripts/rsdiff-index`, command lists |
| first diff runs | 17:27 | 17:30 | rnav 102/102, kubernetes 100/100, vscode 100/100 identical; index bytes identical on all three |
| adversarial tail | 17:36 | 17:51 | synthetic corpus (`mkcorpus.sh`, 147 cmds), plain/no-git corpora; 4 diff classes fixed (below) |
| benchmarks | 17:51 | 18:00 | `rust/bench_files.py`, trigram-only build |
| randomized diffs | 18:01 | 18:25 | 150 corpus-sampled commands per corpus (`gen_random.py`) |

## What is ported

`rnav files` end to end, with nothing shelled out to Go at run time:

- arg parsing, exactly Go's order: `checkCmdFlags`, `takeScope` (repeatable
  and comma lists, cwd-relative rebasing), `takeFlag`/`takeFlagValue`,
  `--context` via `strconv.Atoi` rules, the `--` handling. Args are bytes,
  as in Go (non-UTF-8 argv works).
- repo root (`mustWd`/`repoRoot`, including Go's `$PWD`-preferring `os.Getwd`),
  `NormalizeRoot`, `HomeRnavDir` (sha256 key, `RNAV_HOME`, the writability
  probe, `root.txt`, the in-repo `.rnav` fallback).
- walk: `RepoFiles`/`walkPaths` (root files, parallel top-level subtrees, one
  consumer), gitignore (reused from experiments/rust), `IgnoreFilter`
  (`Ignored`/`Admits`/`SkipsDir`), `IsBinary`, the 1 MiB cap and nested repos.
- trigram index, **in Go's exact on-disk format v3**: full build (old-index
  reuse, parallel extraction, Go's map inversion, delta-varint postings,
  `atomic.WriteFile`), `Query` (mmap, binary search, intersection),
  `LoadFileTable`, `EnsureFreshTrigram`, `IncrementalTick` (Staleness gate:
  `.git/index` mtime + 3 s walk-stamp TTL, non-blocking tick lock,
  `CheckWithDirMtimes` with watch list and `.walk.stamp`, `deferPatch`,
  dirty tracker), `PatchDirtyFiles`.
- `ContentFilter` prefilter, `search.Fulltext`, `search.Regex` (with the
  `(?m)` whole-file precheck), `wordOnly`, `searchLines` merge/dedup,
  `plan.InScope`/`normScope`, glob mode (`MatchGlob` on a byte-exact port of
  `path.Match`).
- output: a port of Go's `text/tabwriter` (cells, column blocks, recursive
  format, `\xff` escapes, `\v`/`\f`), `%q` (`strconv.Quote`), `shellQuote`,
  `strings.TrimSpace`, `encoding/json` string escaping (with SetEscapeHTML(false),
  invalid UTF-8 as `�`, U+2028/9), the auto-context and `--context`
  neighbourhoods (`mergeWindows`, `spanSymbols`, `focusLines`), loop tags
  (`matchColumns`, `loops.Info.At`), `regexHint`.
- Go RE2 on the `regex` crate (`goregex.rs`): Go syntax checked and translated
  (ASCII `\d\s\w\b`, `\Q…\E`, literal `\<`/`\>`, octal `\0`, `\p{^X}`, Go's
  exact Unicode class names), Go's error texts for the common parse errors,
  and Go's invalid-UTF-8 semantics (each bad byte is one U+FFFD rune).

**Index format: kept Go's.** A Rust-built `trigram.idx` is byte-identical to
Go's `BuildFullFromWalk` with a nil symbol extractor (`scripts/rsdiff-index`:
identical on rnav 1.57 MB, kubernetes 37.1 MB, vscode 37.5 MB). The symbol and
name-posting sections are written empty. In the spike the Rust binary stamped its own
`extractor-version` and decided "rebuild" by header validity rather than
Go's `NumSymbols > 0`. **Superseded in step 0** (rust/README.md, "One index"):
Rust now uses Go's stamp and rule and hands every index write to Go.

### Not ported (stubbed): symbols and loops

The `[Symbol]` address annotations, `--json` `"symbol"`, context-region symbol
labels and `[in loop: …]` tags need rnav's 16 parsers and `internal/loops`.
Parsers belong to another agent (rust/crates/parsers). Instead of excluding
those lines from the diff, the harness keeps them in: `go run ./tools/rsoracle
<repo> <dir>` writes one small sidecar per source file with Go's
`GetSymbolsByFile` result (in Go's order) and `loops.Analyze` spans, and
the Rust `rnav` reads it via `RNAV_RS_ORACLE` (`oracle.rs`, a clear TODO). So
**every output line is diffed**, annotations included; the parse itself is the
one thing not exercised. Without `RNAV_RS_ORACLE` the annotations are just
absent. When rust/crates/parsers lands, `oracle.rs` is the one seam to swap.

## Size

| | lines (wc -l, incl. comments) |
|---|---:|
| Rust written for this spike (files, index, goregex, gocompat, tabwriter, oracle, walk, main) | 3,439 |
| Rust reused from experiments/rust (gitignore, gomatch, trigram) | 611 |
| Go replaced, whole files (files.go, looptag.go, search.go, prefilter.go, codeindex.go, store build/query/stat/tick/patch/trigram/load/index/locks/mmap, staleness, walk, gitignore, rnavdir, path, atomic, rpath) | 3,850 |
| Go replaced, partial files (store/format.go trigram half ~450, dispatch.go helpers ~300, flags.go ~50, plan.InScope/normScope ~70) | ~870 |
| Go stdlib behaviour that had to be re-implemented | text/tabwriter, strconv.Quote/IsPrint, json string escaping, strings.TrimSpace/ToLower, Atoi, regexp parse errors + UTF-8 semantics, os.Getwd |
| test tooling: scripts/rsdiff (+index), tools/rsoracle, mkcorpus.sh, gen_random.py, bench_files.py, command lists | ~600 |

**Diff status: zero diffs** on rnav (102 listed + 150 random commands),
kubernetes (100 + 150), vscode (100 + 150), the synthetic adversarial corpus
(147), a no-`.gitignore` repo (4) and a non-git directory (4): 957 commands,
all byte-identical in stdout, stderr and exit code. Index files are
byte-identical on all three real corpora. Caveat: symbols and loop spans come
from the Go-written sidecar (see above).

## Diff classes found, and time to fix

The first harness run on all three real corpora (302 commands) was already
byte-identical, as was the index. Every diff below came from deliberately
adversarial inputs (rust/rsdiff/synthetic.txt on the corpus
rust/rsdiff/mkcorpus.sh builds).

| # | class | example | fix | time |
|---|---|---|---|---|
| 0 | harness: stale symbol sidecar (the corpus changed after the oracle ran) | 18 diffs on rnav after adding Rust files | regenerate per run (now the default) | 2 min |
| 1 | regexp on invalid UTF-8: Go treats each bad byte as one U+FFFD rune (`.`, `[^\d]` match it), Rust does not | `--regex 'caf.\s'` on Latin-1 text | match against a Go-style U+FFFD-substituted haystack; map match columns back to bytes | 6 min (together with 2–3) |
| 2 | Go regexp error texts not reproduced | `(?z)x`, `\p{Foo}`, `(?i`, `(?P<a-b>x)` | Perl-flag and named-capture validation; Go's Unicode-name table (Rust also accepts loose names like `\p{greek}`, which Go rejects) | (with 1) |
| 3 | wrong fragment quoted in Go's nested-repetition error | `a{2}{3}`: Go quotes `` `{2}{3}` `` | record where a `{n}` repeat starts | (with 1) |
| 4 | `\p{^Greek}`: Go syntax, Rust rejects it | | rewrite to `\P{Greek}` | 3 min |
| 5 | non-UTF-8 argv: `std::env::args()` panics; Go passes raw bytes through (`%q` shows `\xff`, plain output shows the raw byte) | `files $'\xff'` | args as bytes end to end (`args_os`); Go's `invalid UTF-8` regexp error | 8 min |

No diffs were found in the tabwriter, `%q`, JSON escaping, TrimSpace, CRLF and
stray `\r`, `\v`/`\f` inside hits, the auto-context and region cap, gitignore
(negation, anchoring, `**`, nested files, comments, trailing spaces), symlinks,
the 1 MiB cap, binary files, nested repos, a `.git` file, no `.gitignore`
(DefaultIgnore), no git repo at all, running from subdirectories with
`--in ..`, unreadable files, or the staleness paths (add/modify/delete past the
3 s TTL, a new file in a directory with no indexed files, a git commit
moving `.git/index`).

### Go bugs found (matched, not fixed)

1. **A pattern with invalid UTF-8 misses hits.** `ContentFilter` lowercases
   the pattern with `strings.ToLower`, which turns each invalid byte into
   U+FFFD (3 bytes). Those trigrams are not in the index, so files that do
   contain the raw bytes are pruned: `files $'\xe9 needle'` reports 0 matches
   on a Latin-1 file containing exactly that. A full scan would find it.
   The Rust port reproduces it (its `to_lower` copies Go's).
2. (Already in experiments/rust/MEMO.md, not re-tested here:
   `ExtractTrigrams` duplicate emission is fixed on main.)

## Benchmarks: `files`, Go vs Rust

`python3 rust/bench_files.py <corpus> 5 …`: median of 5 interleaved rounds,
wall ms; min in parentheses. `rs+orc` reads the symbol sidecar (what the diff
checks); `rs` has no symbol work at all. Go parses hit files for symbols
(≤100 for text output, all hit files for `--json`); Rust reads sidecar files
instead, which is cheaper than a parse. So the Rust warm numbers slightly
flatter it. Modes:
`cold` = no index (full build + query); `warm` = index fresh, walk stamp
younger than 3 s (Staleness fast path); `warm+tick` = stamp aged, so the
command first runs the stat-walk tick (the usual case between agent turns).
Host noise is ±20–40% between identical runs, so read only ratios of about
1.3× or more as signal.

**kubernetes** (32,084 files):

| query | mode | Go | Rust+oracle | Rust | Go/Rust |
|---|---|---:|---:|---:|---:|
| `files NewForConfigOrDie` | cold | 5671 (5432) | 2882 (2622) | 2883 (2473) | **1.97** |
| | warm | 465 (417) | 327 (280) | 391 (285) | 1.19–1.42 |
| | warm+tick | 587 (516) | 418 (366) | 448 (343) | 1.31–1.40 |
| `files 'func (kl *Kubelet)'` | warm | 396 (371) | 403 (271) | 328 (264) | 0.98–1.21 |
| | warm+tick | 542 (508) | 429 (399) | 442 (365) | 1.23–1.26 |
| `files TODO` (7.5k hits) | warm | 746 (480) | 399 (361) | 381 (368) | 1.87–1.96 |
| | warm+tick | 726 (597) | 450 (424) | 490 (457) | 1.48–1.61 |
| `files NewForConfigOrDie --json` | warm | 567 (460) | 362 (301) | 345 (332) | 1.57–1.64 |
| | warm+tick | 599 (573) | 459 (387) | 438 (411) | 1.31–1.37 |
| `files --regex 'func \(kl \*Kubelet\) [a-z]'` | warm | 1000 (922) | 419 (411) | 413 (385) | **2.39–2.42** |
| | warm+tick | 1172 (1111) | 513 (497) | 581 (501) | 2.02–2.28 |
| `files '**/*_test.go'` (walk only) | warm | 422 (372) | 282 (268) | 290 (278) | 1.46–1.50 |
| | warm+tick | 408 (377) | 277 (263) | 291 (255) | 1.40–1.47 |

Peak RSS, cold: Go 700 MB, Rust 383 MB. Warm: Go 12–42 MB, Rust 12–33 MB.

**vscode** (22,308 files):

| query | mode | Go | Rust+oracle | Rust | Go/Rust |
|---|---|---:|---:|---:|---:|
| `files IEditorService` | cold | 5681 (5490) | 3040 (2746) | 3147 (2821) | **1.81–1.87** |
| | warm | 535 (370) | 261 (224) | 257 (230) | 2.05–2.08 |
| | warm+tick | 672 (459) | 319 (297) | 300 (287) | 2.11–2.24 |
| `files createDecorator` | warm | 484 (388) | 282 (236) | 301 (241) | 1.61–1.72 |
| | warm+tick | 583 (466) | 372 (314) | 366 (335) | 1.57–1.60 |
| `files TODO` | warm | 639 (470) | 310 (294) | 300 (251) | 2.06–2.13 |
| | warm+tick | 639 (600) | 401 (326) | 415 (368) | 1.54–1.59 |
| `files createDecorator --json` | warm | 704 (637) | 284 (266) | 252 (227) | 2.48–2.79 |
| | warm+tick | 856 (676) | 350 (328) | 372 (313) | 2.30–2.44 |
| `files --regex 'constructor\(\s*@\w+'` | warm | 1501 (1102) | 528 (447) | 463 (418) | **2.84–3.24** |
| | warm+tick | 1429 (1135) | 533 (478) | 596 (552) | 2.40–2.68 |
| `files '**/*.ts'` (walk only) | warm | 641 (550) | 331 (266) | 368 (334) | 1.74–1.94 |
| | warm+tick | 597 (558) | 318 (272) | 360 (300) | 1.66–1.88 |

Peak RSS, cold: Go 758 MB, Rust 382 MB.

**Cold index build alone, equal work** (trigram-only full build, no symbols on
either side: `tools/rsoracle -index` vs `rnav __build-index` (with `RNAV_RS_NATIVE=__build-index`), median of 5,
same map-inversion algorithm, byte-identical output):

| corpus | Go | Rust | Go/Rust | peak RSS Go/Rust |
|---|---:|---:|---:|---:|
| kubernetes | 5527 ms (min 5302) | 2989 ms (min 2724) | **1.85** | 628 / 382 MB |
| vscode | 4501 ms (min 4310) | 2588 ms (min 2304) | **1.74** | 614 / 382 MB |

Go's cold `files` (which also parses every file for symbols) is within noise
of its trigram-only build (5.7 s vs 5.5 s on kubernetes): parsing is not what
cold costs.

Reading the numbers:
- **Same algorithm, Rust is 1.2–2.0× on warm literal queries, ~1.8–2.0× on
  the cold build, and 2.0–3.2× on `--regex`.** The regex gap is engine
  quality (the regex crate's literal prefilters and lazy DFA against Go's
  backtracker/NFA), not the language.
- The warm queries are still dominated by the per-query repo walk (the
  walk-only glob rows are 280–370 ms in Rust), exactly as the MEMO's profile
  said: O(repo) syscalls per query. The MEMO's index-driven search
  (4–200× in Go) is still the bigger lever than the port. The ~2× target is
  met on cold builds and regex, and only partly (1.2–2.1×) on warm literal
  queries.
- Rust halves cold-build peak RSS (Go's `map[Trigram][]uint32` plus GC
  headroom vs a hash map of Vecs).

## Crates used

| crate | why | could be dropped? |
|---|---|---|
| `regex` 1.x (+ its deps `regex-syntax`, `regex-automata`, `aho-corasick`, `memchr`) | Go's RE2 semantics (linear time, leftmost-first) for `--regex`, `matchColumns`, `regexHint`. Also used as the memmem engine for literal `Fulltext` | no: writing an RE2 is out of scope; memmem alone could be `memchr` |
| `memmap2` | `Query`/`statChanges` mmap the index like Go's `mapReadOnly` | yes: ~20 lines of `libc::mmap`, or read the file |
| `sha2` (+ `digest`, `block-buffer`, `generic-array`, `cpufeatures`, `typenum`) | `HomeRnavDir`'s sha256(repo path) key | yes: ~80 lines of SHA-256 |

std now provides file locks (`File::lock`/`try_lock`), so no `libc`/`fs2`.
The Go side stays zero-dependency. A Rust rnav would realistically keep
`regex` and drop the other two.

## Randomized differential runs

`rust/rsdiff/gen_random.py <corpus> 150 1` samples commands from the corpus
itself: substrings of random lines (spaces, punctuation, unicode), 1–3 char
fragments (<trigram, unprefiltered), identifiers, escaped-sample regexes with
`\w*`, `^\s*`, alternation and `(?i)`, globs from real extensions, and random
`--word/--json/--ballot/--in-loop/--context/--in` (real dirs, basenames, comma
lists).

| corpus | commands | identical |
|---|---:|---:|
| rnav | 150 | 150 (after the sidecar refresh, class 0) |
| kubernetes | 150 | 150 |
| vscode | 150 | 150 |

## Rate and estimate for the rest of rnav

Measured here: about 3.4k lines of new Rust replacing about 4.7k lines of Go
(plus stdlib behaviour), from first read to zero diffs on three real corpora,
in about 16 minutes of wall clock (17:14 to 17:30), then about 15 minutes of
adversarial tail (5 classes). By the VM clock that is roughly 10k Rust
lines/hour. Treat it as an upper bound: this agent had a full spec (the Go
code), a reusable walk/gitignore/trigram port, a byte-exact oracle, and a
command whose semantics are mostly plumbing.

The tail was short **because the harness was built before the fixes, and
because Go's stdlib behaviours were ported deliberately** (tabwriter,
`%q`, TrimSpace, JSON escaping, `os.Getwd`). The real fidelity risk is the
regex engine. Go RE2 vs Rust `regex` differ in errors, Unicode classes,
`\b`, invalid UTF-8 and supported syntax. `goregex.rs` covers what the
harness found, but it is a translation layer with known gaps (TODOs: negated
Perl classes inside brackets keep Unicode meaning; not every Go error code is
reproduced; Go's `IsPrint` is approximated in `%q`).

Estimate for the rest. rnav is ~35.4k lines of non-test Go (internal/ +
main.go, testdata excluded). This spike replaced ~4.7k. What remains:
codeindex/ondemand, mostly the 16 hand-written parsers (~15k); the rest of
dispatch (~5k: focus, orient, refs, plan/commit plumbing, changed, verify);
editcore (1.9k, *generated from the Lean spec*: a Rust port needs its own
extraction or a hand port re-checked against the proofs); structedit (1.7k);
loops (1.6k); plan (1.2k); refs/classify (1.2k); edit (1k); lexkit (0.6k).
At this rate the line-for-line port is days, not months: roughly 2–4
agent-days of porting. **But the tail scales with semantic surface, not
lines.** Parsers and the comment/string/code classifier have an input space
as large as all source code. There the harness must be corpus-driven (every
file of kubernetes/vscode/linux through both, diffing symbol tables, ballots
and plans), not command-list-driven. I would budget 1–2 agent-weeks of
differential tail for parsers + refs/plan + edit, with this same harness and
Go as the oracle throughout. The Lean-generated edit core is the one place
where "faithful port" is a proof question, not a diff question.

## Reproduce

```
cd rust && cargo build --release      # the Rust binary is rust/target/release/rnav
scripts/rsdiff-index <corpus>                                   # index bytes
scripts/rsdiff <corpus> rust/rsdiff/common.txt rust/rsdiff/<corpus>.txt
rust/rsdiff/mkcorpus.sh /tmp/synth && scripts/rsdiff /tmp/synth rust/rsdiff/synthetic.txt
python3 rust/rsdiff/gen_random.py <corpus> 150 1 > /tmp/r.txt && scripts/rsdiff <corpus> /tmp/r.txt
python3 rust/bench_files.py <corpus> 5 <go-rnav> rust/target/release/rnav <oracle-dir> -- files X ';;' files Y
```
