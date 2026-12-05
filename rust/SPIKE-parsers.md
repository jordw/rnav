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

## Step 1d: Ruby (+ DSL) and ERB

Agent: rw sub-agent, 2026-12-05, same VM type. Times are the VM clock
(`date -u`, file birth times).

| phase | UTC | output |
|---|---|---|
| read README, this file, the three Go files, lexkit | ~19:24–19:27 | |
| port ruby.rs + erb.rs, wire dispatch, both symdumps, diff.sh, fixturecorpus exts | 19:27–19:31 | compiled first time |
| fixtures + mutants | 19:31:54 | 33,110 inputs, **0 diffs on the first run** |
| rails, discourse, rubocop, forem; real-file mutants | 19:32–19:33 | 0 diffs |
| coverage, 3 targeted inputs, seeded bugs | 19:33–19:34 | |
| fmt/clippy, final sweep, bench, `rs-ci-diff` | 19:34–19:37 | all clean |

About **7 minutes** from first line to first zero-diff sweep, 13 minutes all in.

### Lines

| Go | code / all | Rust | code / all |
|---|---:|---|---:|
| parse_ruby.go + parse_ruby_dsl.go | 920 / 1,074 | ruby.rs | 1,008 / 1,055 |
| parse_erb.go | 230 / 275 | erb.rs | 246 / 266 |

