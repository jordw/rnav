#!/usr/bin/env bash
# rename_correctness.sh — build-based rename-correctness oracle for rnav.
#
# Ported from edr's scripts/eval (which drove the `edr` binary); this version
# drives `rnav` only, so the corpus is self-contained and edr can be deleted.
#
# For each tuple it applies an ACCEPT-ALL rnav rename in a disposable copy of
# the repo, then scores three independent oracles:
#
#   build  — run the tuple's build_cmd. A compile FAIL is a definitive
#            correctness signal: the rename missed a reference (undefined) or
#            hit a wrong one (type error). A PASS is strong-but-not-conclusive
#            (a globally-consistent over-rename also builds — DESIGN.md §10.2).
#   rg     — word-bounded ripgrep count of the old name before/after, as a
#            language-agnostic FN/FP cross-check (informational; rnav leaves
#            comment/string occurrences, so a nonzero remainder is expected).
#   rt     — round-trip idempotency: rename New->Old again and require the tree
#            to be byte-identical to the start. Compiler-independent; catches
#            span drift or comment mangling that still happens to compile.
#
# Accept-all == scope-correct ONLY for unambiguous names (the corpus targets
# are chosen that way, or isolated in a self-contained fixture). For genuinely
# ambiguous targets the agent's vote is what carries intent — not in scope for
# an automated shell oracle (that's experiments/vote/, the §12.0 path).
#
# Bash 3.2 compatible (macOS /bin/bash) — no associative arrays.
#
# Usage:
#   ./setup.sh                       # clone the real repos first (one-time)
#   ./rename_correctness.sh          # all languages whose toolchain is present
#   EVAL_LANGS='go rust' ./rename_correctness.sh
#   RNAV=/path/to/rnav ./rename_correctness.sh
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
RNAV_REPO="$(cd "$HERE/../.." && pwd)"
RNAV="${RNAV:-rnav}"
CORPUS_DIR="${RNAV_EVAL_CORPUS:-/tmp/rnav-eval-corpus}"
TUPLES_DIR="$HERE/tuples/correctness"

command -v "$RNAV" >/dev/null 2>&1 || { echo "rnav not on PATH (set RNAV=...)" >&2; exit 1; }

# resolve a tuple's repo name to a source checkout, or "" if unavailable
repo_src() {
  case "$1" in
    rnav) printf '%s' "$RNAV_REPO" ;;
    *)    [ -d "$CORPUS_DIR/$1/.git" ] && printf '%s' "$CORPUS_DIR/$1" ;;
  esac
}

