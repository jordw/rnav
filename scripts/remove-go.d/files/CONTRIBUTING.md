# Working on rnav

rnav is a Cargo workspace at the repo root. [DESIGN.md](DESIGN.md) has the
code map; this page is how to build it, test it and change its behaviour
safely. Development on rnav uses rnav (`AGENTS.md`).

## Build

A stable Rust toolchain; releases pin one (`RUST_VERSION` in
`.github/workflows/release.yml`).

```sh
cargo build --release --locked -p rnav   # target/release/rnav
make install                             # that, into ~/.local/bin (BIN=...), then `rnav install`
cargo install --locked --path crates/rnav
```

`rnav version` prints `rnav <tag>` when `RNAV_VERSION=<tag>` is set at build
time (release builds); a dev build prints a version derived from the git
checkout (the tag on HEAD, else a pseudo-version
`v0.0.0-<commit time>-<rev12>`, `+dirty` for a modified tree).

## Test

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all --check
scripts/rs-ci-diff --check [scratch dir]   # the goldens, below; needs python3 and git
```

`make test` runs the first and the last. CI runs all four on Linux, and
`scripts/rs-ci-diff --native --check` (the OS-dependent subset: paths, the
walk, the index, locks, edits) on macOS and Windows, Windows with
`autocrlf` false and true. `--verify` in this repo runs `.rnav/verify`.

## Goldens

rnav's behaviour is pinned byte for byte by goldens under `golden/`
([golden/README.md](golden/README.md)): for each harness, the exact stdout,
stderr, exit code and files written of every command in its lists, on a
pinned copy of this repo (`golden/corpus/`) and on generated adversarial
corpora (`harness/mkcorpus*.sh`), the index files included (as a hash and a
decoded summary). They were recorded from the Go rnav when the Rust port
replaced it ([docs/port/](docs/port/README.md)), so they still say what rnav
did then, except where a later change re-recorded them on purpose.

`scripts/rs-ci-diff --check` runs the Rust binary alone against them. A
check fails on any differing byte, a missing record, or a record the harness
no longer produces.

To change behaviour on purpose (output, a heuristic, an error message, the
cheatsheet):

1. Make the change, run `scripts/rs-ci-diff --check`, and read every
   failure: each should be the change you meant.
2. Re-record from Rust: `scripts/rs-ci-diff --record-from-rust` (one
   harness alone: its own script with `RS_GOLDEN=record RS_GOLDEN_FROM=rust`).
3. `git diff --stat golden` shows what moved; the transcripts diff as text.
   Commit the goldens with the change, and say in CHANGELOG.md what changed.
4. The per-OS goldens (`golden/<harness>/darwin/`, `windows/`) are recorded
   on those OSes: CI's `golden-record` job runs `--native
   --record-from-rust` there and uploads them as an artifact to commit.

`AGENTS.md` and `help/*.md` are embedded in the binary (`crates/rnav/build.rs`)
and printed by `rnav help` and `rnav install`, so editing them is a behaviour
change too: re-record the front's goldens.

Command lists and corpus generators are in `harness/`; adding a case to a list
is adding a golden record, so record after adding. `bench/` has the speed
scripts the port used (each times two binaries on a corpus).

## The edit core

The vote mask, the splice and the plan fingerprint's preimage are generated
from a Lean model with proofs, into `crates/editcore/leanto/`. Never edit the
generated code by hand: change `spec/RnavCore/`, run `make editcore-rs` and
`make spec-check`, and commit both ([spec/README.md](spec/README.md)).
Building and testing rnav needs no Lean.

## Releases

[RELEASING.md](RELEASING.md). What a release may change is in
[STABILITY.md](STABILITY.md); every change goes in
[CHANGELOG.md](CHANGELOG.md) under `[Unreleased]`.
