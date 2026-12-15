# The index

Code: `crates/rnav/src/index.rs` (reader, writer, staleness),
`extract.rs` (the symbol extractor), `trigram.rs`. The index is derived
data: a missing, outdated or unreadable index means a rebuild or live
parsing, never a wrong answer ([DESIGN.md](../../DESIGN.md), "The index").

## Where it lives and what it holds

The index dir is `$RNAV_HOME/repos/<key>/` (default `~/.rnav`), or
`<repo>/.rnav/` when there is no home or it is not writable. The key is
the first 12 hex digits of the SHA-256 of the repo root, then `_` and the
root's base name. The root is hashed as `pathrules::eval_symlinks` resolves
it, as raw bytes ([paths.md](paths.md)), never through `fs::canonicalize`.

| file | what |
|---|---|
| `trigram.idx` | header, file table, trigram postings, symbol table, name postings (format 4) |
| `extractor-version` | the stamp: `format 4 extractor 4\n` |
| `.walk.stamp` | when the tree was last checked, and the directories the tick watches |
| `trigram.dirty` | the dirty tracker: files changed but not yet patched in |
| `.tick.lock` | the writers' lock |
| `rs-walk.snap` | the walk cache ([walk-cache.md](walk-cache.md)); deleting it costs one walk |
| `plans/` | the plan cache ([edits.md](edits.md)) |
| `root.txt` | the repo root the dir belongs to |

Every reader accepts exactly one format version, and the stamp names both
the format and the extractor version, so an index written by any other
rnav is rebuilt, never misread. Bump `EXTRACTOR_VERSION` whenever a parser
change alters the symbols it would store.

## Short identifier queries

The first one- or two-byte ASCII identifier query scans live files when
the index has no short-name entries. It then starts a background build
with the existing non-blocking writer lock. Readers continue to use
the old index until the replacement is published. No sidecar is needed.

The optional header bit `FLAG_SHORT_NAMES` (2) means all indexed files
have exact short-name postings. Keys have an uppercase ASCII `I` prefix
followed by the identifier bytes, padded with a zero for a single byte.
Case-folded trigrams cannot use this prefix. The tokenizer uses the same
ASCII word boundaries as the reference scanner, including non-code hits.
Candidate files are still scanned for locations and classification.
The flag survives incremental updates. Without it, a missing short-name
posting cannot rule out a file.

## The trust rule

The index is trusted when the stamp matches **and** the header carries
`FLAG_SYMBOLS_COMPLETE`. The flag is set only by a full build that ran the
extractor over every file, kept by ticks that re-extract what they patch,
and never set by a trigram-only writer. Otherwise the next command
rebuilds.

A complete table may be empty: a repo of only `.md`/`.txt` files is built
once and then ticked. (The rule used to be "stamp and at least one symbol",
which such a repo never met, so every command rebuilt it; the flag records
the evidence the symbol count stood for.)

An index whose header is inconsistent (say, a symbol offset past the end of
the file) is treated as absent and rebuilt. rnav never writes such a file;
it covers corruption from outside.

## Freshness: full build, tick, patch, deferral

`ensure_fresh` decides, cheapest first:

1. **Read-only fast path.** Trusted, `.git/index` unchanged and the walk
   stamp younger than `WALK_TTL` (3 s): nothing to do, no lock taken.
2. **Full build** (not trusted): walk the repo, extract trigrams and
   symbols. Entries of files whose size and mtime are unchanged are reused
   from the old index, but only from a complete table (an outdated index is
   removed first, so its stale symbols cannot be reused). If nothing
   changed, nothing is rewritten.
3. **Tick** (trusted but possibly stale): stat the indexed files, re-list
   watched directories whose mtime moved (within `DIR_MTIME_SLACK`, 2 s, of
   the last check, for coarse timestamps), and scan new directories. The
   watch list in `.walk.stamp` includes directories that hold no indexed
   files, so a new file in a new sibling directory is found.
4. **Patch** the changed files into the index (file table, trigram map,
   symbol table and name postings rebuilt around them, symbol ids
   remapped), re-extracting each.
5. **Defer**: when the index is large (`trigram.idx` ≥ 32 MiB) and few files
   changed (≤ 256), the tick only records them in the dirty tracker instead
   of rewriting the index. Readers treat tracked files as dirty: `files`
   reads them (the content filter re-stats every file anyway), and
   `orient`/`focus` re-parse them live ([commands.md](commands.md)). Past
   256 files a full patch runs.

A patch of a large index reloads and rewrites the whole file; it costs
about as much as a full build of the changed region plus two passes over
the index (2.7 s for 301 changed files on a 55 MB index). That is why
small changes to large indexes are deferred.

