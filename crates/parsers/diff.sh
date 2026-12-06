#!/usr/bin/env bash
# The parsers (bin symdump) against a golden, on every file of the given
# languages under the given dirs.
#
#   GOLDEN=<transcript under golden> GOLDEN_ROOTS="<dir>=<label> ..." \
#     crates/parsers/diff.sh <go|py|ts|rb|java|kotlin|scala|lua|yaml|cs|swift|php|cpp|zig|rs|all> <dir> [<dir> ...]
#
# Each input dir is under one root. RS_GOLDEN=check (the default) checks
# symdump's dump against the golden (golden/dumpgold.py); record writes
# it as the golden. Prints files=<n> differing=<m>; the dump is left in $OUT
# (default: a temp dir).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../.." && pwd)
lang=$1; shift
OUT=${OUT:-$(mktemp -d)}
mkdir -p "$OUT"
gm=${RS_GOLDEN:-check}
(cd "$here" && cargo build --release -q)
# Standalone, the crate builds into ./target; as a member of the
# workspace, into the workspace target.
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
  bin=$RS
  "$bin" < "$OUT/files" > "$OUT/dump.jsonl"
  # shellcheck disable=SC2086
  st=0; python3 "$top/golden/dumpgold.py" "$gm" "$GOLDEN" "$OUT/dump.jsonl" $GOLDEN_ROOTS || st=$?
  echo "out=$OUT"
  exit $st
fi
