# Step 3: native `refs` and the comment/string classifier

`rnav refs` runs in Rust (`RNAV_RS_NATIVE=refs`) on Linux, macOS and Windows,
byte-identical to Go: stdout, stderr and exit code. It is in
`handoff::implemented()` on every OS and **not** on `handoff::NATIVE` (the
parent flips that). The classifier is a library crate that step 4's
rename/drop ballots and replace can call.

## What was built

| file | what | Go it ports |
|---|---|---|
| `crates/refs/src/classify.rs` | the comment/string classifier: 17 language tables plus the generic guess, `lang_for_base`, `classified_ranges`, `class_of` | `internal/refs/classify.go` (all of it) |
| `crates/refs/src/lib.rs` | `Occurrence`, `scan_file`, `scan_file_substring`, `classify_hits`, `name_occurrences`, `substring_occurrences`, `LineTable` | `internal/refs/refs.go`, the per-file half (scanFile, classify, lineIndex, …) |
| `crates/refs/src/bin/classifydump.rs` | the oracle's Rust side | |
| `internal/refs/cmd/classifydump` + `internal/refs/dumpexport.go` | the oracle's Go side (test tooling only: two exported hooks, no caller in rnav) | |
| `crates/refs/diff.sh` | builds both dumps, runs them on a dir set, counts differing files | |
| `crates/rnav/src/refscmd.rs` | the command: flags, cwd/root, `--in`, rebasing, `file:Symbol` check, Find (walk, content filter, read, classify; on up to 8 threads), roles, `where`, loop tags, enclosing symbols, text/ballot/JSON output, the counts lines | `internal/dispatch/refs.go` (runRefs, roler, where), `refs.Find`/`findWith`, `codeindex.ContentFilter`, `looptag.go`, `enclosingSymbol`, `isTestFile`, `plan.InScope`, `rebaseArg`, `takeScope`, `checkCmdFlags` |

Shared files, additive only: `main.rs` (`mod refscmd;`, one match arm),
`handoff.rs` (`refs` in `implemented()`), `files.rs` (`file_set` and
`FileSet` made `pub(crate)`), `rnav/Cargo.toml` (`refs` path dep),
`tests/handoff.rs` (the "unported command" example is now `changed`),
`fixturecorpus` (`-exts`, `-alpha` flags), `scripts/rs-ci-diff` (three steps),
`docs/port/README.md` (status line, two harness rows, a layout row),
`bench_readcmd.py` (`refs` in its RNAV_RS_NATIVE).

### Shared code (after merging 7e2e30e)

The first cut of this step predates happy-otter's merge, so it carried a
byte-identical copy of rw/kind-owl's `loops.rs` and its own path helpers.
After merging `7e2e30e` (ci/rust-merge: step 2b's files, step 4's edits,
verify/changed), refscmd.rs uses the shared code: `loops.rs` (the merged
one), files.rs's `getwd`, `repo_root_str`, `rebase_arg_from`, `scope_norms`,
`in_scope`, `normalize_root`, `file_set` (the walk cache's admitted files,
made `pub(crate)`) and `index::with_content_filter` (the one-map
ContentFilter). `refs` is in the single `handoff::implemented` list. Only
`take_scope` stays local (files.rs's works on byte args).

- `--in` is applied before Find reads anything (Go filters Find's hits
  afterwards: same output, less work).
- Hit files are parsed and loop-analysed up front on the worker pool
  (`Files::prefetch`), then the row loop only looks results up.
- Find classifies each file only up to its last hit
  (`classified_ranges_through`: a range starting at or before that byte is
  identical to the full scan's), checked by the oracle (occurrence dumps go
  through it).

### Shape

- The command runs on a 1 GiB-stack thread (`extract::PATCH_STACK`), the
  file scans and the parse/loop prefetch on up to 8 threads with
  `PARSE_STACK` (256 MiB; walked files are ≤ 1 MiB; `par_big`). Workers
  share one counter, so if none can start, the command thread does it all.
- Find: Go's walk order is replaced by a sort on (class, absolute OS path
  bytes, line, byte offset), which is exactly the order Go's stable sort
  gives over its walk (within one file, hits come in byte order).
