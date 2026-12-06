# Goldens: Go's outputs, frozen

Until the cutover every Rust check compared against the Go binary at run
time. Go is going away entirely, so each differential harness can now also
**record** what Go does into this directory and **check** the Rust binary
against that record with no Go anywhere.

```
scripts/rs-ci-diff            # diff:   Go and Rust both run (needs go)
scripts/rs-ci-diff --record   # record: Go runs, rust/golden/ is rewritten (needs go)
scripts/rs-ci-diff --check    # check:  Rust alone vs rust/golden/, byte for byte (no go)
```

`--native` restricts any of them to the OS-dependent subset, as before. Each
harness takes the same mode from `RS_GOLDEN=record|check` (rs-ci-diff exports
it), so one harness can be re-recorded alone too.

**Re-recording is one command** on each OS: `scripts/rs-ci-diff --record`
(Linux: the full set; macOS/Windows: `--native --record`, run by the
`golden-record` job of `.github/workflows/rust.yml`, which uploads
`rust/golden/<os>/…` as an artifact to commit). Then `git diff --stat
rust/golden` shows what moved, and the transcripts diff as text.

## Format

A golden is a **transcript** (`golden.py`): records of a title line and
length-prefixed raw fields.

```
=== files TODO --json
-- exit 1
0
-- stdout 1234
<1234 raw bytes>
-- stderr 0

```

- Bytes are stored raw (non-UTF-8, CR, NUL survive); the length prefix makes
  the file parse exactly and still read and diff as text.
- A transcript over 2 MiB is stored as `<name>.xz` (lzma preset 9). Exactly
  one of the two exists.
- Large binary outputs (index files) are stored as their sha256 plus a
  decoded summary (header fields, counts), not their bytes: a mismatch says
  which index and which field moved.
- **Paths are normalised** before storing and before comparing, with the same
  function (`golden.norm`): the scratch dir, corpus dir, HOME and RNAV_HOME
  become placeholders (`$CORPUS`, `$SCRATCH`, `$HOME`, …), in every spelling
  (`/`, `\`, macOS `/private`). Nothing else is rewritten.
- A check fails on a differing field, a missing record, and a golden record
  no longer produced (the harness dropped a case: re-record).

## Layout

```
rust/golden/
  golden.py               the transcript library and CLI
  corpus/rnav.bundle      this repo's history up to PIN (git bundle)
  corpus/materialize.py   that corpus, fixed mtimes, fixed commit ids
  corpus/…                other frozen inputs (fixture corpora that Go code generated)
  <harness>/<os>/…        per-OS goldens (linux, darwin, windows)
  <harness>/common/…      OS-independent goldens (pure computation on bytes)
```

## Determinism rules

- **No live repo.** "This repo" means `corpus/materialize.py`: rnav at PIN
  (`--history`: the bundle cloned, real commit ids; `--fresh`: PIN's tree
  committed once with a fixed author and date). Every file's mtime is fixed
  (`.git/index` a minute later, refreshed, so git never rewrites it), so the
  index bytes are the same on every run and every path.
- **Fixed seeds, fixed counts.** Goldens are recorded at `RSDIFF_SEED=1`,
  `RS_CI_CASES=1`. Generated command lists and cases are stored in the
  golden itself (as a record), so check mode never depends on the generator
  or Python's `random` across versions.
- **Generated corpora** (`rust/rsdiff/mkcorpus*.sh`) are deterministic
  scripts; where index bytes are compared their mtimes are fixed after
  generation.
- Inputs that only Go code could generate (the fixture corpora from Go test
  literals) are frozen as tarballs under `corpus/`.

## The pure-computation dumps (rs-ci-diff steps 2, 3, 3b, 4)

- **Fixture corpora**: `corpus/fixtures-{parsers,classify,loops}.tar.xz`,
  what Go's `fixturecorpus` wrote from Go test literals (plus mutants), each
  input once with its extensions listed (`corpus/fixtures.py freeze|expand`;
  USTAR, sorted, mtime 0, owner 0, xz 9). `--record` (from Go) regenerates
  and refreezes them, rewriting a tarball only when its content changed;
  `--record-from-rust` and `--check` only expand them.
- **parsers/common/, classify/common/**: the symdump and classifydump JSON
  lines (`dumpgold.py`), on `fixtures` (the corpus plus the crate's
  `testdata/targeted`) and `repo` (the pinned corpus). Lines are grouped
  per root label and extension with the path made relative and the
  extension dropped; a group equal to an earlier one is a `same` reference.
- **editcore/common/core.txt**: the 20000 cases themselves and the oracle's
  output (`core_diff.py`); check replays the stored cases.
- **annotations/<os>/{repo,synth}.txt, annotations/common/{loops,lits}.txt**:
  step 3b's `.o` tree, one record per annotated file (`treegold.py`).
- **Step 2's generated tables** are not re-derived without Go: the committed
  `golower_table.rs` and `rust/crates/rnav/testdata/{winpath,unixpath}.golden`
  (the gopath.rs cargo tests' goldens) are the frozen output.
