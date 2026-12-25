# Changelog

All notable changes to rnav are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## Versioning

rnav uses [semantic versioning](https://semver.org). What a version number
promises is in [STABILITY.md](STABILITY.md):

- **Patch** (1.0.x): fixes. No command, flag, exit code or `--json` field
  changes. Fixed heuristics (better symbol spans, classification) can still
  change human-readable output and ballots.
- **Minor** (1.x.0): additions: commands, flags, intents, languages, new
  `--json` fields. Anything that worked in 1.0 keeps working.
- **Major** (2.0.0): the only place a stable command, flag, exit code, address
  or mask form, or `--json` field changes meaning or goes away. A `--json`
  schema bump happens only here and is listed under **Changed**.

Human-readable output and rnav's internal index and plan-cache files are not
covered and may change in any release.

## [Unreleased]

### Removed

- All Go-specific core logic and CLI flags: `go_imports`, `--package`,
  `--import`, `--aliases`, `--include-callers`, `--add-param`,
  `--prepend-param`, `--drop-param`, `--default`, `--replace-body`, `--doc`,
  and the automatic `go vet ./...` fallback in `--verify` (moved into
  `rnav verify --detect` alongside Cargo, Swift, Python, npm and Ruby).
- Process-global `Mutex`/`exit` state in `edit/cmd.rs` and the 256 MiB / 1 GiB
  big-stack worker thread workaround (`PARSE_STACK`/`PATCH_STACK`).
- The hand-rolled `gojson` parser in `verify.rs` (replaced with `serde_json`).

### Changed

- Unified CLI dispatch, help topics (`help/query.md`, `help/transform.md`,
  `help/argument.md`), and `cmdspec` registration across `query`, `inspect`,
  `transform`, `argument`, and `batch`.
- Extracted a typed internal `ops` layer so `query`, `transform`, `argument`,
  and `batch` no longer pass untyped `serde_json::Value` internally.
- Converted recursive interpolation/JSX scanners in TypeScript, Ruby, Kotlin,
  and the comment/string classifier to iterative explicit-stack loops.
- Consolidated `unified_diff` onto Myers O((m+n)·d) matching before DP/greedy
  fallback.

### Fixed

- Previously pinned parser line-drift and scoping bugs in C# (enum members and
  `$"""` raw interpolated strings), Swift (protocol bodyless `func` and
  multiline tuple properties), PHP (multiline `const`), C++ (enum initializer
  closing outer scope), Ruby (`class Foo::` empty name), and Rust (`break`
  mis-scanned as `br` raw byte string). `EXTRACTOR_VERSION` bumped to 6.

## [1.1.0] - 2026-12-15

After upgrading, run `rnav install` again to refresh the managed agent
instructions. Start with `rnav NAME` and reuse your selection for edits.

### Removed

- The Go compatibility layer: Go RE2 regex translation (`regexcompat.rs` is
  now a thin `regexutil.rs` wrapper), the generated Unicode case/print tables, the
  Go `text/tabwriter` port, Go `path/filepath` flavor emulation and its
  recorded path tables, and Go `errno`/path error text formatting. `--regex`
  now uses the `regex` crate's syntax; `--word` uses ASCII word boundaries;
  paths and error messages use the platform's own semantics and Rust's
  error text. Symbol name hashing now uses Rust's lower-casing, so
  `EXTRACTOR_VERSION` is 5 and existing indexes rebuild once.

### Added

- The Python SDK and `rnav batch --json` support snapshot-based selections,
  mixed edits and creates, preview diffs and a single post-commit check.
- The benchmark includes an opt-in Python SDK workflow.
- `rnav NAME` searches code and previews edits with the same selectors.
  `--apply` writes and verifies. Use `rnav query NAME` for reserved names.
- Go edits can coordinate parameters and calls, update a function body
  or rename an identifier in attached documentation.
