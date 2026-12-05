# Releasing rnav

A release is a `vX.Y.Z` tag on `main`. Pushing the tag runs
`.github/workflows/release.yml`, which vets and tests, cross-builds
linux/darwin/windows × amd64/arm64 with the version stamped in
(`-X main.version=vX.Y.Z`), packs `.tar.gz` archives (`.zip` for Windows) with
`LICENSE`, `README.md` and `CHANGELOG.md`, writes `SHA256SUMS`, and publishes a
GitHub release whose notes are the tag's `CHANGELOG.md` section. A tag with a
`-` (`v1.1.0-rc.1`) is published as a pre-release.

Pick the version by [STABILITY.md](STABILITY.md) and the policy at the top of
[CHANGELOG.md](CHANGELOG.md): fixes are a patch, additions a minor, and
anything that breaks the 1.x promise waits for 2.0.

## Checklist

1. **CI is green on every OS** for the commit you will tag: the `CI` workflow
   (Linux, macOS, Windows with `autocrlf` false and true, the cross-build,
   gofmt and the experiments module) passed on `main`. For a risky release,
   push the commit to a `ci/<name>` branch first for a dry run, and delete the
   branch afterwards.

2. **Smoke test** a build of that commit in a real repository (rnav itself is
   fine) and in a scratch repo:

   ```sh
   go build -o /tmp/rnav . && export PATH=/tmp:$PATH
   rnav version
   rnav orient Rename && rnav focus internal/plan/plan.go:Rename
   rnav files TODO --json | head -c 300; echo
   rnav refs Rename --json | head -c 300; echo
   rnav changed HEAD~3 --json | head -n 2
   # in a scratch copy: a voted rename end to end
   rnav plan rename Rename --to RenameX
   rnav commit rename Rename --to RenameX <mask> --verify && git diff --stat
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

   Watch the `Release` workflow; it fails before publishing if tests fail, the
   built binary doesn't report `rnav vX.Y.Z`, or the CHANGELOG section is
   missing.

5. **Verify the release**:

   - The release page lists six archives and `SHA256SUMS`; download one and
     check it: `sha256sum -c SHA256SUMS --ignore-missing`, then
     `rnav version` prints `rnav vX.Y.Z`.
   - `go install` resolves the tag through the module proxy (it can take a
     few minutes to appear):

     ```sh
     cd "$(mktemp -d)" && GOBIN=$PWD go install github.com/jordw/rnav@vX.Y.Z && ./rnav version
     ```

     It prints `rnav vX.Y.Z` (the module version, read from the build info).

6. **Open the next cycle**: an empty `## [Unreleased]` section stays at the top
   of CHANGELOG.md.

## If a release goes wrong

Never move or reuse a published tag: the Go module proxy and checksum database
have already recorded it. Fix forward with the next patch version. A release
with a broken binary can be marked as a pre-release or deleted on GitHub, but
the tag stays.