## Determinism

Output never depends on scheduling. A full build extracts on
`max(NumCPU, 8)` workers, then sorts results by path (bytewise, as raw
bytes) before assigning any file or symbol id; a patch extracts its files
in order on one thread. Every sort that decides index order, the tracker or
the stamp contents is bytewise. The goldens record the index bytes, so any
nondeterminism shows up as a golden failure.

The trigram map uses an integer hasher (`IntHasher`), not SipHash: with
SipHash, hashing the `trigram → file ids` map was about half of a cold
build.

Symbol name postings hash names with FNV-1a 64 over the lower-cased name
(`str`/`char` lower-casing).

## Concurrency and locks

Writers hold `.tick.lock`: a non-blocking try-lock for a tick (if another
process is ticking, skip: the reader's answer does not depend on the tick),
a blocking lock for a full build. `File::lock`/`try_lock`: `flock(2)` on
Unix, `LockFileEx` on Windows.

Readers take no lock. Every index file is replaced by atomic rename, so a
reader sees the old file or the new one, never a torn one. On Unix the
reader maps `trigram.idx`; on Windows it reads it, because a mapped section
would make the writer's rename over the file fail ([paths.md](paths.md)).

Any number of rnav processes may race on one index (cold, stale, under a
concurrent writer): each answer is one a quiet run would give.
`scripts/rs-shared-index` checks this (a crash, an exit other than 0/1, a
line from no version of the file, or a lost hit fails it).

## Parser panics: unwind, catch per file

The release profile unwinds (`panic = "unwind"` in the root `Cargo.toml`),
because with `abort` `catch_unwind` is a no-op and a parser bug would kill
rnav. `extract::index_extract` catches a panic per file and stores no
symbols for that file; the index is still flagged complete. A panic hook
keeps such a panic silent unless `RNAV_DEBUG` is set (then it prints
`rnav: parser panic on <path>: <message>`); any other panic goes to the
default hook. The hidden test hook `RNAV_RS_TEST_PANIC=<path suffix>`
injects one.

## Parser stacks: big-stack threads

Several parsers recurse once per nesting level, and some 1 MiB inputs need
far more than a default 8 MiB stack. Measured through the real parsers on
1 MiB files (the walk's size cap), deepest shape per family:

| shape (1 MiB) | stack needed |
|---|---:|
| `` `${ `` unclosed (TS) | ~43 MiB |
| `<a b={` unclosed (TSX) | ~30 MiB |
| `` `${…}` `` closed (TS) | ~26 MiB |
| `<a b={…}/>` (TSX) | ~20 MiB |
| `"#{` unclosed (Ruby) | ~17 MiB |
| 32 other shapes, all 16 languages | < 8 MiB |

Decision: run parsers on big-stack threads rather than rewrite them with an
explicit stack (which would risk their pinned output):

- `PARSE_STACK` (256 MiB, about 6× the worst measured) for the full build's
  workers, whose files are at most 1 MiB;
- `PATCH_STACK` (1 GiB) for the patch's single extraction thread and for
  commands that parse whole files of any size (`focus`, `refs`, `changed`,
  the edit commands): a modified or focused file is read whatever its size.

Stacks are reserved address space and committed only as recursion reaches
them, so peak RSS does not grow. If no thread with such a stack can be
started, the index write is skipped (`WriteBlocked::NoStack`; search stays
correct on a stale or missing index), worker pools fall back to fewer
threads (they share one work counter, so the command thread can do it
all), and a command whose own thread cannot start exits 2 (`internal
error`) rather than parse on a small stack. `scripts/rs-writer-ticks --deep` builds and patches
1 MiB TS, TSX, Ruby and Kotlin nestings on every CI run.

## SIMD byte search: memchr on by default

The `parsers` crate has `default = ["simd"]`: its lexer scans use `memchr`.
memchr is already in the `rnav` binary's dependency graph (through `regex`),
so this adds no crate. Measured with `symdump -bench` (MB/s, median of 5):

| corpus | std-only | memchr |
|---|---:|---:|
| C#: dotnet CoreLib + Text.Json, 41 MB | 228–230 | 300–302 |
| TS: vscode, 16,457 `.ts` files | 252 | 267 |
| Ruby: rails | 257 | 258 |
| Go: kubernetes `pkg/` | 212 | 250 |

No language got slower. `--no-default-features` still builds the std-only
scans.

The same lesson applies elsewhere: byte loops written as iterator filters
do not vectorise. Counting newlines with `filter().count()` instead of
`memchr_iter` once made a 130k-hunk `plan replace --all` 2.7× slower; the
edit path's byte helpers (`edit/bytes_util.rs`) use memchr throughout.
