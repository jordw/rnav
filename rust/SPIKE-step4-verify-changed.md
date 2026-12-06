# Step 4b: native `verify` and `changed`

`rnav verify` and `rnav changed` run in Rust on every OS when switched on
(`RNAV_RS_NATIVE=verify,changed`), byte-identical to Go on everything
checked here: stdout, stderr, exit code, and for `verify` the work tree and
RNAV_HOME files afterwards. Both are on `handoff::implemented()`, **not** on
`handoff::NATIVE` (the parent flips that). `verify.rs` is also the `--verify`
library the native commit paths (step 4a) call.

## What was built

| file | what | Go it ports |
|---|---|---|
| `crates/rnav/src/verify.rs` | `rnav verify` (`--detect`, `--save [cmd]`, `--related`, files) and the `--verify` library: verifyCommand, platformArgv/findShell, runSteps, detectVerify (with a small encoding/json reader for package.json), relatedTests, goPackages, the side-effect snapshot, failure parsing into addresses, logTail, last-verify.log, atomic `--save` | `internal/dispatch/verify.go`, `verify_shell*.go`, `verify_effects.go`, `verify_failures.go` |
| `crates/rnav/src/changed.rs` | `rnav changed` (every argument form, `--in`, `--json`), symbol diffs, moves, the tabwriter text output | `internal/dispatch/changed.go` |
| `crates/rnav/src/goexec.rs` | subprocesses as Go's os/exec runs them (below) | `os/exec`, `exec.LookPath` (Unix and Windows) |
| `crates/rnav/src/bstr.rs` | Go byte strings carried through this crate's `&str` path code losslessly | — |

