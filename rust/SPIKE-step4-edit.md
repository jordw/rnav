# Step 4a: the edit engine, and replace / insert / drop (ranges) / create

Log of step 4a (rust/README.md, "Next steps"): the edit transaction and the
single-file edit commands in the `rnav` binary, byte-identical to Go.
`handoff::NATIVE` is untouched; `plan` and `commit` are in
`handoff::implemented()` and run natively with `RNAV_RS_NATIVE=plan,commit`.
Dates are 2026-12-06 (VM clock, UTC). Host: Linux arm64 VM.

## What runs natively

`crates/rnav/src/edit/` (3,379 lines with tests and comments):

| module | Go it ports |
|---|---|
| `txn.rs` | internal/edit: Transaction (lock, validate-all against the plan-time hash, splice, backup + fsync, temp + fsync, chmod, rename, dir fsync, rollback), filelock*.go (`lockFiles`, `ReadLocked`), eol.go, edit.go; internal/atomic (`WriteFile`, `Rename` via fsx); os.MkdirAll/CreateTemp/Rename error texts |
| `plan.rs` | internal/plan: ParseEdits, ReplaceBatch, Replace, rangeEdit (Drop, ReplaceRange), Insert, readSource (read.go: one read per file, hashed; a failed read retried under the commit lock), AdaptEOL, UnescapeCandidates, inScope/normScope, Apply |
| `diff.rs` | edit/diff.go and spans.go (UnifiedDiff, ChangedLineSpans, ChangedRuns, Myers), moved from spike C |
| `cmd.rs` | internal/dispatch: runPlan/runCommit's replace, drop, insert, create; replace_batch.go (batchEdits, targetedBlocks, pipedStdin, runReplaceBatch, escapeHint, snapshot, afterCommit, reportTouched, srcSymbol, showChanges); symedit.go (resolveEditAddr, symbolScope, commitSymbolReplace, runCommitInsert, insertPoint, leadingStart); loadArg, takeScope/rebaseArg/cutAddr, checkCmdFlags, warnGenerated/generatedWhy, focusLines |

Every form of the brief runs in Rust: `plan`/`commit replace` with heredoc
blocks, `<<<<<<< <path>` scopes, `--edits @file|@-`, `--old/--new` with
`@file`/`@-`/`@@`, `--all`, `--in file:Symbol` (whole symbol, with the
doc-comment rules; `--old` inside it; blocks on stdin), `--in file:lo-hi`
(`--new` or blocks), the plan previews (unified diffs, the hunk table, the
range listing); `commit insert --after|--before file:Symbol|file:N|file`;
`plan`/`commit drop --in file:lo-hi`; `commit create`.

Symbols come from the parsers crate (`extract::parse_symbols`, Go's
ondemand.Parse + resolveReceivers) on a big-stack thread, as orient/focus do:
GetSymbol's choice rule is ported in `cmd::get_symbol`, and resolving a
symbol makes the repo's RNAV_HOME dir and `root.txt` as Go's NewOnDemand
does. No index is read or written by these commands, as in Go.

### What is handed to Go, and when

Before anything is read or written, `edit::cmd::run` hands the whole
invocation to `rnav-go` (`handoff::hand_off`, the same argv) for:

- any other `plan`/`commit` subcommand (`rename`, `set`: later steps);
- `drop` with `--match` anywhere in its args (step 4c);
- a commit with `--verify` or `--verify=…` (step 4b, see the seam below);
- an argument used as a path that is not UTF-8 (text values, `--old`,
  `--new`, `--content`, `--edits`, may be any bytes);
- a host where the big-stack thread cannot start.