- `rnav inspect` shows non-code mentions and declaration context.
  `rnav plan transform` and `rnav commit transform` combine edits.

### Fixed

- Partial votes reject changed source files even when match offsets stay the
  same. Re-plan any pending votes after upgrading.
- `commit create` refuses existing paths and requires hard-link support.
- Recursive globs respect directory prefixes and nested path components.
- Writes stop on lock failure. Rollback restores each file by atomic rename
  and keeps backups when it detects intervening changes.

### Changed

- **rnav is now written in Rust, and ships as one binary.** It was rewritten
  from Go command by command; each command switched over only when its
  stdout, stderr, exit code, the files it wrote and the index matched the
  previous implementation's byte for byte on the test corpora. That
  behaviour is now frozen in goldens rnav is tested against.
  Commands, flags, exit codes, addresses, the vote mask, ballots and `--json`
  are unchanged; so is the on-disk index (format 4), which is reused as it
  is found.
- **Faster**, measured against the previous implementation on the same machine (warm index
  unless noted; kubernetes is 32k files, vscode similar):
  - building the index from cold: about 2.2× (kubernetes 4.75 s → 2.14 s);
  - `files`: 3–8× on literal searches (kubernetes `files NewForConfigOrDie`
    411 ms → 57 ms), 10–14× on path globs (`files '**/*_test.go'` 392 ms →
    28 ms), 3–4× on `--regex`; the walk is replaced by a cached file list
    where the file system allows it;
  - `refs`: 5–9× on selective names (kubernetes `refs syncLoop` 724 ms →
    89 ms), 14–100× with `--in` (the scope is applied before reading),
    about 3× on names with thousands of hits;
  - `orient`/`focus`: 2.5–6× where the whole symbol table is read (name
    lookups, `Container:member`, full listings; bare `orient` on this repo
    75 ms → 17 ms), a millisecond or two on file outlines;
  - `plan rename`: 2–7× (kubernetes `plan rename GetPodQOS` 398 ms → 58 ms);
  - `drop --match` over many lines of one file: linear instead of quadratic
    (50,000 deletions: 36.7 s → 0.4 s);
  - `plan replace` across a repo: 1.1–2.7×; commits are bound by writing and
    syncing files and take about as long as before.
- Release archives hold `rnav` alone (`rnav.exe` on Windows), with LICENSE,
  README and CHANGELOG.
- From source: `cargo install --locked --git https://github.com/jordw/rnav
  rnav`, `cargo install --locked --path crates/rnav` from a checkout, or
  `make install` (now built with cargo).
- The proved edit core (vote-mask rules, splice, plan fingerprint) is
  generated from the same Lean model in `spec/`, now as Rust (1.0.0 below
  says "generated Go": that was the previous implementation).

### Removed

- `rnav-go` and the hand-off to it: archives no longer ship a second binary,
  and `RNAV_GO` and `RNAV_RS_NATIVE` are no longer read.
- `go install github.com/jordw/rnav` no longer builds rnav: the repository
  has no Go code.

### Fixed

- Symbol spans. A top-level variable now spans its whole statement instead of
  its first line: TS/JS `const`/`let`/`var`, Python and Ruby assignments and
  constants, Kotlin properties (so `replace` and `insert --after` by symbol
  land on all of a multi-line object, array or call, not inside it). A Go
  function whose result type is `struct{}` or `interface{…}`, and a TS
  function with `{` in a parameter or generic, no longer end at that brace.
  Kotlin: a newline inside a property initializer is counted, so later symbols
  stop drifting up a line. Goldens re-recorded; `EXTRACTOR_VERSION` is 4, so
  existing indexes rebuild.
- `commit replace --in file:Symbol` (whole symbol) and `commit insert
  --after|--before file:Symbol` now refuse, with exit 1 and nothing written,
  when the symbol's indexed span leaves a bracket open. The parsers end some
  multi-line declarations early (a TS `type X = {` alias, a C initializer, a
  Ruby heredoc constant), and a splice by that span left the old body
  behind or landed inside the declaration, with a success exit. The error names
  the lines; `file:a-b` is the unguarded way through.
