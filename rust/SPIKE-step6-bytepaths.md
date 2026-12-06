# Step 6: byte paths (every non-UTF-8 hand-off to Go removed)

Paths that are not valid UTF-8 (Unix) or not valid UTF-16 (Windows:
unpaired surrogates) used to be handed to Go: edit arguments, walks that met
one (edits, orient/focus, refs), orient/focus/refs arguments or cwd, and
index writes (`NeedGo::NonUtf8Path` → `rnav-go __ensure-index`); and
`files` silently missed hits in such files (a real diff, disabled in
`rsdiff/mutations.txt`). All of that now runs natively and byte-identically
to Go, on every corpus and list below. This log covers the representation,
what changed per module, the Go behaviour matched, and the checks.

## The representation: `bstr` strings, extended

Three options were on the table: `OsString`/`PathBuf` paths, `Vec<u8>`
paths, or the lossless `String` encoding `bstr.rs` already had for
`verify`/`changed`. **Chosen: the `bstr` encoding, everywhere.** Why:

- Go's own path code (filepath Clean/Join/Rel, rpath, scopes, address
  splitting, the gitignore rules' `/` handling) only ever looks at ASCII.
  An encoding that keeps ASCII as itself commutes with all of it, so
  `gopath.rs`, `files.rs`'s dispatch helpers, `plan.rs`'s scopes, the edit
  engine and `verify`/`changed` keep their `&str` APIs and their tests.
- `OsString` cannot be sliced or compared as Go strings on Windows, and is
  not Go's bytes there anyway (Go's are WTF-8; see below). `Vec<u8>`
  everywhere would have touched nearly every function of a 25 kLOC crate
  that two agents edit at once (the rename/drop agent works in `edit/cmd/`).
- The boundaries are few and nameable: the filesystem, output, the index
  file, the shared tracker/walk-stamp files, sorting, JSON/`%q`, and the
  places Go looks at runes. Each is now an explicit `bstr` call.

**The encoding** (`bstr::enc`/`dec`): valid UTF-8 stays as it is; each byte
of an invalid sequence becomes one code point `U+10FF00 + byte` (a
"marker", end of plane 16, private use). The old encoding could not
round-trip a name that itself held U+10FF00..U+10FFFF (it decoded such a
character as one byte). Fixed: those 256 code points are reserved, so a
*valid* U+10FFxx in the input is escaped too, as its four bytes
(`F4 8F Bx xx`), each a marker. A marker therefore always stands for one
byte and `dec(enc(b)) == b` for every byte string (unit test: every 1- and
2-byte string, every `F4 8F xx xx`, mixed cases; `enc` is injective).

Fast paths: a string with no `0xF4` byte holds no marker, so `dec` borrows
and `cmp` compares directly (`bstr::plain`).

**Go's bytes per OS.** Unix: the raw bytes. Windows: since Go 1.21,
`syscall.UTF16ToString` (argv, `Getwd`, `Getenv`, directory entries) is
`decodeWTF16`: an unpaired surrogate becomes its 3-byte WTF-8 form
(`ED A0..BF xx`), not U+FFFD as this port assumed until now (main.rs's
`go_arg`, `bstr::from_os`, `gopath::path_string` all used
`to_string_lossy`). Rust's `OsStr::as_encoded_bytes` on Windows is that same
WTF-8, so `bstr::from_os` reads it directly. Back to the OS, `bstr::os`
applies Go's `encodeWTF16` (`bstr::encode_wtf16`, ported line for line: a
WTF-8 surrogate becomes its code unit, any other invalid byte U+FFFD, two
WTF-8 halves of a pair become the pair) and `OsString::from_wide`. Both
directions are unit-tested on every host against Go's own `wtf8` test
cases.

## What changed, by module

- `bstr.rs`: the encoding above; `os`, `join(root, rel)`, `from_os`,
  `from_path`, `os_bytes`, `os_from_bytes`, `put` (append Go's bytes),
  `cmp` (Go's bytewise order), `go_chars` (the runes Go's `for range` sees:
  one U+FFFD per invalid byte), `encode_wtf16`/`decode_wtf16`.
- `walk.rs`: names are `bstr::from_os`; every stat/readdir/open goes
  through `bstr::join`; entries sort bytewise (`bstr::cmp`). The sticky
  `NON_UTF8` flag (`note_non_utf8`/`non_utf8_seen`) is gone.
- `gitignore.rs`: patterns and paths are matched as Go's bytes (the
  `.gitignore` is read as bytes; it was read with `from_utf8_lossy`, so a
  pattern holding a non-UTF-8 byte never matched: a pre-existing diff);
  `TrimSpace` is Go's (`gocompat::trim_space`, not `str::trim`).
- `walkcache/snap.rs`: records names that are not UTF-8 like any other
  (it used to refuse them: no snapshot, every query walked); the internal
  order stays `String` order (Rust-only file), names go to `fstatat` as
  bytes.
