# Rust step 2b: native `files` without the Go sidecar, and index-driven search

Owner area: `files.rs`, search and the index read paths (`rust/crates/rnav`).
Oracle: the Go `rnav` built from this repo; bar: byte-identical stdout,
stderr and exit code. `files` stays off `handoff::NATIVE` (the parent flips
it); everything here is tested through `RNAV_RS_NATIVE=files`.

Host: shared 2-vCPU arm64 VM, 7.7 GB RAM, Go 1.24.4, Rust 1.100. Host noise
is ±20–40 % between identical runs: read ratios of about 1.3× or more as
signal.

## 1. Annotations without the sidecar

`files` prints, per hit, its enclosing symbol (`[Symbol]`, `"symbol"` in
`--json`, the symbol labels of context regions) and its loop context
(`[in loop: .each L42]`, `--in-loop`). Until now Rust read both from a
sidecar Go wrote (`tools/rsoracle`, `RNAV_RS_ORACLE`, `oracle.rs`). Now:

- **`symbols.rs`** replaces `oracle.rs`: Go's `GetSymbolsByFile` path
  (`parseFile`: stat, `Parseable`, read, `Parse` with `safeParse`) on the
  parsers crate, per hit file, cached per run. `resolveReceivers` only
  changes symbol types, which `files` never prints. A parser panic is
  "no symbols" (the parsers crate catches it), and with `RNAV_DEBUG` prints
  Go's line (`extract::parsing` marks the thread for the panic hook).
- **`loops.rs`**: a port of `internal/loops` (1.6k lines of Go: the
  C-family/JS/JSX scanner with its JSX snapshot-and-rewind, the Ruby
  scanner with heredocs, `%` literals and endless defs, the Python
  indentation scanner, ERB-to-Ruby blanking), `Analyze`, `Info.At`. Go's
  lexkit pieces the parsers crate lacked (`CFamilyStrings`,
  `ScanInterpolatedString` with Ruby's interpolation, a signed `PeekAt`)
  are local to it.
- `files` runs on a 1 GiB-reserved stack (main.rs): the parsers recurse per
  nesting level, as the writer's threads already do (SPIKE-writer.md).
- The sidecar path is gone from the shipped code: `oracle.rs` and
  `RNAV_RS_ORACLE` are deleted, `scripts/rsdiff` and `rs-shared-index` no
  longer generate it. `tools/rsoracle` stays as test tooling: it is the Go
  side of a new differential, `rnav __symdump <dir> <out>` (a test hook like
  `__build-index`, never on NATIVE), which writes the same per-file dump
  from the Rust code. `rs-ci-diff` diffs the two trees on this repo, on the
  `internal/loops` test literals (+10 mutants each) and on the parser
  fixtures corpus.

### Verified

`diff -r` of `tools/rsoracle` vs `rnav __symdump` (every walked file's
symbols and loops), zero differing files on all of:

| corpus | files walked | files with symbols or loops | loops |
|---|---:|---:|---:|
| rnav (this repo) | 1,189 | 891 | 3,172 |
| rails | 5,028 | 3,829 | 7,579 |
| django | 7,104 | 2,360 | 5,226 |
| react | 7,267 | 4,156 | 7,005 |
| discourse (Ruby, ERB, JS) | 28,200 | 18,622 | 27,562 |
| fixtures: every string literal of the ondemand, lexkit and loops tests, 20 mutants each, × 14 extensions | 496,860 | 48,633 | 12,000+ |

Then `files` end to end with no sidecar: rsdiff on this repo (102/102),
the synthetic corpus (147/147), rs-shared-index (alternating, text-only and
races, 0 failures).

## 2. Index-driven search

### What Go's per-query walk guarantees (the freshness argument)

Go's `files` does, per query: `ensureIndex` (the tick, when the 3 s walk
TTL or `.git/index` says so), then `walk.RepoFiles` over the whole tree,
then for each walked file `ContentFilter` (literal search only) and a read.
So:

1. **The file set is the file system at query time.** Whatever the tick
   did or missed (the TTL window, the tick's dir-mtime heuristics and the
   MEMO's bug 2, deferred patches in the dirty tracker), the walk lists
   every file the walker admits *now*: not ignored by name, `.gitignore`
   (root + nested, last match wins) or the default list; not a symlink; not
   inside a nested repo (a directory with `.git`); lstat ≤ 1 MiB.
2. **The index only prunes, and never hides a hit.** `ContentFilter` reads
   a walked file when it is a trigram candidate, *or* not in the index's
   file table, *or* its stat (mtime ns, size) differs from the table's (or
   cannot be taken). So any file modified since it was indexed is read.
   The one change it cannot see is a content change that keeps both mtime
   and size (`touch -r`, or two writes in one timestamp tick around the
   index's read): Go's literal search misses it, its regex search (which
   reads every walked file) does not. Rust must reproduce both.
3. Nothing else is cached: no result depends on the walk stamp, the TTL or
   the dirty tracker, only on the file system and the index's bytes.

So the walk is what any index-driven search must replace exactly; the
tick's own dir-mtime check cannot (it is a heuristic with a 2 s slack, only
looks at directories that hold indexed files, and has the MEMO's bug 2).

### What Rust does instead (`walkcache.rs`)

A snapshot of the last walk, `rs-walk.snap` in the index dir (Rust-only;
Go never lists the index dir, only its `plans/`), checked per query:

- **Directories.** Every directory the walk entered is recorded with
  (dev, ino, ctime, mtime) from an lstat taken *before* its readdir, and
  its eligible files (passing the name, symlink and `.gitignore` rules;
  admission by size is per query). Adding, removing or renaming an entry
  moves the directory's mtime and ctime; a chmod or ACL change moves its
  ctime; replacing it moves its inode. So an equal stat proves an equal
  listing, as git's untracked cache assumes.
- **The racy window.** A change in the same timestamp tick as the
  observation would leave the stat equal. A record is "safe" only if both
  times are older than 3 s before the observation started (coarse
  timestamps: 1–2 s on some file systems, the kernel's coarse clock);
  otherwise it is re-listed on every query until observed safely. Go's tick
  uses a 2 s slack for the same reason.
- **Nested repos.** A directory with `.git` is recorded with its own stat:
  creating or removing `.git` moves it. A `.git` that is a symlink (it can
  start or stop resolving without its directory changing) disables the
  snapshot.
- **`.gitignore`.** Each one in an entered directory is recorded with its
  stat, taken before the walk's matcher reads it. Any change (stat, racy,
  appearing or disappearing, including the root's, which switches the
  default-ignore mode) sends the query to a full walk: the rules of the
  whole tree may have changed. A symlinked `.gitignore` disables the
  snapshot.
- **Files.** Every eligible file is lstat'd per query (through its
  directory's fd: one open per directory, `fstatat` per name). That stat
  is both the walker's 1 MiB test, which can flip in place, and
  `ContentFilter`'s mtime/size test, so the per-file semantics are Go's
  exactly; the stat is the same object Go stats (the entry is not a
  symlink, or its directory would have changed).
- **What it cannot see** (a name that is not UTF-8, the symlinks above): no
  snapshot is kept and the query walks, as before.
- **Updating.** A query re-lists only the directories whose stat moved (or
  are racy), walks new subdirectories, drops vanished subtrees, and
  rewrites the snapshot (atomic rename, no fsync; a checksum rejects a torn
  file). Records carry what they were observed with, so concurrent writers
  are harmless: whichever rename lands, every record in it is a true
  statement about the moment it was observed.
- The snapshot is keyed by repo root and effective uid (another user may
  not list the same directories). The glob path never builds an index, so
  it uses the cache only when the index dir already exists (it never
  creates one, as Go's glob does not).

Then the search: literal patterns apply Go's `ContentFilter` to the cached
lstats (candidates and the file table from one mmap of the index, keyed by
path bytes; a duplicated path takes the last entry's stat and is a
candidate if any entry is, as Go's two maps do); regex searches read every
admitted file, as Go does (no trigram pruning: item 2 above says it would
differ on a `touch -r`); `--in` scopes and globs filter paths before any
stat; reads run on 4+ threads; results are sorted as before.

Assumptions, as for git's untracked cache: the file system updates a
directory's ctime/mtime on every entry change (true of ext4, xfs, btrfs,
APFS, tmpfs, overlayfs; `RNAV_RS_WALK=1` forces the walk elsewhere), and
the wall clock is not more than 3 s ahead of the file system's timestamps.

### Verified

All with `RNAV_RS_WALKCHECK=1`: each Rust query also runs the real walk
and exits 99 if the two file sets differ.

- `rust/rsdiff/mutations.txt` (new, in rs-ci-diff on a scratch copy of
  HEAD, separate and shared homes): files added within the TTL, into a
  directory holding only directories (the MEMO's bug 2 shape), edits in
  place after records are safe, a same-size edit with mtime put back
  (literal and regex), over and under the 1 MiB cap in place, binary in
  place, nested repo as a `.git` dir / `.git` file / removed (within and
  past the TTL), nested `.gitignore` created / edited in place / removed,
  root `.gitignore` edited / removed (default ignores) / restored,
  symlinks (file, dir, a file replaced by one), chmod 000 on a dir and a
  file, file and dir renames, a dir replaced by a file and back,
  atomic-rename edits, a burst of 40 new dirs, deletions, symlinked `.git`
  and `.gitignore` (the cache steps aside), a dir with a future mtime, a
  commit; queries after each step: literal, regex, glob, `--in`, `--json`,
  `--context`. 75/75 identical, separate and shared homes. The trace
  (`RNAV_RS_WALKTRACE`) shows every path taken: 14 unchanged, 31 partial
  re-lists, 25 full walks (`.gitignore` churn), 2 new, 3 unsafe.
  With the nested-repo step below added: 80/80.
- rsdiff on this repo (102/102, separate and shared homes), the synthetic
  corpus (147/147), rs-shared-index (0 failures).

A bug the list caught after a first pass, fixed: re-listing dropped a
moved directory's old subtree as a *prefix range* of the sorted records,
but in path order `"n" < "n-b" < "n/x"`, so a sibling `n-b` ended the range
and `n/x` survived: a directory that became a nested repo kept its files.
The list now has that exact shape (and the binary before the fix fails it,
78/80); records check their ancestors against the dropped set instead.

(Big-corpus runs and benchmarks: below.)

### Big corpora (all with `RNAV_RS_WALKCHECK=1`)

| corpus | lists | commands | identical |
|---|---|---:|---:|
| kubernetes (shallow clone) | common + kubernetes + 150 randomized (`gen_random.py`, seed 7) + mutations | 330 | 330 |
| kubernetes | mutations again on the final build, one shared home | 80 | 80 |
| vscode (shallow clone) | common + vscode + 150 randomized (seed 11) + mutations | 330 | 330 |
| rails, django, react, discourse (polyglot: Ruby/ERB, Python, JSX, JS) | common + 100 randomized (seed 3) + mutations, each | 4 × 267 | 4 × 267 |

(The first kubernetes run started on the build before the ancestry fix and
picked up the fixed binary partway; the second run is the final build.)

### Benchmarks

`python3 rust/bench_files.py <corpus> 5 go=… rswalk=… rs=…`: median of 5
interleaved rounds, wall ms. `go` is the Go rnav, `rswalk` the Rust `files`
before this step (walk per query, native annotations: commit 1f4792a), `rs`
this step. `warm`: index fresh, walk stamp younger than the 3 s TTL;
`warm+tick`: stamp aged, so the command first runs the index tick (the
usual case between agent turns); `warm+edit`: as warm+tick after rewriting
one file. Each home first builds its index with a fulltext query (a glob
alone never builds one; in a session the index exists).

**kubernetes** (32k files):

| query | mode | Go | Rust, walk | Rust, index-driven | Go / index-driven |
|---|---|---:|---:|---:|---:|
| `files NewForConfigOrDie` | warm | 411 | 315 | **57** | 7.3× |
| | warm+tick | 590 | 405 | 161 | 3.7× |
| | warm+edit | 526 | 409 | 158 | 3.3× |
| `files TODO` (7.5k hits) | warm | 481 | 372 | 128 | 3.8× |
| | warm+tick | 642 | 461 | 234 | 2.7× |
| `files --regex 'func \(kl \*Kubelet\) [a-z]'` | warm | 738 | 382 | 169 | 4.4× |
| | warm+tick | 918 | 476 | 281 | 3.3× |
| `files '**/*_test.go'` | warm | 392 | 288 | **28** | 13.8× |
| | warm+tick | 405 | 286 | 30 | 13.7× |
| `files NewForConfigOrDie --in pkg/kubelet` | warm | 398 | 312 | 57 | 7.0× |
| | warm+tick | 562 | 413 | 166 | 3.4× |
| `files 'func (kl *Kubelet)'` | warm | 396 | 321 | **45** | 8.9× |
| | warm+tick | 544 | 391 | 154 | 3.5× |

**vscode** (22k files):

| query | mode | Go | Rust, walk | Rust, index-driven | Go / index-driven |
|---|---|---:|---:|---:|---:|
| `files IEditorService` | warm | 425 | 248 | 81 | 5.2× |
| | warm+tick | 495 | 331 | 159 | 3.1× |
| `files createDecorator` | warm | 442 | 279 | 71 | 6.2× |
| | warm+tick | 514 | 362 | 154 | 3.3× |
| `files TODO` | warm | 411 | 264 | 83 | 5.0× |
| | warm+tick | 486 | 331 | 156 | 3.1× |
| `files --regex 'constructor\(\s*@\w+'` | warm | 790 | 389 | 232 | 3.4× |
| | warm+tick | 855 | 483 | 304 | 2.8× |
| `files '**/*.ts'` | warm | 346 | 218 | **36** | 9.6× |
| | warm+tick | 353 | 213 | 34 | 10.4× |
| `files IEditorService --in src/vs/workbench/contrib` | warm | 374 | 249 | 55 | 6.8× |
| | warm+tick | 471 | 314 | 130 | 3.6× |

Peak RSS: Go 12–42 MB, Rust 12–41 MB.

### Where the time goes now

`RNAV_RS_TIMING=1` on kubernetes (in-process ms; wall adds ~10–20 ms of
process start, hit-file parsing and output):

| phase | warm literal | warm+tick literal | warm `TODO` | warm regex |
|---|---:|---:|---:|---:|
| index freshness (Staleness; the tick when stale) | 0.05 | **100–140** | 0.05 | 0.05 |
| snapshot read + decode (1.3 MB) | 2 | 1.5 | 2 | 2 |
| directory + file stats (6k dirs, 32k files) | 30–50 | 30–50 | 30–45 | 30–40 |
| ContentFilter (one mmap, file table map) | 3 | 3 | 3–5 | – |
| reads + grep | 10 | 10 | 80–100 (3.5k files) | 130–190 (every file) |

- The per-file stat is the floor of this design, and Go's semantics need
  it: `ContentFilter` checks every indexed file's stat, and an in-place edit
  changes no directory. One `fstatat` per file through its directory's fd
  costs ~1.2 µs on this VM (4 threads; 1 thread: ~55 ms).
- **warm+tick is dominated by the tick** (Go-parity `IncrementalTick`: a
  stat of every indexed file and every directory, then readdirs), which
  stats the same 32k files again. Next lever (the writer's code, not
  touched here): give the tick the same dir-fd stats, or let the tick and
  the walk cache share one stat pass.
- A regex reads every admitted file, as Go does. Pruning it by trigrams
  would differ from Go on a same-size `touch -r` edit (item 2 of the
  freshness argument), so it is not done.

## Gates (final build)

`go test ./...`, `gofmt -l`, `cargo fmt --check`, `cargo clippy --workspace
--all-targets -D warnings`, `cargo test --workspace`: clean. Full
`scripts/rs-ci-diff`: all passed (rsdiff 102/102 ×2, synthetic 147/147,
mutations 80/80 separate and shared; rsdiff-index, rs-writer-ticks; parsers
0 differing; symdump 0 differing on this repo, the loops literals (5,134
annotated files) and the fixtures (22,715); editcore; rs-shared-index).

## Go bugs met

None new. Matched as before: the invalid-UTF-8 literal that `ContentFilter`
lowercases to U+FFFD (SPIKE-files.md), and the literal search's blindness to
a same-size edit with its mtime put back (it is Go's `ContentFilter`
semantics; the mutation list checks Rust shares it, and that the regex path
does not).

## Left / for others

- **Non-UTF-8 file names**: Rust misses hits in them, walk or walk cache
  (pre-existing; `walk.rs` byte paths, 2c's area). The walk cache steps aside
  for them; the mutation step is commented out in `mutations.txt` until
  that lands.
- **The tick** is now most of warm+tick (100–140 ms on kubernetes) and
  re-stats what the walk cache stats; see "Where the time goes now".
- Small shared-file edits: `walk.rs` `MAX_SIZE` made `pub`; `index.rs`
  gains `with_content_filter`/`PathHasher` (`query`/`load_file_table` kept,
  now unused by `files`); `main.rs` runs `files` on a big stack and adds the
  `__symdump` hook; `handoff::implemented` lists `__symdump`; `libc` is a
  new dependency (already in the lock file via memmap2).
- `tools/rsoracle` (Go test tooling) only had its doc comment updated.
