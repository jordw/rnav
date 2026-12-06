# Known issues

Documented and not fixed. Behaviour quirks pinned by the goldens are listed
with their component ([parsers.md](parsers.md), [commands.md](commands.md),
[edits.md](edits.md)); this page is the limitations.

## The generated edit core (leanto's Rust backend)

The generator lives upstream; generated code is never edited by hand
([spec/README.md](../../spec/README.md)).

- The generated `Cargo.toml` makes the `bigint` feature (num-bigint,
  num-integer, num-traits) mandatory: `--no-default-features` does not
  compile. rnav never needs a `Nat` past u64.
- The generated splice is quadratic in close-gap deletions per file.
  rnav routes around it by splicing in pieces
  ([edits.md](edits.md), "Splicing in pieces"); the fix proper is a slice
  view for list suffixes in the backend's runtime template.
- The generated code trips `clippy::needless_late_init` (`splice.rs`), so
  `crates/editcore/leanto` is excluded from the workspace and its lint.

## The walk cache

- It trusts directory timestamps, as git's untracked cache does, and only on
  the file systems listed in [walk-cache.md](walk-cache.md); it assumes the
  clock is not more than 3 s ahead of the file system's. Elsewhere every
  query walks; `RNAV_RS_WALK=1` forces the walk anywhere.
- On Windows it is off, so `files` is not faster there than a walk.
- A file system mounted deep inside a repo is found only while walking, so
  each query there walks twice (the partial snapshot walk, then the real
  one) until the mount goes. A "disabled" marker in the snapshot would
  avoid it.

## Search

- Literal search misses a content change that keeps both size and mtime
  (`touch -r`); regex search sees it ([walk-cache.md](walk-cache.md)).
- A literal pattern containing invalid UTF-8 misses hits in files holding
  those raw bytes ([commands.md](commands.md), "`files`").
- `refs` memory is O(hits × line length) ([parsers.md](parsers.md)).

## Index

- Patching a large index reloads and rewrites the whole file; small changes
  to large indexes are deferred to the dirty tracker instead
  ([index.md](index.md)).

## Platforms

- `pathrules`'s `rel` never returns for a UNC share root against itself with a
  trailing separator or `..`; reachable only with a repo at the root of a
  UNC share ([paths.md](paths.md)).
- A repo at a file system or drive root (`/`, `C:\`) is not exercised.