- Output is buffered and written at exit. Hand-offs to Go (same argv, before
  anything is printed): an argument, the cwd or a walked path that is not
  UTF-8; a symbol of the searched name starting at line 0 (Go would index
  line -1 and panic); no big-stack thread.
- Paths: gopath.rs throughout (Join, Rel, Base, IsAbs, FromUser, ToSlash,
  EvalSymlinks, Getwd); the classifier and loop analyser take the base name
  of the slash `rel`, which equals Go's `filepath.Base` of the OS path.

## The classifier oracle

`classifydump` (both sides) reads paths on stdin and prints per file the
language and every comment/string range `[start,end,class,open]` (everything
else is code). With `-occ N` it also picks N names from the file's own
identifiers (spread evenly over first appearances), plus `""` and an absent
name, and prints `scanFile` and `scanFileSubstring` (on the name's first 3
bytes) results: line, col, byte, class, suspect and the trimmed text, bytes
escaped one by one.

| corpus | files | diffs |
|---|---:|---:|
| fixtures: every string literal of `internal/refs`, ondemand, lexkit and loops tests (incl. `classifySeeds` and both FuzzClassify seed sets), 10 mutants each, written as 33 extensions (every classifier extension incl. `.c++`, `.KKts`, plus `.txt` for the generic table) | 687,159 | 0 |
| targeted inputs (`crates/refs/testdata/targeted`, below) | 10 | 0 |
| this repo (internal, rust/crates, scripts, docs) | 1,099 | 0 |
| polyglot set (17 repos, below) | 9,018 | 0 |
| 1,341 real files from the polyglot set, 8 mutants each, as 19 extensions | 229,311 | 0 |
| kubernetes | 32,098 | 0 |
| vscode (ranges for every file; occurrences for files ≤ 64 KiB: `-occmax`, see quirk 4) | 22,334 | 0 |

Polyglot set (shallow clones, outside the repo, deleted after): go-chi/chi,
psf/requests, sindresorhus/ky, expressjs/express, google/gson, square/okhttp,
com-lihaoyi/os-lib, nvim-lua/plenary.nvim, zigtools/zls, jbogard/MediatR,
apple/swift-argument-parser, slimphp/Slim, fmtlib/fmt, DaveGamble/cJSON,
BurntSushi/ripgrep, rails/rails, nvm-sh/nvm (shell): all 16 parser
languages plus shell; 3,519 .rb, 576 .kt, 515 .erb, 347 .java, 325 .yml, …

### Coverage (Go statement coverage of the oracle run)

`go build -cover -coverpkg=./internal/refs,./internal/refs/cmd/classifydump`,
on the fixtures, this repo and the targeted inputs: **classify.go: every
block but two** (28 functions at 100 %), and both remaining blocks are
defensive guards that no path reaches:

- `add`'s `end > len(src)` clamp: every caller passes an end ≤ len (the
  scanners return at most len; `sqRust` checks `i+1+size < n` first; a
  template's `${` add ends at `j+2 ≤ n`).
- `scanUntil`'s `j > len(src)`: every caller starts at most at len (Lua
  long brackets are checked open first; raw strings start past a quote
  that exists).

refs.go: every block of the per-file half except `lineTable.text`'s
out-of-range guard (locate never returns such a line). Find/findWith are
covered by the command runs (below).

The targeted inputs (written from the uncovered list): `Rakefile`/`Gemfile`
(basename table), Python `'''…\'…'''` (escape in a triple string),
`f'a\{x}'` (backslash before a field), `f"""q{y}"""""` (extra closing
quotes), a Java text block with `\"""`, Ruby `a <<b` / `<<1` (not
heredocs), shell `<<<` and `<<-  EOF`, PHP `<<<  EOT`; and the three below.

### Seeded bugs

Eight one-token mutations of the Rust port, each run against the fixtures
corpus and targeted inputs:

| mutation | caught by the corpus | after targeted inputs |
|---|---|---|
| Ruby bare heredoc admits lowercase ids | 31 files | |
| C# `@"…"` ignores `""` | 11 files | |
| YAML value start drops `?` | 42 files | |
| word boundary on the right dropped | 50,458 files | |
| `typeof` dropped from regex-start keywords | **0** | `typeof.js`: caught |
| `.` dropped from the C++ digit-separator run | **0** | `raw.cpp` (`v.0'x'`): caught |
| C++ raw delimiter limit 16 → 15 | **0** | `raw.cpp` (17-char delimiter): caught |
| f-string field `!=` exception dropped | 0 | equivalent mutant: both branches do nothing (`!` starts no token) |

## `refs` verification (rsdiff: Go vs `RNAV_RS_NATIVE=refs`)

Lists in `harness/`:

- `refs.txt` (any corpus): no target, unknown and valueless flags, `--`,
  `-`, help forms (go to Go), empty and colon-only targets, Windows drive
  addresses, absolute and missing files, `.`/`..`/`/` file parts, short
  names that defeat the trigram filter (`x`, `_`, `ab`), `#`, `@`, non-ASCII
  names, empty `--in` parts.
- `refs-rnav.txt`: this repo, every flag and combination, `--in` forms
  (comma lists, repeated, basename, `./`, missing, absolute), `file:Symbol`
  good/bad/empty, non-file prefixes (`dir:Sym`), subdirectory cwds with
  `../` scopes and targets.