- Two rnav processes committing to one file at once could mis-apply an edit:
  a plan took its offsets from one reading of the file and its hash guard from
  a second, so a commit landing between the two reads passed the guard and the
  edit was spliced at stale offsets (a mangled line, or with a batched
  `replace` the other commit's change reverted). Every plan now hashes the
  bytes it was built from, and rename and `drop --match` skip an occurrence
  whose offset no longer holds the text; a commit planned against the old text
  is refused as "splice failed" and can be retried.
- On Windows, `commit replace` could report "no occurrences … nothing
  changed" for text that is in the file, when another process (a concurrent
  rnav commit) was renaming a new version over it at that moment: the failed
  read was taken as an unreadable file. A plan now retries such a read under
  the file's commit lock.
- In a repo whose files have no symbols at all (only Markdown, text and the
  like), every command rebuilt the index from scratch. The index now records
  that its symbol table is complete even when it is empty, so such a repo is
  indexed once and then updated incrementally like any other. The index format
  goes to version 4: existing indexes are rebuilt once, on the first command.

## [1.0.0] - Unreleased

The first stable release. rnav is a command-line tool AI coding agents use to
read and edit code: outlines, single symbols and search hits to read, and
edits that apply only when they match the file exactly. 16 languages (C, C++,
C#, Go, Java, JavaScript, Kotlin, Lua, PHP, Python, Ruby, Rust, Scala, Swift,
TypeScript, Zig) plus YAML and ERB addresses, each with a hand-written parser;
no language server, build step or configuration.

### What 1.0 contains

- **Reading**: `orient` (find symbols; `--address` for the shortest unique
  address), `focus` (outline, symbol, `Class:method`, bare name, lines, a span
  across two symbols, `--pad`, several targets per call), `files` (literal or
  `--regex` fulltext, path globs, automatic context for a handful of hits,
  `--context`, `--word`, loop tags and `--in-loop`), `refs` (code uses tagged
  `def`/`decl`/`call`/`ref`, test and view files labelled, comment/string
  mentions counted) and `changed` (symbols added, removed and modified between
  revisions or against the working tree, moves detected).
- **Editing**, one-shot and stateless: `plan` previews, `commit` applies,
  all-or-nothing across files. `rename Old --to New` with a voted mask
  (`1`/`0`/`?`) or `--code` in one shot; `replace` by literal text, by symbol
  (`--in file:Symbol`), by line range, or as conflict-marker edit blocks;
  `insert --after/--before` a symbol or line; `drop` by line range or by
  `--match` with a vote; `set` for JSON/YAML values by key path; `create`.
  A partial vote applies only to the ballot it was voted on.
- **Checking**: `--verify` runs `.rnav/verify`, `$RNAV_VERIFY_CMD` or
  `go vet`, reports failures as addresses, warns when the check writes tracked
  files and when an edit touches generated files; `--verify=related` maps the
  changed files to their tests. `rnav verify --detect` / `--save` set it up.
- **Setup**: `rnav install` writes the agent cheatsheet into
  `~/.claude/CLAUDE.md` as a managed block; `rnav help <topic>` documents each
  area and `rnav help <command>` (or `rnav <command> --help`) lists its flags;
  `rnav version`.
- **Platforms**: Linux, macOS and Windows on amd64 and arm64. Paths print
  repo-relative with `/` everywhere; CRLF files keep their line endings.
- **Compatibility promise** for 1.x ([STABILITY.md](STABILITY.md)) and
  versioned `--json` output, schema 1 ([docs/json.md](docs/json.md)).
