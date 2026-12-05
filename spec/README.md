# spec/: rnav's edit core in Lean

rnav promises that a commit is all-or-nothing and changes exactly what was
voted. The pure logic behind that promise is written here in Lean, with
proofs, and [leanto](https://github.com/jordw/leanto) generates the Go that
rnav runs (`internal/editcore/`, committed). The proofs therefore cover the
code rnav actually runs. File I/O, hashing, fsync, rollback and error
messages stay hand-written Go, around the generated calls.

| Lean (`RnavCore/`) | Generated Go | Called from |
|---|---|---|
| `Mask.checkMask`, `Mask.accepted` | `editcore/rnavcore/mask` | `dispatch.checkMask`, `plan.accepted` |
| `Splice.splice` | `editcore/rnavcore/splice` | `edit.spliceFile` (in `Transaction.Commit`) |
| `Fingerprint.preimage` | `editcore/rnavcore/fingerprint` | `plan.Plan.Fingerprint` (sha256 stays in Go) |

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
- **Splice** (`Specs/Splice.lean`): `splice` equals rnav's Go loop
  (`spliceRef`: reverse the edits, stable-sort by descending start,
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

The generated splice also replaces a quadratic loop (it copied the rest of
the file for every hunk) with one forward pass: `go test ./internal/edit
-bench Splice` compares the two, and `TestSplice_MatchesLegacyLoop` checks
them against each other on 200,000 random cases, LF and CRLF (with enough
gaps cut short by a following edit, and insertions at one offset, to
count). `FuzzTransactionSplice` checks whole commits against a model. Replacements
are converted to the file's line ending in Go before the splice.

## Working on it

Lean v4.36.0 (`lean-toolchain`; the only version leanto supports) through
[elan](https://github.com/leanprover/elan); leanto is pinned to a commit in
`lakefile.toml`. Building rnav needs none of this.

```sh
make spec-check        # build, then check every spec is proved
make editcore          # regenerate internal/editcore (scripts/gen-editcore.sh)
make editcore-check    # regenerate and fail if the committed Go differs
```

After changing anything under `RnavCore/`, run `make editcore` and commit
the Lean and the Go together. Never edit `internal/editcore/` by hand
(`.gitattributes` marks it generated). The script deletes the `go.mod` that
leanto writes, so the generated packages are part of rnav's module and
`go.mod` gains no dependency. The runtime (`editcore/rt`) uses the standard
library only.

## CI

rnav's Go CI (`.github/workflows/ci.yml`) does not need Lean. The Lean
side is its own workflow, `.github/workflows/spec.yml`: on a push to `main`
or `ci/**` that touches `spec/`, `internal/editcore/` or the generator, and
on demand. It installs elan, caches the toolchain and `spec/.lake` (keyed on
`spec/lean-toolchain` and `spec/lake-manifest.json`), and runs:

```sh
make spec-check
make editcore-check    # regenerate; `git diff --exit-code` on internal/editcore
```

It fails when a proof breaks or when the committed Go no longer matches
what the Lean generates. A cold build takes about two minutes: one for
leanto's library and one for its `leanto` command.
