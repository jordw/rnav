# spec/: rnav's edit core in Lean

rnav promises that a commit is all-or-nothing and changes exactly what was
voted. The pure logic behind that promise is written here in Lean, with
proofs, and [leanto](https://github.com/jordw/leanto) generates the Rust that
rnav runs (`crates/editcore/leanto/`, committed). The proofs therefore cover
the code rnav actually runs. File I/O, hashing, fsync, rollback and error
messages stay hand-written Rust, around the generated calls.

| Lean (`RnavCore/`) | Generated Rust (`crates/editcore/leanto/src/rnav_core/`) | Called from |
|---|---|---|
| `Mask.checkMask`, `Mask.accepted` | `mask.rs` | the vote check of `commit rename` and `commit drop --match` (`crates/rnav/src/edit/`) |
| `Splice.splice` | `splice.rs` | `edit::txn::splice_file` (in `Transaction::commit`) |
| `Fingerprint.preimage` | `fingerprint.rs` | the plan fingerprint (`crates/rnav/src/edit/`; sha256 stays hand-written) |

`Specs/` states the properties in plain terms: one `Spec.*` definition
each, with a docstring. `Proofs/` proves them. `lake exe leanto check Specs
Proofs` confirms that every spec is proved, with no `sorry` and no
non-standard axiom (19 of 19).

- **Mask** (`Specs/Mask.lean`): the empty mask applies everything; otherwise
  only a `1` applies, so `0`, `?` and positions past the end never do.
  `checkMask` accepts exactly the masks of `0`/`1`/`?` bytes that are no longer
  than the ballot and cover its code candidates. A refused byte is reported at
  its first position. On a code-first ballot, an accepted mask votes every code
  candidate explicitly.
- **Splice** (`Specs/Splice.lean`): `splice` equals the splice loop rnav
  ran before it (modelled as `spliceRef`: reverse the edits, stable-sort by descending start,
  validate, splice from the end; a closing whole-line deletion also takes
  the blank lines after it, each `"\n"` or `"\r\n"`, up to the start of the
  next edit) on every input. It applies a file's edits exactly when all
  spans are in range and no two overlap. The result is the file's bytes
  outside the edits, in order, with each replacement in its place and
  whole, edits at one offset in the order they were given; a whole-line
  deletion may also drop blank lines of the file, only before the next edit
  (`changesOnlyEditsAndGaps`; `changesOnlyEdits` for literal edits).
  Splicing from the end equals splicing from the front with shifted offsets.
  Closing the gap after a deleted line removes only whole blank lines (never
  the `"\r"` of a CRLF without its `"\n"`), stops at the next edit and never
  joins two lines: for the loop's step (`closeGapJoinsNoLines`) and, for one
  deletion, for the generated splice itself, stated without the model
  (`deleteLinesNeverJoins`).
- **Fingerprint** (`Specs/Fingerprint.lean`): the bytes the fingerprint
  digests are injective in the ballot (files, offsets, lengths, replacements,
  in order) when no file name or replacement holds a NUL byte. A proved
  counterexample shows two ballots colliding without that condition.
  The Rust cache wrapper adds a version tag and source hashes to this encoding.
  The proof covers the encoding alone.

The generated splice is one forward pass, linear in the file: the loop it
replaced copied the rest of the file for every hunk. Replacements are
converted to the file's line ending before the splice, in hand-written code.
The goldens (`golden/`, [CONTRIBUTING.md](../CONTRIBUTING.md)) check whole
commits, splice included, byte for byte.

## Working on it

Lean v4.36.0 (`lean-toolchain`; the only version leanto supports) through
[elan](https://github.com/leanprover/elan); leanto is pinned to a commit in
`lakefile.toml`. Building rnav needs none of this.

```sh
make spec-check          # build, then check every spec is proved
make editcore-rs         # regenerate crates/editcore/leanto (crates/editcore/gen.sh)
make editcore-rs-check   # regenerate and fail if anything under leanto/ differs
```

After changing anything under `RnavCore/`, run `make editcore-rs` and commit
the Lean and the Rust together. Never edit `crates/editcore/leanto/` by hand.
It is a path dependency of the workspace, not a member, so clippy's `-D
warnings` does not apply to it, and its `rustfmt.toml` (written by `gen.sh`)
keeps `cargo fmt` off it, so the committed code stays byte for byte what
leanto wrote. The check fails on any file added, changed or deleted under
`leanto/`.

Known issues of the generated code, fixed upstream or not at all (never by
hand here): its `Cargo.toml` makes the `bigint` feature mandatory
(`--no-default-features` does not compile); the splice is quadratic in
close-gap deletions per file (`skip` on a shared `Arc` list copies it); and
it trips `clippy::needless_late_init`. Details: [docs/design/known-issues.md](../docs/design/known-issues.md).

## CI

Building and testing rnav (`.github/workflows/ci.yml`) does not need Lean.
The Lean side is its own workflow, `.github/workflows/spec.yml`: on a push to
`main` or `ci/**` that touches `spec/`, `crates/editcore/leanto/`, the
generator or the Makefile, and on demand. It installs elan, caches the
toolchain and `spec/.lake` (keyed on `spec/lean-toolchain` and
`spec/lake-manifest.json`), and runs:

```sh
make spec-check
make editcore-rs-check
```

It fails when a proof breaks or when the committed Rust no longer matches
what the Lean generates. A cold build takes a few minutes, a cached one
seconds.