- `mkcorpus-refs.sh` + `refs-synthetic.txt`: the name `Widget` in code,
  comments and strings of every classifier language with the hard cases
  (heredocs, raw strings, f-strings, templates, regex literals, Lua long
  brackets, `=begin`, YAML quotes), Ruby DSL `declared` symbols (role
  `decl`), test and view files (`_test.go`, `test_x.py`, `.spec.ts`,
  `test/`, `spec/`, `__tests__/`, `.erb`, `.vue`), CRLF, tabs (tabwriter),
  non-UTF-8 bytes and U+2028 in a line (JSON), `<>&`, a binary file, an
  unreadable file, a symlink, an ignored file, a nested repo, a 1.2 MiB file,
  names with spaces and colons, a JS template nested 100k deep (stack). Then
  edits: appended and new files before and after the walk TTL, a deletion,
  a commit, a file name that is not UTF-8 (Rust hands off), and a root that
  cannot be listed (`chmod 300 .`: Go's `RepoFiles` error).
- `refs-kubernetes.txt`, `refs-vscode.txt`: names of those trees, with
  edits (appended defs and calls, a new file, before and after the TTL,
  restored).
- `gen_refs.py <corpus> <n> <seed>`: random commands from the corpus's own
  symbols (symdump) and raw words (so comment/string-only names too),
  round-robin over extensions, with random `file:Symbol` (good, typo,
  empty), `--in` (dir, basename, comma list, `./`, missing, `.`), flags in
  any position (also between `--in` and its value), and subdirectory cwds.

| corpus | lists | commands | identical |
|---|---|---:|---|
| this repo | refs + refs-rnav + gen_refs 400 seed 1 | 501 | all |
| refs corpus | refs + refs-synthetic | 150 | all |
| refs corpus, one shared RNAV_HOME | refs-synthetic | 93 | all |
| polyglot (17 repos as one, 8,951 files) | refs + gen_refs 500 seed 11 | 546 | all |
| kubernetes (32k files) | refs + refs-kubernetes + gen_refs 200 seed 21 | 284 | all |
| kubernetes, after merging 7e2e30e | refs-kubernetes + gen_refs 80 seed 22 | 114 | all |
| vscode (final build) | refs-vscode + gen_refs 120 seed 31 | 152 | all |
| this repo / refs corpus, after the merge | refs + refs-rnav + gen 400; refs + refs-synthetic | 503; 148 | all |
| `scripts/rs-ci-diff` (final tree, after the merge) | refs steps: 203 + 52 (shared home) on this repo, 148 on the refs corpus; classifier: 363,466 fixture inputs + 1,115 repo files | — | all; every other step passed too |

Also checked by hand: with `RNAV_GO=/nonexistent`, `refs` answers (nothing
is handed to Go); `--help` forms reach Go.

Go statement coverage of the command path, from the same lists run through
a `-cover` Go build (`internal/dispatch/refs.go`, `looptag.go`,
`internal/refs/refs.go`): every block that `refs` reaches is covered
(runRefs, roler incl. `decl`, where, the loop tagger, Find/findWith incl.
the unreadable and binary skips and the root error). Not reached by `refs`:
`definitionSites`, `FindSubstring`/`scanFileSubstring` and
`matchColumns` (rename and `files`; the substring scan is covered by the
classifier oracle), and `lineTable.text`'s guard.

## Go behaviour matched (not fixed; logged here)

1. **Interpolated strings are all string.** Code inside `"${x}"` (Kotlin),
   `"\(x)"` (Swift), `"#{x}"` (Ruby), `$"{x}"` (C#), `"{$x}"` (PHP),
   `"$(x)"` (shell) is classified string, so a use there is counted in
   "filtered … string", not listed. Only JS/TS templates and Python
   f-strings scan their fields as code. Both dumps agree on each form
   (checked on one-line files for all six).
2. **JSX prose is code.** `<p>Say "hi" to Widget</p>`: `Widget` is a code
   ref; a `"`, backtick or `//` in JSX text opens a string or comment (the
   classifier has no JSX grammar; `don't` after a name is handled).
3. **`where` looks at the absolute path.** `/test/`, `/spec/` and
   `__tests__/` anywhere in the path count, so a repo cloned under a
   directory named `test` lists every candidate as `test`, and the
   "every non-definition use … is in test code" line follows. `test/` and
   `spec/` as a prefix never match (the path is absolute).
4. **Memory is O(hits × line length).** Every occurrence carries its
   trimmed line, so a name that hits many times on one long line
   (minified JS, a 100k-deep template line) allocates hits × line bytes
   before `--in` filters anything: `refs '$'` on the refs corpus and
   `refs id` / `refs data` on the polyglot set exceed several GB; both
   sides are OOM-killed alike (the lists avoid those names). The dump
   oracle has the same cost in its occurrence half, hence `-occmax` on
   vscode (without it the Go dump reached 7 GB).
5. **`--in` filters after Find** in Go: an out-of-scope file is still read
   and classified (and counted toward 4). Rust filters first; the output is
   the same (an out-of-scope hit is never printed or counted), the memory
   and time are not (Rust can answer where Go runs out of memory: a
   difference only in that case).
6. `file:Symbol` checks the symbol only when `Join(root, file)` is a file:
   an absolute `file` outside the repo is joined onto the root, so the check
   is skipped and only the name is searched; a non-file prefix (`dir:Sym`,
   `Class:method`) silently becomes just the name.
7. The `call` test reads the line split on `\n` only: in a CRLF file the
   `\r` stays, which never matters for `(`.

## Not matched, by design

- A symbol starting at line 0 (Go panics indexing line -1): handed to Go.
  No parser emits one on any corpus here.
- Paths or arguments that are not UTF-8: handed to Go.
- On Windows a hand-off after a native start passes argv as decoded
  (lossy) UTF-8; such argv has no unpaired surrogates left by then.

## Benchmarks

Warm (`bench/bench_readcmd.py`: one shared RNAV_HOME built once, the walk
stamp touched before each run so both take the read-only freshness path),
Go and Rust interleaved, outputs compared on every run; median of 7, wall
ms, peak RSS MB. Linux arm64, **2 vCPUs** (the worker pool has 2 threads
here).

kubernetes (32k files; merged build, before the prefetch and early-stop
changes, which only help):

| command | Go | Rust | Go/Rust | Go RSS | Rust RSS |
|---|---:|---:|---:|---:|---:|
| `refs syncLoop` | 724.0 | 89.4 | 8.1 | 33 | 35 |
| `refs NewForConfigOrDie` | 822.5 | 149.2 | 5.5 | 29 | 37 |
| `refs Pod --in pkg/apis/core` | 2,639.5 | 104.9 | 25.2 | 70 | 15 |
| `refs HandlePodAdditions --json` | 919.1 | 99.8 | 9.2 | 31 | 40 |
| `refs Kubelet --in-loop --in pkg/kubelet` | 1,675.7 | 85.3 | 19.7 | 33 | 23 |
| `refs err --in pkg/kubelet` | 4,788.2 | 331.1 | 14.5 | 147 | 57 |
| `refs pkg/kubelet/kubelet.go:syncLoop` | 722.3 | 91.7 | 7.9 | 25 | 32 |
| `refs id` (no trigram: every file read) | 3,875.3 | 797.5 | 4.9 | 77 | 108 |

vscode (final build):

| command | Go | Rust | Go/Rust | Go RSS | Rust RSS |
|---|---:|---:|---:|---:|---:|
| `refs ExtensionHostManager` | 388.6 | 47.3 | 8.2 | 35 | 35 |
| `refs DisposableStore --in src/vs/base` | 1,879.0 | 53.9 | 34.9 | 33 | 32 |
| `refs toDisposable --json` (6,855 hits, 2,317 files) | 3,183.1 | 1,089.6 | 2.9 | 284 | 234 |
| `refs …/lifecycle.ts:DisposableStore` (8,896 hits) | 3,921.5 | 1,178.8 | 3.3 | 331 | 279 |
| `refs dispose --in src/vs/base/common` | 2,707.0 | 26.9 | 100.5 | 55 | 18 |
| `refs forEach --in-loop --in src/vs/base` | 1,457.7 | 52.2 | 27.9 | 29 | 22 |
| `refs localize --in …/contrib/search` | 1,561.6 | 31.6 | 49.4 | 48 | 22 |
| `refs id` | 8,918.9 | 2,929.5 | 3.0 | 772 | 713 |

Where the time goes (`RNAV_RS_REFS_TIMING=1` phase marks in Rust; Go's
`RNAV_CPUPROFILE`):

- **Go, a selective name** (`refs syncLoop`, kubernetes, ~0.7 s): ~70 % is
  the repo walk (`walkPaths`, mostly gitignore matching on 32k paths), the
  rest reading and classifying the ~300 trigram candidates. Rust replaces
  the walk with the walk cache (~50 ms of stats; `RNAV_RS_WALK=1`, a real
  walk, costs ~450 ms), so it lands at 80–90 ms, of which reading and
  classifying the candidates is ~30 ms.
- **`--in`**: Go reads and classifies every candidate in the repo, then
  drops out-of-scope hits; Rust filters by scope before reading. That is the
  25–100× rows.
- **Many hits** (`toDisposable`, 2.3k files): Rust ~35 ms file set,
  ~360 ms read+classify (2.3k TS files on 2 threads, each classified only up
  to its last hit), ~530 ms parsing and loop-analysing the hit files for
  roles, enclosing symbols and loop tags. Go does the same work single
  threaded (its profile: Find/classify 36 %, loops.Analyze 26 %, the
  rest parsing and the walk). Before the prefetch and early stop this row
  was 1.5 s (2.0×).
- **No trigram** (`refs id`): every walked file is read and scanned; both
  are I/O and scan bound; Rust 3–5×.

## Gates

On the final tree (after merging 7e2e30e), Linux arm64: `go test ./...`,
`go vet ./...`, gofmt (0 files), `cargo fmt --check`, `cargo clippy
--workspace --all-targets -D warnings`, and `cargo clippy -p rnav -p refs
--all-targets -D warnings` for x86_64-pc-windows-msvc and
aarch64-apple-darwin, `cargo test --workspace` (55 passed), full
`scripts/rs-ci-diff` (all checks passed). macOS and Windows runs of
`rs-ci-diff --native` (which now includes the refs steps) are not run from
here.

## Left for later

- `NATIVE` stays empty (the parent flips it).
- macOS and Windows: `rs-ci-diff --native` now runs the refs steps there;
  not run from here (no such host).
