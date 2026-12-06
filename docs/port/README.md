# How rnav was ported from Go to Rust

**The migration is complete.** rnav is one Rust binary; the Go
implementation, the `rnav-go` binary and the hand-off to it (`RNAV_GO`,
`RNAV_RS_NATIVE`, `__ensure-index`, `RNAV_FROM_RS`) no longer exist. What
Go did is kept as the goldens (`golden/`, [CONTRIBUTING.md](../../CONTRIBUTING.md)),
recorded from the Go binary before it was deleted. This page is the record
of how the port was done. The step logs beside it (`SPIKE-*.md`, and
`SPIKE-0-memo.md`, the spike that started it) are kept as written: their
paths to Go code (`main.go`, `internal/…`, `tools/…`) name code that has
since been deleted, and the harnesses they describe ran Go and Rust side by
side.

rnav moved from Go to Rust **one command at a time**. Agents had to see one
tool, `rnav`, with identical behaviour throughout: same output bytes, same
exit codes, same files written, same index.

Logs, in order: `SPIKE-files.md` (`files`, the index and the harness),
`SPIKE-parsers.md` (all 16 parsers), `SPIKE-editcore.md` (the
leanto-generated edit core and `replace`), `SPIKE-writer.md` (the index
writer, symbols included); step 2: `SPIKE-step2-orient-focus.md` (2a),
`SPIKE-step2-files.md` (2b), `SPIKE-step2-platforms.md` (2c),
`SPIKE-step2-merge.md` (2b on 2c, the walk cache per OS, `orient`/`focus` on
Windows); step 3: `SPIKE-step3-refs.md`; step 4: `SPIKE-step4-edit.md`,
`SPIKE-step4-set.md`, `SPIKE-step4-verify-changed.md`,
`SPIKE-step4c-rename.md` (`rename` and `drop --match`: ballots, votes, the
plan cache); step 5:
`SPIKE-step5-front.md`; step 6: `SPIKE-step6-bytepaths.md` (paths that are
not UTF-8).

## The hand-off

During the migration a release was two binaries side by side:

- `rnav`: the Rust binary, the one agents called.
- `rnav-go`: the Go rnav, unchanged apart from one hidden entry
  (`__ensure-index`, see "One index").

`rnav` checked argv[1] against its native allow-list. A listed command ran in
Rust. Every other invocation was handed to `rnav-go` exactly as it came:

