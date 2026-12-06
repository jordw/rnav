# Step 5-1: the front natively — `help`, `--help`, the usage text, `version`, `install`

Everything rnav prints that is not a command's work now runs in Rust when
switched on (`RNAV_RS_NATIVE=help,version,install`), byte-identical to Go on
everything checked here: stdout, stderr, exit code, and for `install` the
files it leaves (bytes, modes, symlinks). The three names are on
`handoff::implemented()`, **not** on `handoff::NATIVE` (the parent flips
that). The "`rnav <command> --help` always goes to Go" special case in
main.rs is gone: such an invocation is now the `help` key, native when
`help` is on.

## What was built

| file | what | Go it ports |
|---|---|---|
| `crates/rnav/src/front.rs` | `native_key` (which allow-list name argv falls under, in main.go's order), the usage text, `help [topic]` with aliases, `help all`, `help <command>`, `<cmd> --help`, unknown commands, `version` | main.go: main, runHelp, printCommandHelp, printSurface, helpAliases |
| `crates/rnav/src/cmdspec.rs` | the command registry | internal/cmdspec |
| `crates/rnav/src/install.rs` | `rnav install` (`--target`, `--uninstall`, `--print`, `--dry-run`), the block splice, CRLF files, FNV-1a stamp | internal/dispatch/install.go |
| `crates/rnav/src/buildvcs.rs` | `rnav version`'s string for dev builds (below), with a semver/pseudo-version port | versionString + cmd/go's VCS stamping + modfetch |
| `crates/rnav/build.rs` | bakes `RNAV_VERSION_STRING` in; generates `$OUT_DIR/embedded.rs`: `include_str!` of AGENTS.md and of every `help/*.md` (the list is the directory's, sorted as Go sorts it) | `//go:embed AGENTS.md`, `//go:embed help/*.md` |

Shared files, small and additive: `main.rs` (the key dispatch replaces the
`--help` rule; three match arms; the `__buildvcs` hook), `handoff.rs`
(`help`, `version`, `install`, `__buildvcs` in `implemented()`),
`verify.rs` (`atomic_write`, two fixes below), `scripts/rs-ci-diff` (step 8;
touches build.rs before building), `scripts/release-check` (a comment),
`README.md`.

### One copy of the text

- help/*.md and AGENTS.md are `include_str!`'d from the repo root by the
  generated `embedded.rs`; Go `//go:embed`s the same files. A topic added to
  help/ appears in both without touching Rust (build.rs watches the dir;
  `front::tests` checks the embedded list equals the directory).
- The registry (summaries, args, flags) is data in Go's cmdspec.go; Rust has
  it as `cmdspec::REGISTRY`, and `cargo test`
  (`cmdspec::tests::registry_matches_go`) parses cmdspec.go and fails on any
  difference in order, name, category, args, summary or flag. When Go is
  deleted, cmdspec.rs becomes the one copy.

### Which invocations are `help`

`front::native_key`, in main.go's order: no arguments, `-h`, `--help`,
`help …` → `help`; `version`, `--version` → `version` (any further
arguments ignored, `version --help` included); exactly two arguments with
the second `--help`/`-h` → `help` (for any first argument: a command, an
unknown name, a hook); `__ensure-index` alone with `RNAV_FROM_RS=1` → Go's
hidden entry (or this binary's native one when switched on); this binary's
`__` test hooks when switched on; any other name that is not a command →
`help` (Go's "unknown command" and usage on stderr, exit 2); else argv[1].

### `rnav version`

Go prints `rnav <-X main.version>` when linked with it (releases:
scripts/release-build; `make build`: `git describe`), else
debug.ReadBuildInfo's module version, else `rnav devel <rev12>[-dirty]`,
else `rnav (devel, unknown revision)`. The Rust binary gets the same string
at build time (build.rs → `RNAV_VERSION_STRING`):

- **Release builds** set `RNAV_VERSION=<tag>` (scripts/release-build already
  did, for the stamp): `rnav <tag>`, exactly Go's `-X main.version=<tag>`.
  No git involved. scripts/release-check's `rnav version` = `rnav <tag>`
  holds natively as through the hand-off.
- **Dev builds** (RNAV_VERSION unset) compute what `go build` (Go 1.24,
  `-buildvcs=auto`) stamps from the same checkout, by running the git
  commands cmd/go runs: `git status --porcelain` (dirty if any output,
  untracked files included), `git log -1 --format=%H:%ct`, the commit's
  `%D` tags, `git for-each-ref refs/tags --merged`. Then modfetch's rules
  for a module at the repo root with no major suffix: the highest canonical
  v0/v1 tag on HEAD; else a pseudo-version over the highest allowed tag
  merged into HEAD (`vX.Y.(Z+1)-0.<UTC yyyymmddhhmmss>-<rev12>`,
  `vX.Y.Z-pre.0.…` for a prerelease base, `v0.0.0-…` with none, a `+build`
  suffix of a non-canonical base kept); `+dirty` appended. A checkout with
  no commit, no git, or no repo: `rnav (devel, unknown revision)`.
  Today's tree prints `rnav v0.0.0-20261206024640-7e2e30ee1ceb` on both.
- Equivalent to `make build`'s Go: `RNAV_VERSION=$(git describe --tags
  --always --dirty) cargo build`.
- **Staleness, dev builds only:** cargo reruns build.rs when HEAD, a ref,
  packed-refs or the tags move (a commit, checkout, tag), not on every
  edit: watching the index would recompile the crate (~45 s in release)
  after every `git status`. So a dev binary's `+dirty` reflects the tree
  when build.rs last ran; `touch rust/crates/rnav/build.rs` refreshes it
  (rs-ci-diff does, before its build). build.rs's git calls set
  `GIT_OPTIONAL_LOCKS=0` so they never rewrite the index themselves.
- Not modelled (none applies to this repo; logged in buildvcs.rs): retract
  directives, `+incompatible` for a repo without go.mod, a module in a
  subdirectory (tag prefixes), v2+ module paths. A Go toolchain whose
  stamping changes (a future Go) would show in rs-version-check.

## Verification

### rust/rsdiff/front_diff.py (231 cases on Linux)

Each case runs once per binary in the same scratch dir, rebuilt from its
fixture for each side, with HOME and USERPROFILE pointing into it; the Rust
side has `RNAV_GO` pointing nowhere, so a hand-off fails instead of
matching. Compared: stdout, stderr, exit, the whole scratch tree afterwards
(paths, types, modes, bytes, symlink targets). os.CreateTemp's random digits
in an error message are the one normalized field.

- **Front:** no args, `-h`, `--help`, `help`, `help all`/`ALL`, `help` with
  extra args, `help --help`/`-h`, `help ""`, unknown topics (`nope`,
  `../AGENTS`, `focus.md`, `help/focus`, quotes/backslash/tab/newline for
  %q, non-UTF-8 bytes), Unicode lowering (`FÖCUS`, `İnstall` → Go's
  ToLower gives `install`, the Kelvin sign); `help <t>` and `help <T>` for
  every topic, alias and command; `<cmd> --help`, `-h`, `<CMD> --help` for
  every command and alias; `version`, `--version`, `version --help`,
  `version x --bogus`; unknown commands (`nope`, with args, `--help`/`-h`
  after one, `""`, `-`, `-x`, `--nope`, `--Help`, `-help`, `Help`, bytes,
  control and zero-width characters), the hooks as Go sees them
  (`__symdump`, `__ensure-index`, `__build-index`, `__buildvcs`,
  `__ensure-index --help`), `--help --help`, `-h x`.
- **install (72 cases):** fresh home (creates `~/.claude` 0700, the file
  0600); `--print`; `--dry-run`; `--uninstall` with no file, no block, a
  block first/last/only/between blank runs; existing files with and without
  a trailing newline, empty, only newlines; a stale block (updated), a
  current one (up to date; then `--dry-run`, then `--uninstall`); an open
  marker without close, close before open; CRLF files (add, update,
  uninstall), mixed EOLs, lone CRs; `--target` relative (from a subdir and
  `..`), absolute, nested new dirs, twice, last without a value, swallowing
  `--print`, empty, a directory (`read d: read d: is a directory`), under
  a file (`open f/x.md: not a directory`), `new/` (EEXIST from Go's
  rename), `.`; flags: `--bogus`, `-x`, `-`, `--` then `--bogus`, a bogus
  flag as `--target`'s value, positional junk, repeats, `--verify`,
  `--verify=related`, `--help`/`-h` (help, not install), non-UTF-8 flags;
  HOME unset, empty, relative, with `..` and a trailing slash, not UTF-8;
  modes 0644/0755 (both end 0600, as Go's atomic write leaves them), a
  symlinked CLAUDE.md (replaced by a regular file, the target untouched), a
  dangling one, an unreadable file, a read-only `.claude` (create temp
  fails), an unwritable parent for MkdirAll, a non-UTF-8 target.

Result: **231 cases, 231 identical** (159 front, 72 install).

### scripts/rs-version-check (27 checks)

The `__buildvcs <dir>` hook runs the build-time algorithm at run time, so
it can be checked against `go build` on scratch clones of HEAD: no tags;
untracked, modified and staged files; tags at HEAD (lightweight, annotated
above it, v1.10.0 vs v1.9.0, prerelease, prerelease plus release, `+meta`,
v2.0.0 only, v0.9.0 with v2.0.0) with and without dirt; bases below HEAD
(release, prerelease, patch 9 → 10, dirty); a tag only on another branch,
a non-`v` tag, a pseudo-version-shaped tag, short tags `v1` and `v1.2`; a
commit after a tag; a depth-3 shallow clone; a `git archive` export (no
repo) and an unborn repo. Plus this checkout: `rnav-go version` against the
algorithm, and the string baked into the Rust binary against both.
Result: **27/27**.

Finding on the way: modfetch's local-only repo returns no remote refs, so
Go's "tags exist but none merged" branch never errors there; a first draft
printed `rnav devel …` for that case, Go prints the `v0.0.0-…`
pseudo-version. Fixed before commit (the check caught it).

### Gates (Linux arm64, 2026-12-06)

`go test ./...`, gofmt, `cargo fmt --check`, `cargo clippy --workspace
--all-targets -D warnings`, `cargo clippy -p rnav --all-targets -D warnings`
for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`, `cargo test` (new:
the registry against cmdspec.go, the embedded topic list against help/,
native_key, the splice cases, golang.org/x/mod's semver and pseudo-version
tables), and the full `scripts/rs-ci-diff` on the final commit: **all differential
checks passed**, every step (rsdiff lists 103/102/178/1119/452/81/80,
rsdiff-index and writer ticks identical, rsdiff-edit 82/82 and 21/21,
`changed` 66 + 116, verify_diff 267/267, front_diff 231/231,
rs-version-check 27/27). An earlier run failed only rs-version-check's
"this checkout" line: I wrote a file into the tree mid-run, so the
algorithm (run at the end) saw `+dirty` and the Go binary (built at the
start) did not. rs-ci-diff now saves the algorithm's answer right after the
Go build (`$RS_VCS_AT_BUILD`).

**Not run here: macOS and Windows.** Step 8 runs in the `native` CI job.
Windows specifics worth watching: Go's ReadFile on a directory (Go opens it
with backup semantics, the read fails; Rust's open fails first, so
install.rs reports `read <p>: read <p>: Incorrect function.` itself, from
the docs, unverified until CI); `USERPROFILE` as the home; Git Bash paths
in rs-version-check (it runs `rnav __buildvcs .` from inside each dir).

## Go behaviour matched (logged, not fixed)

1. `rnav help <x>` lowercases with Unicode rules before the lookup, so
   `rnav help İnstall` prints install's help, `rnav help ORIENT` orient's.
   An unknown command is case-sensitive (`rnav Help` is unknown).
2. `rnav help --help` is "no topic "--help"" (exit 2); `rnav version
   --help` prints the version; `rnav <x> --help` is help only with exactly
   two arguments (`rnav orient --help x` runs orient and rejects the flag).
3. `rnav <unknown> --help` says `rnav help: no topic …`, not "unknown
   command".
4. install: `--target --print` prints the block (checkFlags skips
   `--print` as `--target`'s value, then takeFlag removes it as a flag, and
   `--target` is left without a value); flags after `--` are still taken by
   takeFlag; the file ends
   0600 whatever its mode was, and a symlinked CLAUDE.md becomes a regular
   file (atomic rename over the link); uninstalling a file holding only the
   block leaves an empty file; `--target new/` creates `new/` and then
   fails with `file exists` (os.Rename refuses a directory as the new name).
5. The error of a failing ReadFile is wrapped twice: `rnav install: read
   <p>: open <p>: permission denied`.

Fixed in the shared `verify::atomic_write` (atomic.WriteFile's port), both
reachable from `verify --save` too:
- os.CreateTemp returns OpenFile's own error, `open <dir>/<base>.<n>.tmp:
  …`; the port printed `createtemp <pattern>: …` (Go says that only after
  10,000 name collisions).
- The temp name is `dir + separator + base.<n>.tmp` with no Clean (dir `.`
  gives `./t.md.<n>.tmp` in messages); the port Cleaned it.
- os.Rename on Unix refuses an existing directory as the new name with
  EEXIST before rename(2).

## Not matched, by design

- `RNAV_CPUPROFILE`: Go creates (truncates) the profile file before `<cmd>
  --help`, an unknown command and `install`, and writes a pprof profile
  after `install`. Rust ignores the variable, as every native command does.
- A dev build's baked `+dirty` can lag the tree (above). Release builds
  are exact.

## What still goes to Go (the inventory)

Every place the Rust front hands anything to Go, by `grep -n hand_off\|
find_go\|NeedGo\|HAND_OFF` over `crates/rnav/src` on this commit:

**By default, everything.** `handoff::NATIVE` is empty: until the parent
puts names on it, every command goes to Go unless `RNAV_RS_NATIVE` lists it
(main.rs: `if !on(&key) { hand_off }`).

**Commands with no native implementation** (not in `implemented()`):
- `refs` (jolly-moose, this round).

**Inside native commands** (each a fall-back to Go for one invocation):

| where | when | reason |
|---|---|---|
| `edit/cmd.rs` `run` | `plan rename`, `commit rename`, `plan set`, `commit set`, any other `plan`/`commit` subcommand or none | not ported yet (step 4c/4d) |
| `edit/cmd.rs` `run` | `plan drop` / `commit drop` with `--match` | step 4c (the voted drop) |
| `edit/cmd.rs` `run` (`verify_seam`) | `commit … --verify` / `--verify=…` | fresh-seal is wiring `verify::run_verify` into the commit paths |
| `edit/cmd.rs` `run` (`paths_utf8`) | an argument used as a path is not UTF-8 | paths are `String` in this port |
| `edit/cmd.rs` `exit`, `before_write` | the walk met a non-UTF-8 path (before anything is written) | same |
| `edit/cmd.rs` `run` | the big-stack thread cannot start | resource |
| `main.rs` → `readcmd::run` → None | `orient`/`focus` with a non-UTF-8 argument, a non-UTF-8 cwd (`must_wd`, HAND_OFF), a walk that met a non-UTF-8 path, or the thread failing | paths as `String` |
| `main.rs` `changed` arm | the big-stack thread cannot start | resource |
| `index.rs` `ensure_fresh` → `rnav-go __ensure-index` (`find_go`) | `NeedGo::NonUtf8Path` (a walked, indexed or dirty-tracked path not UTF-8), `NeedGo::NoStack`, or `RNAV_RS_GO_WRITER=1` (debugging) | the index write goes to Go's writer |

**Update (SPIKE-step6-bytepaths.md):** the non-UTF-8 rows above are gone
(`paths_utf8`, `exit`/`before_write`, readcmd's non-UTF-8 cases and
`NeedGo::NonUtf8Path`), and `files` finds hits in such files.

**Not a hand-off, but Go-only today:** `files` misses hits in files whose
name is not UTF-8 (README "Known issues"); `RNAV_CPUPROFILE`.

So, before Go can be deleted: `refs`; `rename`, `set`, `drop --match`;
`--verify` in commits; and bytes paths (one change, `walk.rs`/`files.rs`/
`index.rs`/`readcmd.rs`/`edit` carrying `bstr` or `OsString` paths, which
removes the four non-UTF-8 rows and `__ensure-index` with them). Then
`hand_off`, `find_go`, `NeedGo` and the `RNAV_GO`/`rnav-go` lookup go, and
scripts/handoff-test's "missing rnav-go" check (it uses `rnav version`,
which needs Go only while `version` is off `NATIVE`: flipping `version`
makes that check fail as written; it needs a command still handed off, or
to go).

## Left for later

- `NATIVE` stays empty (the parent flips `help`, `version`, `install` after
  the macOS and Windows `native` jobs are green), with the handoff-test
  note above.
- Go's `__ensure-index` entry in main.go stays until the bytes-paths change.
