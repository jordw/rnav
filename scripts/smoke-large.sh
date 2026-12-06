#!/usr/bin/env bash
# smoke-large.sh — run rnav's main commands on a large public repository with
# time budgets. Fails on any command error or budget overrun.
#
#   scripts/smoke-large.sh                # kubernetes/kubernetes, shallow clone
#   SMOKE_REPO=https://github.com/torvalds/linux SMOKE_SYMBOL=kmalloc \
#     SMOKE_FILE=include/linux/slab.h scripts/smoke-large.sh
#
# Env:
#   SMOKE_REPO    git URL to clone (default kubernetes)
#   SMOKE_SYMBOL  a function defined in the repo, used by every query
#   SMOKE_FILE    a file defining SMOKE_SYMBOL (focus target; commit/changed edit it)
#   SMOKE_DIR     reuse this clone instead of cloning (kept afterwards)
#   SMOKE_SCALE   multiply every budget (default 1; slow runners: 2 or 3)
#   RNAV          rnav binary to test (default: built from this checkout)
#
# The first command builds the index (cold budget); the rest run warm.
set -euo pipefail

repo_url=${SMOKE_REPO:-https://github.com/kubernetes/kubernetes}
symbol=${SMOKE_SYMBOL:-NewForConfig}
file=${SMOKE_FILE:-staging/src/k8s.io/client-go/kubernetes/clientset.go}
scale=${SMOKE_SCALE:-1}
here=$(cd "$(dirname "$0")/.." && pwd)

work=$(mktemp -d)
cleanup() { rm -rf "$work"; }
trap cleanup EXIT
export RNAV_HOME="$work/rnav-home" # a cold index, not the user's

if [ -z "${RNAV:-}" ]; then
  echo "== building rnav"
  (cd "$here" && go build -o "$work/rnav" .)  # go-only
  # go-only-begin
  # go-only-else
  # (cd "$here/rust" && cargo build --release --locked -q -p rnav) && cp "$here/rust/target/release/rnav" "$work/rnav"
  # go-only-end
  RNAV="$work/rnav"
fi

if [ -n "${SMOKE_DIR:-}" ]; then
  clone=$SMOKE_DIR
else
  clone="$work/repo"
  echo "== cloning $repo_url (shallow)"
  t0=$(date +%s)
  git clone -q --depth 1 "$repo_url" "$clone"
  echo "   $(( $(date +%s) - t0 ))s, $(git -C "$clone" ls-files | wc -l | tr -d ' ') files"
fi
cd "$clone"

now() { # milliseconds
  if [ -n "${EPOCHREALTIME:-}" ]; then
    local t=${EPOCHREALTIME/[.,]/}
    echo $(( t / 1000 ))
  else
    echo $(( $(date +%s) * 1000 ))
  fi
}

failures=0
report=()
# step <name> <budget-seconds> <expected-exit-codes> <command...>
step() {
  local name=$1 budget=$2 codes=$3
  shift 3
  local budget_ms=$(( budget * scale * 1000 ))
  local out="$work/out.txt" t0 t1 code=0
  t0=$(now)
  "$@" >"$out" 2>&1 || code=$?
  t1=$(now)
  local ms=$(( t1 - t0 )) status=ok
  if [[ ",$codes," != *",$code,"* ]]; then
    status="FAIL (exit $code)"
  elif [ "$ms" -gt "$budget_ms" ]; then
    status="FAIL (over budget)"
  fi
  local line
  line=$(printf '%-28s %8d ms  budget %6d ms  %s' "$name" "$ms" "$budget_ms" "$status")
  echo "$line"
  report+=("$line")
  if [ "$status" != ok ]; then
    failures=$((failures + 1))
    sed -n 1,40p "$out" | sed 's/^/    | /'
  fi
  cp "$out" "$work/last.txt"
}

# expect <pattern>: the last step's output must contain pattern.
expect() {
  if ! grep -qF -- "$1" "$work/last.txt"; then
    echo "    output lacks: $1"
    sed -n 1,20p "$work/last.txt" | sed 's/^/    | /'
    failures=$((failures + 1))
  fi
}

echo "== rnav on $(basename "$clone") ($symbol in $file)"
step "orient (cold: index build)" 180 0 "$RNAV" orient "$symbol"
expect "$file"
step "orient (warm)"               5 0 "$RNAV" orient "$symbol"
step "orient --kind --glob"        5 0 "$RNAV" orient "$symbol" --kind function --glob '**/*.go'
step "focus file outline"          5 0 "$RNAV" focus "$file"
step "focus symbol"                5 0 "$RNAV" focus "$file:$symbol"
expect "func $symbol"
step "files literal"              20 0 "$RNAV" files "func $symbol("
expect "$file"
step "files --regex"              30 0 "$RNAV" files --regex "func [A-Z][a-z]+$symbol\\("
step "files glob"                 10 0 "$RNAV" files '**/clientset.go'
step "refs"                       30 0 "$RNAV" refs "$symbol"
step "refs --json"                30 0 "$RNAV" refs "$symbol" --json
step "plan rename"                60 0 "$RNAV" plan rename "$symbol" --to "${symbol}Renamed"
expect "candidate hunks"
step "commit replace"             20 0,3 "$RNAV" commit replace --in "$file:$symbol" --old "func $symbol(" --new "func ${symbol}Smoke("
step "changed"                    20 0 "$RNAV" changed
expect "${symbol}Smoke"
step "orient after edit"           5 0 "$RNAV" orient "${symbol}Smoke"
expect "$file"
git checkout -q -- "$file"
step "changed after revert"       20 0 "$RNAV" changed

echo
if [ "$failures" -gt 0 ]; then
  echo "smoke-large: $failures failure(s)"
  exit 1
fi
echo "smoke-large: all steps passed"
