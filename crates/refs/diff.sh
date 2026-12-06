#!/usr/bin/env bash
# The classifier and occurrence finder (classifydump) against a golden, on
# every regular file under the given dirs; exits 1 on any difference.
#
#   GOLDEN=<transcript under golden> GOLDEN_ROOTS="<dir>=<label> ..." \
#     crates/refs/diff.sh DIR...       OCC=6 (names per file, default 4)
#   OCCMAX=<bytes>: no occurrence dump for bigger files (ranges still dumped)
#
# Each input dir is under one root. RS_GOLDEN=check (the default) checks
# classifydump's dump against the golden (golden/dumpgold.py); record
# writes it as the golden.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
occ=${OCC:-4}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
gm=${RS_GOLDEN:-check}
exe=""; [ "$(python3 "$repo/golden/golden.py" os)" = windows ] && exe=.exe
(cd "$repo/rust" && cargo build -q --release -p refs --bin classifydump)
rsdump=$repo/target/release/classifydump$exe
for d in "$@"; do d=$(cd "$d" && pwd); find "$d" -type f -not -path '*/.git/*'; done | LC_ALL=C sort > "$tmp/list"
if [ -n "$gm" ]; then
  : "${GOLDEN:?GOLDEN=<transcript> is needed with RS_GOLDEN}" "${GOLDEN_ROOTS:?GOLDEN_ROOTS is needed with RS_GOLDEN}"
  bin=$rsdump
  "$bin" -occ "$occ" -occmax "${OCCMAX:-0}" < "$tmp/list" > "$tmp/dump.txt"
  # shellcheck disable=SC2086
  python3 "$repo/golden/dumpgold.py" "$gm" "$GOLDEN" "$tmp/dump.txt" $GOLDEN_ROOTS
  exit $?
fi
