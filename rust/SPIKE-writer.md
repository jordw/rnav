# Rust step 1, last part: Rust writes the shared index itself

Agent: rw sub-agent of rnav-misty-horse-mlv9b3, 2026-12-05. Host: shared 2-vCPU
arm64 VM, 3 GB RAM (Linux 6.18), Go 1.24.4, Rust 1.100.1. Times are UTC from
the commit log and `date -u`.

## Result in one paragraph

The Rust `rnav` builds, ticks and patches the shared index itself, symbol table
and name postings included, and writes **byte-identical index files to Go** for
the same tree: 14 corpora covering all 16 languages (kubernetes and vscode
among them) for full builds, and Go-ticked against Rust-ticked indexes over
rounds of edits on 5 trees, including the deferred-patch path of a 55 MB index
and the rebuild paths. `index::NATIVE_WRITER` is on, so `files` (when switched
on with `RNAV_RS_NATIVE=files`) runs no Go process at all, for reads or writes.
`RNAV_RS_GO_WRITER=1` hands every write back to `rnav-go __ensure-index`
for debugging, and Rust hands a write to Go on its own only when a path is not
UTF-8 (below). A cold build is **2.2× faster than Go** on kubernetes and vscode,
with about 30–40% less peak RSS. No crate was added.

## Timeline

| phase | end | what |
|---|---|---|
| read the brief, README, spikes, Go store/codeindex/dispatch, the Rust index | ~20:10 | |
| port: extractor, symbol table, name postings, faithful loads, build/tick/patch with the extractor, `__ensure-index` natively | 20:19 | first full build identical on this repo |
| big-stack threads, `rs-writer-ticks`, `rsdiff-index` on full indexes | 20:25 | 14 corpora identical; ticks identical on this repo, rails, the deep-nesting corpus |
| `rs-shared-index` with Rust as a writer, `rs-ci-diff` wiring, NameHash test | 20:32 | |
| profile (SipHash was half the build), integer hasher, benchmarks | 20:35–20:45 | 2.2× Go |
| non-UTF-8 fallback test, kubernetes deferred path, gates, this log | ~21:00 | |

## What was built

| piece | where |
|---|---|
| Go's `indexExtractor` + `safeParse`: `ondemand.Parse` (no receiver resolution, as Go), YAML/ERB excluded (`FileScoped`), `store.ParseKind` numbering, per-file panic catch, a silent panic hook (Go's `rnav: parser panic on …` line under RNAV_DEBUG) | `crates/rnav/src/extract.rs` (new) |
| the symbol table and name postings in `Snapshot.Marshal` order (uint16 length truncation included), `BuildNamePostings`, `NameHash` (FNV-1a 64 over Go's `strings.ToLower`) | `index.rs`: `marshal`, `build_name_postings`, `name_hash` |
| Go's `unicode.ToLower` as a generated table (Go 1.24 is Unicode 15; Rust's tables are newer and some mappings expand) | `tools/golowerdump` → `crates/rnav/src/golower_table.rs`; `gocompat::go_lower_rune` |
| `Unmarshal`/`UnmarshalTrigrams`, check for check (truncated tables are errors, truncated symbols stop) | `index.rs`: `load_index(dir, with_symbols)` |
| `buildFullFromWalk` with an extractor: old-index reuse of trigrams **and** symbols (ghost filter, reuse only from a complete table), the "nothing changed" fast path (no rewrite), FlagSymbolsComplete | `index.rs`: `build_full_from_walk` |
| `PatchDirtyFiles` with an extractor: `collectPatches`, `rebuildFileTable`, `rebuildTrigramMap`, `rebuildSymbolTable` (the kept/not-kept cases), `remapSymbols`, the flag rule | `index.rs`: `collect_patches`, `patch_dirty_files` |
| `IncrementalTick` and `EnsureFreshTrigram` with the extractor; Go's dir modes (0700) and stamp mode (0644) | `index.rs`: `incremental_tick`, `ensure_fresh`, `ensure_fresh_native` |
| `__ensure-index` natively (test entry, `RNAV_RS_NATIVE=__ensure-index`; exit 3 when it had to hand the write to Go) | `main.rs`, `files::ensure_index_here` |
| extension lookup as Go's `strings.ToLower(filepath.Ext(p))` (the Kelvin sign and U+0130 lower to ASCII) | `parsers/src/types.rs`: `lang_for_path` |

