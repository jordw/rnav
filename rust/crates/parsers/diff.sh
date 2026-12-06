#!/usr/bin/env bash
# go-only-begin
# Differential oracle: Go parsers (cmd/symdump) vs the Rust port (bin symdump)
# on every file of the given languages under the given dirs.
#
#   rust/crates/parsers/diff.sh <go|py|ts|rb|java|kotlin|scala|lua|yaml|cs|swift|php|cpp|zig|rs|all> <dir> [<dir> ...]
#
# Prints the number of files compared and of differing files, and leaves
# the two dumps and the per-file diff in $OUT (default: a temp dir).
#
# Golden modes (rust/golden/README.md), RS_GOLDEN=record|check with
# GOLDEN=<transcript under rust/golden> and GOLDEN_ROOTS="<dir>=<label> ..."
# (each input dir under one root): record runs one side (RS_GOLDEN_FROM=go,
# the default: Go's symdump; rust: the Rust one) and writes its dump as the
# golden (rust/golden/dumpgold.py); check runs the Rust symdump alone
# against it (no go). Prints files=<n> differing=<m> either way.
# go-only-else
# # The parsers (bin symdump) against a golden, on every file of the given
# # languages under the given dirs.
# #
# #   GOLDEN=<transcript under rust/golden> GOLDEN_ROOTS="<dir>=<label> ..." \
# #     rust/crates/parsers/diff.sh <go|py|ts|rb|java|kotlin|scala|lua|yaml|cs|swift|php|cpp|zig|rs|all> <dir> [<dir> ...]
# #
# # Each input dir is under one root. RS_GOLDEN=check (the default) checks
# # symdump's dump against the golden (rust/golden/dumpgold.py); record writes
# # it as the golden. Prints files=<n> differing=<m>; the dump is left in $OUT
# # (default: a temp dir).
# go-only-end
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../../.." && pwd)
lang=$1; shift
OUT=${OUT:-$(mktemp -d)}
mkdir -p "$OUT"
# go-only-begin
gm=${RS_GOLDEN:-}; gfrom=${RS_GOLDEN_FROM:-go}
if [ -z "$gm" ] || { [ "$gm" = record ] && [ "$gfrom" = go ]; }; then
  (cd "$top" && go build -o "$OUT/symdump-go" ./internal/codeindex/ondemand/cmd/symdump)
fi
# go-only-else
# gm=${RS_GOLDEN:-check}
# go-only-end
(cd "$here" && cargo build --release -q)
# Standalone, the crate builds into ./target; as a member of the rust/
# workspace, into rust/target.
tdir=$here/target; [ -f "$here/../../Cargo.toml" ] && tdir=$here/../../target
RS=${CARGO_TARGET_DIR:-$tdir}/release/symdump
case $lang in
  go) re='\.go$' ;;
  py) re='\.pyi?$' ;;
  ts) re='\.([cm]?[jt]s|[jt]sx)$' ;;
  rb) re='\.(rb|erb)$' ;;
  all) re='\.(go|pyi?|[cm]?[jt]s|[jt]sx|rb|erb|lua|ya?ml|cs|swift|php|c|h|cc|cpp|cxx|hpp|hxx|hh|zig|rs)$' ;;
  java) re='\.java$' ;;
  kotlin) re='\.kts?$' ;;
  scala) re='\.(scala|sc)$' ;;
  lua) re='\.lua$' ;;
  yaml) re='\.ya?ml$' ;;
  cs) re='\.cs$' ;;
  swift) re='\.swift$' ;;
  php) re='\.php$' ;;
  cpp) re='\.(c|h|cc|cpp|cxx|hpp|hxx|hh)$' ;;
  zig) re='\.zig$' ;;
  rs) re='\.rs$' ;;
esac
[ "$lang" = all ] && re="$re|\.(java|kts?|scala|sc)\$"   # java, kotlin, scala
: > "$OUT/files"
for d in "$@"; do [ -n "$gm" ] && d=$(cd "$d" && pwd); find "$d" -type f -not -path '*/.git/*' | grep -iE "$re" || true; done | LC_ALL=C sort >> "$OUT/files"
if [ -n "$gm" ]; then
  : "${GOLDEN:?GOLDEN=<transcript> is needed with RS_GOLDEN}" "${GOLDEN_ROOTS:?GOLDEN_ROOTS is needed with RS_GOLDEN}"
  # go-only-begin
  bin=$RS; [ "$gm" = record ] && [ "$gfrom" = go ] && bin=$OUT/symdump-go
  # go-only-else
  # bin=$RS
  # go-only-end
  "$bin" < "$OUT/files" > "$OUT/dump.jsonl"
  # shellcheck disable=SC2086
  st=0; python3 "$top/rust/golden/dumpgold.py" "$gm" "$GOLDEN" "$OUT/dump.jsonl" $GOLDEN_ROOTS || st=$?
  echo "out=$OUT"
  exit $st
fi
# go-only-begin
"$OUT/symdump-go" < "$OUT/files" > "$OUT/go.jsonl"
"$RS" < "$OUT/files" > "$OUT/rs.jsonl"
n=$(wc -l < "$OUT/files")
paste -d'\n' "$OUT/go.jsonl" "$OUT/rs.jsonl" | awk 'NR%2==1{g=$0; next} g!=$0{print g; print $0; print ""}' > "$OUT/diffs"
nd=$(grep -c '^{"f"' "$OUT/diffs" || true); nd=$((nd/2))
echo "files=$n differing=$nd out=$OUT"
# go-only-end
