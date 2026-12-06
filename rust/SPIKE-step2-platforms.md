# Step 2c: the native path on Windows and macOS, and the release pair

Log of step 2c (rust/README.md, "Next steps"): make the native read path and
the index writer byte-identical to Go on Windows and macOS, check them there in
CI, and ship the Rust `rnav` with the Go `rnav-go` in every release archive.
`handoff::NATIVE` is untouched (empty); everything here is tested through
`RNAV_RS_NATIVE`.

## What was Unix-only, and what replaced it

| was | now | Go reference |
|---|---|---|
| `mod … #[cfg(unix)]` on every native module, deps unix-only | all modules on every OS; only `memmap2` stays unix-only | |
| `getwd` via dev/ino (`MetadataExt`) | `gopath::getwd`: `$PWD` check on Unix only, `GetCurrentDirectory` on Windows | os/getwd.go |
| `repo_root` with `Path::parent` | `filepath.Dir` steps (`C:\`, `\\host\share` end the walk as in Go) | dispatch.repoRoot |
| `clean`, `rel` for `/` paths | `gopath::Flavor::{clean, rel, join, dir, base, is_abs, volume_name}` | path/filepath, internal/filepathlite |
| `fs::canonicalize` for the root, the index key and `--in` symlinks | `gopath::eval_symlinks`: Go's `walkSymlinks` (+ `toNorm` on Windows, FindFirstFileW for each element's on-disk case) | path/filepath/symlink*.go |
| `$HOME` | `os.UserHomeDir`: `%USERPROFILE%` on Windows | os/file.go |
| `rebase_arg`: `split_once(':')`, no `FromUser` | `cutAddr` (steps over a drive letter, on every OS as Go does) and `rpath.FromUser` | dispatch.rebaseArgFrom |
| glob pattern as typed | `rpath.FromUser` first (Windows: `internal\**\*.go`) | dispatch/files.go |
| results sorted by slash path | sorted as Go's absolute OS paths (`gopath::os_path_cmp`) | files.go, search.go |
| `memmap2::Mmap` for the index | `fsx::map_read`: mmap on Unix, a read on Windows | store/mmap_windows.go |
| `DirBuilderExt`/`OpenOptionsExt`/`PermissionsExt` modes | `fsx::{mkdir_all, with_mode, create_mode, chmod_private}` (no-ops on Windows, as Go) | |
| `MetadataExt::mtime` | `fsx::mtime_nanos` (`modified()` on Windows: FILETIME, 100 ns) | ModTime().UnixNano() |
| `FileExt::read_exact_at/write_all_at` | `fsx::{read_exact_at, write_all_at}` (seek_read/seek_write) | |
| `fs::rename` | `fsx::rename`: Go's backoff on Windows errors 5/32/33 | internal/atomic/rename*.go |
| `is_symlink()` in the walk, `is_file()` in `Admits` | Go 1.23+ typing on Windows: only IO_REPARSE_TAG_SYMLINK is a link; a junction is ModeIrregular (walk admits it as a file, `Admits` refuses it); a non-DEDUP reparse file is irregular | os/types_windows.go |
| `"no such file or directory"` | Windows: `FormatMessageW` in US English, CR/LF trimmed | syscall.Errno.Error |
| argv as raw bytes (`OsStringExt`) | Windows: the UTF-16 command line decoded with U+FFFD, as Go's os.Args | |
| stdout/stderr `write_all` | Windows console: invalid UTF-8 replaced rune by rune (Rust's console writer would refuse it) | os/file_windows.go writeConsole |

Locks were already portable (`File::lock`/`try_lock` are `LockFileEx` on
Windows; README, "Same locks").

## How it was verified

**Path rules, against Go on any host.** `tools/winpathdump` is Go 1.24's
Windows path code (filepathlite and path/filepath, function bodies copied
unchanged by `tools/winpathdump/gen.py`) built for any GOOS. It answers a
12,945-case corpus (`rust/crates/rnav/testdata/winpath.in`: Go's tricky cases,
drive letters, UNC and device paths, `\??\`, mixed separators, case-varied
Rel pairs, random combinations). `cargo test` compares the Windows flavour
against `winpath.golden` and the Unix flavour against `unixpath.golden`
(`winpathdump -unix`, the host's real path/filepath): **0 differences of
12,945 in each**. `rs-ci-diff` checks the goldens and `winpath.go` are current.

**Cross-compiled lint.** `cargo clippy -p rnav --all-targets -D warnings` is
clean for x86_64-pc-windows-msvc, x86_64-pc-windows-gnu, aarch64-apple-darwin
and aarch64-unknown-linux-gnu (checked on this Linux VM).

**Linux, full differential run** (`scripts/rs-ci-diff`, 2026-12-06): all
checks passed: rsdiff on this repo 103/103 and 102/102 (separate and shared
homes; the first count includes the new index-dir check), synthetic +
platform 174/174 (6 case-variant lines skipped: no such dir on Linux),
rsdiff-index identical (full, this repo 2,215,170 bytes; synthetic; trigram
half), rs-writer-ticks all identical, parsers and editcore unchanged,
rs-shared-index OK. `--native` mode passes too.

**Not run here: macOS and Windows.** This VM cannot run either. The `native`
job in rust.yml (macos-latest, windows-latest under Git Bash) runs
`rs-ci-diff --native` there; zero diffs on those two OSes is claimed only
once that job is green. Nothing in the port is believed to need a
per-platform allow-list; if the job finds a diff that truly cannot be made
identical, the allow-list proposal goes here with the reason.

### New checks

- `rust/rsdiff/platform.txt` (on the synthetic corpus, every OS): names whose
  order differs between `/` and `\` paths (`ord/a/x`, `ord/a0.txt`,
  `ord/aB/x`, `ord/a-b/x`, `ord/a@.txt` …) in fulltext, `--json`,
  `--context`, `--ballot` and glob output; backslash scopes and globs;
  absolute scopes from `$corpus` (Git Bash hands `/d/…` to Windows programs
  as `D:/…`), trailing and doubled separators, `..`; working dirs and the
  repo root spelled in another case (`@ORD`, `@../$corpus_uc`): skipped on
  Linux, live on macOS and Windows, where the index key must be Go's.
- `scripts/rsdiff`, separate homes: the index dirs each side made
  (`RNAV_HOME/repos/<key>` and their `root.txt`) must be the same. A root
  resolved differently (realpath vs EvalSymlinks, case, `\\?\`) changes the
  key while the outputs can still match; this catches it.
- Harnesses made portable: `.exe` suffixes (`go env GOEXE`), no GNU-only
  `date +%N`/`stat -c`, and rs-shared-index counts Go calls through a
  compiled Go wrapper (Windows cannot spawn the old `#!/bin/sh` one; checked
  that `--go-writer` still counts 2 Go processes in 4 steps).

