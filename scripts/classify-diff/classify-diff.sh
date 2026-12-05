#!/usr/bin/env bash
# classify-diff.sh — differential check of rnav's comment/string classifier
# (internal/refs) against a real lexer, over a corpus of your choosing.
#
#   scripts/classify-diff/classify-diff.sh python [dir]   # Python's tokenize
#   scripts/classify-diff/classify-diff.sh ts [dir]       # the TypeScript scanner (npm)
#
# python: dir defaults to the running python3's standard library.
# ts:     dir is required (any tree of .ts/.tsx/.js files, e.g. a clone of
#         microsoft/vscode); the typescript package is installed once into
#         ${RNAV_TS_CACHE:-~/.cache/rnav-classify-diff} with npm.
#
# Env: MAX_FILES (default 2000) caps the sample, taken evenly across the corpus.
# Exit status 1 when any mismatch is found; the report groups them by kind.
# Go itself is covered by a regular test (TestClassify_GoScannerDiff).
set -euo pipefail

lang=${1:?usage: classify-diff.sh python|ts [dir]}
dir=${2:-}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
max=${MAX_FILES:-2000}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case $lang in
python)
  [ -n "$dir" ] || dir=$(python3 -I -c 'import sysconfig; print(sysconfig.get_paths()["stdlib"])')
  pattern='.*\.pyi?$'
  ;;
ts)
  [ -n "$dir" ] || { echo "ts: give a corpus directory" >&2; exit 2; }
  pattern='.*\.(ts|tsx|mts|cts|js|jsx|mjs|cjs)$'
  cache=${RNAV_TS_CACHE:-$HOME/.cache/rnav-classify-diff}
  if [ ! -f "$cache/node_modules/typescript/lib/typescript.js" ]; then
    mkdir -p "$cache"
    (cd "$cache" && npm install --silent --no-audit --no-fund typescript@5.6.3 >/dev/null)
  fi
  ;;
*) echo "unknown language: $lang" >&2; exit 2 ;;
esac

dir=$(cd "$dir" && pwd)
find "$dir" -type f -regextype posix-extended -regex "$pattern" \
  -not -path '*/node_modules/*' -not -name '*.d.ts' | LC_ALL=C sort >"$work/all"
total=$(wc -l <"$work/all")
step=$(( total > max ? (total + max - 1) / max : 1 ))
awk -v s="$step" 'NR % s == 0' "$work/all" >"$work/list"
echo "$lang: $(wc -l <"$work/list") of $total files under $dir"

(cd "$repo" && RNAV_CLASSIFY_DUMP="$work/list" RNAV_CLASSIFY_OUT="$work/dump.jsonl" \
  go test -count=1 -run '^TestClassifyDump$' ./internal/refs >/dev/null)

case $lang in
python) python3 -I "$here/python_tokens.py" "$work/dump.jsonl" ;;
ts) NODE_PATH="$cache/node_modules" node "$here/ts_tokens.js" "$work/dump.jsonl" ;;
esac