After stdin was read (a heredoc), one more case: a walk that met a path that
is not UTF-8 (this port keeps paths as `String`) hands off before any write,
and Go gets the same bytes on its stdin: they are put on fd 0 (Windows:
STD_INPUT_HANDLE) as an unlinked temp file, which Go's pipedStdin and `@-`
read exactly as they read the pipe or file that held them. Checked by hand
with a heredoc batch replace in a repo holding `b\xff.txt`: same stdout,
stderr (but the wrapper's own line), exit code and files as Go. Once a file
is written nothing hands off (a flag guards `exit`), so Go never applies an
edit twice.

### The seam for step 4b (`--verify`)

`edit/cmd.rs` has the three places 4b fills in:

- `verify_seam(args)`: today true for `--verify`/`--verify=…`, which hands
  the commit to Go; 4b makes it false;
- `take_verify(args)`: today returns the args unchanged (verify off); 4b
  returns `(args, mode)` as Go's takeVerify does (and its `--verify=bogus`
  exit 2);
- `run_verify(root, changed)`: called where Go calls runVerify (the end of
  afterCommit, and `commit create` with `[abs]`); 4b replaces it with the
  library call, passing the mode.

## Verification

All on this Linux VM. macOS and Windows: clippy only (below); the `native`
CI job now runs step 6 of rs-ci-diff there.

**CLI oracle** (`rust/crates/editcore/difftest/oracle.py`, spike C's, now on
the `rnav` binary). Each case is a 1–4 step sequence on a fresh copy of a
generated tree (corpus files keep their language, so symbols, "now:" and
`[Sym]` run the parsers; CRLF, mixed endings, no final newline, a BOM-free
UTF-8 mix, invalid UTF-8, read-only and executable files, symlinks to a file
and a dir, generated files, a nested repo, gitignored files, a 1 MiB file);
stdin as a file, a pipe, or an idle pipe. Compared per step: stdout,
stderr, exit code, every file's bytes, mode and symlink target, plus what
the run wrote outside the tree: RNAV_HOME (`root.txt`) and the lock files
under TMPDIR (their names are Go's lock key). Random temp-file names in
error messages are normalised (random in Go too).

| run | corpus | steps | native | diffs |
|---|---|---:|---:|---:|
| seed 1, 300 cases | internal, docs, parsers/src | 432 | 417 | 11 → fixed (classes 1, 2) |
| seed 2, 150 cases | same | 232 | 228 | 0 |
| seed 11, 3,000 cases | + kubernetes pkg, staging | 4,449 | 4,323 | 12, all the temp-name class (harness) |
| seed 21, 3,000 cases | same | 4,504 | 4,364 | **0** |
| seed 22, 3,000 cases | same | 4,576 | 4,445 | **0** |

The rest of each run was handed to Go on purpose (`--verify`, `drop --match`).

**Mutation lists** (`scripts/rsdiff-edit`, new): a list is one sequence on a
fresh copy, every line compared (output, exit, whole tree), with orient and
focus native too, so reads check what the edits wrote.
`rust/rsdiff/edit-synthetic.txt` on `mkcorpus-edit.sh`'s corpus: 82/82
identical (Go exit codes 53×0, 18×1, 11×2), covering every form above, edits
through a symlink, a read-only file, a generated file, CRLF and mixed files,
a BOM, `#define` above a doc comment, decorators, YAML addresses, a
basename in two dirs, cwd in a subdir, conflicting and dependent blocks, an
edit of text an earlier line changed, `!` mutations between steps, escape
hints. `edit-rnav.txt` on a copy of HEAD: 21/21.

**Crash safety** (`scripts/rs-edit-crash`, new). Seven commits (a 3-file
batch with CRLF and a 0755 file, a symbol replace, a range drop, an insert
through a symlink, a repo-wide `--all`, two creates). (1) Rust aborts at
every step of each commit (`RNAV_RS_CRASH_AT=N`, a test hook in `txn.rs`:
after the lock, each file's backup, temp, chmod, rename, dir sync, each
backup removal; create: after the temp, before the rename): 63 crash points,
each file afterwards exactly its old or its new bytes, modes and symlinks
kept, nothing else in the tree but Go's leftovers (`.rnav-backup-*`,
`.rnav-edit-*`, `<base>.*.tmp`). (2) After each crash, Go and Rust re-run the
commit on copies of the crashed tree: identical (leftover backups are
ordinary files to both walks). (3) 140 random SIGKILLs of Go and of Rust:
same invariants, 0 failures.