## Go bugs matched

- **`filepath.Rel` never returns on Windows** for a UNC share root against
  itself with a trailing separator or a `..` (`Rel(\\host\share,
  \\host\share\)`, `Rel(\\host\share, \\host\share\..)`, Go 1.24.4): base
  becomes `\` and the element loop stops advancing. rnav reaches it only
  with a repo at the root of a UNC share. The port loops the same way
  (`gopath::tests::rel_unc_hang_matches_go`); winpathdump prints `!hang`.
- **A junction inside a repo is walked as a file** on Windows (Go 1.23+
  types it ModeIrregular, neither link nor dir); reading it fails, so it
  yields no hits. Matched (`walk::is_go_symlink`).

## Release packaging

- `scripts/release-build <tag> <os> <arch> <outdir>` builds `rnav-go`
  (unchanged Go flags) and `rnav` (pinned Rust 1.100.1, `--locked`,
  `RNAV_VERSION=<tag>`, stripped, path prefixes remapped) and packs them
  deterministically (`scripts/release-pack.py`). Linux: cargo-zigbuild 0.24.1
  + zig 0.13.0 against glibc 2.17 (both arches from one x64 runner; the
  arm64 build was checked here: `GLIBC_2.17` is the highest symbol version);
  macOS 11+; Windows MSVC with `+crt-static`.
- Version: `rnav version` is handed to Go and prints what it always printed.
  The Rust binary embeds `rnav-rs-version:<tag>;` (`build.rs`); the stamp
  survives `strip`.
- `scripts/release-check <archive> <tag> [full|version|static]`: exact
  contents, 0755 binaries, the stamp, `rnav version` = `rnav-go version` =
  `rnav <tag>`, `scripts/handoff-test`.
- `scripts/release-dry-run`: all six that this machine can build, checked,
  with SHA256SUMS. Here (Linux arm64, zig installed): linux/amd64 and
  linux/arm64 built; linux/arm64 passed `full` (handoff-test 20/20; hand-off
  latency within noise), linux/amd64 `static`; darwin and windows skipped
  (no SDK/MSVC linker here, as the script reports). Two rebuilds gave the
  same archive bytes (sha256 271a91ce…).
- `release.yml`: test → build (6 jobs on native runners; full check where
  the runner runs the binary, qemu for linux/arm64, Rosetta for
  darwin/amd64, static for windows/arm64) → release (six archives, static
  checks, SHA256SUMS, notes, `gh release create` on a tag push only).
  `workflow_dispatch` is the dry run: same jobs, archives uploaded as
  `release-dry-run-<tag>`, no release.

musl was considered for Linux (static like Go, linkable with rust-lld and no
extra tools): on this VM it measured 10–40 % slower on a warm `files` and
~17 % on a cold index build in a quiet run (later runs were within noise),
so glibc 2.17 was chosen; Alpine users have `go install`.

## First CI run on macOS and Windows: fixes

The first run (2026-12-06) gave rsdiff on this repo 0 diffs on both OSes
and the synthetic corpus 180/180 on macOS. Every failure was in a harness or
the release plumbing, none in the port's output:

- **macOS, rs-writer-ticks**: APFS refuses the name `zz_\xff_latin1.go`
  (EILSEQ). The non-UTF-8 case is skipped when the filesystem refuses the
  name, and the output says so. On Windows the case is the UTF-16 analogue,
  an unpaired surrogate (`zz_\udcff_latin1.go`: Go reads it as U+FFFD,
  `OsStr::to_str` fails, so Rust must hand the write to Go).
- **Windows, cp1252**: mkcorpus.sh, gen.py, rs-writer-ticks and
  rs-shared-index read and wrote text in the locale's encoding (and CRLF).
  All now use UTF-8 with no newline translation, or bytes; reproduced and
  checked on Linux under a generated `en_US.CP1252` locale (the whole
  `rs-ci-diff --native` passes under it).
- **Windows, unixpath.golden**: `winpathdump -unix` used the host's
  path/filepath, which on Windows is the Windows code. gen.py now also
  copies Go's Unix path code (`--unix` → `tools/winpathdump/unixpath`), so
  the Unix golden is the same on every host; on Linux it reproduces
  unixpath.golden byte for byte. `.gitattributes` marks the goldens, the
  corpus and the generated files `-text`.
- **Windows, rs-writer-ticks setup**: GNU tar read `-C D:\a\_temp/...` as a
  remote host; it now gets the shell's spelling (`/d/a/_temp/...`). The
  injected-panic hook (`RNAV_RS_TEST_PANIC`, a slash path) is matched in OS
  separators, and the expected message uses Go's root from root.txt.
- **Release, Windows stamp**: `#[used]` keeps the stamp in the object file,
  but MSVC's `/OPT:REF` drops an unreferenced section (`#[used(linker)]` is
  unstable). main() takes its address through `black_box`; the emitted COFF
  assembly shows main referencing it.
- **Release, linux/arm64**: the runner image (Ubuntu "resolute") has no
  qemu-user-static; it installs qemu-user + qemu-user-binfmt (both in noble
  and resolute). Not an arm64 runner: this repo is private.

## Left open

- The macOS and Windows `native` jobs and the release workflow have not run
  (no push from here). Untested assumptions: windows-latest has the MSVC
  ARM64 libraries for aarch64-pc-windows-msvc; macos-latest can install
  Rosetta (if not, darwin/amd64 falls back to the static check with a
  warning); Git Bash path conversion of `$corpus` in platform.txt.
- A repo at a filesystem or drive root (`/`, `C:\`) is not exercised.
- `equal_fold` (Windows `Rel`) uses one-to-one Unicode case mappings, not
  Go's SimpleFold orbits; they agree for every letter with a single-rune
  case mapping (Kelvin sign and long s included).
- editcore (spike C) is still Unix-only; it moves with step 4.
