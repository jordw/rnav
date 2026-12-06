# Paths and platforms

Code: `crates/rnav/src/bstr.rs` (paths as bytes), `pathrules.rs` (path
algebra for both flavours, repo-relative paths), `fsx.rs` (file system
calls that differ by OS), `main.rs` (argv and output), `walk.rs`.

## Paths are bytes

A file name is not necessarily UTF-8 (Unix) or valid UTF-16 (Windows:
unpaired surrogates). rnav handles such names everywhere, byte-exactly: as
arguments, in the cwd, in walks, in the index's file table, the dirty tracker
and the walk stamp, in output and JSON.

**Representation.** Paths are `String`s in `bstr`'s lossless encoding:
valid UTF-8 stays itself; each byte of an invalid sequence becomes one code
point `U+10FF00 + byte` (a "marker", end of plane 16, private use). The 256
marker code points are reserved: a *valid* U+10FFxx in the input is escaped
too, as its four bytes, each a marker. So a marker always stands for one
byte and `dec(enc(b)) == b` for every byte string (unit-tested: every 1- and
2-byte string, every `F4 8F xx xx`, mixed cases). A string with no `0xF4`
byte holds no marker, so `dec` borrows and `cmp` compares directly.

Why this and not `OsString`/`PathBuf` or `Vec<u8>`:

- The path algebra (clean, join, rel, scopes, address splitting, the
  gitignore rules' `/` handling) only looks at ASCII. An encoding that keeps
  ASCII as itself commutes with all of it, so that code keeps `&str` APIs
  and string tests.
- `OsString` cannot be sliced or compared as bytes on Windows; `Vec<u8>`
  everywhere would touch nearly every function.
- The boundaries are few and nameable, and each is an explicit `bstr` call:
  the file system (`bstr::os`, `from_os`), output (`bstr::put`), the index
  and tracker files, sorting (`bstr::cmp`, bytewise), JSON and `%q`
  quoting, and the places that look at runes (`bstr::go_chars`: one U+FFFD
  per invalid byte).

**Bytes per OS.** Unix: the raw bytes. Windows: WTF-8. An unpaired
surrogate in a UTF-16 name (argv, the cwd, environment values, directory
entries) becomes its 3-byte WTF-8 form (`ED A0..BF xx`), not U+FFFD; Rust's
`OsStr::as_encoded_bytes` is that same WTF-8, so `bstr::from_os` reads it
directly. Back to the OS, `bstr::encode_wtf16` turns a WTF-8 surrogate into
its code unit, any other invalid byte into U+FFFD, and two halves of a pair
into the pair. Both directions are unit-tested on every host.

What these choices imply, pinned by the goldens:

- Case-insensitive comparison (Windows `rel`) folds runes as decoded: two
  different invalid bytes are both U+FFFD, so they compare equal.
- Lower-casing (commit-lock keys on macOS/Windows) turns invalid bytes into
  U+FFFD.
- JSON output has one U+FFFD per invalid byte; `%q`-style quoting prints
  `\xff` per invalid byte and `\U0010ff41` for a (non-printable) U+10FFxx.
- A regex pattern that is not valid UTF-8 is rejected (`invalid UTF-8`).
- A Windows console gets one U+FFFD per invalid byte (it takes UTF-16
  only); a pipe or file gets the bytes.
- Every sort is bytewise on these bytes (walk entries, index files, the
  tracker, hunks, lock keys, outputs); on Windows, results sort as absolute
  OS paths (below).

## Slash-form repo-relative paths: `pathrules.rs`

Printed paths are repo-relative and slash-form on every OS
([DESIGN.md](../../DESIGN.md), "Addressing"). `pathrules.rs` implements the
path algebra for both flavours, with the semantics of Go's `path/filepath`
(Clean, Join, Rel with Windows' case-insensitive compare, Dir, Base, IsAbs,
VolumeName, EvalSymlinks with Windows' on-disk case normalisation), plus
`getwd` (`$PWD` when it names the cwd, on Unix only), the home directory
(`%USERPROFILE%` on Windows) and the repo-relative helpers (`rpath_*`). The
string algorithms take a `Flavor`, so Windows rules are unit-tested on every
host against recorded tables (`crates/rnav/testdata/winpath.*`,
`unixpath.golden`); the file system calls use the build target's flavour.

The repo root, the index dir key, `--in` scopes and address arguments go
through it, never through `fs::canonicalize`: realpath changes case on
macOS, and on Windows it returns `\\?\` paths.

Two edge cases are pinned rather than fixed: `rel` never returns for a UNC
share root against itself with a trailing separator or `..`
(`Rel(\\host\share, \\host\share\)`), which rnav reaches only with a repo
at the root of a UNC share (`pathrules::tests::rel_unc_hang_matches_go`); and
`equal_fold` uses one-to-one Unicode case mappings, which agree with full
simple-fold orbits for every letter with a single-rune case mapping (Kelvin
sign and long s included).

## Per-OS file system calls: `fsx.rs`

- Permission bits (`0o600`, `0o700`, `0o644`) on Unix; ignored on Windows.
- The index is mapped read-only on Unix and read on Windows, because a
  mapped section would make the writer's rename over the file fail.
- mtimes in nanoseconds (Windows: FILETIME, 100 ns).
- Positional reads and writes (`pread`/`pwrite`; `seek_read`/`seek_write`).
- `rename`, shared by the index writer, `verify --save` and the edit
  transaction. Unix: refuses a directory as the target (EEXIST) before
  `rename(2)`. Windows: `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` on
  long-path-prefixed names (`\\?\` added from 248 bytes, measured as WTF-8),
  retried with a backoff (about 1 s) on errors 5, 32 and 33 (access denied,
  sharing violations). Not std's `fs::rename`: its POSIX-semantics fallback
  replaces a read-only target, or one open without `FILE_SHARE_DELETE`,
  which rnav should refuse and retry like any other sharing violation.
  Windows-only unit tests cover the prefix rules, both refusals and a
  rename past `MAX_PATH`.
- Locks are `File::lock`/`try_lock` (`flock`; `LockFileEx` on Windows).

## Windows specifics

- **Sort order**: results sort as absolute OS paths do, where `\` orders
  after digits and capitals and `/` before them (`pathrules::os_path_cmp`), so
  output order can differ from Unix for names around those characters
  (`harness/platform.txt`).
- **Junctions**: only `IO_REPARSE_TAG_SYMLINK` is a symlink. A junction is
  neither a link nor a directory (irregular): the walk admits it as a file,
  reading it fails, so it yields no hits.
- **Error texts** are Windows' own (`FormatMessageW`, US English, CR/LF
  trimmed); on Unix, `strerror` with the first letter lowered ("no such file
  or directory").
- **argv** is the UTF-16 command line decoded to WTF-8 as above.
- **No walk cache**: every query walks ([walk-cache.md](walk-cache.md)).
- **Checks** run through `sh` when one is found; otherwise `cmd.exe /d /s /c
  "<line>"` ([commands.md](commands.md)).

The `--native` subset of `scripts/rs-ci-diff` runs on macOS and Windows in
CI, Windows with `autocrlf` both false and true; the harnesses read and
write UTF-8 with no newline translation, so a cp1252 locale cannot change
what they compare. A repo at a file system or drive root (`/`, `C:\`) is not
exercised.