- **A proved edit core**: the vote-mask rules, the in-memory splice and the
  plan fingerprint are generated Go from a Lean model in `spec/` (via
  [leanto](https://github.com/jordw/leanto)), with machine-checked proofs that
  the mask applies exactly the `1` votes, overlapping edits are refused, an
  applied commit changes only the edited bytes, and deleting whole lines never
  joins two lines. The splice is also linear now: 10,000 hunks in a 5 MB file
  take milliseconds instead of seconds.

### Fixed since the pre-1.0 audit

- The splice refuses overlapping hunks and, when any file's write fails, rolls
  back every file already written, not just the failing one.
- Repo-relative paths are slash-form everywhere: in output, in the index and
  in the plan cache (they were OS-separated on Windows).
- `files --json` and `refs --json` printed absolute paths, and `changed`
  printed paths relative to the current directory; all output is now
  repo-relative.
- An index written by another rnav version is rebuilt, never read: every index
  reader checks the format version (two did not), and the rebuild stamp names
  the format as well as the extractors.
- `rename --code` refuses when it can't tell code from comment/string text
  with confidence, and comment/string classification is per language.
- `replace --in file:Symbol` or `file:lo-hi` with edit blocks applies them;
  with neither `--new` nor blocks it refuses instead of deleting the symbol.
- A whole-symbol `replace --in file:Symbol --new` whose new text starts with
  a doc comment replaces the old doc comment instead of duplicating it.
- Text inserted into a CRLF file takes CRLF line endings; `focus` no longer
  shows the trailing `\r` of CRLF lines.
- An absolute Windows path outside the repo (`C:\other\x.go:Sym`) is no longer
  split at the drive letter's colon.
- The plan cache and index fall back to `<repo>/.rnav/` when the home directory
  isn't writable, and `plan` warns when it can't record a ballot.
- Help lists exactly the flags each command accepts (a test now ties the two
  together): `commit`'s help was missing `--in`, `--to`, `--round`,
  `--substring`, `--old`, `--new` and `--match`, and read commands and `plan`
  silently accepted `--verify`.
- `plan` no longer prints an opaque plan hash.
- Two rnav processes committing to one file could both report success while
  one edit was lost; commits to a file are now serialized and the loser is
  refused cleanly.
- Several insertions at one offset land in the order they were added (they
  came out reversed, and past 12 edits in no fixed order), and a whole-line
  deletion's gap-closing stops at the next edit instead of eating a blank line
  that edit inserted.
- The incremental index missed new files under directories that held no
  indexed file (and renamed or moved directories) until a full rebuild.
- A truncated or corrupted index made `files` and `refs` panic; it is now
  detected and rebuilt.
- Index builds emitted each trigram up to 8 times (deduplicated later):
  cold builds are about 20% faster and use less memory.
- `set` on YAML quotes plain values holding `,[]{}` (they split flow
  collections), refuses paths or values that aren't valid UTF-8, rejects text
  after a flow value, and inserts into an empty document before its end marker.
- Comment/string classification: names inside Python f-string fields are code,
  and JS/TS regex literals and JSX apostrophes no longer open strings; checked
  against `go/scanner` over Go's own source, Python's `tokenize` and the
  TypeScript parser.
- Parser fixes: Go type/const/var spans, Python scopes, PEP 695 type aliases,
  Java record components, Ruby `Data.define`/`Struct.new` members, TS/JS
  destructuring, decorated members and JSX.
- Windows: the index reads instead of memory-mapping and locks with
  `LockFileEx`; file replacement retries transient failures; `--verify` finds
  Git for Windows' `sh` and runs `$RNAV_VERIFY_CMD` through `cmd.exe` when
  there is no `sh`.

### Removed

- The never-implemented `index` and `status` commands.

[Unreleased]: https://github.com/jordw/rnav/compare/v1.1.0...HEAD
[1.1.0]: https://github.com/jordw/rnav/releases/tag/v1.1.0
[1.0.0]: https://github.com/jordw/rnav/releases/tag/v1.0.0