| | Unix (Linux, macOS) | Windows |
|---|---|---|
| mechanism | `exec`: the Go process replaced the Rust one (same pid, same fds) | spawn, wait, exit with the child's code |
| argv | raw bytes, non-UTF-8 included | WTF-16, unpaired surrogates included |
| stdin / stdout / stderr | the same fds (pipe, file, tty, closed) | inherited handles; nothing copied through rnav |
| env, cwd | unchanged (`$PWD` included, which Go's `os.Getwd` reads) | unchanged |
| exit code | Go's own | Go's own; rnav ignored Ctrl-C while it waited (after the spawn, so the child did not inherit that), and the child decided how to end |

`rnav` found the Go binary next to its own executable (symlinks resolved),
else at `$RNAV_GO`; with neither it exited 2 naming every place it looked,
and it refused a "Go binary" that was itself, so a misinstall could not exec
in a loop. The cost was about **0.6 ms per call** on Linux arm64 (`rnav
version` 1.82 ms against `rnav-go version` 1.23 ms, median of 200); on
Windows, a process spawn.

### The allow-list

- `handoff::NATIVE` listed the commands that ran in Rust by default. Adding a
  name to it was the act of moving a command over, and needed the zero-diff
  rule below. Rolling a command back was taking it off the list; a release
  with an empty list behaved exactly as Go alone.
- `RNAV_RS_NATIVE=files,…` switched more commands on, for testing only.
- The allow-list name of an invocation was not always argv[1]
  (`front::native_key`, in Go's main order): `help` covered no arguments,
  `-h`, `--help`, `help …`, `<anything> --help|-h` and an unknown command;
  `version` covered `version` and `--version`; everything else was argv[1].

### The zero-diff rule

A command moved to the allow-list only when the differential harness showed
**zero diffs** in stdout, stderr and exit code, every byte, and in the files
written:

- on the CI corpora (this repo's tree and the synthetic adversarial corpus,
  run by `scripts/rs-ci-diff` on every push);
- on the big corpora (kubernetes, vscode, and the others the logs name), run
  by hand, with the command lists, counts and date recorded in the PR;
- with randomized command lists (`harness/gen_random.py` and the other
  `gen_*.py`) on each corpus;
- for edits, the files and the backups written too (the CLI oracles,
  `crates/editcore/difftest/oracle.py` and `harness/set_oracle.py`).

Any diff found later sent the command back to Go: off `NATIVE` first, fixed
second. Go stayed the oracle until the last command had moved; then
`scripts/rs-ci-diff --record` froze its outputs as the goldens, and the Go
code, the hand-off and every Go-side oracle were deleted.

## One index

Go and Rust read and wrote **the same index dir**
(`$RNAV_HOME/repos/<sha256(root)>`, or the in-repo `.rnav` fallback). Neither
rebuilt the other's index, and they shared one lock protocol. Everything
here except the hand-off is still how rnav's index works.

- **One stamp.** `extractor-version` holds `format 4 extractor 3\n`. While
  Go existed, `cargo test` checked the Rust constants against the Go source.
- **One trust rule.** The index is trusted when the stamp matches and its
  symbol table is complete (a valid v4 header with `FlagSymbolsComplete`, set
  by a full build that ran the extractor over every file, kept by ticks that
  re-extract what they patch, never set by a trigram-only writer). Otherwise
  the next command rebuilds it. A complete table may be empty: a repo of only
  `.md`/`.txt` is built once, then ticked. Before format 4 the rule was
  "stamp and `NumSymbols > 0`", which such a repo never met, so every command
  rebuilt it; the flag records the evidence the symbol count stood for.
- **Two writers, one set of bytes.** Rust wrote exactly what Go wrote
  (`index::NATIVE_WRITER`, `SPIKE-writer.md`): it reads the index natively
  (mmap; both sides replace files by atomic rename, so a reader never sees a
  torn file); checks freshness with Go's read-only fast path (trusted, plus
  `.git/index` mtime and the 3 s walk-stamp TTL); otherwise builds in full
  (reusing unchanged files' trigrams and symbols from a complete index),
  ticks and patches, or defers to the dirty tracker, with the same flag rule,
  stamp and locks. Paths are stored as Go's bytes (not UTF-8, or on Windows
  not UTF-16, included: `SPIKE-step6-bytepaths.md`). Until the cutover a
  write could still be handed to `rnav-go __ensure-index` (with
  `RNAV_FROM_RS=1`) when no big-stack parser thread could start.
  Parser panics degrade to "no symbols for this file", as Go's `safeParse`
  did (the release profile unwinds), and parsers run on big-stack threads
  (Go's goroutine stacks grow; `SPIKE-writer.md`, decisions a, b).
- **One Rust-only file.** `rs-walk.snap` is `files`'s walk cache
  (`walkcache.rs`); Go never read it, and deleting it only costs one walk.
- **Same locks.** Writers hold `.tick.lock`: a non-blocking try-lock for a
  tick, a blocking lock for a full build; `flock(2)` on Unix and `LockFileEx`
  on Windows. Rust's whole-file range on Windows overlaps Go's 1-byte range,
  so the two excluded each other.
- **Byte-identical, checked:** `scripts/rsdiff-index` compared full indexes
  built by each side; `scripts/rs-writer-ticks` compared Go-ticked and
  Rust-ticked indexes over rounds of edits; `scripts/rs-shared-index`
  alternated and raced Go and Rust processes on one index (any output had to
  be one a quiet run gives; a crash, an exit other than 0/1, a line from no
  version of the file, or a lost hit failed).

## Harnesses

Each ran a command list or a case generator twice, Go plain and Rust with
`RNAV_RS_NATIVE=<first word>`, and compared every byte. They now run the
Rust side alone against the goldens (`scripts/rs-ci-diff --check`).

| what | harness |
|---|---|
| `files`, `orient`, `focus`, `refs`, `changed` output | `scripts/rsdiff <corpus> <lists>`: `harness/common.txt`, `readcmd*.txt`, `refs*.txt`, `changed*.txt`, `platform.txt`, `bytepaths*.txt`; random lists from `harness/gen_*.py` |
| synthetic and edge corpora | `harness/mkcorpus*.sh` (`oddnames.py` adds paths that are not UTF-8, or in U+10FF00..U+10FFFF, to each) |
| index-driven search under edits | `scripts/rsdiff` on `harness/mutations.txt` with `RNAV_RS_WALKCHECK=1` (each query's file set also checked against a real walk) |
| index bytes; ticked indexes; one shared index | `scripts/rsdiff-index`, `scripts/rs-writer-ticks`, `scripts/rs-shared-index` |
| parsers | `crates/parsers/diff.sh` over every string literal of the Go parser tests plus mutants (the fixtures corpus, now frozen under `golden/corpus/`) |
| comment/string classifier | `crates/refs/diff.sh` (`classifydump`, Go vs Rust) |
| `files` annotations | Go's `tools/rsoracle` vs `rnav __symdump` |
| edit core | `crates/editcore/difftest/core_diff.py` (`coredump`, Go vs Rust) |
| edit commands | `crates/editcore/difftest/oracle.py`; `scripts/rsdiff-edit` with `harness/edit-*.txt`; `scripts/rs-edit-crash` (abort at every commit step, random kills, recovery); the concurrency e2e tests with Go and Rust processes interleaved |
| `set` | the structedit core (Go's `tools/setdump` vs `rnav __setdump`, with coverage gaps and seeded mutants), `harness/set_oracle.py`, `harness/set-synthetic.txt` |
| `verify` | `harness/verify_diff.py` (fixtures with their resulting trees, kill -9 and races on `--save`) |
| the front (usage, `help`, `--help`, `version`, `install`) | `harness/front_diff.py`; `rnav version` against `go build`'s VCS stamping: `scripts/rs-version-check` |
| speed | `bench/bench_files.py`, `bench_readcmd.py`, `bench_writer.py`, `bench_edit.py`, `bench_changed.py` |

## CI during the migration

`.github/workflows/rust.yml` ran next to the Go CI:

- **rust** (Linux): `cargo build`, `cargo test`, `cargo clippy -D warnings`,
  then every differential in `scripts/rs-ci-diff` (a few minutes).
- **handoff** (Linux, macOS, Windows): the Go binary and the Rust front
  together through `scripts/handoff-test`: a heredoc `commit replace`, piped
  stdin, `/dev/null`, closed stdin and a tty, exit codes 0/1/2/3, non-UTF-8
  argv, a subdirectory cwd, a missing Go binary and `$RNAV_GO`, and the
  latency. Native commands off, as in a release.
- **native** (macOS, Windows): `scripts/rs-ci-diff --native` with the native
  commands on: the OS-dependent subset.

At the cutover rust.yml was folded into `ci.yml` and the differentials became
golden checks.

## The steps

Each step ended with its commands on `NATIVE` under the zero-diff rule; Go
kept working for everything not yet moved.

1. **The 16 parsers** (`SPIKE-parsers.md`) and **the index writer**
   (`SPIKE-writer.md`: symbol and name-posting sections, full indexes
   byte-identical).
2. **`files`, `orient`, `focus`**, plus index-driven search (an O(hits) query
   on a walk cache, instead of walking the repo on every query), on every OS.
3. **`refs`** and the comment/string/code classifier (`crates/refs`).
4. **Edits**: `plan`/`commit` `replace`, `insert`, `drop`, `create`, `set`,
   `rename` (votes and ballots), on the leanto-generated core.
5. **`changed`, `verify`, the front** (`help`, `version`, `install`), then
   the cutover: every command native, the goldens recorded from Go on each
   OS, and the Go code, `rnav-go`, the hand-off and `__ensure-index` deleted
   (`scripts/remove-go`, which also moved the workspace from `rust/` to the
   repo root).

## Release packaging during the migration

Each archive held `rnav` (Rust) and `rnav-go` (Go, the build releases had
always shipped, renamed). `go install github.com/jordw/rnav` gave the Go rnav
alone. `scripts/release-check` matched `rnav version` = `rnav-go version` =
`rnav <tag>` and ran `scripts/handoff-test` on the pair. Rust's `rnav
version` string, baked in by `build.rs`, reproduces what Go printed:
`rnav <RNAV_VERSION>` for a release, and for a dev build what `go build`
stamped from the checkout (`src/buildvcs.rs`). Linux builds chose glibc 2.17
over static musl, which measured 0–40 % slower on `files` and ~17 % slower on
a cold build.

## Platforms

Still how rnav runs on each OS (`SPIKE-step2-platforms.md`,
`SPIKE-step2-merge.md`); "as Go" below is the behaviour the goldens froze.

- `gopath.rs` is Go's `path/filepath` for both flavours (Clean, Join, Rel
  with Windows' case-insensitive compare, Dir, Base, IsAbs, VolumeName,
  EvalSymlinks with Windows' `toNorm` case normalisation), `os.Getwd` (`$PWD`
  on Unix only), `os.UserHomeDir` (`%USERPROFILE%` on Windows) and `rpath`.
  The repo root, the index dir key (sha256 of the root as Go resolved it),
  `--in` scopes and address arguments go through it, never through
  `fs::canonicalize` (realpath fixes case on macOS; on Windows it returns
  `\\?\` paths). Its golden tests (`crates/rnav/testdata/`) were recorded
  from Go's own Windows and Unix code.
- The walk cache (`walkcache.rs`) is on only where its freshness argument
  holds: Linux on ext2/3/4, xfs, btrfs, tmpfs, f2fs, zfs, overlayfs; macOS
  on apfs and hfs. Anywhere else (network and FUSE file systems, FAT, other
  Unixes, Windows) every query walks. The argument, per OS, is in
  `walkcache.rs` ("Which file systems").
- `fsx.rs` holds the calls that differ by OS: permission bits (Unix only),
  the index mapped on Unix and read on Windows (a mapping would block the
  writer's rename), mtimes, positional I/O and the rename retry on Windows
  sharing violations. Locks are `File::lock`/`try_lock`, which are
  `LockFileEx` on Windows.
- Windows specifics: results sort as Go's absolute OS paths did (`\` orders
  after digits and capitals, `/` before them); a junction is neither a link
  nor a dir (Go 1.23+'s ModeIrregular), so the walk admits it as a file and
  `Admits` refuses it; error texts are Windows' own (FormatMessage, US
  English); argv is the UTF-16 command line decoded as Go decoded it; output
  to a console replaces invalid UTF-8 rune by rune, as Go's console writer
  did.

## Known issues, documented and not fixed in the port

- **leanto's Rust backend** (the generator lives upstream; generated code is
  never edited by hand; details in `SPIKE-editcore.md`):
  - The generated `Cargo.toml` makes the `bigint` feature (num-bigint and
    friends) mandatory: `--no-default-features` does not compile.
  - The generated splice is quadratic in close-gap deletions per file:
    `skip` on a shared `Arc` list copies it. rnav routes around it
    (`crates/rnav/src/edit/splice_batch.rs`): a file with many close-gap
    edits is spliced in pieces of at most 64 edits, cut only where the
    pieces provably give the whole-file bytes (`SPIKE-step4c-rename.md`:
    50k deletions in one file commit in well under a second instead of
    minutes). The fix proper is a slice view for list suffixes in leanto's
    Rust backend, as its Go backend has.
  - The generated code trips `clippy::needless_late_init` (splice.rs), which
    is why `crates/editcore/leanto` is excluded from the workspace lint.
- **The walk cache trusts directory timestamps**, as git's untracked cache
  does, on the file systems listed under "Platforms" only: an entry added,
  removed or renamed moves its directory's mtime and ctime, and the clock is
  not more than 3 s ahead of the file system's (`walkcache.rs`). Other file
  systems walk on every query; `RNAV_RS_WALK=1` forces the walk anywhere. On
  Windows the cache is off, so `files` is not faster there than a walk.
- **Patching a large index** was at parity with Go, not faster
  (`SPIKE-writer.md`).
