# Command notes

Per-command decisions and pinned behaviour. The user-facing reference is
`rnav help <topic>` (`help/*.md`); the overview is
[DESIGN.md](../../DESIGN.md).

## `orient` and `focus`

Code: `readcmd.rs`, `symstore.rs`, `signature.rs`.

- They run on one `PATCH_STACK` (1 GiB) thread: `focus` parses whole files
  of any size (a file over 1 MiB is outside the index but still focusable).
- Output is buffered and written at exit; a file that cannot be read in the
  middle of a batch ends the command with what was rendered so far.
- **Symbols** come from the index's symbol table (ghosts, symbols ending
  past their file's current size, filtered), plus a live parse of every file
  in the dirty tracker ([index.md](index.md)). Pinned consequences:
  - dirty YAML/ERB files show up repo-wide (`orient --lang yaml` lists keys
    of an edited YAML file, while clean ones never appear);
  - receivers exist only for live-parsed symbols: `orient` shows
    `Server.Dirty1` for a method in a dirty file and `Close` for one in a
    clean file;
  - when a name has a clean definition in the index, a dirty file's
    definition of the same name is not looked up;
  - ghost filtering shifts posting ids within the filtered table; the name
    check hides most of it.
- **Ambiguity order.** When a name is found only by live parsing in more
  than one file, candidate files are taken in path order, so the ballot is
  stable from run to run.
- Case-insensitive name matching (`--kind`, `--lang`, the resolver's
  fallback) folds with simple case mappings: two runes fold when their
  lower-case forms agree or both upper-case to one rune, except i/İ/ı; two
  invalid bytes fold together.
- Signatures are chosen by the case-sensitive extension: `.GO`, `.pyi`,
  `.mjs` and the languages without a signature extractor get the symbol's
  first line.
- `focus --pad ''` is no pad; a `file:N` inside a symbol of 120+ lines
  prints N±10 instead of the symbol.

## `files`

Code: `files.rs`, `symbols.rs`, `loops.rs`, `walkcache.rs`. The file set and
its freshness argument are in [walk-cache.md](walk-cache.md). A literal
pattern holding invalid UTF-8 is lower-cased for the trigram lookup with
each invalid byte as U+FFFD, so files containing the raw bytes are pruned
and missed (regex search does not prune and finds them). `--regex` takes
Go's RE2 syntax (`regexcompat.rs` translates it to the `regex` crate: ASCII
Perl classes, `\Q…\E`, the RE2 error texts for common syntax errors).

## `refs`

Code: `refscmd.rs`, `crates/refs`.

- The command runs on a `PATCH_STACK` thread; file scans and the
  parse/loop prefetch run on up to 8 `PARSE_STACK` threads sharing one work
  counter (if none starts, the command thread does it all).
- Hits are sorted on (class, absolute OS path bytes, line, byte offset).
- `--in` filters files before they are read.
- `file:Symbol` checks the symbol only when `root/file` is a file; an
  absolute `file` outside the repo, or a non-file prefix (`dir:Sym`,
  `Class:method`), silently becomes just the name.
- A symbol of the searched name starting at line 0 would index line -1; the
  command then ends as a runtime panic (message on stderr, exit 2). No parser
  produces such a symbol.
- Classifier behaviour: [parsers.md](parsers.md).

## `rename` and `drop --match`

Code: `edit/cmd/vote.rs`, `rename.rs`, `dropmatch.rs`. Fingerprints, the
plan cache and TOCTOU are in [edits.md](edits.md). Pinned behaviour:

- `plan rename` with no candidates exits 0 ("0 candidate hunks");
  `plan replace` and `plan drop --match` exit 1 on no occurrences.
  `commit drop --match X` with no mask and no occurrences prints "dropped
  0/0 hunks" and exits 0.
- `--substring` tries three case variants; the Title form upper-cases the
  first *byte*, so a name starting with a multi-byte character gets a
  variant that matches nothing.
- `--code` counts a header and its source (`compute.h`/`compute.c`) as one
  definition (one per file stem).
- `--expand` prints the bodies and exits 0, records no plan; ids that do not
  parse as integers are skipped.
- A mask's bad character is reported at its byte index.
- `commit rename` re-reads every candidate file for its "left:" summary;
  the index only speeds that up, never changes it.

## `set`

Code: `structedit.rs`, `edit/cmd/set.rs`. A JSON/JSONC and YAML span tree
with its own small encoder; the commit is one hunk through the common
transaction. Pinned behaviour:

- The file argument is resolved against the repo root, not the cwd.
- `rnav commit <file> set …` is a rename (the verb must be the first
  positional).
- A plain string value is written plain without the YAML 1.1 typing check
  unless `--string` is given (`yes`, `on`, `0o17` land unquoted).
- Text that is already valid JSON is written as typed into a JSON document,
  spacing included.
