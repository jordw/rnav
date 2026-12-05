#!/usr/bin/env bash
# Differential oracle: Go parsers (cmd/symdump) vs the Rust port (bin symdump)
# on every file of the given languages under the given dirs.
#
#   rust/crates/parsers/diff.sh <go|py|ts|rb|java|kotlin|scala|lua|yaml|cs|swift|php|cpp|zig|rs|all> <dir> [<dir> ...]
#
# Prints the number of files compared and of differing files, and leaves
# the two dumps and the per-file diff in $OUT (default: a temp dir).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../../.." && pwd)
lang=$1; shift
OUT=${OUT:-$(mktemp -d)}
mkdir -p "$OUT"
(cd "$top" && go build -o "$OUT/symdump-go" ./internal/codeindex/ondemand/cmd/symdump)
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
for d in "$@"; do find "$d" -type f -not -path '*/.git/*' | grep -iE "$re" || true; done | LC_ALL=C sort >> "$OUT/files"
"$OUT/symdump-go" < "$OUT/files" > "$OUT/go.jsonl"
"$RS" < "$OUT/files" > "$OUT/rs.jsonl"
n=$(wc -l < "$OUT/files")
paste -d'\n' "$OUT/go.jsonl" "$OUT/rs.jsonl" | awk 'NR%2==1{g=$0; next} g!=$0{print g; print $0; print ""}' > "$OUT/diffs"
nd=$(grep -c '^{"f"' "$OUT/diffs" || true); nd=$((nd/2))
echo "files=$n differing=$nd out=$OUT"
