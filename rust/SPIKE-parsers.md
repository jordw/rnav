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
