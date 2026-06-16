#!/usr/bin/env bash
# build-based rename oracle (DESIGN.md §10.1/§12.0).
#
# The §12.0 run showed edr's refs-to is the WRONG accuracy oracle (over-broad on
# aliases, under-broad on interfaces). The trustworthy oracle is: apply the
# rename, compile. This harness does exactly that, using rnav itself — it renames
# each target (accept-all, the agent's "all real" vote) in a DISPOSABLE git
# worktree and runs `go build`. The build outcome IS the oracle:
#
#   build OK   -> the candidate set was complete + consistent (vote would pass)
#   build FAIL -> a site was missed (undefined) or a wrong site hit (broke it)
#
# This is precisely what `commit --verify` runs inline in production — here run
# across many targets to score candidate-set correctness, with no edr dependency.
#
# Usage:  RNAV=/path/to/rnav ./experiments/buildoracle.sh
# Targets: "Old --to New [--in scope]" lines below (renamed in the rnav repo itself).
set -uo pipefail

RNAV=${RNAV:-rnav}
REPO=$(git rev-parse --show-toplevel)
WT=$(mktemp -d)/wt
git worktree add -q --detach "$WT" HEAD
cleanup() { git -C "$REPO" worktree remove -f "$WT" 2>/dev/null; }
trap cleanup EXIT

TARGETS=(
  "inScope --to inScopeRenamed"
  "filterRound --to filterRoundRenamed"
  "MatchGlob --to MatchGlobRenamed"
  "Occurrence --to OccurrenceRenamed"
  "classifiedRanges --to classifiedRangesRenamed"
)

pass=0; fail=0
printf '%-44s %-7s %s\n' "rename" "hunks" "build (the oracle)"
for spec in "${TARGETS[@]}"; do
  git -C "$WT" checkout -q -- .   # reset the worktree to HEAD
  # plan to get the hunk count, then commit accept-all (empty mask) + verify
  n=$(cd "$WT" && "$RNAV" plan rename $spec 2>&1 >/dev/null | grep -oE '[0-9]+ candidate hunks' | grep -oE '[0-9]+')
  out=$(cd "$WT" && "$RNAV" commit rename $spec --verify 2>&1)
  if grep -q 'verify: build+vet OK' <<<"$out"; then
    printf '%-44s %-7s %s\n' "$spec" "${n:-?}" "OK"
    pass=$((pass+1))
  else
    printf '%-44s %-7s %s\n' "$spec" "${n:-?}" "FAIL"
    fail=$((fail+1))
  fi
done
echo "---"
echo "build-based oracle: $pass/$((pass+fail)) renames produced a building repo"
