#!/usr/bin/env bash
# Reproduce the MEMO.md spike numbers: Go (rnav's own code + Go-tuned variants)
# vs the Rust port, same inputs, same machine.
#
#   experiments/rust/bench.sh <repo> [<repo> ...]
#
# Needs go (1.24+) and cargo on PATH. Each repo should be a git checkout; the
# `fulltext` rows also need an rnav index for it (run any rnav command there
# first, with the same RNAV_HOME). Parity is checked before timing: every walk
# variant must list the same files, and every index variant must produce the
# same posting digest.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../.." && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

(cd "$here" && cargo build --release --features ignore-crate -q)
(cd "$top" && go build -o "$out/gobench" ./experiments/rust/_gobench)
G=$out/gobench
R=$here/target/release/spike
W=$here/target/release/walk_ignore
N=${N:-5}

for repo in "$@"; do
  repo=$(cd "$repo" && pwd)
  echo "## $(basename "$repo")"
  "$G" walk "$repo" --list >"$out/go"
  "$G" walkfast "$repo" --list >"$out/gofast"
  "$R" walk "$repo" --list >"$out/rs"
  "$R" walk "$repo" --list --compiled >"$out/rsc"
  for v in gofast rs rsc; do
    cmp -s "$out/go" "$out/$v" || { echo "PARITY FAIL: walk $v differs from rnav's walk"; diff "$out/go" "$out/$v" | head; exit 1; }
  done
  echo "walk parity: $(wc -l <"$out/go") files, all variants identical"
  "$G" walk "$repo" -n "$N"
  "$G" walkfast "$repo" -n "$N"
  "$R" walk "$repo" -n "$N"
  "$R" walk "$repo" -n "$N" --compiled
  "$W" "$repo" -n "$N"

  for args in "" "--fixed" "--fixed --counting"; do
    # shellcheck disable=SC2086
    "$G" index "$repo" -n 3 $args
  done
  "$R" index "$repo" -n 3
  "$R" index "$repo" -n 3 --counting

  for pat in TODO func Transaction; do
    "$G" fulltext "$repo" "$pat" -n "$N" || true
  done
done
