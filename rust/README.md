# rnav in Rust: the migration

rnav is moving from Go to Rust **one command at a time**. Agents must see one
tool, `rnav`, with identical behaviour throughout: same output bytes, same
exit codes, same files written, same index. This directory is the Rust side.

Status: **step 1 done: all 16 parsers, and Rust writes the shared index.**
The Rust binary still hands every command to Go by default (`NATIVE` is
empty); no command runs natively in a release yet. Release archives ship the
pair (Rust `rnav` + Go `rnav-go`, "Release packaging" below); with `NATIVE`
empty that behaves exactly as Go alone. `go install` gives the Go rnav alone.
The native code builds and runs on Linux, macOS and Windows ("Platforms").
With `files` switched on (`RNAV_RS_NATIVE=files`), Rust reads, builds, ticks
and patches the index itself, byte-identical to Go and about 2× faster on a
cold build (`SPIKE-writer.md`); its annotations come from the Rust parsers
and a port of `internal/loops`, and its search is index-driven (a walk
cache instead of a walk per query, on the file systems where that is sound;
`SPIKE-step2-files.md`, `SPIKE-step2-merge.md`). `orient` and `focus` also
run natively when switched on (`RNAV_RS_NATIVE=orient,focus`;
`SPIKE-step2-orient-focus.md`). All three, on every OS.
The single-file edits, `plan`/`commit replace`, `commit insert`,
`plan`/`commit drop --in a range` and `commit create`, also run natively on
every OS, `--verify` included (`RNAV_RS_NATIVE=plan,commit`; `SPIKE-step4-edit.md`), and so
do the voted edits, `plan`/`commit rename` and `drop --match` (`SPIKE-step4c-rename.md`): with
`plan,commit` switched on, no `plan` or `commit` form is handed to Go. So does `plan`/`commit set`
(`SPIKE-step4-set.md`), and so do `verify` and `changed`
(`RNAV_RS_NATIVE=verify,changed`; `SPIKE-step4-verify-changed.md`);
`verify.rs` is the `--verify` library the native commit paths call. The
front runs natively too (`RNAV_RS_NATIVE=help,version,install`;
`SPIKE-step5-front.md`): the usage text, `help`, `<command> --help`,
unknown commands, `version` and `install`, from the same AGENTS.md and
help/*.md Go embeds.
`refs` runs natively too (`RNAV_RS_NATIVE=refs`, every OS;
`SPIKE-step3-refs.md`), on the comment/string classifier crate `crates/refs`.
Paths are Go's bytes end to end: names that are not UTF-8 (Windows: not
UTF-16) run natively in every command and in the index writer, with no
hand-off to Go (`SPIKE-step6-bytepaths.md`).

The spikes that came before this are logged in `SPIKE-files.md` (`files`, the
index and the harness), `SPIKE-parsers.md` (all 16 parsers),
`SPIKE-editcore.md` (the leanto-generated edit core and `replace`) and
`SPIKE-writer.md` (the index writer, symbols included). Step 2 is logged in
`SPIKE-step2-orient-focus.md` (2a), `SPIKE-step2-files.md` (2b),
`SPIKE-step2-platforms.md` (2c) and `SPIKE-step2-merge.md` (2b on 2c, the
walk cache per OS, `orient`/`focus` on Windows).

## How the migration works

### The hand-off

The end state is two binaries side by side:

- `rnav`: this Rust binary, the one agents call.
- `rnav-go`: the Go rnav, unchanged apart from one hidden entry
  (`__ensure-index`, see "One index").

`rnav` checks argv[1] against its native allow-list. A listed command runs in
Rust. Every other invocation is handed to `rnav-go` exactly as it came:

| | Unix (Linux, macOS) | Windows |
|---|---|---|
| mechanism | `exec`: the Go process replaces the Rust one (same pid, same fds) | spawn, wait, exit with the child's code |
| argv | raw bytes, non-UTF-8 included | WTF-16, unpaired surrogates included |
| stdin / stdout / stderr | the same fds (pipe, file, tty, closed) | inherited handles; nothing is copied through rnav |
| env, cwd | unchanged (`$PWD` included, which Go's `os.Getwd` reads) | unchanged |
| exit code | Go's own | Go's own; rnav ignores Ctrl-C while it waits (after the spawn, so the child does not inherit that), and the child decides how to end |

`rnav` finds the Go binary in this order:

1. `rnav-go` (or `rnav-go.exe`) next to its own executable, with symlinks
   resolved.
2. `$RNAV_GO`.

If neither exists, it exits 2 with a message that names every place it
looked. It also refuses a "Go binary" that turns out to be itself, so a
misinstall cannot exec in a loop.

Cost: about **0.6 ms per call** on Linux arm64 (`rnav version` 1.82 ms
against `rnav-go version` 1.23 ms, median of 200; `scripts/handoff-test`
prints this on every run). On Windows the cost is a process spawn, which is
larger, and CI prints that number too.

Code: `crates/rnav/src/handoff.rs` and `src/main.rs`.

### The allow-list

- `handoff::NATIVE` lists the commands that run in Rust by default. It is
  **empty**. Adding a name to it is the act of moving a command over, and
  needs the zero-diff rule below.
- `RNAV_RS_NATIVE=files,…` switches more commands on, for testing only. Names
  this build has no native implementation of are ignored. `handoff::implemented()`
  lists what exists: today `files`, `orient`, `focus`, `plan`/`commit` (every
  subcommand: SPIKE-step4-edit.md, SPIKE-step4-set.md, SPIKE-step4c-rename.md), `verify`, `changed`, and the front: `help`, `version`,
  `install` (plus the `__build-index`, `__ensure-index`, `__symdump` and
  `__buildvcs` hooks), on every OS.
- The allow-list name of an invocation is not always argv[1]
  (`front::native_key`, in Go's main order): `help` covers no arguments,
  `-h`, `--help`, `help …`, `<anything> --help|-h` and an unknown command
  (the usage on stderr, exit 2); `version` covers `version` and
  `--version`; everything else is argv[1].
- The variable is passed on to Go untouched, like any other env var.

### The zero-diff rule

A command moves to the allow-list only when the differential harness shows
**zero diffs** in stdout, stderr and exit code, every byte, and in the files
written:

- on the CI corpora (this repo's tree and the synthetic adversarial corpus,
  run by `scripts/rs-ci-diff` on every push);
- on the big corpora (kubernetes, vscode, and the others the spikes used), run
  by hand. The PR that moves the command records the command lists, the counts
  and the date.
- with randomized command lists (`rsdiff/gen_random.py`) on each corpus.
- for edits: the files and the backups written are compared too
  (`editcore/difftest/oracle.py` does this).

Any diff found later sends the command back to Go: take it off `NATIVE`
first, fix it second. Go stays the oracle until the last command has moved.

### One index

Go and Rust read and write **the same index dir**
(`$RNAV_HOME/repos/<sha256(root)>`, or the in-repo `.rnav` fallback). Neither
rebuilds the other's index, and they share one lock protocol:

- **One stamp.** `extractor-version` holds Go's `indexStamp()`,
  `format 4 extractor 3\n`. The Rust constants are checked against the Go
  source by `cargo test` (`index::tests::stamp_matches_go`). If either side
  changes the format or the extractor version, that test fails.
- **One trust rule.** The index is trusted when the stamp matches and its
  symbol table is complete (Go's `HasCompleteSymbols`: a valid v4 header with
  `FlagSymbolsComplete`, set by a full build that ran the extractor over every
  file, kept by ticks that re-extract what they patch, and never set by a
  trigram-only writer). Otherwise the next command rebuilds it. A complete
  table may be empty: a repo of only `.md`/`.txt` is built once, then ticked.
  Rust uses exactly this rule (`index::trusted`); `stamp_matches_go` ties it,
  the flag and the header size to the Go source.
- **Two writers, one set of bytes.** The index holds every file's symbols,
  from all 16 parsers, and Rust writes exactly what Go writes
  (`index::NATIVE_WRITER`, `SPIKE-writer.md`). Rust:
  - reads the index natively (mmap; both sides replace files by atomic
    rename, so a reader never sees a torn file);
  - checks freshness natively with Go's read-only fast path (trusted, and
    `Staleness`: `.git/index` mtime and the 3 s walk-stamp TTL). That is the
    point where Go's `IncrementalTick` returns before taking any lock or
    writing anything;
  - otherwise does what Go's `EnsureFreshTrigram` does, natively, with the
    production extractor (`extract.rs`: Go's `indexExtractor` on the parsers
    crate): full build (reusing unchanged files' trigrams and symbols from a
    complete index), or tick and patch (symbols re-extracted, the table
    carried over), or defer to the dirty tracker; same flag rule, same
    stamp, same locks;
  - stores every path as Go's bytes (paths that are not UTF-8, or on
    Windows not UTF-16, included: `SPIKE-step6-bytepaths.md`), and hands a
    write to `rnav-go __ensure-index` (with `RNAV_FROM_RS=1`, in the same
    cwd and env) only when no big-stack parser thread can start, or when
    `RNAV_RS_GO_WRITER=1` asks it to (debugging). Without `RNAV_FROM_RS`,
    `__ensure-index` is an unknown command to Go, as before.
  - Parser panics degrade to "no symbols for this file" as in Go's
    `safeParse` (the release profile unwinds), and parsers run on big-stack
    threads (Go's goroutine stacks grow; `SPIKE-writer.md`, decisions a, b).
- **One Rust-only file.** `rs-walk.snap` is `files`'s walk cache
  (`walkcache.rs`): Go never reads it, and deleting it only costs one walk.
- **Same locks.** Writers hold `.tick.lock`: a non-blocking try-lock for a
  tick, a blocking lock for a full build. That is `flock(2)` on Unix and
  `LockFileEx` on Windows. Rust's `File::lock`/`try_lock` are those same
  calls, and on Windows Rust's whole-file range overlaps Go's 1-byte range,
  so the two exclude each other. Rust's writer takes them exactly where Go's
  does.
- **Byte-identical, checked:** `scripts/rsdiff-index` compares full indexes
  (symbols included) built by each side; `scripts/rs-writer-ticks` compares
  Go-ticked and Rust-ticked indexes over rounds of edits (`SPIKE-writer.md`
  lists the corpora). `index::NATIVE_WRITER = false` restores the step-0
  shape (every write through Go).

Tests: `scripts/rs-shared-index`, `scripts/rs-writer-ticks` (below), and
`rustfront_e2e_test.go` for the Go entry.

Fixed since step 0: in a repo with no symbols at all (only `.txt`/`.md` and
the like), the rule used to be "stamp and `NumSymbols > 0`", which such an
index never met, so every command rebuilt it and Rust called `__ensure-index`
on every native command. `NumSymbols > 0` was the only evidence that the
extractor had run (a trigram-only index has no symbols either, and a tick never
starts a symbol table), so format 4 records that evidence as a header flag.

## Harnesses

| what | command | needs |
|---|---|---|
| everything CI runs (below) | `scripts/rs-ci-diff` | go, cargo, python3, git |
| `files` output, Go vs Rust | `scripts/rsdiff <corpus> rust/rsdiff/common.txt rust/rsdiff/<corpus>.txt` (`RSDIFF_SHARED=1`: one RNAV_HOME for both) | the corpus |
| synthetic adversarial corpus | `rust/rsdiff/mkcorpus.sh /tmp/synth && scripts/rsdiff /tmp/synth rust/rsdiff/synthetic.txt` | |
| randomized commands | `python3 rust/rsdiff/gen_random.py <corpus> 150 1 > /tmp/r.txt && scripts/rsdiff <corpus> /tmp/r.txt` | |
| index bytes, full (symbols included) | `scripts/rsdiff-index <corpus>` (`--trigram-only`: the trigram half) | |
| Go- vs Rust-ticked indexes | `scripts/rs-writer-ticks [--deep] [--rounds N] <scratch git tree>` (edits the tree) | git |
| cold build speed | `python3 rust/bench_writer.py <corpus> <rounds> <rnav-go> <rust rnav>` | |
| parsers | `rust/crates/parsers/diff.sh <go\|py\|ts\|all> <dir>…`; corpus of every test literal plus mutants: `go run ./internal/codeindex/ondemand/cmd/fixturecorpus -out DIR -mutants 10 <_test.go files>` | |
| edit core (generated) | `python3 rust/crates/editcore/difftest/core_diff.py <go coredump> <rust coredump> -n N` | `go build ./tools/coredump` |
| edit commands (replace, insert, drop, create, rename, drop --match; sequences, plan-then-commit votes with `--vote` of the cases) | `python3 rust/crates/editcore/difftest/oracle.py --go <rnav-go> --rust rust/target/release/rnav --corpus <dirs> -n N --scratch DIR` | go (builds a counting wrapper) |
| voted edits on a big corpus (ballots from the corpus's own names; commits restored by git) | `python3 rust/rsdiff/vote_big.py --go <rnav-go> --rust <rnav> --corpus <clean git tree> -n N --seed S --scratch DIR`; lists: `scripts/rsdiff-edit <mkcorpus-edit.sh dir> rust/rsdiff/vote-synthetic.txt`, `vote-rnav.txt` on a copy of this repo | git, `symdump` built |
| voted edits' speed (50k deletions in one file; `plan rename` on a big corpus) | `python3 rust/bench_vote.py deletions <rnav-go> <rnav> <scratch> [k…]`; `python3 rust/bench_vote.py rename <rnav-go> <rnav> <git corpus> <rounds> <name>…` | git |
| edit mutation lists | `rust/rsdiff/mkcorpus-edit.sh DIR && scripts/rsdiff-edit DIR rust/rsdiff/edit-synthetic.txt`; on a git copy of this repo with `edit-rnav.txt` | |
| edit crash safety | `scripts/rs-edit-crash <rnav-go> <rust rnav> [--kills N]` | |
| Go and Rust committing at once | `RNAV_E2E_RUST=<rust rnav> go test -run TestConcurrent .` (every other e2e process is Rust) | git |
| edit speed | `python3 rust/bench_edit.py <git corpus> <rounds> <rnav-go> <rust rnav>` (edits and restores the corpus) | |
| one shared index | `scripts/rs-shared-index [--races N]` | git |
| hand-off with the real Go | `scripts/handoff-test <rust rnav> <rnav-go> [latency runs]` | |
| hand-off pass-through bytes | `cargo test -p rnav` (`tests/handoff.rs`, with `examples/handoff_probe.rs` standing in for Go) | |
| `files` speed | `python3 rust/bench_files.py <corpus> <rounds> go=<rnav-go> rs=<rust rnav> … -- <query>` (SPIKE-step2-files.md) | |
| `files` annotations (symbols, loops per file) | `go run ./tools/rsoracle <dir> A && RNAV_RS_NATIVE=__symdump rnav __symdump <dir> B && diff -r A B` | |
| index-driven search under edits | `scripts/rsdiff <scratch copy> rust/rsdiff/mutations.txt` with `RNAV_RS_WALKCHECK=1` (each Rust query's file set also checked against a real walk; exit 99 on a difference); `RNAV_RS_WALKTRACE=<file>` logs which path each query took, `RNAV_RS_WALK=1` forces the walk, `RNAV_RS_TIMING=1` prints phase times | git |
| `orient`/`focus` output | `scripts/rsdiff <corpus> rust/rsdiff/readcmd.txt rust/rsdiff/readcmd-<corpus>.txt`; random: `python3 rust/rsdiff/gen_readcmd.py <corpus> <files> <seed>`; edges: `rust/rsdiff/mkcorpus-readcmd.sh DIR --big` with `readcmd-synthetic.txt readcmd-dirty.txt` | `symdump` built |
| `changed` output | `scripts/rsdiff . rust/rsdiff/changed-rnav.txt`; random over a history: `python3 rust/rsdiff/gen_changed.py <repo> <n> <seed>`; edges: `rust/rsdiff/mkcorpus-changed.sh DIR` with `changed-synthetic.txt` | git |
| `verify` (outputs, trees, `--save` under kill -9 and races) | `python3 rust/rsdiff/verify_diff.py --go <rnav-go> --rust <rnav> --scratch DIR` | git, sh, go |
| the front: usage, `help` (every topic, alias, command), `<cmd> --help`, unknown commands, `version`, `install` (files, modes compared) | `python3 rust/rsdiff/front_diff.py --go <rnav-go> --rust <rnav> --scratch DIR` | |
| `rnav version` vs `go build`'s VCS stamping (tags, dirty, shallow, unborn, no repo) | `scripts/rs-version-check <rnav-go> <rnav> [DIR]` | git, go |
| `set` core (structedit), Go vs Rust | `go build -o setdump ./tools/setdump && go run rust/rsdiff/set_seeds.go internal/structedit > seeds.bin && python3 rust/rsdiff/set_diff.py --go-dump setdump --rust <rnav> --seeds seeds.bin --corpus <dirs>`; uncovered Go blocks: build setdump with `-cover -coverpkg=./internal/structedit,./tools/setdump`, then `rust/rsdiff/set_cov_gaps.py <profile> internal/structedit`; seeded bugs: `rust/rsdiff/set_mutants.py` | go |
| `plan`/`commit set` CLI | `python3 rust/rsdiff/set_oracle.py --go <rnav-go> --rust <rnav> --go-dump setdump --corpus <dirs> -n N --scratch DIR`; list: `scripts/rsdiff-edit <mkcorpus-edit.sh dir> rust/rsdiff/set-synthetic.txt` | go, git |
| paths that are not UTF-8 (Windows: not UTF-16) and in U+10FF00..U+10FFFF, every command | `rust/rsdiff/oddnames.py` adds them to every `mkcorpus*.sh` corpus (macOS skips the non-UTF-8 ones); `rsdiff/bytepaths.txt` (files, orient, focus, refs), `bytepaths-edit.txt` (rsdiff-edit), `bytepaths-changed.txt`, `mutations.txt`, rs-writer-ticks; rsdiff and rsdiff-edit fail any line the Rust side hands to Go that it must run natively (`tools/handofflog` stands in for `rnav-go` and logs each hand-off; SPIKE-step6-bytepaths.md) | |
| `refs` output | `scripts/rsdiff <corpus> rust/rsdiff/refs.txt rust/rsdiff/refs-<corpus>.txt`; random: `python3 rust/rsdiff/gen_refs.py <corpus> <commands> <seed>`; edges and edits: `rust/rsdiff/mkcorpus-refs.sh DIR` with `refs-synthetic.txt` | `symdump` built |
| comment/string classifier | `rust/crates/refs/diff.sh <dir>…` (Go `internal/refs/cmd/classifydump` vs Rust `classifydump`: ranges and occurrences per file); corpus: `fixturecorpus -exts <the classifier's> …` (rs-ci-diff step 3) | |
| `orient`/`focus` speed (warm) | `python3 rust/bench_readcmd.py <corpus> <rounds> <rnav-go> <rust rnav> -- <args> ;; …` | |

`rsdiff` runs each command line twice. The Go run is plain. The Rust run sets
`RNAV_RS_NATIVE=<first word>`, so ported commands run natively and the rest
fall through to Go (and match trivially). Rust computes `files`'s
annotations itself (the parsers crate, `loops.rs`); `tools/rsoracle` is the
Go side of their differential (`rnav __symdump`).

`rs-shared-index` checks that Rust's `files` never runs Go's `__ensure-index`
(its writer is native; `--go-writer` tests the old shape), and does three
things:

- It alternates Go and Rust `files` on one RNAV_HOME, with edits in between
  (modify, add, delete, commit, a burst of new files, the walk TTL aged each
  time). Every output must equal Go's on a freshly built private index, the
  two binaries must agree, and the stamp must never be rewritten.
- It does the same in a repo of only text files (no symbols): the index must
  be trusted with zero symbols, never rebuilt, and Rust must run no Go
  process while nothing changed (counted through a wrapper in `RNAV_GO`).
- It races 4 Go and 4 Rust processes on one index: cold, stale, and with a
  concurrent writer flipping a file. Every output must be one that a quiet
  run gives. Under the writer that holds line by line: a query reads the
  file more than once (search, symbol spans, printed lines), so one output
  may take its `[Symbol]` from one version and the lines from the other.
  That is the file changing during the query, and it is accepted. A crash, an
  exit other than 0/1, a line or annotation from no version, or a lost hit
  fails. Afterwards the index must be trusted and answer `files` and `orient`
  like a fresh one.

## CI

`.github/workflows/rust.yml` has three jobs. `ci.yml` (Go) is unchanged.

- **rust** (Linux): `cargo build`, `cargo test` and `cargo clippy -D warnings`
  on the whole workspace, then `scripts/rs-ci-diff`:
  - rsdiff on this repo (separate homes and one shared home) and on the
    synthetic corpus plus `platform.txt`, with the index dirs compared;
  - rsdiff of `orient`/`focus` on this repo (fixed lists and 40 random
    files) and on `mkcorpus-readcmd.sh --big`'s corpus (edges, and edits
    deferred to the dirty tracker);
  - rsdiff of `rsdiff/mutations.txt` (edits between `files` queries) on a
    copy of HEAD, separate and shared homes, with `RNAV_RS_WALKCHECK=1`;
  - the index writer: the generated `golower_table.rs` and the
    `winpathdump` goldens are current,
    rsdiff-index (full, on this repo and the synthetic corpus; trigram half),
    rs-writer-ticks `--deep` on a copy of HEAD;
  - the parsers diff on the fixtures corpus (~66k inputs), the targeted
    inputs and this repo;
  - `files` annotations: `tools/rsoracle` vs `rnav __symdump` (symbols and
    loops per file) on this repo, the loops test literals and the fixtures;
  - editcore: 20k core cases and 300 replace cases;
  - rs-shared-index with 2 race rounds.
  - the edit commands: 150 oracle cases, rsdiff-edit on the edit corpus and
    on a copy of HEAD, rs-edit-crash, the concurrency e2e tests with Go and
    Rust processes interleaved (also in `--native`).
  - `set`: the structedit core differential (setdump vs `__setdump`), 150
    CLI oracle cases and the set list (step 8, also in `--native`).

  It takes a few minutes.
- **handoff** (Linux, macOS, Windows): builds the Go binary and the `rnav`
  crate, runs `cargo test`/`clippy -p rnav` and `scripts/handoff-test`. The
  test script checks a heredoc `commit replace`, piped stdin, `/dev/null`,
  closed stdin and a tty (via `script`, where available), exit codes 0/1/2/3,
  non-UTF-8 argv, a subdirectory cwd, a missing Go binary and `$RNAV_GO`, and
  prints the latency. Native commands stay off, as in a release.
- **native** (macOS, Windows): `cargo test -p rnav` and `scripts/rs-ci-diff
  --native` (rsdiff incl. `platform.txt`, `orient`/`focus` and the mutation
  list, the `__symdump` annotations on this repo, rsdiff-index,
  rs-writer-ticks, rs-shared-index) with the native commands on via
  `RNAV_RS_NATIVE` ("Platforms").


## Layout

| path | what |
|---|---|
| `crates/rnav` | the `rnav` binary: hand-off, allow-list, native `files` (spike A; index-driven search `walkcache.rs`, annotations `symbols.rs` + `loops.rs`), native `orient`/`focus` (`readcmd.rs` on `symstore.rs`, the ondemand symbol layer, and `signature.rs`), the index reader and writer (`index.rs`, `extract.rs`), Go's path rules (`gopath.rs`, golden tests in `testdata/`) and per-OS fs calls (`fsx.rs`) |
| `crates/parsers` | the 16 parsers + `symdump`; `simd` (memchr) on by default |
| `crates/refs` | the comment/string classifier (`classify.rs`, Go's classify.go) and occurrence finding (refs.go's per-file half): the library `refs` and the rename/replace ports call; bin `classifydump` (the oracle's Rust side). `rnav`'s `refscmd.rs` is the command |
| `crates/rnav/src/{front,cmdspec,install,buildvcs}.rs` | the front: usage and help (`front.rs`, on `cmdspec.rs`, Go's registry, tested against cmdspec.go), `install`, and `rnav version`'s dev string (`buildvcs.rs`, also run by build.rs, which embeds AGENTS.md and help/*.md) |
| `crates/rnav/src/bstr.rs` | paths as Go's bytes: the lossless `String` encoding every module carries paths in, decoded at the filesystem, output, index and sort boundaries; Go's WTF-8 on Windows (SPIKE-step6-bytepaths.md) |
| `crates/rnav/src/edit` | the edit engine and commands: `txn.rs` (transaction, locks, EOL, atomic write), `plan.rs`, `diff.rs`, `cmd.rs` (SPIKE-step4-edit.md), `cmd/set.rs` (`plan`/`commit set`, SPIKE-step4-set.md), `cmd/rename.rs`, `cmd/dropmatch.rs`, `cmd/vote.rs` (`plan`/`commit rename`, `drop --match`: planners, ballot, masks, plan cache; SPIKE-step4c-rename.md), `splice_batch.rs` (many close-gap deletions spliced in pieces) |
| `crates/rnav/src/structedit.rs` | internal/structedit: JSON/YAML span parsers and the set-by-path splice (SPIKE-step4-set.md) |
| `crates/editcore` | the leanto-generated core re-exported, bin `coredump`, the core and CLI oracles (`difftest/`) |
| `crates/editcore/leanto` | generated by `gen.sh` from `spec/`; never edited by hand; a path dependency, excluded from the workspace (not linted) |
| `rsdiff/` | command lists and corpus generators for `scripts/rsdiff` |
| `../scripts/rsdiff*`, `rs-ci-diff`, `rs-shared-index`, `handoff-test` | harnesses |
| `../scripts/release-build`, `release-check`, `release-pack.py`, `release-dry-run` | release archives (RELEASING.md) |
| `../tools/winpathdump` | Go's Windows path code, runnable on any host: the oracle for `gopath.rs` |
| `../tools/setdump` | Go's structedit over framed cases: the oracle for `rnav __setdump` |
| `../tools/rsoracle`, `../tools/coredump`, `../tools/isprintdump`, `../tools/golowerdump`, `../internal/codeindex/ondemand/cmd/{symdump,fixturecorpus}` | Go-side oracles (test tooling only) |
| `../tools/handofflog` | stands in for `rnav-go` in rsdiff/rsdiff-edit, logging every hand-off (test tooling only) |

## Next steps, in order

Each step ends with its commands on `NATIVE` under the zero-diff rule. Go
keeps working for everything not yet moved.

1. ~~**The remaining 13 parsers**~~ (done, SPIKE-parsers.md) and ~~**the
   index writer**~~ (done, SPIKE-writer.md: symbol and name-posting sections,
   `NATIVE_WRITER` on, full indexes byte-identical).
2. **`files`, `orient`, `focus`**, plus index-driven search (the MEMO's
   O(hits) query, instead of walking the repo on every query). Done and
   waiting for the flip (zero diffs on Linux; macOS and Windows per the
   `native` CI job): `files` with native annotations and index-driven
   search (SPIKE-step2-files.md), `orient`/`focus` (SPIKE-step2-orient-focus.md),
   both on every OS (SPIKE-step2-platforms.md, SPIKE-step2-merge.md).
3. **`refs`** and the comment/string/code classifier.
4. **Edits**: `plan`/`commit` `replace`, `insert`, `drop`, `create`, `set`,
   `rename` (votes and ballots), on the leanto-generated core.
5. **`changed`, `verify`, `help`** and the rest. Then delete the Go: `rnav-go`,
   the hand-off and `__ensure-index` go with it. `changed`, `verify` and the
   front (`help`, `version`, `install`) are done; SPIKE-step5-front.md lists
   every place the Rust front still hands anything to Go.

## Release packaging (in effect)

RELEASING.md has the details and the dry run; in short:

- Each archive (`rnav_<tag>_<os>_<arch>.tar.gz`, `.zip` on Windows) holds two
  binaries side by side: `rnav` (Rust) and `rnav-go` (Go), plus LICENSE,
  README and CHANGELOG. The six targets: linux/darwin/windows × amd64/arm64.
  The Go build is the one releases always shipped, renamed. Rust builds with
  `--release --locked` and a pinned toolchain on GitHub's runner for each OS
  (`scripts/release-build`): Linux with cargo-zigbuild against glibc 2.17
  (both arches from the x64 runner), macOS 11+ (both arches from the arm64
  runner), Windows MSVC with a static CRT (both arches from the x64 runner).
  Archives are deterministic (`scripts/release-pack.py`).
- Linux: glibc, not musl. A static musl build (rust-lld links it with no
  extra tools) measured 0–40 % slower on `files` and ~17 % slower on a cold
  build here, musl's allocator being the usual cause; glibc 2.17 runs on
  every mainstream distribution, and Alpine has `go install`.
- `rnav version` prints `rnav <tag>` either way: through the hand-off while
  `version` is off `NATIVE`, natively once it is on (build.rs bakes
  `rnav <RNAV_VERSION>` in, as Go's `-X main.version`; a dev build without
  RNAV_VERSION gets what `go build` stamps from the checkout,
  `src/buildvcs.rs`, checked by `scripts/rs-version-check`). The Rust
  binary also carries the tag as a stamp, `rnav-rs-version:<tag>;`
  (`build.rs`), which `scripts/release-check` matches against the archive's
  tag, next to `rnav version` = `rnav-go version` = `rnav <tag>` and, where
  the runner can run the pair, `scripts/handoff-test`.
- `go install github.com/jordw/rnav@vX` keeps working and gives the Go-only
  rnav, until step 5. So does `make install`. The README says the archives
  are the primary install.
- `rnav install` (the agent instructions) is the same command in either
  binary (`src/install.rs` writes the AGENTS.md that build.rs embeds, the
  same file Go embeds). Off `NATIVE`, it is reached through the hand-off.
- Rollback: a release can ship with an empty `NATIVE`. That is the same
  behaviour as Go alone, at the hand-off's cost of under a millisecond.

## Platforms

The native read path (`files`, `orient`, `focus`, the index reader) and the
index writer run on Linux, macOS and Windows, byte-identical to Go on each
(SPIKE-step2-platforms.md, SPIKE-step2-merge.md):

- `gopath.rs` is Go's `path/filepath` for both flavours (Clean, Join, Rel
  with Windows' case-insensitive compare, Dir, Base, IsAbs, VolumeName,
  EvalSymlinks with Windows' `toNorm` case normalisation), `os.Getwd` (`$PWD`
  on Unix only), `os.UserHomeDir` (`%USERPROFILE%` on Windows) and `rpath`.
  The repo root, the index dir key (sha256 of the root as Go resolves it),
  `--in` scopes and address arguments go through it, never through
  `fs::canonicalize` (realpath fixes case on macOS; on Windows it returns
  `\\?\` paths). `cargo test` checks it against Go's own Windows code
  (`tools/winpathdump`, run on any host) and the host's `path/filepath`.
  dispatch's helpers on top of it (repoRoot, relPath, cutAddr,
  rebaseArgFrom, normScope/InScope, MatchGlob, NormalizeRoot) live once, in
  `files.rs`, and `orient`/`focus` use the same ones.
- The walk cache (`walkcache.rs`) is on only where its freshness argument
  holds: Linux on ext2/3/4, xfs, btrfs, tmpfs, f2fs, zfs, overlayfs; macOS
  on apfs and hfs. Anywhere else (network and FUSE file systems, FAT, other
  Unixes, Windows) every query walks, as Go does. The argument, per OS, is
  in `walkcache.rs` ("Which file systems").
- `fsx.rs` holds the calls that differ by OS: permission bits (Unix only, as
  in Go), the index mapped on Unix and read on Windows (Go's
  `mmap_windows.go`: a mapping would block the writer's rename), mtimes,
  positional I/O and Go's rename retry on Windows sharing violations. Locks
  are `File::lock`/`try_lock`, which are `LockFileEx` on Windows.
- Windows specifics matched: results sort as Go's absolute OS paths do (`\`
  orders after digits and capitals, `/` before them); a junction is neither
  a link nor a dir to Go 1.23+ (ModeIrregular), so the walk admits it as a
  file and `Admits` refuses it, and so does Rust; error texts are Windows'
  own (FormatMessage, US English), as Go prints them; argv is the UTF-16
  command line decoded as Go decodes it; output to a console replaces
  invalid UTF-8 rune by rune, as Go's console writer does.
- CI: the `native` job in rust.yml runs `scripts/rs-ci-diff --native` on
  macOS and Windows (Git Bash): rsdiff on this repo, the synthetic corpus and
  `rust/rsdiff/platform.txt` (backslash and absolute scopes, case-variant
  working dirs and roots, sort order), with the index dirs each side made
  compared; rsdiff-index; rs-writer-ticks; rs-shared-index.

## Known issues, documented and not fixed here

- **leanto's Rust backend** (the generator lives upstream; generated code is
  never edited by hand):
  - The generated `Cargo.toml` makes the `bigint` feature (num-bigint and
    friends) mandatory: `--no-default-features` does not compile.
  - The generated splice is quadratic in close-gap deletions per file:
    `skip` on a shared `Arc` list copies it. rnav routes around it
    (`edit/splice_batch.rs`): a file with many close-gap edits is spliced in
    pieces of at most 64 edits, cut only where the pieces provably give the
    whole-file bytes (SPIKE-step4c-rename.md: 50k deletions in one file
    commit in well under a second instead of minutes). The fix proper is a
    slice view for list suffixes in leanto's Rust backend, as its Go backend
    has.
  - The generated code trips `clippy::needless_late_init` (splice.rs).
    That is why `crates/editcore/leanto` is excluded from the workspace
    lint.

  Details are in SPIKE-editcore.md.
- **The walk cache trusts directory timestamps**, as git's untracked cache
  does, on the file systems listed under "Platforms" only: an entry added,
  removed or renamed moves its directory's mtime and ctime, and the clock is
  not more than 3 s ahead of the file system's (walkcache.rs). Other file
  systems walk on every query; `RNAV_RS_WALK=1` forces the walk anywhere.
  On Windows the cache is off (no snapshot), so `files` is not faster there
  than the walk-based port.
- **Patching a large index** is at parity with Go, not faster
  (SPIKE-writer.md).
