# scripts/remove-go.d

What `scripts/remove-go` applies (read its header first). Not run yet.

| File | Step | What |
|---|---|---|
| `apply.py` | 3, 4 | `go-only` markers in every tracked text file; the replacement files |
| `files/`, `files.manifest` | 4 | files as they read without Go (docs, ci.yml, CONTRIBUTING.md, the golden README); the manifest pins the sha256 of the source each was written against |
| `rust-nohandoff.patch` | 5 | the Rust side of the hand-off removed: no `handoff.rs`, no rnav-go, RNAV_GO, RNAV_RS_NATIVE, RNAV_FROM_RS, RNAV_RS_GO_WRITER; hidden `__` hooks only with RNAV_HOOKS=1; tests that read Go sources replaced by frozen constants |
| `relayout.py` | 7 | the Cargo workspace to the root (`crates/`, `golden/`, `harness/`, `docs/port/`) |
| `verify-no-go` | dry run | build, test, lint and every golden check with no Go on PATH |

## Keeping them current

- **A replacement file is stale** (`apply.py` refuses: its source changed):
  merge the source's change into `files/<path>` and update its sha256 in
  `files.manifest` (`sha256sum <path>`).
- **The patch no longer applies** (`git apply --3way` fails), e.g. after the
  native rename/drop --match landed in `edit/cmd.rs`: rebuild it on a branch.

  ```
  git switch -c nohandoff
  git rm -q rust/crates/rnav/tests/handoff.rs rust/crates/rnav/examples/handoff_probe.rs
  git commit -qm "simulate remove-go step 2"
  git apply --3way scripts/remove-go.d/rust-nohandoff.patch   # fix what conflicts
  (cd rust && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace)
  git add -A && git commit -qm "rust: no Go hand-off"
  git diff --binary HEAD~1 HEAD > /tmp/p && git switch main && cp /tmp/p scripts/remove-go.d/rust-nohandoff.patch
  ```

  The patch must not touch the files step 2 deletes.
- **A new path into the pinned corpus** (a harness writing or naming
  `rust/...` or `internal/...` inside the frozen rnav tree): mark its line
  `relayout:keep`, or relayout rewrites it to the new layout.
- **A new Go-only line** (anything that runs Go, names rnav-go, or describes
  the Go side): end it with a `go-only` comment, or wrap it in a
  `go-only-begin` / `go-only-else` / `go-only-end` block.

Then `scripts/remove-go --dry-run <scratch>` (about 45 minutes on 2 cores):
the summary must show cargo build, test, fmt, clippy and `rs-ci-diff --check`
all ok with no Go on PATH.