WORK="$(mktemp -d "${TMPDIR:-/tmp}/rnav-oracle.XXXXXX")"
cleanup() {
  for d in "$WORK"/wt-*; do
    [ -d "$d" ] || continue
    r=$(basename "$d"); r=${r#wt-}
    s=$(repo_src "$r")
    if [ -n "$s" ]; then git -C "$s" worktree remove --force "$d" >/dev/null 2>&1 || rm -rf "$d"; else rm -rf "$d"; fi
  done
  rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

# --- load tuples (optionally filtered by EVAL_LANGS) ---
TUPLES=()
for f in "$TUPLES_DIR"/*.txt; do
  [ -f "$f" ] || continue
  base=$(basename "$f" .txt)
  if [ -n "${EVAL_LANGS:-}" ]; then
    case " $EVAL_LANGS " in *" $base "*) ;; *) continue ;; esac
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in ''|\#*) continue ;; esac
    TUPLES+=("$line")
  done < "$f"
done

# count word-bounded occurrences of a name under a dir (rg if present)
count_word() {
  command -v rg >/dev/null 2>&1 || { printf '?'; return; }
  rg -wF --count-matches -- "$2" "$1" 2>/dev/null | awk -F: '{s+=$NF} END{print s+0}'
}

# build tool from a `cd X && tool ...` build_cmd, for a clean toolchain skip
build_tool() { local last="${1##*&& }"; printf '%s' "${last%% *}"; }

pass=0; fail=0; skip=0; rt_ok=0; rt_bad=0
printf '%-30s %-6s %-8s %-6s %6s  %s\n' label result rt rg files notes
printf '%s\n' "------------------------------------------------------------------------------------"

for tuple in "${TUPLES[@]}"; do
  label=${tuple%%|*};   rest=${tuple#*|}
  repo=${rest%%|*};     rest=${rest#*|}
  target=${rest%%|*};   rest=${rest#*|}
  new_name=${rest%%|*};  build_cmd=${rest#*|}
  old_name=${target##*:}
  note=""

  src=$(repo_src "$repo")
  if [ -z "$src" ]; then
    printf '%-30s %-6s %-8s %-6s %6s  %s\n' "$label" SKIP - - - "repo '$repo' not cloned (run setup.sh)"
    skip=$((skip+1)); continue
  fi
  tool=$(build_tool "$build_cmd")
  if ! command -v "$tool" >/dev/null 2>&1; then
    printf '%-30s %-6s %-8s %-6s %6s  %s\n' "$label" SKIP - - - "toolchain '$tool' not installed"
    skip=$((skip+1)); continue
  fi

  # --- disposable worktree at HEAD (per repo, reset per tuple) ---
  # build_cmd is written to run from the repo root (fixtures keep their real
  # path scripts/eval/fixtures/<name>/), so we run renames in a worktree, not
  # a copy. For a self-contained fixture we scope the rename to its own dir
  # with `--in` so one fixture's names can't collide with another's.
  wt="$WORK/wt-$repo"
  if [ ! -d "$wt" ]; then
    if ! git -C "$src" worktree add --detach "$wt" HEAD >/dev/null 2>&1; then
      printf '%-30s %-6s %-8s %-6s %6s  %s\n' "$label" SKIP - - - "worktree add failed"
      skip=$((skip+1)); continue
    fi
  else
    git -C "$wt" checkout -q -- . 2>/dev/null
  fi
  root="$wt"

  scope_arg=""; oracle_dir="$root"
  case "$target" in
    scripts/eval/fixtures/*)
      fixture_sub=${target#scripts/eval/fixtures/}
      fixture_name=${fixture_sub%%/*}
      scope_arg="--in scripts/eval/fixtures/$fixture_name"
      oracle_dir="$root/scripts/eval/fixtures/$fixture_name"
      ;;
  esac
  # rnav self-host targets: scope to the Go source so the rename can't rewrite
  # this corpus's own tuple files (which mention the symbol names verbatim) —
  # that self-reference would otherwise break the round-trip check. Real repos
  # don't contain the corpus, so they need no such scope.
  if [ "$repo" = rnav ] && [ -z "$scope_arg" ]; then
    scope_arg="--in internal"; oracle_dir="$root/internal"
  fi

  before_old=$(count_word "$oracle_dir" "$old_name")

  # --- apply accept-all rename (blank mask) ---
  # shellcheck disable=SC2086 # scope_arg is intentionally word-split
  if ! ( cd "$root" && "$RNAV" commit rename "$old_name" --to "$new_name" $scope_arg ) >/dev/null 2>&1; then
    printf '%-30s %-6s %-8s %-6s %6s  %s\n' "$label" ERR - - - "rnav rename failed/no candidates"
    fail=$((fail+1)); continue
  fi

  files=$(git -C "$root" diff --name-only 2>/dev/null | wc -l | tr -d ' ')
  after_old=$(count_word "$oracle_dir" "$old_name")
  if [ "$before_old" != '?' ]; then rg_delta=$((before_old - after_old)); else rg_delta='?'; fi

  # --- build oracle ---
  log="$WORK/build-$label.log"
  if ( cd "$root" && eval "$build_cmd" ) >"$log" 2>&1; then
    result=PASS; pass=$((pass+1))
  else
    # Disambiguate a rename failure from an environment failure: reset the tree
    # to pristine and rebuild. If the UNMODIFIED tree also fails, the toolchain
    # is unusable here (e.g. a javac stub with no JRE installed) — SKIP rather
    # than blame the rename. Only pristine-builds / renamed-breaks is a real FAIL.
    git -C "$root" checkout -q -- . 2>/dev/null
    if ( cd "$root" && eval "$build_cmd" ) >/dev/null 2>&1; then
      result=FAIL; fail=$((fail+1))
      note=$(grep -Ei 'error' "$log" | head -1 | cut -c1-66)
    else
      result=SKIP; skip=$((skip+1))
      note="baseline build fails — toolchain/runtime unusable here"
    fi
  fi

  # --- round-trip idempotency (only meaningful if the forward build passed) ---
  rt='-'
  if [ "$result" = PASS ]; then
    # shellcheck disable=SC2086
    if ( cd "$root" && "$RNAV" commit rename "$new_name" --to "$old_name" $scope_arg ) >/dev/null 2>&1; then
      if git -C "$root" diff --quiet HEAD 2>/dev/null; then rt=RT_OK; else rt=RT_DIFF; fi
    else
      rt=RT_ERR
    fi
    if [ "$rt" = RT_OK ]; then rt_ok=$((rt_ok+1)); else rt_bad=$((rt_bad+1)); fi
  fi

  printf '%-30s %-6s %-8s %-6s %6s  %s\n' "$label" "$result" "$rt" "$rg_delta" "$files" "$note"
done

echo "------------------------------------------------------------------------------------"
echo "build:  $pass PASS / $fail FAIL / $skip SKIP    round-trip: $rt_ok RT_OK / $rt_bad not-clean"
[ "$fail" -eq 0 ]
