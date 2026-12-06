# Goldens: rnav's expected outputs, byte for byte

Every harness checks rnav against a record in this directory: what rnav
printed, exited with, and left on disk, for every case. They change only
when a change re-records them on purpose. The design they pin is described
in [docs/design/](../docs/design/README.md).

```
scripts/rs-ci-diff            # check (the default): rnav vs golden/, byte for byte
scripts/rs-ci-diff --check    # the same, spelled out
scripts/rs-ci-diff --record   # record: rnav runs, golden/ is rewritten
```

`--native` restricts either to the OS-dependent subset (paths, the walk, the
index, the platform corpus). Each harness takes the same mode from
`RS_GOLDEN=record|check` (rs-ci-diff exports it; unset means check), so one
harness can be checked or re-recorded alone too.

**Recording is for intentional behaviour changes.** Run `--check` first and
read every failure: each should be the change you meant. Then
`scripts/rs-ci-diff --record` (Linux: the full set; macOS/Windows: `--native
--record`, run by the `golden-record` job of `.github/workflows/ci.yml`, which
uploads `golden/<os>/…` as an artifact to commit). `git diff --stat
golden` shows what moved, and the transcripts diff as text; commit them
with the change.

## What each harness checks

| what | harness |
|---|---|
| `files`, `orient`, `focus`, `refs`, `changed` output | `scripts/rsdiff <corpus> <lists>`: `harness/common.txt`, `readcmd*.txt`, `refs*.txt`, `changed*.txt`, `platform.txt`, `bytepaths*.txt`; generated lists from `harness/gen_*.py` |
| synthetic and edge corpora | `harness/mkcorpus*.sh` (`oddnames.py` adds paths that are not UTF-8, or in U+10FF00..U+10FFFF, to each) |
| index-driven search under edits | `scripts/rsdiff` on `harness/mutations.txt` with `RNAV_RS_WALKCHECK=1` (each query's file set also checked against a real walk) |
| index bytes; ticked indexes; one shared index | `scripts/rsdiff-index`, `scripts/rs-writer-ticks`, `scripts/rs-shared-index` |
| parsers | `crates/parsers/diff.sh` over the frozen fixture corpus and this repo |
| comment/string classifier | `crates/refs/diff.sh` (`classifydump`) |
| `files` annotations | `rnav __symdump` |
| edit core | `crates/editcore/difftest/core_diff.py` (`coredump`) |
| edit commands | `crates/editcore/difftest/oracle.py`; `scripts/rsdiff-edit` with `harness/edit-*.txt`, `vote-*.txt`; `scripts/rs-edit-crash` (abort at every commit step, random kills, recovery); `harness/concurrency.py` |
| `set` | `rnav __setdump` (structedit's core), `harness/set_oracle.py`, `harness/set-synthetic.txt` |
| `verify` | `harness/verify_diff.py` (fixtures with their resulting trees, kill -9 and races on `--save`) |
| the front (usage, `help`, `--help`, `version`, `install`) | `harness/front_diff.py`; `scripts/rs-version-check` |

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
golden/
  golden.py               the transcript library and CLI
  gharness.py             shared pieces of the Python harnesses
  corpus/rnav.bundle      this repo's history up to PIN (git bundle)
  corpus/materialize.py   that corpus, fixed mtimes, fixed commit ids
  corpus/…                other frozen inputs (fixture corpora, set seeds)
  <harness>/<os>/…        per-OS goldens (linux, darwin, windows)
  <harness>/common/…      OS-independent goldens (pure computation on bytes)
```

## Determinism rules

- **No live repo.** "This repo" means `corpus/materialize.py`: rnav at PIN
  (`--history`: the bundle cloned, real commit ids; `--fresh`: PIN's tree
  committed once with a fixed author and date). Every file's mtime is fixed
  (`.git/index` a minute later, refreshed, so git never rewrites it), so the
  index bytes are the same on every run and every path. PIN is an older rnav
  tree, mostly Go sources (`internal/`, `tools/`, …): corpus files, inputs
  in a language rnav supports, like any other.
- **Fixed seeds, fixed counts.** Goldens are recorded at `RSDIFF_SEED=1`,
  `RS_CI_CASES=1`. Generated command lists and cases are stored in the
  golden itself (as a record), so check mode never depends on the generator
  or Python's `random` across versions.
- **Generated corpora** (`harness/mkcorpus*.sh`) are deterministic
  scripts; where index bytes are compared their mtimes are fixed after
  generation.
- The fixture corpora (test literals of the parsers, the classifier and the
  loop analysis, plus mutants) are frozen under `corpus/` and never
  regenerated.

## The pure-computation dumps (rs-ci-diff steps 2, 3, 3b, 4)

- **Fixture corpora**: `corpus/fixtures-{parsers,classify,loops}.tar.xz`,
  string literals of the parser, classifier and loops tests (plus mutants),
  each input once with its extensions listed (`corpus/fixtures.py
  expand`; USTAR, sorted, mtime 0, owner 0, xz 9). Both modes only expand
  them.
- **parsers/common/, classify/common/**: the symdump and classifydump JSON
  lines (`dumpgold.py`), on `fixtures` (the corpus plus the crate's
  `testdata/targeted`) and `repo` (the pinned corpus). Lines are grouped
  per root label and extension with the path made relative and the
  extension dropped; a group equal to an earlier one is a `same` reference.
- **editcore/common/core.txt**: the 20000 cases themselves and the expected
  output (`core_diff.py`); check replays the stored cases.
- **annotations/<os>/{repo,synth}.txt, annotations/common/{loops,lits}.txt**:
  step 3b's `.o` tree (`rnav __symdump`), one record per annotated file
  (`treegold.py`).
- **set-oracle/, setdiff/**: `plan`/`commit set` and structedit's core
  (`rnav __setdump`) on the frozen seeds `corpus/set-seeds.bin`.
- **Step 2's generated tables** are frozen: the committed `lower_table.rs`
  and `crates/rnav/testdata/{winpath,unixpath}.golden` (the pathrules.rs
  cargo tests' goldens).
