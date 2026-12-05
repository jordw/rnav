#!/usr/bin/env bash
# Parse throughput, Go vs Rust, same files: each tool loads every file, then
# parses them all N times in-process and prints the median MB/s per language.
#
#   rust/crates/parsers/bench.sh <go-dir> <py-dir> <ts-dir> [rounds=3] [reps=7]
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../../.." && pwd)
out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
(cd "$top" && go build -o "$out/go" ./internal/codeindex/ondemand/cmd/symdump)
(cd "$here" && cargo build --release -q)
tdir=$here/target; [ -f "$here/../../Cargo.toml" ] && tdir=$here/../../target
RS=${CARGO_TARGET_DIR:-$tdir}/release/symdump
find "$1" -type f -name '*.go' -not -path '*/.git/*' | LC_ALL=C sort > "$out/go.list"
find "$2" -type f \( -name '*.py' -o -name '*.pyi' \) -not -path '*/.git/*' | LC_ALL=C sort > "$out/py.list"
find "$3" -type f -not -path '*/.git/*' | grep -iE '\.([cm]?[jt]s|[jt]sx)$' | LC_ALL=C sort > "$out/ts.list"
for r in $(seq "${4:-3}"); do
  for l in go py ts; do
    "$out/go" -bench "${5:-7}" < "$out/$l.list"
    "$RS" -bench "${5:-7}" < "$out/$l.list"
  done
done