**Concurrency.** `e2e_test.go`'s `rnav()` runs every other process with the
Rust binary when `RNAV_E2E_RUST` is set (Rust hands back to the test binary
for what it does not run). `TestConcurrent_*` then has Go and Rust
processes committing to the same file at once through the same lock files:
passes, with refusals ("splice failed", the hash guard) and retries on both
sides (e.g. 10 A, 14 B), no lost edit, no leftovers. The whole root e2e
suite also passes mixed.

**Unit tests** (`cargo test`): EOL rules, Go's HashBytes, a commit through
CRLF conversion and a refused stale hash with nothing left behind,
ParseEdits, rangeSpan, dropLine, address parsing, shellAddr, the
leading-line and preprocessor rules.

**Gates**: go test ./..., gofmt, cargo fmt --check, `cargo clippy
--workspace --all-targets -D warnings`, and `cargo clippy -p rnav
--all-targets -D warnings` for x86_64-pc-windows-msvc and
aarch64-apple-darwin: clean. Full `scripts/rs-ci-diff`: see the report.

## Diff classes found

| # | class | cause | fix |
|---|---|---|---|
| 1 | `%q` of U+0378, U+FFFE, U+10FFFF, U+2028 … printed raw | `gocompat::quote` used an IsPrint approximation (a TODO since step 2) | spike C's exact table (`isprint_table.rs`, dumped from Go by tools/isprintdump) moved into the rnav crate; `gocompat::quote` uses it, so `files`/`orient`/`focus` messages are exact too |
| 2 | `commit create <dir>`: "is a directory" vs Go's "file exists" | Go's os.Rename refuses a rename over a directory itself, with EEXIST (os/file_unix.go) | `txn::rename` makes the same Lstat check before fsx::rename |
| — | oracle hung | harness: an idle pipe with an explicit `@-` waits forever, in Go as in Rust | idle-stdin runs are cut at 3 s and compared as "timeout" |
| — | temp names in messages | harness: os.CreateTemp names are random | normalised before comparing |

## Go behaviours matched (not fixed; worth knowing)

- `commit replace --in file:Sym --old … --new …` keeps the literal's hunks
  by byte span alone: with a basename scope that also matches another file,
  that file's hunks inside the same byte span are kept too.
- `plan`/`commit replace --in file:Sym` with edit blocks applies them to the
  whole file, not the symbol; and a symbol that does not resolve prints
  `rnav commit replace:` even under `plan`.
- `commit create` writes mode 0600 (atomic.WriteFile chmods its temp) and
  replaces a symlink with a regular file; parent dirs are made 0700.
- `commit insert`'s line count is `Count(TrimRight(content, "\n"), "\n")+1`.
- Range previews read through `focusLines`, so their read error says
  `rnav focus:`.
- A batched replace converts a whole file's line endings to its dominant one
  (WithLineEnding on a whole-file hunk), untouched lines included (spike C).
- An explicit `@-` on an idle pipe waits forever (pipedStdin's 300 ms probe
  only guards the implicit read).

## Benchmark

`python3 rust/bench_edit.py <kubernetes, shallow clone of 2026-12-06> 5
<rnav-go> <rnav>`: wall ms, median (min) of 5, Go and Rust alternating on one
warm tree; commits are undone after each run. Biggest file:
pkg/generated/openapi/zz_generated.openapi.go.