rustfmt at 120 columns spreads struct literals over lines, so ruby.rs is
longer than the Go. Shared-file edits are additive: `Lang::Ruby`/`Lang::ERB`
and their two adapters in types.rs (`module` becomes `class`, as in
`rubyToSymbolInfo`; ERB gets parent -1, as in `lineSpanSymbol`), two `mod`
lines, a `rb` case in diff.sh (also in `all`), one `exts = append(...)` line in
cmd/fixturecorpus, and the Ruby imports (`[kind,path,line]`) in both symdumps.
lexkit is untouched: Ruby needs `ScanInterpolatedString`, which another agent
may port too, so ruby.rs carries a local copy fixed to `#{` and
`rbSkipInterp`. When lexkit gets the shared one, ruby.rs can switch to it.
ERB reuses `go::trim_space` (Go's Unicode `strings.TrimSpace`).

### Diffs

No diff class found. Each parser gave byte-identical output on its first
compile, on every corpus:

| corpus | files (.rb + .erb) | diffs |
|---|---:|---:|
| fixture literals of all ondemand/lexkit tests + 10 mutants each, as .rb and .erb | 33,110 | 0 |
| rails/rails (515 .erb) | 4,017 | 0 |
| discourse/discourse (140 .erb) | 13,425 | 0 |
| rubocop/rubocop | 1,802 | 0 |
| forem/forem (895 .erb) | 5,216 | 0 |
| 1,529 real files sampled from those 4, plus 20 mutants each, as .rb and .erb | 64,218 | 0 |
| targeted | 3 | 0 |
| final sweep of all of the above on the final build (19:35) | 121,791 | 0 |

The harness can fail. Two seeded bugs, run separately: `def` dropped from
`rbStatementTokens`' block openers, and ERB's `#2` suffix starting at 3. They
gave 25 differing files on rails (20 of them .erb) and 164 on the mutants.

Go bugs: none surfaced as diffs, and none needed matching beyond quirks kept
as they are. Examples: `class Foo::` emits a class with an empty name;
`parseValueClassMembers` can step `Pos` past `len(Src)` on a trailing
backslash inside a string (harmless there; `targeted/structeof.rb` covers
it); ERB `<%= render … %>` inside a string or `%>` in Ruby strings end tags
early, as documented.

Deep nesting: `rbSkipInterp` and `ScanInterpolatedString` recurse once per
nested `"#{"`. That is the TS template issue again. symdump's 1 GiB thread
covers it; a real port must do the same or use an explicit stack.

### Coverage

Go statement coverage (`go build -cover -coverpkg=<ondemand>,<cmd/symdump>`,
where the main package has to be in `-coverpkg` or no counters are written)
under all the corpora: **99.0%**. Seven blocks were uncovered.
`testdata/targeted/{valueclass.rb,structeof.rb,contentfor.erb}` cover six of
them, bringing coverage to **99.9%**: `Struct.new(: …)`, an escaped quote in
`Struct.new("…")`, quoted `attr_reader` names, `has :"="` (an empty name
reaching `validRubyIdent`), a bare `define_method`, and `content_for "name"`.
The one block left, parse_ruby.go:382 (`parseValueClassMembers`' `=` check),
is unreachable: its only caller has already checked that `=` follows after
spaces and tabs.

### Benchmark

rails + discourse + forem, all files loaded, `Parse` 7 times per round,
median, 3 rounds, Go and Rust alternating:

| lang | files | bytes | Go MB/s | Rust MB/s | Rust/Go |
|---|---:|---:|---|---|---:|
| Ruby | 21,108 | 90 MB | 157.3 / 166.9 / 159.7 | 179.1 / 186.1 / 176.9 | 1.10–1.14 |
| ERB | 1,550 | 4 MB | 247.1 / 279.5 / 263.3 | 264.6 / 328.6 / 315.9 | 1.07–1.20 |

Both sides found the same symbol counts (161,634 / 2,080). As before, the
port is literal and untuned. ERB's `strings.Index` is a naive `windows()`
search in Rust, against Go's assembly.

`scripts/rs-ci-diff` now diffs .rb and .erb as well: the fixture corpus
writes them, and `diff.sh all` picks them up. 99,348 parser inputs, 0 diffs,
all checks passed, in about 1 minute. Corpora were shallow clones in
/tmp/rbcorp, deleted at the end.
## Step 1b: Java, Kotlin and Scala

Agent: rw sub-agent of rnav-misty-horse-mlv9b3, 2026-12-05, same kind of
shared 2-vCPU arm64 VM, Go 1.24.4, Rust 1.100.1. VM clock (`date -u`).

### Shared to the three

- Timeline: brief and Go sources read 19:27:20 to 19:27:55; the three ports
  written in one pass, Java, Kotlin, Scala, and first compiled at about 19:31
  (**~3.5 min for all three**; one missing lifetime and one clippy
  `collapsible_match` were the only fixes); fixtures 0 diffs at 19:31:37;
  real repos and their mutants 0 diffs by 19:34; coverage, targeted inputs and
  seeded bugs by 19:38; CI script, benchmarks and gates by 19:41.
- Wiring: `Lang::{Java,Kotlin,Scala}` routed as langs.go does (`.java`,
  `.kt`/`.kts`, `.scala`/`.sc`); Go `cmd/symdump` and Rust `symdump` dump
  their `[path,line]` imports; `diff.sh java|kotlin|scala`, and `all` takes
  them too. lexkit is unchanged: Kotlin's `ScanInterpolatedString` call
  (fixed `"`, `${`, and a `SkipBalanced` callback) is a local
  `scan_kotlin_string` in kotlin.rs, so no shared-file conflict;
  `ScopeStack.Any` is `entries.iter().any`.
- Corpora (shallow clones in /tmp, deleted at the end): spring-framework,
  guava, pekko, scala/scala, ktor, JetBrains/kotlin sparse
  (`compiler/frontend`, `compiler/fir/tree`, `core/compiler.common`,
  `libraries/stdlib/src`). Fixtures: the 16,555 `cmd/fixturecorpus` inputs
  (every ondemand/lexkit test literal plus 10 mutants each) as each extension.
  Real-file mutants: `fixturecorpus -from <list> -sample 400 -mutants 20`
  per language.
- CI: `scripts/rs-ci-diff` hard-links each fixture to `.java`, `.kt` and
  `.scala`, so its parser step now diffs 115,906 inputs (was ~66k); the 6 new
  targeted inputs are picked up by the existing copy loop.
- Coverage: Go `go build -cover` symdump run over every input below
  (note: with `-coverpkg=./internal/codeindex/ondemand` this Go wrote no
  counter files at all; plain `-cover` works).
- Harness can fail: 6 seeded one-token bugs in the Rust; 3 were caught by the
  corpora (1,679 / 131 / 83 differing files), 3 survived every corpus and are
  now each caught by a targeted input (below).
- Diff classes found: **none**. Every input was byte-identical from the first
  compile. No Go bug needed matching for output; see the per-language notes
  for dead code and quirks kept.
- `panic = "abort"` is set in the workspace release profile, which
  `diff.sh` builds with, so `parse_lang`'s `catch_unwind` (safeParse) cannot
  catch anything there: a Rust parser panic would abort symdump rather than
  degrade to no symbols. None happened on any input here. Worth settling
  before the parsers go into `crates/rnav`.

### Java

- Rust `java.rs`: 543 code / 571 lines (Go parse_java.go 517 / 621).
- Zero diffs: fixtures 16,555; real 13,886 files (spring-framework, guava,
  pekko, scala, kotlin, ktor); 8,568 real-file mutants; targeted.
- Coverage of parse_java.go: 98.0% from corpora, **98.3%** with targeted
  (296/301). Uncovered, unreachable: the `'\n'` arms of
  `parseRecordHeader` and `tryParseMethod` (both follow
  `SkipWSAndCSlashComments`, which eats newlines); `atClassScope`'s
  `javaFunction` arm and final `return false` (function scopes are never
  pushed, and it is only called with a class scope on top).
- Targeted: `recordeof.java` (record header ending in spaces at EOF),
  `nonsealed.java` (kills the seeded "drop the `non` modifier" survivor).
- Benchmark (spring-framework, 9,298 files, 49.7 MB, 3 rounds): Go
  219 / 227 / 202 MB/s, Rust 306 / 302 / 306 MB/s, **1.35–1.51×**.

### Kotlin

- Rust `kotlin.rs`: 666 / 697 (Go 640 / 806).
- Zero diffs: fixtures 16,555; real 3,986 files (kotlin sparse, ktor,
  spring-framework's .kt); 9,324 mutants; targeted.
- Coverage of parse_kotlin.go: 98.4%, **99.0%** with targeted (383/387).
  Unreachable: `parsePrimaryCtorParams`' not-`(` guard (only called on `(`)
  and its `//` and `/*` arms (`kotlinStringScanner` consumes comments first).
- Targeted: `companionkw.kt` (keyword after `companion object` put back),
  `typealiaseof.kt` (`typealias` with no name), `ctorangle.kt` (`<` nested
  inside a default value; kills the seeded "drop the depth==1 guard"
  survivor).
- Quirks kept: `parseTopLevelProperty` steps over a newline inside brackets
  with `Pos++`, so the scanner's line count misses it (later symbols on
  lines after a multi-line top-level initializer are off by those lines).
  The seeded `Next()` "fix" changed 1,679 files.
- Benchmark (kotlin sparse + ktor, 3,590 files, 15.1 MB): Go 219 / 226 / 182,
  Rust 303 / 303 / 301 MB/s, **1.34–1.66×**.

### Scala

- Rust `scala.rs`: 368 / 391 (Go 425 / 476). Shorter because Go's
  `memberStart` is written but never read, and `currentKind` and
  `scalaObject` are unused: the port drops all three.
- Zero diffs: fixtures 16,555; real 12,318 files (scala/scala, pekko);
  8,631 mutants; targeted.
- Coverage of parse_scala.go: **98.8%** (245/248); the 3 uncovered
  statements are the dead `currentKind`.
- Targeted: `importtab.scala` (trailing tab trimmed from an import path;
  kills the seeded "trim spaces only" survivor).
- Benchmark (scala/scala, 9,465 files, 21.0 MB): Go 197 / 195 / 166,
  Rust 248 / 254 / 253 MB/s, **1.26–1.52×**.
## Step 1e: Lua (parse_lua.go → lua.rs)

Agent: rw sub-agent of rnav-misty-horse-mlv9b3, 2026-12-05, same host type
(2-vCPU arm64), Go 1.24.4, Rust 1.100.1. Lua and YAML were ported in one
session; times are VM clock (`date -u`).

| phase | start | end |
|---|---|---|
| read README, this log, both parsers, lexkit, adapters | 19:27:53 | ~19:29 |
| lua.rs + yaml.rs, dispatch, symdump (Go and Rust), diff.sh, fixturecorpus exts | ~19:29 | 19:30:38 |
| fixtures (16,555 inputs per language): 0 diffs on the first run | 19:30:38 | 19:30:42 |
| real repos, real-file mutants, CRLF/tab transforms: 0 diffs | 19:30:42 | ~19:32 |
| coverage, targeted inputs, seeded-bug checks | ~19:32 | ~19:37 |
| fmt/clippy/test, benchmark, YAML fast path, final sweep, rs-ci-diff | ~19:37 | 19:41 |

Port time for both parsers, to the first zero-diff run: about **2 minutes**.
The session took about 15 minutes in all, tail included.

- **Lines.** parse_lua.go has 363 code lines (447 in all). lua.rs has 323
  (349). The Go has three copies of the same token loop (`run`,
  `skipFunctionBody`, and part of `luaStringScanner`). The Rust shares one
  `step()` between `run` and `skipFunctionBody`, and the control flow stays
  the same. lexkit gained nothing: `ScopeStack.Any` is inlined as an
  iterator over `entries`.
- **Zero diffs** (final sweep, 19:39:46) on 44,002 `.lua` inputs:
  - neovim, kong and awesome (3,058 files, shallow clones);
  - 16,555 fixtures (every test literal plus mutants);
  - 21,329 mutants of 3,047 real files;
  - a CRLF copy of every real file;
  - the targeted inputs.

  That is 76,152 symbols and 68,557 imports. The imports come from the raw
  parser and are compared too.
- **Diff classes found:** none. The parser does not recurse, so the
  stack-depth class does not apply.
- **Coverage** (`go build -cover` symdump over the whole corpus): 100% of
  reachable blocks once the targeted inputs (`luacomments.lua`,
  `luaedge.lua`) were added. Before them it was 94.7–100% per function. Two
  blocks cannot be reached, because every caller already checks the
  condition:
  - `scanLuaLongString`'s `Peek() != '['` early return;
  - `scanStringLiteral`'s EOF return.
- **Seeded bugs.** The CI-sized corpus (fixtures plus targeted) catches:
  - `until` no longer closing a skipped body (1 file);
  - `receiver = name` dropped (33 files);
  - the newline stop in `scanStringLiteral` removed (1 file).

  One mutant survives and is equivalent: dropping `s.Pos = save` after a
  failed long bracket in `skipWSAndComments`. `scanLuaLongString` already
  rewinds to the same position.
- **Go bug, matched and logged:** `blockDepth` (if/do/repeat) is shared with
  the function stack. A file-scope function inside a top-level block (`if jit
  then function f() … end end`) has its own `end` taken by the block, so `f`
  ends at the block's `end` line. `testdata/targeted/luablockend.lua` pins
  this.

  Other kept quirks:
  - `require(` followed by a newline records no import
    (`skipWSAndComments` does not cross newlines).
  - Import paths keep their escapes raw (`m.c\'x`).
- **Benchmark** (symdump `-bench 7`, 3 alternating rounds, median per round):
  neovim+kong+awesome, 3,058 files, 29.7 MB. Go 264.6 / 263.0 / 273.9 MB/s,
  Rust 318.4 / 328.8 / 316.3 MB/s: **1.15–1.25×**. Symbol counts are
  identical (9,787).

## Step 1e: YAML (parse_yaml.go → yaml.rs)

Same session as Lua (above).

- **Lines.** parse_yaml.go has 313 code lines (382 in all). yaml.rs has 403
  (438).
  - Go strings become byte slices.
  - `strings.TrimSpace` is `go::trim_space` (Unicode-aware), behind an ASCII
    fast path like Go's own.
  - `TrimLeft(" \t")`, `IndexAny(" \t")` and `TrimRight("\r")` are
    byte-level, as they are in Go for ASCII cutsets. ASCII bytes are never
    part of a multi-byte rune, even in invalid UTF-8.
  - The `#n` counter map is a `HashMap`. Output order follows the nodes, not
    the map, so Go's map order never shows.
- **Zero diffs** (final sweep) on 67,035 `.yaml`/`.yml` inputs, 886,533
  symbols:
  - kubernetes, ansible community.general, helm/charts, plus the YAML in
    neovim, kong and awesome (their GitHub workflows among them): 12,628
    files in all;
  - 16,555 fixtures;
  - 31,535 mutants of 6,307 real files;
  - CRLF and tab-indent copies of every 4th real file;
  - the targeted inputs.
- **Odd YAML, covered by `testdata/targeted/odd.yaml`, `crlf.yml` and
  `yamledge.yaml`:**
  - anchors, aliases, `<<` merge keys and tags;
  - `%YAML` directives;
  - quoted keys with `''` and `\"` escapes;
  - flow maps and sequences, and quoted scalars, that span lines;
  - `|` and `>-` block scalars containing `key:` and `- key:` lines;
  - nested `- -` sequences;
  - named, id-labelled, anchored and unlabelled items, and duplicate names
    (`#2`);
  - multi-document streams (`---`, `...`, `--- # c`);
  - tab indents;
  - URL values with colons, `#` inside and before keys, and `? ` complex
    keys;
  - an unclosed flow collection at EOF;
  - CRLF, including `\r\r` line ends;
  - VT and NBSP between a quoted key and its colon.
- **Diff classes found:** none.
- **Coverage:** 100% of parse_yaml.go statements under the real corpora and
  fixtures, before any targeted input.
- **Seeded bugs.** Statement coverage was not enough: 3 of 6 seeded bugs
  first survived the CI-sized corpus at 100% coverage:
  - `trim_space` in place of `TrimLeft(" \t")` after a quoted key;
  - `:` dropped from yamlScanFlow's quote-start set;
  - only one trailing `\r` trimmed.

  `yamledge.yaml` was written to kill them, and the CI corpus now catches
  all 6. The other three were caught from the start:
  - the `open` check in `pop` (2 files);
  - the `''` escape step in yamlQuoteEnd (1 file);
  - the item depth bound (12 files).
- **Go behaviour kept** (not bugs, but worth knowing for `rnav set`):
  - a tab counts as one indent column, like a space;
  - a key line ending `:\r` that survives the CR trim is not a key;
  - labels unescape only `''` and `\"`.
- **Benchmark:** kubernetes, 6,764 files, 11.3 MB.
  - Straight port: Go 84.2 / 91.0 / 88.7 MB/s against Rust 83.8 / 84.3 /
    84.8 MB/s, **about 0.95×**.
  - With the ASCII TrimSpace fast path and one key clone fewer: Go 81.6 /
    83.4 against Rust 86.2 / 95.6, **about 1.05–1.15×**.
  - The rest is per-node allocation: owned keys and labels, and the
    qualified names. The parser is line-based and allocation-bound, unlike
    the byte state machines. Not tuned further.
- **Shared-file edits** (all additive):
  - `lib.rs`: 2 lines.
  - `types.rs`: 2 `Lang` variants, 2 extension arms, 2 parse arms and the
    `yaml_raw` adapter.
  - Rust symdump: Lua import arm and bench keys.
  - Go `cmd/symdump`: `lang()` cases and Lua imports.
  - Go `cmd/fixturecorpus`: `exts = append(exts, ".lua", ".yaml")`.
  - `diff.sh`: `lua`/`yaml` selectors. Its `all)` regex line was extended
    in place, which is the one spot where parallel agents' edits will touch
    the same line.

  `scripts/rs-ci-diff` needed no change: it runs `diff.sh all` on the
  fixtures and targeted dirs, so CI now diffs Lua and YAML too (99,350
  inputs, 0 diffs).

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