- Excerpts in messages cut at a byte count, which can split a multi-byte
  character.
- Labels match `name:` then `id:` case-insensitively, only for maps; a
  numeric bracket on a map is a key (`[04]` finds `"04"`).
- Only the first YAML document is edited.
- A set leaving the value as it was prints `unchanged: …`, exits 0, writes
  nothing.

## `verify`, `--verify` and `changed`

Code: `verify.rs`, `changed.rs`, `subproc.rs`.

**Order of checks**: `.rnav/verify`, else `$RNAV_VERIFY_CMD`, else a
detected default (`go vet ./...` in a Go module, others by project file),
else none (exit 3, the edit stays applied). `--verify=related` passes the
related tests (`RNAV_RELATED_TESTS`; for Go, the changed packages).

**Output before the check.** A commit writes its own report before the check
starts: a check can run for minutes, and a kill must not lose the report of
an edit that already landed.

**Side effects**: `git status` snapshots before and after the check; files
the check changed are reported (in a repo; a concurrent commit's writes
count too).

**Subprocesses** (`subproc.rs`) are run so that output is stable across
platforms:

- Lookup in rnav's own process: the first executable in `$PATH` (an empty
  element is `.`, a relative hit is refused); on Windows with `PATHEXT`, and
  `.\name` only when `$PATH` has nothing.
- argv[0] is the name as given (`git`), on Unix. On Windows Rust's
  `Command` puts the resolved path first; only a check printing its own `$0`
  sees it.
- With a working directory and no explicit environment, `PWD` is set to it
  on Unix (git reads `PWD`); the check's explicit environment (the parent's
  plus `RNAV_CHANGED_FILES`/`RNAV_RELATED_TESTS`) leaves `PWD` alone.
- stdin is the null device, or a pipe closed once written.
- Combined output uses one pipe for both streams, so a check's interleaving
  of stdout and stderr is kept.
- On Windows with no `sh`: `cmd.exe /d /s /c "<line>"` as a raw command line.
- Errors read `exit status N`, `signal: killed`, `exec: "git": executable
  file not found in $PATH`, `chdir <dir>: <errno>`, with lower-case errno
  texts.
- There is no timeout: a check that leaves a background process holding
  its output pipe keeps rnav waiting until it exits.

Pinned `verify` behaviour: `rnav verify` drops every argument spelled
`verify`; `verify --save` silently drops `--detect` and `--related` from the
saved command; a check that cannot start is `verify: FAILED (<label>)` with
an empty log; `--related` maps a root-level Python file to `./test_x.py`.

Pinned `changed` behaviour: a tracked file the work tree holds as a symlink
is diffed through the link; an unmerged path is `M`; line numbers past i64
saturate; a symbol starting past its file's last line is skipped.

## The front: `help`, `version`, `install`

Code: `front.rs`, `cmdspec.rs`, `install.rs`, `buildvcs.rs`, `build.rs`.

- **One copy of the text.** `AGENTS.md` and `help/*.md` are embedded by
  `build.rs` (`include_str!` in a generated `embedded.rs`; the topic list is
  the directory's, sorted bytewise); `front::tests` checks the embedded list
  equals the directory. The command registry (names, summaries, flags) is
  `cmdspec::REGISTRY`.
- **Which invocations are help**, in order: no arguments, `-h`, `--help`,
  `help …`; `version`/`--version` (further arguments ignored); exactly two
  arguments with the second `--help`/`-h` (for any first argument); any
  other name that is not a command (usage on stderr, exit 2). `rnav help
  <x>` lower-cases with Unicode rules (`help İnstall` is install's help);
  an unknown command is case-sensitive.
- **`rnav version`**: `rnav <RNAV_VERSION>` when set at build time
  (releases). A dev build computes a Go-module-style version from the
  checkout, with the git commands `build.rs` runs: the highest canonical
  v0/v1 tag on HEAD, else a pseudo-version over the highest tag merged into
  HEAD (`vX.Y.(Z+1)-0.<UTC yyyymmddhhmmss>-<rev12>`, `v0.0.0-…` with none),
  `+dirty` for a modified tree; with no commit or no git, `rnav (devel,
  unknown revision)`. cargo reruns `build.rs` when HEAD, a ref,
  `packed-refs` or the tags move, not on every edit (watching the git index
  would recompile the crate after every `git status`), so a dev binary's
  `+dirty` reflects the tree when `build.rs` last ran: `touch
  crates/rnav/build.rs` refreshes it. Its git calls set
  `GIT_OPTIONAL_LOCKS=0`. `scripts/rs-version-check` checks the scheme.
- **`install`** writes the cheatsheet as a managed block (an FNV-1a stamp,
  CRLF files kept CRLF) by atomic rename: the file ends mode 0600, and a
  symlinked target becomes a regular file. Uninstalling a file holding only
  the block leaves an empty file.
