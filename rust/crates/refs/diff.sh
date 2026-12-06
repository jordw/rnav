#!/usr/bin/env bash
# go-only-begin
# Differential oracle for the classifier and occurrence finder: Go's
# internal/refs/cmd/classifydump vs Rust's classifydump, on every regular
# file under the given dirs (or the files listed in $LIST). Prints the number
# of files dumped and the number whose dumps differ; exits 1 on any diff.
#
#   rust/crates/refs/diff.sh DIR...            OCC=6 (names per file, default 4)
#   OCCMAX=<bytes>: no occurrence dump for bigger files (ranges still dumped)
#   GO_DUMP=<binary> to use a prebuilt (e.g. coverage) Go dump.
#
# Golden modes (rust/golden/README.md), RS_GOLDEN=record|check with
# GOLDEN=<transcript under rust/golden> and GOLDEN_ROOTS="<dir>=<label> ..."
# (each input dir under one root; not with LIST): record runs one side
# (RS_GOLDEN_FROM=go, the default: Go's classifydump; rust: the Rust one)
# and writes its dump as the golden (rust/golden/dumpgold.py); check runs
# the Rust classifydump alone against it (no go).
# go-only-else
# # The classifier and occurrence finder (classifydump) against a golden, on
# # every regular file under the given dirs; exits 1 on any difference.
# #
# #   GOLDEN=<transcript under rust/golden> GOLDEN_ROOTS="<dir>=<label> ..." \
# #     rust/crates/refs/diff.sh DIR...       OCC=6 (names per file, default 4)
# #   OCCMAX=<bytes>: no occurrence dump for bigger files (ranges still dumped)
# #
# # Each input dir is under one root. RS_GOLDEN=check (the default) checks
# # classifydump's dump against the golden (rust/golden/dumpgold.py); record
# # writes it as the golden.
# go-only-end
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
occ=${OCC:-4}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# go-only-begin
gm=${RS_GOLDEN:-}; gfrom=${RS_GOLDEN_FROM:-go}
exe=""; [ "$(python3 "$repo/rust/golden/golden.py" os)" = windows ] && exe=.exe
godump=${GO_DUMP:-$tmp/classifydump-go$exe}
if [ -z "$gm" ] || { [ "$gm" = record ] && [ "$gfrom" = go ]; }; then
  [ -n "${GO_DUMP:-}" ] || (cd "$repo" && go build -o "$godump" ./internal/refs/cmd/classifydump)
fi
# go-only-else
# gm=${RS_GOLDEN:-check}
# exe=""; [ "$(python3 "$repo/rust/golden/golden.py" os)" = windows ] && exe=.exe
# go-only-end
(cd "$repo/rust" && cargo build -q --release -p refs --bin classifydump)
rsdump=$repo/rust/target/release/classifydump$exe
# go-only-begin
if [ -n "${LIST:-}" ]; then
  cp "$LIST" "$tmp/list"
else
  for d in "$@"; do [ -n "$gm" ] && d=$(cd "$d" && pwd); find "$d" -type f -not -path '*/.git/*'; done | LC_ALL=C sort > "$tmp/list"
fi
# go-only-else
# for d in "$@"; do d=$(cd "$d" && pwd); find "$d" -type f -not -path '*/.git/*'; done | LC_ALL=C sort > "$tmp/list"
# go-only-end
if [ -n "$gm" ]; then
  : "${GOLDEN:?GOLDEN=<transcript> is needed with RS_GOLDEN}" "${GOLDEN_ROOTS:?GOLDEN_ROOTS is needed with RS_GOLDEN}"
  # go-only-begin
  bin=$rsdump; [ "$gm" = record ] && [ "$gfrom" = go ] && bin=$godump
  # go-only-else
  # bin=$rsdump
  # go-only-end
  "$bin" -occ "$occ" -occmax "${OCCMAX:-0}" < "$tmp/list" > "$tmp/dump.txt"
  # shellcheck disable=SC2086
  python3 "$repo/rust/golden/dumpgold.py" "$gm" "$GOLDEN" "$tmp/dump.txt" $GOLDEN_ROOTS
  exit $?
fi
# go-only-begin
"$godump" -occ "$occ" -occmax "${OCCMAX:-0}" < "$tmp/list" > "$tmp/go.txt"
"$rsdump" -occ "$occ" -occmax "${OCCMAX:-0}" < "$tmp/list" > "$tmp/rs.txt"
files=$(wc -l < "$tmp/list" | tr -d ' ')
lines=$(wc -l < "$tmp/go.txt" | tr -d ' ')
if cmp -s "$tmp/go.txt" "$tmp/rs.txt"; then
  echo "classify diff: $files files, $lines dump lines, 0 differ"
  exit 0
fi
python3 - "$tmp/go.txt" "$tmp/rs.txt" <<'PY'
import sys
g = open(sys.argv[1], 'rb').read().split(b'\n')
r = open(sys.argv[2], 'rb').read().split(b'\n')
bad = set()
shown = 0
for i in range(max(len(g), len(r))):
    a = g[i] if i < len(g) else b''
    b = r[i] if i < len(r) else b''
    if a != b:
        f = a.split(b'"f":', 1)[-1].split(b',"', 1)[0]
        bad.add(f)
        if shown < 5:
            shown += 1
            print('GO:', a[:600].decode('utf-8', 'replace'))
            print('RS:', b[:600].decode('utf-8', 'replace'))
print(f'classify diff: {len(bad)} files differ (of {len(g) - 1} dump lines; Go {len(g)} lines, Rust {len(r)})')
PY
exit 1
# go-only-end
