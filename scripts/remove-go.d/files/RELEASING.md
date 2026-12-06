# Releasing rnav

A release is a `vX.Y.Z` tag on `main`. Pushing the tag runs
`.github/workflows/release.yml`:

1. **test**: `cargo test --workspace` and the golden checks
   (`scripts/rs-ci-diff --check`, [CONTRIBUTING.md](CONTRIBUTING.md)).
2. **build**, one job per platform (linux/darwin/windows × amd64/arm64), each
   running `scripts/release-build <tag> <os> <arch> dist`. An archive
   (`rnav_<tag>_<os>_<arch>.tar.gz`, `.zip` for Windows) holds the binary and
   the docs:
   - `rnav` (`rnav.exe`), built with `cargo build --release --locked` on
     GitHub's runner for its OS with a pinned Rust (`RUST_VERSION` in the
     workflow): Linux through cargo-zigbuild against glibc 2.17 (any glibc
     distribution runs it), macOS for 11.0 and later, Windows with a static
     CRT. `RNAV_VERSION=<tag>` at build time makes `rnav version` print
     `rnav <tag>` and puts the tag in the binary as a stamp
     (`rnav-rs-version:<tag>;`).
   - `LICENSE`, `README.md`, `CHANGELOG.md`.

   Archives are deterministic (`scripts/release-pack.py`: sorted entries, the
   tag commit's time, owner 0): the same commit and toolchain give the same
   bytes. Each job then runs `scripts/release-check` as far as its runner can
   run the binary: **full** (contents, stamp, and `rnav version` prints
   `rnav <tag>`, run natively) for linux/amd64, darwin/arm64 and
   windows/amd64; **version**, the same under emulation, for linux/arm64
   (qemu) and darwin/amd64 (Rosetta); **static** (contents and stamp) for
   windows/arm64.
3. **release**: all six archives present and statically checked,
   `SHA256SUMS`, the notes from the tag's `CHANGELOG.md` section, and a
   GitHub release. A tag with a `-` (`v1.1.0-rc.1`) is published as a
   pre-release.

Linux builds are glibc, not musl: a static musl build measured 0–40 % slower
on `files` and ~17 % slower on a cold index build, musl's allocator being the
usual cause. On Alpine, build from source (`cargo install --locked --path
crates/rnav`).

## Dry run

Before a release that changes packaging or toolchains:

- **On GitHub, no release created**: Actions → Release → *Run workflow*
  (any branch), or

  ```sh
  gh workflow run release.yml --ref <branch> -f tag=v0.0.0-dry
  gh run watch
  gh run download <run-id> -n release-dry-run-v0.0.0-dry -D /tmp/dry
  ```

  This runs every job a tag push runs, with the archives stamped
  `v0.0.0-dry`, and stops before `gh release create`: the six archives,
  `SHA256SUMS` and the notes are the run's artifact
  `release-dry-run-<tag>`. A missing CHANGELOG section is only a notice
  here. The workflow file must be on the branch you run it from; a branch
  pushed for this (say `ci/release-dry-run`) is deleted afterwards.
- **Locally**: `scripts/release-dry-run [tag] [outdir]` builds every archive
  this machine has toolchains for, writes `SHA256SUMS`, runs the full check
  on this host's own archive and the static one on the rest, and lists what
  it skipped and why (the build logs are in the outdir). Linux targets need
  zig and cargo-zigbuild (`pip install ziglang==0.13.0`, `cargo install
  cargo-zigbuild --version 0.24.1 --locked`) and `rustup target add
  x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu`; macOS targets build on
  a Mac, Windows ones on Windows (Git Bash, with MSVC). Without zig,
  `RNAV_RS_BUILDER=cargo` builds the Linux host target with plain cargo (not
  release-grade: it links the host's glibc). One archive:
  `scripts/release-build <tag> <os> <arch> <outdir>`, then
  `scripts/release-check <archive> <tag> [full|version|static]`.

Pick the version by [STABILITY.md](STABILITY.md) and the policy at the top of
[CHANGELOG.md](CHANGELOG.md): fixes are a patch, additions a minor, and
anything that breaks the 1.x promise waits for 2.0.

## Checklist

1. **CI is green on every OS** for the commit you will tag: the `CI` workflow
   (build, tests, clippy and rustfmt; the golden checks on Linux, macOS and
   Windows, Windows with `autocrlf` false and true) passed on `main`. For a
   risky release, push the commit to a `ci/<name>` branch first, run the
   release dry run there (above), and delete the branch afterwards.

2. **Smoke test** a build of that commit in a real repository (rnav itself is
   fine) and in a scratch repo:

   ```sh
   scripts/release-dry-run v0.0.0-smoke /tmp/dist   # this host's archive, fully checked
   d=$(mktemp -d) && tar -xzf /tmp/dist/rnav_v0.0.0-smoke_<os>_<arch>.tar.gz -C "$d"
   export PATH=$(echo "$d"/rnav_*):$PATH
   rnav version
   rnav orient replace_batch && rnav focus crates/rnav/src/edit/plan.rs:replace_batch
   rnav files TODO --json | head -c 300; echo
   rnav refs replace_batch --json | head -c 300; echo
   rnav changed HEAD~3 --json | head -n 2
   # in a scratch copy: a voted rename end to end
   rnav plan rename replace_batch --to replace_batch_x
   rnav commit rename replace_batch --to replace_batch_x <mask> --verify && git diff --stat
   rnav install --print | head -n 3
   ```

   Every `--json` object says `"schema":1` (or the schema the CHANGELOG
   announces), and exit codes match STABILITY.md.

3. **CHANGELOG.md**: move the `[Unreleased]` entries into a new
   `## [X.Y.Z] - YYYY-MM-DD` section (today's date), add the compare link at the
   bottom, and commit on `main`. The release job refuses a tag with no section.
   If the cheatsheet (`AGENTS.md`) changed, say so: `rnav install` must be
   re-run to pick it up.

4. **Tag and push** the CHANGELOG commit:

   ```sh
   git tag -a vX.Y.Z -m "rnav vX.Y.Z"
   git push origin vX.Y.Z
   ```

   Watch the `Release` workflow; it fails before publishing if tests or the
   golden checks fail, an archive is missing or malformed, `rnav version`
   doesn't report `rnav vX.Y.Z`, or the CHANGELOG section is missing.

5. **Verify the release**: the release page lists six archives and
   `SHA256SUMS`; download one and check it: `sha256sum -c SHA256SUMS
   --ignore-missing`, then `scripts/release-check <archive> vX.Y.Z` (or by
   hand: `rnav` is in it, and `rnav version` prints `rnav vX.Y.Z`).

6. **Open the next cycle**: an empty `## [Unreleased]` section stays at the top
   of CHANGELOG.md.

## If a release goes wrong

Never move or reuse a published tag: users, mirrors and caches have already
fetched it. Fix forward with the next patch version. A release with a broken
binary can be marked as a pre-release or deleted on GitHub, but the tag stays.