| case | Go ms | Rust ms | Go/Rust |
|---|---:|---:|---:|
| plan replace --old ZZZ_NOPE (walk + read every file) | 1200 (725) | 570 (493) | 2.10x |
| plan replace --old kubernetes --all (many hunks) | 5045 (3783) | 2841 (2718) | 1.78x |
| plan replace, 3 blocks --all --in pkg/kubelet (whole-file diffs) | 1050 (1025) | 831 (823) | 1.26x |
| commit replace --in <biggest .go>:<func> --old/--new | 425 (384) | 324 (317) | 1.31x |
| commit insert --after <biggest .go>:<func> | 157 (95) | 134 (124) | 1.18x |
| commit replace --in pkg/kubelet --all (walk + ~100 files written) | 1744 (1189) | 1765 (1083) | 0.99x |
| commit create (atomic write) | 6 (6) | 4 (2) | 1.65x |

Commits are fsync-bound (both make the same syscalls), so Rust buys little
there; the walk and the plan side are 1.3–2.1× faster.

## leanto's quadratic close-gap splice

Routed around, not fixed: it does not bite this step. `replace` and
`insert` never set close-gap, and `drop --in a range` sets it on one edit
per file, so the generated `fwd` loop's `skip` copy is O(1) edits long.
`drop --match` (step 4c) puts many close-gap deletions in one file and will
meet it; the fix belongs in leanto's Rust backend (a slice view for list
suffixes, as its Go backend has), generated code is never edited by hand.

## The spike crate, merged

`crates/editcore` keeps only what is not a command: the generated core
(re-exported), `coredump` and `difftest/` (core_diff.py; oracle.py now on the
`rnav` binary). Its replace path (`cli.rs`, `plan.rs`, `txn.rs`, `diff.rs`),
its copies of `walk`, `gitignore`, `gomatch`, `gostr` and `tabwriter`, and the
`rnav-replace` binary are gone: the rnav crate's walk (Go's codeindex walk),
gopath (both path flavours), fsx (Windows rename retry, modes), gocompat and
tabwriter replace them, so the edit path is portable. The Unix-only bits
left are behind cfg: getuid, the rename-over-directory check, dir fsync.

## Left

- macOS and Windows: only cross-compiled clippy here; the `native` CI job
  runs step 6 (oracle, rsdiff-edit, rs-edit-crash, mixed e2e). Expected
  Windows-only differences to watch: the read-only attribute on a rename
  target (Go retries ~1 s, as fsx does), symlink creation in the harnesses
  (skipped when refused), Git Bash path spellings in rsdiff-edit lists.
- Windows rename: std's `fs::rename` retries an ACCESS_DENIED
  MoveFileExW with `FileRenameInfoEx` (POSIX semantics), which replaces a
  read-only target, or one open without FILE_SHARE_DELETE, that Go's
  `os.Rename` refuses. The edit path therefore calls MoveFileExW itself
  (`txn::move_file_ex`, Go's backoff on 5/32/33). `fsx::rename`, which the
  index writer shares, still uses std's: the index files are never
  read-only, but its behaviour under a reader holding the index open may
  differ from Go's on Windows (not checked here; a candidate for step 2's
  owners).
- `--verify` (4b), `drop --match` (4c), `rename`/`set` stay with Go.
- Non-UTF-8 paths are handed to Go (as everywhere in the port).

# Step 4b, part 2: `--verify` on the native commits

Dates 2026-12-06 (VM clock, UTC), Linux arm64 VM. `handoff::NATIVE`
untouched.

## What changed

- **No more hand-off for `--verify`.** `verify_seam` is gone; every commit
  form above runs `--verify`, `--verify=all` and `--verify=related` in Rust,
  and `--verify=<other>` exits 2 with Go's message.