- `index.rs`: the file table is written and read as Go's bytes (length
  prefix = byte length); every sort that decides index order or the
  tracker/stamp contents is bytewise; the dirty tracker and `.walk.stamp`
  are read and written as bytes (`read_walk_stamp` used `read_to_string`:
  a stamp listing a non-UTF-8 directory was dropped whole, so every tick
  rescanned: a pre-existing diff in what the tick read). `NeedGo` keeps one
  variant, `NoStack`.
- `gopath.rs`: `path_string` is `bstr::from_path`; `abs`, `lstat_kind`,
  `readlink`, Windows' `norm_base`/`reparse_tag`/`go_regular`/
  `go_symlink` go through `bstr::os`; `os_path_cmp` is bytewise on Go's
  bytes; `equal_fold` folds Go's runes (`go_chars`).
- `files.rs`: root, scopes (a non-UTF-8 `--in` is now rebased, as in Go),
  `home_rnav_dir` (one function again: the key hashes Go's bytes of the
  root; the realpath special case for non-UTF-8 roots is gone), the content
  filter's lookups, globs (matched on bytes), output and JSON (`json_string`
  on Go's bytes: U+FFFD per invalid byte, as encoding/json).
- `symbols.rs`, `extract.rs`: paths for the parsers' language choice and the
  `RNAV_DEBUG` panic line (printed as Go's bytes).
- `symstore.rs`, `readcmd.rs`, `refscmd.rs`: arguments are `bstr::enc`'d
  (never refused); symbol names, kinds, languages and `--grep` are compared
  as Go's bytes (`--grep` compiles through `compile_bytes`, so a non-UTF-8
  pattern gets Go's "invalid UTF-8" error); messages carrying paths go out
  through `bstr::put` (`gw!`, `die`); the cwd is `path_string`'d (no
  `HAND_OFF` exit code any more).
- `edit/txn.rs`: a small `fs` shim takes `bstr` path strings (so no call can
  pass the encoded form to the OS); commit-lock keys are Go's
  `strings.ToLower` of Go's bytes (invalid bytes become U+FFFD there, as in
  Go) and sorted bytewise; `edit/cmd.rs` uses the same shim, `eout!` and
  `gb` print Go's bytes, `--in` and `<<<<<<< path` scopes reach `plan.rs`
  as Go's bytes; `paths_utf8`, `before_write` and the exit-time
  `non_utf8_seen` hand-off are gone. `plan.rs`: scopes `bstr::enc`'d, hunk
  and file order bytewise; `diff.rs`: the `--- a/` label as bytes;
  `cmd/set.rs`: read errors as bytes. The rename/drop-`--match` agent's
  modules can use the same shim and `gb`/`eout!`.
- `main.rs`: argv as Go's bytes on every OS (`bstr::os_bytes`), hooks'
  path arguments and hand-off argv back through `bstr::os_from_bytes`.
- `fsx.rs`: `fix_long_path` measures Go's `len(path)` as WTF-8 bytes.

## Hand-offs left

