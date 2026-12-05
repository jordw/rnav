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

## Step 1c: C#, Swift and PHP

Agent: rw sub-agent (step 1c of 5 parallel parser agents), 2026-12-05, same
kind of host (shared 2-vCPU arm64 VM), Go 1.24.4, Rust 1.100.1. Times are the
VM clock (`date -u`).

### Timeline

| phase | start | end | wall |
|---|---|---|---|
| read README, this file, the three Go parsers, lexkit, harness | 19:27 | 19:28 | ~1 min |
| port all three, wire dispatch, symdump (Go + Rust), diff.sh, fixturecorpus | 19:28 | 19:31:30 | ~3.5 min |
| fixture corpus diff (first compile) | 19:31:34 | 19:31:39 | 0 diffs |
| clone corpora, real-repo diff | 19:31:50 | 19:32:49 | 0 diffs |
| seeded bugs, coverage, targeted inputs, seeds again | 19:32:49 | 19:36:30 | ~4 min |
| fmt/clippy/test, final sweep, `scripts/rs-ci-diff` | 19:36:30 | 19:38:30 | 2 min |
| benchmarks (and the C# slowdown hunt), this log | 19:38:30 | ~19:45 | |

Per language: the three ports were written in one pass; at the measured
rate that is about 1.2 minutes each (C# a little longer, Swift and PHP a
little shorter). Each one compiled and gave zero diffs on its first run.

### Lines (code lines excl. blank and `//` lines / all lines)

| Go | code / all | Rust | code / all |
|---|---:|---|---:|
| parse_csharp.go | 664 / 784 | csharp.rs | 674 / 713 |
| parse_swift.go | 533 / 643 | swift.rs | 520 / 548 |
| parse_php.go | 518 / 625 | php.rs | 497 / 523 |

No lexkit change was needed. `ScopeStack.Any` is not ported; each parser
checks `stack.entries.iter().any(..)` itself. Shared-file edits are
additive: 3 `Lang` variants and extensions in `types.rs`, 3 `pub mod` lines,
3 import arms and bench keys in both symdumps (plus a `pathLine` helper),
3 cases in `diff.sh` (`cs`, `swift`, `php`, and the `all` regex), 1 line in
`fixturecorpus` (`.cs .swift .php` added to the written extensions). The CI
parser diff (`scripts/rs-ci-diff` step 3) needed no change: it runs
`diff.sh all` over the fixtures and `testdata/targeted/`, so it now covers
the three languages (115,917 fixture inputs, was ~66k).

### Zero diffs, on what

Final sweep (19:37, final build), per language: the fixture corpus (1,505
literals of the ondemand and lexkit tests plus 10 mutants each = 16,555
inputs), the targeted inputs and the real repos.

| lang | real repos (shallow, deleted after) | files compared | symbols (Go) | diffs |
|---|---|---:|---:|---:|
| C# | dotnet/runtime `src/libraries` (21,036), dotnet/roslyn `src/Compilers`+`src/Workspaces` (5,465) | 43,060 | 652k (real) | 0 |
| Swift | swiftlang/swift `stdlib`+`test/Interpreter`, Alamofire, swift-nio, swift-syntax, vapor (2,845) | 19,407 | 79k (real) | 0 |
| PHP | laravel/framework (3,212), symfony/symfony (13,278) | 33,050 | 182k (real) | 0 |

No panics on either side. The SIMD build (`--features simd`) also gave
byte-identical output on the same sets.

### Diff classes found

None. No diff of any kind turned up, before or after the targeted inputs.

### Can the harness fail? Seeded bugs

A coarse seed (PHP: `trait` dropped from the type keywords) gave 485
differing files. Three subtle seeds survived **every** fixture and every real
repo (~95k inputs):

- C#: `fixed` dropped from `handleIdent`'s modifier list;
- Swift: `<` dropped from the depth openers in `parsePropertyName`;
- PHP: the `\r` terminator after a heredoc label dropped.

The targeted inputs catch each one (`cs_enum.cs`, `swift_props.swift`,
`php_heredoc_cr.php`, one differing file each). A fourth seed (Swift:
`isolated` dropped from the modifier list) is an **equivalent mutant**: the
Swift parser writes `memberStart` but never reads it, so its modifier list
cannot change any output.

### Coverage (Go statements, `go build -cover` symdump over the corpus)

| file | corpora + fixtures | + targeted (19 files) |
|---|---:|---:|
| parse_csharp.go | 95.8% | **97.5%** (393/403) |
| parse_swift.go | 86.9% | **97.5%** (306/314) |
| parse_php.go | 98.1% | **100%** (314/314) |

What the targeted inputs reach: C# `using global::`/`static`, enum members
with `}` inside parens, `event` with no type or name, `event` at EOF; Swift
tuple and comma `var` declarations, generic/paren depth in property types,
`}` right after a property name, `case` at EOF, `case (`; PHP nowdoc and
`"LABEL"` heredocs, a `\r` after the label, unterminated heredocs (label
longer than the rest, no final newline), `<<< 5`, `#` and `/* */` comments
inside declarations.

Unreachable blocks (all checked by reading the Go):

- C# `csStringScanner` `$"""` raw-interpolated case: the `$"` case above it
  always wins.
- C# `parseRecordPositionalParams` early return: only called on `(`.
- C# `//` and `/*` cases in `parseRecordPositionalParams`: `csStringScanner`
  consumes comments first.
- C# `tryParseMember` `{` with empty `lastName`: `lastName` starts as the
  first word and is only ever set to a scanned identifier.
- C# `tryParseMember` attribute `[` case: shadowed by the earlier
  `c == '[' || c == ']'` case.
- C# `tryParseMember` and Swift `skipToFuncBodyOrEnd` `\n` cases:
  `skipWSAndComments` runs first and eats every newline.

### Go bugs matched (not fixed; Go stays the oracle)

1. **Swift: protocol requirements after the first are lost.** The `\n`
   case in `skipToFuncBodyOrEnd` that should end a bodyless `func a()` is
   unreachable, because newlines are skipped first. So the scan runs on
   through `func b()` (to the protocol's `}` or the next `{`/`;`), and `b`
   is never recorded. In `protocol P { func a()\n func b()\n var c: Int { get } }`
   only `P` and `a` come out, and `a` takes `c`'s `{ get }` as its body
   (`swift_enum.swift` has the plain case).
2. **Swift: `memberStart` is dead state.** It is written everywhere and read
   nowhere. The modifier list in `handleIdent` therefore has no effect.
3. **C#: `tryParseMember`'s attribute case is dead.** `[` is caught by the
   array-bracket case first, so `[Attr(...)]` between a modifier and a
   member is scanned token by token rather than skipped. This is harmless
   in practice: the member's own name comes later and wins
   (`public [Obsolete("x")] int Foo()` still gives `Foo`).
4. **C#: `$"""` raw interpolated strings** are scanned as `$"` plus a simple
   string: the raw-string case comes after the `$"` case and never runs. A
   `$"""` string spanning lines inside a method ends the method early, and
   later members are lost.
5. **Lost line counts: loops that step `Pos++` over `\n` without counting it.**
   Every symbol after one of these in the file gets start and end lines that
   are too small:
   - **C# `parseEnumMember`**, on the newline between the last member and
     `}`. So any enum whose last member has no trailing comma shifts the
     rest of the file up one line. That is the common style, so this is the
     most visible of these bugs: `enum E {\n A,\n B\n}` followed by `class C`
     reports `B` correctly but puts `E`'s end, `C` and its methods one line
     early. Multi-line member values (`A = (1 |\n 2),`) lose a line each.
   - **PHP `parseConst`**, on multi-line values: after a 3-line
     `const B = [...]`, the next method, the class end and a later top-level
     function all come out 2 lines early.
   - **Swift `parsePropertyName`**, on a tuple pattern split across lines
     (`var (a,\n b)`): `b` and everything after it lose the line.

### Benchmark (MB/s, median of 7 in-process passes, 3 rounds alternating)

| corpus | bytes | Go | Rust (default, std only) | Rust `--features simd` |
|---|---:|---|---|---|
| C#: dotnet/runtime, 21,036 files | 279 MB | 192.5 / 203.9 / 201.5 | 105.5 / 104.5 / 108.0 | 245.4 / 257.7 / 271.9 |
| Swift: swift-syntax, 783 files | 10.6 MB | 216.8 / 221.8 / 240.8 | 286.6 / 313.2 / 312.4 | 329.2 / 313.7 |
| PHP: symfony, 13,277 files | 97 MB | 297.1 / 280.7 / 296.2 | 349.9 / 310.1 / 350.8 | 402.9 / 390.5 |

Both sides found the same symbol counts in every run. **C# without `simd` is
about 0.5× Go.** The C# sources are dominated by long `///` doc-comment
lines, and the std-only `index_byte` (`iter().position`, which does not
vectorize) loses to Go's assembly `IndexByte` there. Inlining
`cs_string_scanner` gained only ~10%. With `memchr`, C# is 1.2–1.35× Go,
Swift 1.3–1.5×, PHP 1.3–1.4×. The spike found no gain from `simd` on Go,
Python and TS; for C# it is the difference between 0.5× and 1.3×.
**Recommendation: make `simd` (memchr) the default before the parsers go
live.** That is a lexkit/Cargo change, so I left it to whoever owns the
shared crate.