- **One output model on top of the other.** `edit/cmd.rs` keeps its
  `out`/`err` buffers and `exit()`; `with_out` lends them to verify.rs as an
  `Out` (moved in, what is left moved back). `take_verify` calls
  `verify::take_verify` (the mode kept in a static for the commit tail, as
  Go passes `verify` down); `run_verify` (afterCommit's last call, and
  `commit create`) calls `verify::run_verify`, which writes the command's
  output so far before the check starts, as Go had printed it, and exits 1
  (failed, or no sh for a hook on Windows) or 3 (no check configured, the
  edit applied) through `exit()`. Exit 0 otherwise.
- **One warnGenerated.** cmd.rs's copies of `GENERATED_NAMES`,
  `generated_why` and `warn_generated` are gone; the "plan touches" and
  "edited" warnings come from `verify::warn_generated`.
- **fsx::rename is Go's os.Rename on every OS** (the flagged item). The
  index writer, `verify --save` and the edit transaction now share one
  implementation: Unix, the EEXIST check over a directory (moved from
  txn.rs); Windows, `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` on
  `fixLongPath`'d names (moved from txn.rs, plus Go's `addExtendedPrefix`,
  which txn.rs's version lacked: it fell back to std for names of 248 bytes
  or more), under atomic.Rename's backoff on errors 5/32/33. So the index
  writer no longer replaces a target held open without FILE_SHARE_DELETE
  (or read-only) that Go would refuse and retry: it now retries and fails
  exactly as Go. Go skips the prefix when its process is long-path aware;
  a Rust process is not, so it always prefixes, which names the same file.
  Windows-only unit tests (run by the `native` CI job's `cargo test -p
  rnav`): Go's TestAddExtendedPrefix cases verbatim, and a rename over a
  read-only target and over one open without FILE_SHARE_DELETE refused
  (ERROR_ACCESS_DENIED / sharing violation, after the ~1 s retry), then a
  rename into a dir past MAX_PATH.

## Harnesses

- **oracle.py**: each generated tree gets a check (`setup_verify`): none
  (exit 3), none but a detectable one (Makefile, package.json, Cargo.toml),
  a `.rnav/verify` hook (passing; failing with go/tsc/Python addresses,
  missing files and `./` paths; echoing RNAV_CHANGED_FILES /
  RNAV_RELATED_TESTS / pwd; sleeping 1 s; editing tracked and untracked
  files, passing or failing; interleaving stdout and stderr with no final
  newline; `kill -9 $PPID`, which checks the output was written before the
  check ran; not executable), RNAV_VERIFY_CMD (six commands: passing,
  failing, blank, slow, one that edits a file), or `go vet ./...` via a
  go.mod (GOFLAGS=-p=1, so its output order is fixed). Half the trees are
  real git repos, so the side-effect report runs; their `.git` is left out of
  the tree comparison (git status rewrites its index's stat data).
  `--verify`, `--verify=related`, `--verify=all`, `--verify=bogus` go on
  every commit form (insert, drop, create, symbol and range replaces too),
  a quarter of the cases. go test's run time and `(cached)` are normalised.
  Trees are now 8 cases each (was 25), so more setups are seen per run. The
  output adds `verify_setups` and `verify_outcomes`. Harness fix: the
  counting wrapper (RNAV_GO on the Rust side) now dies by SIGKILL when its
  Go child did, instead of exiting 255.
- **rsdiff-edit**: `&<bash line>` runs a line as is, with `"$B"` for rnav,
  so a line can set RNAV_VERIFY_CMD or GOFLAGS. `edit-synthetic.txt` gains
  27 lines (from a clean tree): exit 3 with and without a detected check, a
  bad `--verify=`, `--verify=related` from a subdir, RNAV_VERIFY_CMD passing,
  failing with addresses, blank, slow, writing a file, a repo-wide `--all`
  under verify; `.rnav/verify` beating RNAV_VERIFY_CMD, a hook editing
  tracked (a generated one included) and 9 untracked files, a related hook,
  a hook that is not executable, a hook killing rnav; then `go vet ./...` via
  a go.mod, failing with an address, passing with `go test ./other`
  (related), and on a created file. `edit-rnav.txt` gains `go vet ./...` on
  this repo failing (a renamed exported func) and `--verify=related`'s
  `go test ./internal/atomic`, and a hook run from a subdir. That costs
  about two minutes (two whole-repo vets per side).
- **Concurrency e2e**: `TestConcurrent_CommitsWithVerify`: two processes
  (Go and Rust alternating under RNAV_E2E_RUST) commit to one file with
  `--verify`, a slow hook appending to a log: every landed commit says
  `verify: OK (.rnav/verify)` and ran exactly one check, a refused one ran
  none, no edit lost.

## Results

CLI oracle (Go vs `RNAV_RS_NATIVE=plan,commit`; RNAV_GO is the counting
wrapper, so a hand-off is seen):

| run | cases | steps | with --verify | handed to Go | diffs |
|---|---:|---:|---:|---:|---:|
| seed 2 (first wiring) | 400 | 583 | 134 | 5 | 0 |
| seed 21 | 2,000 | 3,054 | 771 | 13 | 1 → 0 (harness: the wrapper's exit after a SIGKILL) |
| seed 21, after both fixes | 2,000 | 3,054 | 771 | 11 (all `drop --match`) | **0** |
| seed 22 | 1,500 | 2,268 | 575 | 14 (all `drop --match`) | **0** |

Seed 21's verify steps: 99 FAILED (exit 1), 57 OK, 56 NOT RUN (exit 3),
86 bad `--verify=` (exit 2), 21 killed mid-check by the hook (-9), the rest
edits refused before any check (exit 1/2, as Go). Setups seen: 135 trees
with a hook, 42 RNAV_VERIFY_CMD, 27 go vet, 46 none/detect.

One real fix found on the way: `paths_utf8` (the hand-off check for
arguments that are not UTF-8) ran before `--verify` was stripped, so
`--old --verify <bytes>` took `--verify` as --old's value and the text as a
path, and handed the commit to Go. Go's takeVerify strips it first; so does
`paths_utf8` now. (Output was identical either way; the hand-off was not
needed.)

rsdiff-edit: edit-synthetic.txt 102/102 identical (Go exits 59×0, 25×1,
13×2, 4×3, 1×-9), edit-rnav.txt 24/24. Concurrency e2e mixed
(RNAV_E2E_RUST): all `TestConcurrent_*` pass, the new one with retries on
both sides (e.g. 0 A, 2 B refused and retried).

Gates: go test ./..., go vet, gofmt, cargo fmt --check, cargo clippy
--workspace --all-targets -D warnings, cargo clippy -p rnav --all-targets
-D warnings for x86_64-pc-windows-msvc and aarch64-apple-darwin, cargo test:
clean. Full `scripts/rs-ci-diff`: **all differential checks passed** (every
step; step 6's oracle 235 steps, 61 with --verify, 0 handed to Go, 0 diffs;
rs-edit-crash clean; verify_diff 267/267). That run was on the binary before
the `paths_utf8` fix; after it the oracle (seeds 21, 22), rsdiff-edit and
the mixed e2e were rerun as above.

## Go behaviours matched, worth knowing

- A check that edits files while another rnav commits reports the other
  commit's writes as its own side effects (the snapshot is the whole tree's
  git status); in Go too.
- `drop --match … --verify` still goes to Go (step 4c) with the rest of the
  invocation.

## Left

- A path containing U+10FF00..U+10FFFF (valid UTF-8) is read by verify.rs
  as a bstr escape: the generated-file check and RNAV_CHANGED_FILES would
  see another name (SPIKE-step4-verify-changed.md, "bstr"). Not in any list.
- macOS and Windows: clippy here; the `native` job runs the oracle,
  rsdiff-edit (the `&` lines need bash, which Git Bash has; the `kill`
  hook is left out of the oracle on Windows) and the Windows-only fsx
  tests.