Removed: every non-UTF-8 row of SPIKE-step5-front.md's inventory
(`edit/cmd.rs` `paths_utf8`, `exit`/`before_write`; `readcmd::run`'s
non-UTF-8 argument/cwd/walk cases; `refscmd`'s; `index::ensure_fresh`'s
`NeedGo::NonUtf8Path`). Kept, as asked: `RNAV_RS_GO_WRITER=1` (debugging)
and `NeedGo::NoStack` (no big-stack thread). Not path-related, unchanged:
the whole-command fall-backs when a thread cannot start (orient/focus,
changed, refs, edits), `refs` on a symbol starting at line 0 (Go panics),
and the edit subcommands not ported yet (`rename`, `drop --match`: the
other agent's).

## Go behaviour matched (quirks included)

- `strings.EqualFold` on invalid bytes: each is RuneError, so two different
  invalid bytes compare equal (Windows' case-insensitive `Rel`).
- `strings.ToLower` replaces invalid bytes with U+FFFD (commit-lock keys on
  macOS/Windows).
- encoding/json: one `�` per invalid byte; `%q`: `\xff` per invalid
  byte, `\U0010ff41` for a (non-printable) U+10FFxx.
- Windows: WTF-8 everywhere Go reads a name, argument or env value; a
  console still gets one U+FFFD per invalid byte (Go's console writer).
- `regexp.Compile` rejects a non-UTF-8 pattern with `invalid UTF-8: `…``
  (orient `--grep`, files `--regex`).
- Sort orders are Go's bytewise string orders (walk entries, index files,
  tracker, hunks, lock keys, outputs); on Windows the OS-path order with `\`.

## Checks

All on Linux arm64 (this host), with `RNAV_RS_NATIVE` on for the command:

- **Hand-off detector.** `tools/handofflog` (new) stands in for `rnav-go`
  in the Rust runs of `scripts/rsdiff` and `scripts/rsdiff-edit` and logs
  every hand-off. rsdiff fails a line when `files`, `orient`, `focus`,
  `refs`, `changed` or `verify` is handed off at all, or any command hands
  an index write to Go; rsdiff-edit fails any hand-off except edit/cmd.rs's
  by-design ones (`rename`, `drop --match`). Both allow `<cmd> --help`/`-h`,
  which is the front's `help` key, not the command, and is handed off when
  only the command is native. Checked to fire (`RNAV_RS_GO_WRITER=1`).
  handofflog refuses to run when `RNAV_HANDOFF_REAL` names itself (a first
  draft of rsdiff set it from `$RNAV_GO` after overriding that, and the
  wrapper exec'd itself until the host ran out of threads).
- **Corpora.** `rsdiff/oddnames.py` (new) adds an `odd/` tree to every
  `mkcorpus*.sh` corpus: a name with 0xFF, a lone continuation byte, a
  truncated sequence, a non-UTF-8 directory with a subtree, a nested
  `.gitignore` whose pattern holds 0xFF, names with U+10FF41 and U+10FFFF,
  mixed ones; Go/Python/Ruby symbols, loops, needle text. One spec for every
  OS (`'\udcXX'`: byte XX on Unix, an unpaired surrogate on Windows); macOS
  (APFS) refuses non-UTF-8 names and skips them; on Windows they are kept out
  of git's index (`.git/info/exclude`) in case Git for Windows refuses them.
  `mkcorpus-changed.sh` also edits, deletes and renames odd files in c2.
  `oracle.py` (edit CLI oracle) draws odd file and directory names too.
- **Lists.** `rsdiff/bytepaths.txt` (76 lines: files, orient, focus, refs;
  odd arguments, scopes, globs, cwd in an odd dir), `bytepaths-edit.txt`
  (39 lines: replace in every form, insert, drop, create, set, `--verify`
  with the changed-file list, cwd in an odd dir), `bytepaths-changed.txt`
  (history and work-tree changes over odd names); `mutations.txt`'s
  non-UTF-8 steps are back on and extended (an odd directory, a U+10FFxx
  name, an ignore rule with 0xFF, edits and removals across ticks and the
  walk cache). `gen_readcmd.py`/`gen_refs.py` keep non-UTF-8 names now
  (`rsdiff/shq.py` quotes them as `$'\xHH'`), and rs-ci-diff runs
  `gen_readcmd` on the readcmd corpus too.
- Results (this host):
  - bytepaths.txt on the synthetic, readcmd and refs corpora: 76/76 each;
    random gen_readcmd (3 seeds × 80 files) on the readcmd corpus: 1173/1173;
    gen_refs (3 seeds × 150) on the refs corpus: 451/451; no hand-off.
  - mutations.txt (with `RNAV_RS_WALKCHECK=1`): 89/89 separate homes,
    88/88 shared.
  - rsdiff-edit bytepaths-edit.txt: 39/39 (outputs and trees).
  - changed: bytepaths-changed.txt + changed-synthetic.txt: 133/133.
  - rsdiff-index on the synthetic corpus: identical (full and trigram half);
    `__symdump` vs `tools/rsoracle` on it (odd names included): identical.
  - rs-writer-ticks: the non-UTF-8 section now runs natively (no Go binary
    reachable) through a tick, a patch, a full build and removal, plus a
    non-UTF-8 directory and a U+10FF41 name: all IDENTICAL.
  - edit oracle (150 cases, odd names drawn): 0 diffs, 240 native steps,
    1 hand-off (`drop --match`, by design).
  - Gates: `go test ./...`, gofmt, `cargo fmt --check`, `cargo clippy -D
    warnings` (workspace; `-p rnav` for x86_64-pc-windows-msvc and
    aarch64-apple-darwin), `cargo test` (bstr's round-trip, rune and WTF-16
    tests added), and the full `scripts/rs-ci-diff` (with a scratch HOME,
    USERPROFILE and RNAV_HOME): exit 0. Its new parts: the synthetic corpus
    253/253 (bytepaths.txt included), the readcmd corpus 527/527 plus
    337/337 random over odd names, mutations 89/89 and 88/88, the refs
    corpus 223/223, rsdiff-edit on the edit corpus 141/141 (bytepaths-edit
    included), changed on the history corpus 133/133, rsdiff-index on the
    synthetic corpus identical, `__symdump` on it 0 differ, rs-writer-ticks'
    odd-path rounds IDENTICAL; no hand-off flagged anywhere.

Not checked here: macOS and Windows (the parent's CI). The Windows-specific
paths are compiled and clippy-clean but have not run; the WTF-8/WTF-16
conversions are unit-tested on every host.

## Left

- `gen_random.py` reads `git ls-files` without `-z` (git quotes non-ASCII
  names), so its random `files` lists never name odd files; it is only run
  by hand.
- `scripts/handoff-test` is unchanged (native commands off there).
