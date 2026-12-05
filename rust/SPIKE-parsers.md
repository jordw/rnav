# Rust spike B: Go, Python and TypeScript parsers

Agent: rw sub-agent of rnav-misty-horse-mlv9b3, 2026-12-05. Host: shared 2-vCPU
arm64 VM (Linux 6.18), Go 1.24.4, Rust 1.100.1. The VM clock was checked
against go.dev and github.com response headers (agreed to the second).

## Result in one paragraph

`parse_go.go`, `parse_python.go` and `parse_ts.go` and the lexkit primitives
they use are ported to std-only Rust (`rust/crates/parsers`, 3,229 lines incl.
the dump bin). The differential oracle (Go `cmd/symdump` vs Rust `symdump`,
byte-compared JSON lines: every `SymbolInfo` field `ParseBytes` sets plus the
raw parsers' imports) shows **zero diffs on 273,285 file inputs (2.92M symbols; final sweep 17:34:26)**: rnav, kubernetes,
django, cpython, vscode, every string literal of the ondemand/lexkit tests
(incl. the FuzzParsers seeds) with mutants, ~26k mutants of real files from
the three corpora, and a targeted set. Every input goes to the parser for its
extension; the synthetic ones go to all four (`.go`, `.py`, `.ts`, `.tsx`).
Each parser compiled to zero diffs on its first run. The only divergence found
came from a deep-nesting probe I wrote, not from the corpora: Rust's fixed
8 MiB main stack against Go's growable one. **Throughput: Rust is 1.15 to 1.65×
Go**, a median of about 1.25× for Go source, 1.5× for Python and 1.3× for TS.
That is short of the ~2× target.

## Timeline (UTC, from `date -u` in the session)

| phase | start | end | wall | output |
|---|---|---|---|---|
| read brief, MEMO, parsers, lexkit; install Rust; find Go missing, install Go 1.24.4 | 17:14:24 | 17:16:48 | 2.4 min | |
| oracle: `cmd/symdump` (Go) | (in the above) | 17:16:48 | | 160 Go lines |
| **Go parser**: lexkit, types/adapters, go.rs, Rust symdump, diff.sh | 17:16:48 | 17:19:05 | **2.3 min** | first run 0 diffs (rnav 255 files, k8s 18,374) |
| fixture corpus tool + run | 17:19:05 | 17:19:39 | 0.6 min | 31,605 inputs, 0 diffs |
| **Python parser** | 17:19:39 | 17:20:27 | **0.8 min** | first run 0 diffs (fixtures, rnav, django, cpython) |
| **TS parser** | 17:20:27 | 17:23:28 | **3.0 min** | first run 0 diffs (63,210 fixtures, rnav, vscode 16,942) |
| TS tail: prove the harness can fail, deep-nesting probe (1 diff class), coverage, targeted inputs | 17:23:28 | 17:26:53 | 3.4 min | |
| real-file mutant corpora | 17:26:53 | 17:27:44 | 0.9 min | 105,772 inputs, 0 diffs |
| benchmarks, memchr experiment, clock check | 17:27:44 | 17:31:03 | 3.3 min | |
| final sweep (all corpora, final build), log, report | 17:31:03 | ~17:37 | | 273,285 inputs, 0 diffs |

Port time for all three parsers, oracle tail included: 17:16:48 to 17:26:53, about
**10 minutes**. The whole spike took under 30 minutes of a 4-hour box. These
are agent wall-clock times, generation included. A human porting the same code
would take roughly 100 times as long. The times are dominated by how quickly
the model emits code, so treat them as an order of magnitude.

## Lines

Code lines exclude blank and `//` comment lines; the second figure is all lines.

| Go (replaced) | code / all | Rust | code / all |
|---|---:|---|---:|
| parse_go.go | 440 / 521 | go.rs | 484 / 514 |
| parse_python.go | 428 / 515 | python.rs | 406 / 427 |
| parse_ts.go | 1,494 / 1,835 | ts.rs | 1,509 / 1,576 |
| lexkit (used parts of 600 lines; CFamilyStrings, ScanIdent, ScanInterpolatedString, SkipSpacesAndNewlines and StartsWith' callers not ported) | ~330 / ~450 | lexkit.rs | 355 / 374 |
| handwritten_adapt.go + langs.go `Parse`/`safeParse` (ported parts) | ~110 / ~150 | types.rs | 126 / 147 |
| oracle `cmd/symdump`, `cmd/fixturecorpus` (new, Go, test tooling) | 293 / 325 | bin/symdump.rs | 169 / 180 |

About 3,470 lines of Go were replaced by 3,049 lines of Rust (library and
bin). Rate: **~3,000 Rust lines in ~10 agent-minutes, about 18k lines/hour**,
tail included. Per parser: Go about 1,150 lines (with the shared lexkit,
types and bin) in 2.3 minutes. Python 427 lines in 0.8 minutes. TS 1,576
lines in 3.0 minutes, plus 3.4 minutes of tail.

## Oracle

- `internal/codeindex/ondemand/cmd/symdump` (Go) and
  `rust/crates/parsers/src/bin/symdump.rs` read paths on stdin and print one
  line per file: `{"f":path,"s":[[type,name,startLine,endLine,startByte,endByte,parentIndex,receiver],…],"i":[imports]}`.
  The Go tool asserts that `Body`, `IndexID` and `File` are untouched, so
  nothing the parser emits is left out. Strings are escaped byte by byte, so
  names that are not UTF-8 compare exactly. A panic in the raw import parse
  shows up as `"panic":true`. There were none on either side.
- `rust/crates/parsers/diff.sh <go|py|ts|all> <dir>…` builds both tools, dumps
  both, compares the files line by line, and counts the files that differ.
- `cmd/fixturecorpus` writes every string literal in the given `_test.go`
  files (1,505 from the ondemand and lexkit tests) as `.go/.py/.ts/.tsx`
  inputs, plus deterministic mutants of each: truncation, delimiter byte
  flips, splices and insertions. With `-from <list>` it mutates real files
  instead.
- `testdata/targeted/`: 15 small inputs written from the Go coverage report
  (the invalid Go ones are stored as `*.go.in` so `gofmt -l .` in Go's CI
  skips them; `scripts/rs-ci-diff` copies them back to `.go` before diffing)
  (see the tail section).
- Go code changes: only the two new `cmd/` tools. No behaviour changes.

## Diff classes found

1. **Recursion depth (stack overflow).** The TS parser recurses as deep as its
   input nests: template `${` goes through skipExpr, skipTemplate and skipExpr
   again, and JSX attributes and patterns recurse too. Go's goroutine stack
   grows to 1 GiB. Rust's main thread has 8 MiB, and running out aborts the
   whole process: `catch_unwind` can't catch it. My probe `` const a = `${ ``
   repeated 200,000 times made Go return a symbol while Rust aborted, taking
   the other files of the run down with it. Found at 17:24, fixed by 17:25:
   symdump now runs on a thread with a 1 GiB stack, which is reserved, not
   committed. This is a design point for any real port. Rust frames are a
   different size from Go's, so the depth at which each side dies still
   differs, and both die fatally. A port should either run parsers on
   big-stack threads or turn the recursion into explicit stacks. None of the
   real corpora came close.
2. Nothing else. Every parser produced byte-identical output from its first
   compile.

### How much "zero diffs" is worth: coverage and mutants

- The harness can fail: a one-token mutation (`get` dropped from the class
  modifiers) produced 2,300 differing files.
- Two mutations survived every real corpus and the 63k fixture inputs:
  `x++` at the end of a declaration line no longer ending the list, and the
  pattern depth limit lowered from 64 to 2. Exact port bugs in such rarely hit
  branches would have passed the same way.
- Go statement coverage of the parsers under the whole corpus (`go build
  -cover`): parse_go.go 97.1%, parse_python.go 98.9%, parse_ts.go 98.6%.
  I wrote `testdata/targeted/` from the list of uncovered blocks. It kills
  both surviving mutants and brings coverage to **parse_ts.go 100%,
  parse_go.go 100%, parse_python.go 98.9%**. The three Python blocks left are
  defensive guards I believe are unreachable: `scanPyString` is only called on
  a quote, and the two `endLine < StartLine` clamps would need Line to
  disagree with the newline count, which no path does.
- Statement coverage is not path coverage. The claim is "identical on every
  input tried, with every statement exercised", not "proved equal".

## Benchmarks

Both tools load all files into memory, then parse each language's files
through the same entry point (`Parse`: parser plus adapter, with
panic recovery on both sides) 7 times in-process and report the median.
I ran 3 rounds, alternating Go and Rust. Rust is a release build with LTO and
codegen-units=1. The host is shared and noisy.

| corpus | bytes | Go MB/s (3 rounds) | Rust MB/s (3 rounds) | Rust/Go |
|---|---:|---|---|---:|
| Go: kubernetes, 18,374 files | 199 MB | 193.1 / 197.3 / 198.4 | 245.3 / 220.8 / 246.1 | 1.12–1.27 |
| Python: django + cpython, 5,328 files | 64 MB | 196.0 / 184.0 / 205.8 | 318.6 / 290.3 / 278.1 | 1.35–1.73 |
| TS/JS: vscode, 16,942 files | 257 MB | 191.2 / 172.5 / 190.6 | 246.9 / 246.0 / 246.4 | 1.29–1.43 |

Both sides found the same symbol counts in every run (367,772 / 156,490 /
231,638). The `simd` feature (the `memchr` crate for lexkit's
IndexByte/Index/newline counting, matching Go's assembly) measured
244 / 324 / 254 MB/s: no gain beyond noise, with identical output. Time goes to
the byte-at-a-time state machines, not to memchr-style scans. The Rust is a
literal port; I tuned nothing: no unchecked indexing, no borrowed names, the
Go control flow kept as is. Per MEMO.md §1.1, parsing is about 10% of
cold-index CPU, so this speedup is worth about 2–5% end to end.

## Crates

- Default build: **none** (std only).
- Optional `simd` feature: `memchr` 2.x, for SIMD byte search. It measured no
  gain and can be dropped.

## Estimate for the rest of rnav

- **The other 13 parsers** (~8.5k Go lines: C/C++, C#, Java, Kotlin, Swift,
  PHP, Scala, Lua, Zig, Rust, Ruby (+DSL), YAML, ERB) have the same shape:
  lexkit state machines. At the measured rate that is under an hour of agent
  time, plus the same coverage and targeted-input tail for each, perhaps 2–3
  hours in total. Some use lexkit functions not yet ported
  (`ScanInterpolatedString` for Ruby, `CFamilyStrings`).
- **Everything else** (~24k Go code lines: index, store and persistence,
  walk/gitignore (already spiked), search, refs, the edit and rename engine,
  CLI and output formatting, git subprocesses): the parsers were the easiest
  possible case. They are pure functions over bytes with one stdlib semantic
  (`strings.TrimSpace` with Unicode spaces), deterministic, and easy to
  oracle. The rest depends on Go stdlib behaviour that must be matched byte
  for byte: `sort.Slice` instability, map iteration order wherever it leaks
  into output, `fmt` `%v`/`%q`, `encoding/json` escaping (`<>&` become
  `<` and similar), `filepath.Match`, RE2 `regexp` against the `regex`
  crate, `strconv` float formatting, error message text, and file
  locking/concurrency. It also needs a CLI-level oracle (run both binaries on
  the same repos and commands and diff the outputs), which is more work to
  build than symdump was. My guess is a 3–10× lower rate with a much longer
  tail: roughly 1–2 agent-days to a first full port, and an unknown tail of
  CLI-output diffs that dominates. This spike measured only the easy end.

## Not done / caveats

- No `perf` profile of the Rust side, and no attempt to tune it.
- The Rust library has no `cargo test`; `diff.sh` is the test and needs Go.
- Corpora were shallow clones in /tmp/spikeB, deleted at the end.

# Step 1a: C/C++, Zig and Rust parsers

Agent: rw sub-agent, 2026-12-05, same VM class (shared 2-vCPU arm64), Go 1.24.4.
Clock: `date -u` in the session. Start 19:27:13, all three parsers written
and wired, first fixtures run at zero diffs 19:31:52 (about **4.5 minutes for
all three**, reading included; per-parser stamps were not taken). Real corpora
19:32:29, mutants 19:40, coverage, targeted inputs and seeded bugs to 19:52,
benchmarks 19:54, final sweep 20:01. About 35 minutes end to end.

Shared pieces (each a few additive lines): `Lang::{Cpp,Zig,Rust}` in
`types.rs` with Go's extensions (`.c .h .cc .cpp .cxx .hpp .hxx .hh`, `.zig`,
`.rs`), the three modules in `lib.rs`, imports in both symdumps (`[path,line]`,
`pathLine` on the Go side), `cpp|zig|rs` in `diff.sh` (and in `all`), and
`.cpp .zig .rs` appended to `fixturecorpus`'s extensions, so `rs-ci-diff` now
diffs them on the fixtures (115,906 inputs in CI), the targeted inputs and this
repo's `rust/`. No lexkit change: Zig's `ScopeStack.Any` is an iterator over
`entries`. All three parsers are iterative (no recursion that grows with the
input), so the deep-nesting stack issue does not apply.

Every corpus run diffed each language's files only. The mutant corpora
(`fixturecorpus -from`, 12 mutants of ~1,800 sampled real files per language)
are written in all 7 extensions, and each language's parser read all three
mutant sets, so C++ source also went through the Rust and Zig parsers as
adversarial input.

## C/C++ (`parse_cpp.go` → `cpp.rs`)

- Lines (code/all): Go 908/1,033, Rust 893/925.
- **Zero diffs** on 93,140 inputs: git (990 files), redis (856), abseil-cpp
  (884), fmt (75), llvm-project `llvm/lib` + `llvm/include/llvm/ADT` (4,376),
  zig's `src/` C, the fixtures and mutants. First compile was already at zero.
- Coverage of parse_cpp.go: 95.4% from the corpora, **98.9%** with the
  targeted inputs (`cpp_crlf.cpp`: `\`+CRLF macro continuation;
  `cpp_final.cpp`: a class named `final`; `cpp_enumattr.cpp`: `[[attr]]` in
  enum bodies). Unreachable: the five `kind == cppFunction` returns in
  `handleIdent` (function bodies are skipped in `handleOpenBrace` and never
  pushed, so `currentKind()` is never `cppFunction`) and the `'\n'` case of
  `tryParseDeclaration` (it runs right after `skipWSAndComments`).
- Go bug, matched and pinned by `cpp_enuminit.cpp`: an enum whose last
  enumerator has an initializer and no trailing comma (`enum E { A = 1 };`)
  returns from `parseEnumBody` without consuming the `}`. The main loop then
  pops the *enclosing* scope: in `namespace n { enum E { A = 1 }; int x; }`
  the namespace ends on the enum's line and `x` gets parent -1.
- Seeded bugs: `class` reported as `struct` → 467 differing fixture files.
  Dropping `final` from the declarator skip list survived the fixtures, was
  killed by the real corpora (237 files).

## Zig (`parse_zig.go` → `zig.rs`)

- Lines: Go 506/593, Rust 464/491.
- **Zero diffs** on 87,801 inputs: ziglang/zig `lib/std` + `src` (723 files),
  tigerbeetle + ghostty (1,128), the fixtures and mutants.
- Coverage of parse_zig.go: 97.4%, **98.1%** with `zig_structparen.zig`
  (`struct (…) {`). Unreachable: `currentKind` (never called), the `'\n'`
  case in `parseFn`'s loop (after `skipWSAndComments`), and `skipBraceBlock`'s
  guard (its only caller checks for `{`). Go quirk kept: `memberStart` and
  `isPub` are written and never read (kept as `#[allow(dead_code)]` fields).
- Seeded bugs: `error` mapped to `enum` → 10 fixture files. Letting
  `error (…) {` skip the parens survived the fixtures and was killed by one
  file of the full set.

## Rust (`parse_rust.go` → `rust.rs`)

- Lines: Go 667/752, Rust 658/689.
- **Zero diffs** on 91,169 inputs: rust-lang/rust `library/` + `compiler/`
  (4,360 files), tokio (816), rnav's own `rust/`, the fixtures and mutants.
- Coverage of parse_rust.go: 99.0%, **100%** with `rs_macro_bracket.rs`
  (`macro_rules! m [ … ];`).
- Equivalent mutant, so a Go no-op rather than a bug: `isCfgMacro` +
  `tryCfgMacroBrace` leave the parser exactly where the main loop would (it
  skips `!` and opens a plain block for `{`), so changing the `cfg_` length
  test survives everything and cannot be observed. Quirk kept: `b` followed
  by `r` starts a raw-string scan, so identifiers such as `break` lose their
  first two bytes to it (harmless: the rest is not a keyword the parser
  reacts to).
- Seeded bug: impl start line +1 → 53 fixture files.

## Benchmarks

`symdump -bench 7` on each side (median of 7 in-process `Parse` passes over
files preloaded in memory), 3 rounds, alternating Go and Rust; release build
with LTO. Symbol counts agreed in every run.

| corpus | files | bytes | Go MB/s | Rust MB/s | Rust/Go |
|---|---:|---:|---|---|---:|
| C/C++: llvm-project (sparse) | 4,376 | 115.0 MB | 199.2 / 199.9 / 199.2 | 224.0 / 224.0 / 223.5 | 1.12 |
| Zig: zig + tigerbeetle + ghostty | 1,851 | 62.0 MB | 233.9 / 236.2 / 227.7 | 288.6 / 288.4 / 287.1 | 1.23 |
| Rust: rust-lang/rust (sparse) | 4,360 | 78.2 MB | 204.1 / 203.5 / 203.8 | 245.4 / 244.9 / 244.2 | 1.20 |

As with the first three parsers, a literal port with no tuning: 1.1 to 1.25×.

## Merge notes for the other step-1 agents

The shared-file edits are the lines named above. Expect textual conflicts
only where two agents append at the same spot (the `Lang` enum and its
matches, symdump's `lang()`/`imports` switches, `diff.sh`'s `all` regex,
`fixturecorpus`'s `exts = append(…)` line). Keep both sides. If another agent
also adds a `pathLine` helper to the Go symdump, keep one.