About 700 lines of Rust (510 net in `index.rs`, 160 in `extract.rs`), plus
the 1,438-line generated table, against Go's build.go, patch.go, tick.go
(extractor half), symbols.go (`BuildNamePostings`, `NameHash`), format.go
(`Marshal`, `Unmarshal*`) and dispatch's extractor.

Concurrency matches Go's semantics, not its shape: the full build takes the
blocking `.tick.lock`, a tick the non-blocking one (both `flock`, Go's file),
extraction runs on `max(NumCPU, 8)` workers, results are sorted by path before
any ID is assigned, and the patch extracts its files in order on one thread.
Output depends on none of the scheduling.

## The three decisions

### a. Panics: unwind in release, catch per file

`panic = "abort"` made `catch_unwind` a no-op, so a parser bug would have
killed rnav where Go's `safeParse` drops that one file's symbols. The release
profile now unwinds (`rust/Cargo.toml`), `extract::index_extract` catches per
file and returns no symbols, and a panic hook keeps such a panic silent unless
RNAV_DEBUG is set (then it prints Go's line, with Rust's panic message in place
of Go's runtime error text). Any other panic still goes to the default hook.
The hand-off and `files` are unaffected; the binary is about the same size.

Tested through the real release build with an injected panic
(`RNAV_RS_TEST_PANIC=<path suffix>`, a hidden test hook read once per process):
`rs-writer-ticks` checks, on a full build and on a tick's patch, that Rust's
index equals Go's minus exactly that file's symbols, still flagged complete
(as Go's would be), with nothing on stderr, or exactly Go's debug line under
RNAV_DEBUG. Passed on this repo, rails, kubernetes and the deep corpus.

### b. Deep recursion: big-stack threads

The TS (templates, JSX attributes) and Ruby (interpolation) parsers recurse
per nesting level; Kotlin, Swift, Scala, C#, PHP, Python, Go, Rust, C, Java,
Lua and Zig did not overflow 8 MiB on any shape tried. Measured on 1 MiB files
(the walk's cap) with the deepest shape per family, through the real parsers:

| shape (1 MiB) | stack needed |
|---|---:|
| `` `${ `` unclosed (TS) | ~43 MiB |
| `<a b={` unclosed (TSX) | ~30 MiB |
| `` `${…}` `` closed (TS) | ~26 MiB |
| `<a b={…}/>` (TSX) | ~20 MiB |
| `"#{` unclosed (Ruby) | ~17 MiB |
| 32 other shapes, all 16 languages | < 8 MiB |

Decision: big-stack threads, not an explicit-stack rewrite (which would touch
the byte-identical parsers). The full build's workers get 256 MiB each
(`PARSE_STACK`, 6× the worst measured; files are ≤ 1 MiB), the patch's single
extraction thread 1 GiB (`PATCH_STACK`, Go's own goroutine limit, because a
modified file is re-read whatever its size, as in Go). Stacks are reserved
address space, committed only as touched (peak RSS: Benchmarks). If no thread with that
stack can be started, Rust hands the write to Go instead of parsing on a small
stack.

Tested through the real build: a corpus of 51 adversarial files (52 MB, every
shape above at 1 MiB) builds byte-identical to Go (1.4M symbols), and
`rs-writer-ticks` appends a 2.1 MB unclosed-template nesting to a TS file and
patches it in a tick (identical). `rs-ci-diff` runs `rs-writer-ticks --deep`
(1 MiB TS, TSX, Ruby and Kotlin nesting) on every push.

### c. SIMD: memchr on by default

`parsers` now has `default = ["simd"]`. memchr 2.8.3 was **already in the
`rnav` binary's dependency graph** (regex → aho-corasick, regex-automata), so
this adds no crate. symdump `-bench` (MB/s, median of 5 passes; 3 runs, all
three alike):

| corpus | Go | Rust std-only | Rust memchr |
|---|---:|---:|---:|
| C#: dotnet CoreLib + Text.Json, 2,539 files, 41 MB | 242–245 | 228–230 (0.94×) | 300–302 (1.24×) |
| TS: vscode, 16,457 `.ts` files | 202 | 252 | 267 |
| Ruby: rails | 194 | 257 | 258 |
| Go: kubernetes `pkg/` | 209 | 212 | 250 |

No language got slower with memchr. `--no-default-features` still builds the
std-only scans.

## Verification

### Full builds (`scripts/rsdiff-index <corpus>`: `rnav-go __ensure-index` vs Rust's native one, separate homes, `trigram.idx` and `extractor-version` compared byte for byte)

| corpus | languages | files | symbols | index | identical |
|---|---|---:|---:|---:|---|
| this repo | Go, Rust, Python, YAML, … | 1,182 | 7,507 | 2.1 MB | yes |
| kubernetes | Go, YAML, Python, shell | 32,086 | 364,365 | 55.4 MB | yes |
| vscode | TS/JS, Rust (cli), CSS | 22,309 | 234,151 | 50.1 MB | yes |
| rails | Ruby, ERB, JS, YAML | 5,029 | 61,875 | 10.4 MB | yes |
| llvm (sparse: clang Sema, Support, ADT, lldb Core, mlir IR) | C, C++ | 620 | 27,290 | 3.8 MB | yes |
| dotnet/runtime (sparse: CoreLib, Text.Json) | C# | 2,923 | 69,591 | 8.0 MB | yes |
| swift-nio | Swift | 810 | 16,722 | 2.6 MB | yes |
| laravel/framework | PHP | 3,534 | 43,621 | 6.4 MB | yes |
| neovim | C, Lua, Vim script | 3,952 | 22,147 | 11.7 MB | yes |
| ziglang/zig | Zig, C | 20,532 | 1,010,930 | 78.7 MB | yes |
| okhttp | Kotlin, Java | 846 | 9,963 | 2.8 MB | yes |
| scala3 | Scala | 27,039 | 159,104 | 20.1 MB | yes |
| ripgrep | Rust | 230 | 4,117 | 1.1 MB | yes |
| django | Python, HTML, JS | 7,104 | 48,215 | 11.2 MB | yes |
| deep (51 adversarial nesting files, 1 MiB each) | TS, TSX, Ruby, Kotlin, Swift, Scala, C#, PHP, Python, Go, Rust, C, C++, Java, Lua, Zig | 51 | 1,418,319 | 35.5 MB | yes |

(The trigram-only mode, `--trigram-only`, stays as it was, also identical.)

### Ticks and patches (`scripts/rs-writer-ticks`)

Two homes start from the same full build; each round applies the same edits to
the tree (append definitions in the file's language, truncate, mtime-only
touch, add files next to existing ones and in new nested directories, delete,
rename (same extension and to `.ts`), turn a file binary, a 2.1 MB deep
nesting, a git commit every third round), ages both walk stamps, then Go's
`__ensure-index` ticks one home and Rust's the other. Compared after every
round: `trigram.idx`, `extractor-version`, the dirty tracker and the walk
stamp's watch list. Then: a stale extractor stamp (rebuild), a cleared
FlagSymbolsComplete (rebuild), cross-writer ticks (Go ticks Rust's index and
Rust ticks Go's), the injected panic (full build and patch), and a file name
that is not UTF-8 (tick and full build: Rust exits 3, Go writes; identical).

| tree | rounds | result |
|---|---:|---|
| copy of this repo (also `--deep`) | 8, 3, 2 | all identical |
| rails copy | 5 | all identical |
| deep corpus copy | 5, 2 | all identical |
| kubernetes (55 MB index: ticks defer to the tracker, 19 files a round) | 4 | all identical, tracker included |
| kubernetes, 301 changed files (past the 256-file deferral cap: a full patch of the 55 MB index) | 1 | identical |

### One shared index (`scripts/rs-shared-index`)

Now asserts that Rust runs Go's `__ensure-index` zero times in every phase
(alternating with edits, the text-only repo, and 4 Go + 4 Rust racing cold,
stale and under a concurrent writer). Passed with `--races 3` (default steps)
and, in the old shape, with `--go-writer --races 1`.

### `files` output (`scripts/rsdiff`, Rust writer active)

kubernetes, common + kubernetes lists: **100/100 identical** with separate
homes and **100/100** with one shared home (Go and Rust writing the same
index). The randomized kubernetes run and the vscode runs that followed were
stopped part-way by the host's memory pressure (3 GB VM, 2 corpora
resident); they were not re-run. On CI corpora, see below (rsdiff 351
commands, 0 diffs).

### CI (`scripts/rs-ci-diff`)

Step 2 now checks the generated lowercase table is current, runs
`rsdiff-index` on full indexes (this repo and the synthetic corpus) and on the
trigram half, then `rs-writer-ticks --deep --rounds 4` on a copy of HEAD;
step 5's `rs-shared-index` covers Rust as a writer. The full script passes
here in 1 min 25 s: rsdiff 102 + 102 + 147 commands identical, the index
steps identical, parsers 281,494 + 977 inputs with 0 differing, editcore
20,000 core cases and 300 replace cases with 0 diffs, rs-shared-index OK.

## Benchmarks

### Cold index build (`rust/bench_writer.py <corpus> 5`, fresh RNAV_HOME, Go and Rust alternating, indexes compared every round)

| corpus | Go wall | Rust wall | Go/Rust | Go peak RSS | Rust peak RSS |
|---|---:|---:|---:|---:|---:|
| kubernetes (55.4 MB index) | 4.75 s | 2.14 s | **2.22×** | 691 MB | 455 MB |
| vscode (50.1 MB index) | 4.85 s | 2.24 s | **2.17×** | 613 MB | 431 MB |

Median of 5 (mins: Go 4.60/4.84 s, Rust 2.13/2.23 s). Before the integer
hasher the Rust build was 3.76 s on kubernetes (1.31×): SipHash on the
`trigram → file IDs` map was half of it.

### `files` with the Rust writer active (`rust/bench_files.py <corpus> 5`, median ms)

`rs` writes its own index in every mode; `warm+edit` rewrites one `.go` file
before the query, so the tick patches it (rails) or defers it to the tracker
(kubernetes, vscode: index ≥ 32 MiB).

| corpus, query | mode | Go | Rust | Go/Rust |
|---|---|---:|---:|---:|
| kubernetes `NewSharedInformerFactory` | cold | 4,923 | 2,348 | 2.10 |
| | warm | 439 | 286 | 1.54 |
| | warm+tick | 549 | 406 | 1.35 |
| | warm+edit | 544 | 403 | 1.35 |
| kubernetes `--regex 'func \(c \*Controller\) [A-Z]'` | warm | 668 | 349 | 1.91 |
| | warm+edit | 787 | 440 | 1.79 |
| vscode `IInstantiationService` | cold | 5,202 | 2,432 | 2.14 |
| | warm | 366 | 241 | 1.52 |
| | warm+edit | 436 | 299 | 1.46 |
| vscode `--regex 'registerAction2\(class \w+'` | warm | 698 | 323 | 2.16 |
| | warm+edit | 779 | 382 | 2.04 |
| rails `has_many` | cold | 783 | 378 | 2.07 |
| | warm | 54 | 37 | 1.47 |
| | warm+edit (patch) | 452 | 363 | 1.24 |

A large patch is no faster than Go's: 301 changed files on kubernetes took
2.7 s on both (it reloads and rewrites the whole 55 MB index twice over, as
Go does).

## Crates added

None. `rnav` gained a path dependency on the workspace's own `parsers` crate;
`parsers`' optional memchr became a default feature, and memchr was already
in `rnav`'s graph through regex.

## Known issues and what is left

- **Paths that are not UTF-8.** This port keeps paths as `String`; Go keeps
  their bytes. When the walk, the tick's directory scan, the index's file
  table or the dirty tracker meets one, the Rust writer hands that write to
  `rnav-go __ensure-index` (before writing anything) rather than store a lossy
  path. Correct, but such a repo pays the Go process on every write. Fixing it
  means bytes paths through `walk.rs` and `files.rs`.
- **`files` annotations still come from the Go sidecar** (`oracle.rs`,
  `RNAV_RS_ORACLE`): the parsers now run in the binary, but wiring them into
  `files`'s `[Symbol]` and loop tags is step 2's.
- **Corrupt indexes:** where Go's `Unmarshal` would panic on a scribbled header
  (a `symbolOff` past the file with no symbols), Rust treats the index as
  absent and rebuilds. Go never writes such a file.
- **The test hooks** `RNAV_RS_TEST_PANIC` and native `__ensure-index` (exit 3)
  are hidden, as `RNAV_FROM_RS` is in Go.
- **Patches of large indexes** are at parity with Go, not faster (above).
- Native code (the writer included) is still Unix-only.