Shared files, small and additive: `main.rs` (two match arms; `changed` runs
on a `PATCH_STACK` thread, as the parsers recurse), `handoff.rs` (+ verify,
changed in `implemented()`), `README.md` (status line, two harness rows, the
layout row), `scripts/rs-ci-diff` (step 6), `.github/workflows/rust.yml`
(`fetch-depth: 0` on the two checkouts that run rs-ci-diff, so `changed` sees
this repo's history).

### The seam for the commit paths (step 4a)

Documented at the top of `verify.rs`:

```rust
let (args, mode) = verify::take_verify(&args, o)?;   // first, as Go's takeVerify: exit 2 on --verify=<bad>
// ... plan; verify::warn_generated(&root, "plan touches" | "edited", &files, o); apply ...
verify::run_verify(&root, mode, &changed, o)?;        // last
```

`run_verify` writes the command's buffered stdout/stderr out before the check
starts (Go had printed them; a check can run for minutes, and a kill must not
lose the commit's report), runs the check, appends its report to `o.stderr`,
and returns `Err(Exit(3))` (no check configured; edit applied), `Err(Exit(1))`
(check failed, or no sh on Windows for a hook) or `Ok(())`. `root` is mustWd's
root; `changed` are the touched files, absolute or root-relative, as Go's
callers pass them. `generated_why`, `rel_path`, `shell_addr`, `must_wd`,
`check_flags`, `take_flag` and `atomic_write` (atomic.WriteFile) are public too.

### How subprocesses are run (goexec.rs)

Go's output depends on details of os/exec, so they are reproduced:

- **Lookup**: exec.LookPath in rnav's own process: on Unix the first
  executable in $PATH (`faccessat(AT_EACCESS)`, then mode bits), an empty
  element is ".", a relative hit is refused (ErrDot); on Windows PATHEXT, and
  `.\name` only when $PATH has nothing.
- **argv[0]** is the name as given (`git`, not `/usr/bin/git`), via `arg0`.
- **Environment**: `Env == nil` with a `Dir` sets `PWD` to the absolute dir on
  Unix (exec.Cmd.environ; git reads PWD); the check's explicit Env
  (os.Environ() + RNAV_CHANGED_FILES/RNAV_RELATED_TESTS) leaves PWD alone.
- **stdin**: nil is the null device; gitIn's strings.Reader is a pipe closed
  once written.
- **CombinedOutput**: one pipe for both streams (`std::io::pipe`), so the
  check's interleaving of stdout and stderr is kept.
- **cmd.exe** (Windows, no sh found): Go's raw command line
  `cmd.exe /d /s /c "<line>"` through `raw_arg`.
- **Errors**: `exit status N`, `signal: killed` (+ ` (core dumped)`),
  `exec: "git": executable file not found in $PATH`, `fork/exec <p>: <errno>`,
  `chdir <dir>: <errno>`; Unix errno texts as Go prints them (`is a
  directory`, not Rust's `Is a directory (os error 21)`).

## Verification

### `changed` (scripts/rsdiff: Go vs RNAV_RS_NATIVE=changed)

- `rust/rsdiff/mkcorpus-changed.sh DIR` builds a history (tags c1..c9, a side
  branch and merge, an empty commit, a submodule added and moved), plus
  sibling dirs: not a repo, an unborn repo, and a depth-2 shallow clone. It
  holds: the root commit; body edits, pure line shifts, a nested method edit;
  a rename with an edit (R), a rename to another extension, deletes; binary
  edits and adds (numstat `-`); a mode-only change; a file turned into a
  symlink (T, folded into M); overloads (Java, TS) paired positionally;
  duplicate names (line-span addresses); a function moved between files
  (moved to/from); Go receivers, Ruby modules, Python classes, YAML step
  labels (quoted addresses), ERB; a 2,100-line body rewrite (lineDiff's raw
  fallback, n·m > 4M); CRLF; names with spaces, quotes, `ü`, and a byte that
  is not UTF-8 (in a file name and in a symbol name).
- `rust/rsdiff/changed-synthetic.txt` (116 commands): every argument form
  (`<rev>`, `a..b`, `a...b`, empty sides, `--since`, `--in` relative,
  absolute, `..`, a file, nonexistent, from subdirs), all error paths (unknown
  revisions, root^, a blob rev, two revs, unknown flags, `--since` without a
  value, `--`, `-`), inside the submodule, the shallow clone (HEAD~1 is a
  grafted root: `(root)`), `.git` and `.git/refs` as cwd, the non-git dir,
  the unborn repo; detached HEAD; then the work tree mutated: unstaged and
  staged edits, deleted files, untracked text and binary files, ignored
  files, intent-to-add, a staged rename, a mode change, a tracked file
  replaced by a symlink, a tracked symlink to a directory (`read …: is a
  directory`, exit 1) and a dangling one (`open …: no such file or
  directory`), a nested untracked repo (`nested/`), a merge conflict
  (unmerged paths), and the restore.
- `rust/rsdiff/changed-rnav.txt`: this repo's history (root commit, the
  latest merge and its second parent, ranges, `--in` from subdirs).
- `rust/rsdiff/gen_changed.py <repo> <n> <seed>`: random commands over a
  repo's own history (commits incl. merges and roots at 7/9/12/40-char
  hashes, `HEAD~n`, ranges both ways, `--since`, `--json`, `--in` with dirs,
  files, `$corpus` absolute paths and `.`/`..`, subdirectory cwds).

| corpus | lists | commands | identical |
|---|---|---:|---|
| synthetic history | changed-synthetic | 116 | all |
| this repo (250 commits) | gen_changed 300, seed 1 | 301 | all |
| this repo | changed-rnav + gen_changed 40 (rs-ci-diff step 6) | 66 | all |

Also checked: with `RNAV_GO=/nonexistent` the Rust side still answers
(nothing is handed to Go).

### `verify` (rust/rsdiff/verify_diff.py)

rsdiff runs Go then Rust in one corpus, which a command that writes files
cannot use. verify_diff.py builds each fixture once, then for each binary
copies it to the **same path** with the same fresh RNAV_HOME, runs the
case's commands, and compares stdout, stderr and exit of each command, the
work tree afterwards (bytes, modes, symlink targets; `.git` excluded) and
the RNAV_HOME files (`last-verify.log`, `root.txt`). The Rust side runs with
`RNAV_GO` pointing nowhere, so a hand-off would fail rather than match.

Cases (61 fixtures, 145 commands; 267 checks with each fixture's tree and RNAV_HOME): nothing configured (exit 3) with every
detectVerify branch (rails ± compose web/app/neither, CRLF compose lines,
rspec, npm/pnpm/yarn/bun/bun.lockb, the `npm init` placeholder, invalid
JSON, a non-string test script, `Scripts`/`SCRIPTS` keys merging, a later
`null`, `\u` escapes and lone surrogates, tsconfig, Cargo, Swift, Python,
Makefile with and without a test target); `--detect` with each source
configured (hook, RNAV_VERIFY_CMD, whitespace-only RNAV_VERIFY_CMD, go.mod,
hook that is a directory); `--save` given, detected, nothing detected, flags
inside the command, `.rnav` being a file, overwrite, then running the saved
hook, from a subdir; every unknown-flag form; RNAV_VERIFY_CMD passing,
failing quietly, without a trailing newline; the env the check sees
(RNAV_CHANGED_FILES, RNAV_RELATED_TESTS, cwd) incl. relatedTests for Ruby,
lib/, ERB views, Python, TS/JS/Vue, test files mapping to themselves, and a
saved hook with `--related`; a hook that is not executable, a directory, a
symlink, dangling; failure parsing: go/compiler `file:line[:col]`, `./` and
backslash paths, a drive path, bare test names resolved through
`git ls-files`, ambiguous basenames narrowed by the changed files' dirs,
vendored and `../` paths, missing files, tsc `file(l,c)`, Python tracebacks,
pytest node ids with params, a line number past i64 (saturated, as Atoi),
line 0, duplicates, a YAML label (quoted address), a source line over 100
bytes cut inside a rune, a binary file, no enclosing symbol, several hits on
one line, CRLF output, bytes that are not UTF-8, `\v`/`\f` (Go's `\s` has no
`\v`), more than 12 locations, more than 60 lines (log tail +
`last-verify.log`), a 4 MiB line (bufio.Scanner stops there, as in Go) and
one byte under, a check killed by SIGKILL, outside a git repo, from a
subdirectory; side effects: tracked files modified (go.sum, a `DO NOT EDIT`
header, `.min.js`, names with a space and a quote → shell-quoted discard
line), more than 8 untracked created, untracked deleted, a dirty file
restored, a tracked file deleted, a name that is not UTF-8; the built-in
`go vet ./...` passing and failing, and `--related`'s `go test <pkgs>` step
failing (its run time normalized: the one non-deterministic field).

Result: **267 checks, 267 identical.**

File safety of `--save` (atomic.WriteFile: a 0600 temp file
`verify.<random>.tmp`, write, fsync, rename, chmod 0755):

- **crash**: 100 rounds of `kill -9` at a random point while a ~100 KB hook
  is replaced (73 landed mid-run): the hook was always the old or the new
  script, never torn or missing. A kill can leave the temp file, as Go's can.
- **race**: 10 rounds of 4 Go and 4 Rust saves of different scripts at
  once: the hook is always exactly one of them, mode 0755, no temp file left.

Neither command takes a lock in Go (`changed` only reads; `verify` writes the
hook atomically and the log with a plain write), so there is no lock
protocol to share.

### Gates (Linux arm64, 2026-12-06)

`go test ./...`, `go vet`, gofmt, `cargo fmt --check`, `cargo clippy
--workspace --all-targets -D warnings`, `cargo clippy -p rnav --all-targets
-D warnings` for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`, `cargo
test` (new unit tests: Go's TestFindShell/TestPlatformArgv cases with
Windows path rules on any host, cmdExeLine, the scanner limit, Atoi
saturation, logTail, the package.json reader, name-status/numstat parsing,
LCS, exit/signal texts, PWD and argv[0], the 4a seam), and the full
`scripts/rs-ci-diff`: every step passed, step 6 included, except two that
were mine to fix and are fixed (rerun: identical): the `is a directory`
errno text, and a list line (`ln -sf` over a symlink to a directory needs
`-n`). The shared-home `files --in-loop` step differed by one file in that
run because I created `rust/bench_changed.py` while it ran (after its
sidecar was built); rerun alone, 102/102. A second full `scripts/rs-ci-diff`
on the final commit: **all differential checks passed** (step 6: 66 + 116
`changed` commands identical, verify_diff 267/267, crash 40 rounds / 0 torn,
races clean).

**Not run here: macOS and Windows.** `rs-ci-diff --native` (steps 1, 2, 5,
6) runs there in CI; zero diffs on those OSes is claimed only once that job
is green. Windows specifics worth watching: Git Bash's `sh` is found on PATH
by both; mkcorpus-changed.sh's symlinks become copies under MSYS (both sides
see the same tree); the cmd.exe path (no sh at all) is covered by unit tests
only.

## Go behaviour matched (logged, not fixed)

1. `rnav verify` drops every argument spelled `verify`, so a file of that
   name cannot be passed as a changed file.
2. `verify --save` checks no flags and silently drops `--detect` and
   `--related` from the saved command (`verify --save --bogus --related`
   saves `--bogus`).
3. A check that cannot start (not executable, missing interpreter) is
   `verify: FAILED (<label>)` with an empty log: the exec error is not shown.
4. `--related` maps a Python file at the root to `./test_x.py` (a `./`
   prefix), from `path.Dir`.
5. A line number past i64 saturates (`a.go:9223372036854775807`); line 0
   with no symbol prints `a.go:` as the address.
6. A tracked file the work tree holds as a symlink is diffed through the
   link: a symlink to another file shows that file's symbols; to a
   directory, `changed` fails (exit 1, `read …: is a directory`); dangling,
   `open …: no such file or directory`.
7. An unmerged path (merge conflict) is `M` with the conflict markers'
   duplicates as non-unique names (line-span addresses).
8. A `--since` given last with no value is `unknown flag --since` (exit 2).
9. go test's run time is part of the failure log (the only field the
   harness normalizes).
10. A check that leaves a background process holding its output pipe keeps
    rnav waiting until that process exits (Go waits for EOF too); there is
    no timeout in Go's verify, so none here.

## Not matched, by design

- **Windows, the check's argv[0]**: Go's command line starts with the bare
  name (`sh`, `go`), Rust's with the resolved path (Rust's Command always
  puts the program first). The parsed arguments are the same; only a check
  that prints its own `$0` shows it.
- **A symbol starting past its file's last line**: Go's `make([]bool, n)`
  with a negative n panics (a crash with a stack trace); Rust skips the
  cut. No parser produces such a span on any input here.
- **bstr**: a name containing one of the 256 code points U+10FF00..U+10FFFF
  (unassigned, private use) would print as raw bytes. None in any list.

## Benchmarks

`rust/bench_changed.py`, Linux arm64, 2 vCPU, interleaved, median wall ms.
Both are bound by the git processes (`changed`) or the check (`verify`);
this is what rnav adds.

This repo (250 commits, 1,224 files):

| command | Go | Rust | Go/Rust |
|---|---:|---:|---:|
| `changed` (clean tree) | 60.3 | 54.5 | 1.11 |
| `changed HEAD` | 66.9 | 65.8 | 1.02 |
| `changed HEAD~10..HEAD` | 230.9 | 194.8 | 1.19 |
| `changed HEAD~100..HEAD` | 2,724.9 | 2,192.2 | 1.24 |
| `changed --since <root>` | 276.5 | 187.3 | 1.48 |
| `changed --since <root> --json` | 269.5 | 203.7 | 1.32 |
| `changed <root>` | 32.9 | 30.1 | 1.09 |

The synthetic history: `changed c4` (the 2,100-line rewrite) 23.9 / 22.8,
`changed --since c1` 66.2 / 70.8, `changed c1..c9 --json` 55.6 / 53.0.

`verify` around a trivial check (`RNAV_VERIFY_CMD=true`, two `git status`
snapshots): 22.4 / 16.4 ms; with `--related` and files 27.3 / 16.9; a
failing check whose log names two files (parse, `git ls-files`, symbol
resolution, last-verify.log) 33.0 / 31.3; `verify --detect` 1.9 / 1.1.

## Left for later

- `NATIVE` stays empty (the parent flips it, after the macOS and Windows
  `native` jobs are green).
- The commit paths' `--verify` (4a) call `verify::run_verify`; until they
  land, `--verify` runs inside Go's commits.
- `goexec.rs` and `bstr.rs` are general: `refs`/edits that shell out or
  print git paths can reuse them. `verify::must_wd`/`check_flags`/`take_flag`
  duplicate small helpers of `files.rs`/`readcmd.rs`, kept separate as those
  belong to other agents this round.
