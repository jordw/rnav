#!/usr/bin/env bash
# rename_correctness.sh — build-based rename-correctness oracle for rnav.
#
# For each tuple it applies an ACCEPT-ALL rnav rename in a disposable worktree
# of the repo (every code candidate voted 1, the comment/string tail left off),
# then scores three independent oracles:
#
#   build  — run the tuple's build_cmd. A compile FAIL is a definitive
#            correctness signal: the rename missed a reference (undefined) or
#            hit a wrong one (type error). A PASS is strong-but-not-conclusive
#            (a globally-consistent over-rename also builds — docs/history.md §10.2).
#   grep   — word-bounded `git grep` count of the old name before/after, as a
#            language-agnostic FN/FP cross-check (informational; rnav leaves
#            comment/string occurrences, so a nonzero remainder is expected).
#   rt     — round-trip idempotency: rename New->Old again and require the tree
#            to be byte-identical to the start. Compiler-independent; catches
#            span drift or comment mangling that still happens to compile.
#
# Accept-all == scope-correct ONLY for unambiguous names (the corpus targets
# are chosen that way, or isolated in a self-contained fixture). For genuinely
# ambiguous targets the agent's vote is what carries intent — not in scope for
# an automated shell oracle (that's experiments/vote/).
#
# Bash 3.2 compatible (macOS /bin/bash) — no associative arrays.
#
# Usage:
#   ./setup.sh                       # clone the real repos first (one-time)
#   ./rename_correctness.sh          # all languages whose toolchain is present
#   EVAL_LANGS='go rust' ./rename_correctness.sh
#   RNAV=/path/to/rnav ./rename_correctness.sh
#   EVAL_TOOL=rg ./rename_correctness.sh   # the ripgrep baseline (see below)
#
# EVAL_TOOL picks what does the rename; everything else is identical:
#   rnav — rnav plan + a vote of 1 for every code candidate + rnav commit.
#   rg   — what an agent does without rnav: `rg -lw Old` finds the files and a
#          word-bounded replace rewrites every hit in them, comments and
#          strings included.
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
RNAV_REPO="$(cd "$HERE/../.." && pwd)"
RNAV="${RNAV:-rnav}"
EVAL_TOOL="${EVAL_TOOL:-rnav}"
CORPUS_DIR="${RNAV_EVAL_CORPUS:-$HOME/.cache/rnav-eval-corpus}"
TUPLES_DIR="$HERE/tuples/correctness"

case "$EVAL_TOOL" in
  rnav) command -v "$RNAV" >/dev/null 2>&1 || { echo "rnav not on PATH (set RNAV=...)" >&2; exit 1; } ;;
  rg)   command -v rg >/dev/null 2>&1 || { echo "EVAL_TOOL=rg needs ripgrep on PATH" >&2; exit 1; } ;;
  *)    echo "EVAL_TOOL must be rnav or rg" >&2; exit 2 ;;
esac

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

# count word-bounded occurrences of a name in the tracked files under a dir
count_word() {
  git -C "$1" grep -owF -- "$2" -- . 2>/dev/null | wc -l | tr -d ' '
}

# plan a rename into a file: plan_to <out> <old> <new> [scope args]
plan_to() {
  local out=$1 old=$2 new=$3; shift 3
  ( cd "$root" && "$RNAV" plan rename "$old" --to "$new" "$@" ) >"$out" 2>>"$rnav_log"
}

# accept-all mask: a 1 for every code candidate in the plan, stopping before
# the comment/string tail — the vote an agent gives when every code site is
# real. (A blank mask would also rename `#include "old.h"`-style strings.)
# LC_ALL=C: a candidate line can carry arbitrary bytes.
code_mask() {
  LC_ALL=C awk '/^— comment\/string/ {exit} /^\[[0-9]+\]/ {n++} END {for (i = 0; i < n; i++) printf "1"}' "$1"
}

# candidate paths in a plan that git ignores (build output, vendored deps).
# rnav should never offer these; one listed is a walker bug, not a rename one.
ignored_paths() {
  LC_ALL=C sed -n 's/^\[[0-9][0-9]*\] \([^:]*\):[0-9].*/\1/p' "$1" | sort -u |
    git -C "$root" check-ignore --stdin 2>/dev/null
}

# rename_with <old> <new>: apply the rename with $EVAL_TOOL in $root, within
# $scope_arg. Returns non-zero with $note set if nothing could be applied.
rename_with() {
  local old=$1 new=$2 ign mask
  if [ "$EVAL_TOOL" = rg ]; then
    local dir=${scope_arg#--in }
    ( cd "$root" && rg -lw -F --null -- "$old" "${dir:-.}" ) >"$WORK/rg-files" 2>>"$rnav_log"
    if [ ! -s "$WORK/rg-files" ]; then note="rg: no matches"; return 1; fi
    ( cd "$root" && OLD=$old NEW=$new xargs -0 perl -pi -e \
        's/(?<![A-Za-z0-9_])\Q$ENV{OLD}\E(?![A-Za-z0-9_])/$ENV{NEW}/g' ) <"$WORK/rg-files" 2>>"$rnav_log"
    return
  fi
  # shellcheck disable=SC2086 # scope_arg is intentionally word-split
  plan_to "$plan" "$old" "$new" $scope_arg
  ign=$(ignored_paths "$plan")
  if [ -n "$ign" ]; then
    note="plan lists gitignored $(printf '%s' "$ign" | head -1 | cut -c1-48)"; return 2
  fi
  mask=$(code_mask "$plan")
  # shellcheck disable=SC2086
  if [ -z "$mask" ] || ! ( cd "$root" && "$RNAV" commit rename "$old" --to "$new" $scope_arg "$mask" ) >>"$rnav_log" 2>&1; then
    note="rnav: $(grep -v '^[[:space:]]*$' "$rnav_log" | tail -1 | cut -c1-60)"; return 1
  fi
}

# build tool from a `cd X && tool ...` build_cmd, for a clean toolchain skip
build_tool() { local last="${1##*&& }"; printf '%s' "${last%% *}"; }

pass=0; fail=0; skip=0; rt_ok=0; rt_bad=0
printf '%-30s %-6s %-8s %-6s %6s  %s\n' label result rt grep files notes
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
  # build_cmd runs in the worktree, which has none of the clone's untracked
  # dependencies (node_modules, vendor/, …). It can reach them via $EVAL_SRC,
  # e.g. `ln -sfn "$EVAL_SRC/node_modules" node_modules && npx tsc …`.
  export EVAL_SRC="$src"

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
  # A fresh worktree isn't always clean: on a case-insensitive filesystem,
  # paths that differ only by case (linux has some) show as modified. Record
  # that baseline so the file count and round-trip compare against it, not HEAD.
  base_files="$WORK/base-files"
  git -C "$root" diff --name-only HEAD >"$base_files" 2>/dev/null
  base_diff=$(git -C "$root" diff HEAD 2>/dev/null | cksum)

  # --- apply the accept-all rename ---
  rnav_log="$WORK/rnav-$label.log"; : >"$rnav_log"
  plan="$WORK/plan-$label.txt"
  rename_with "$old_name" "$new_name"; rc=$?
  if [ "$rc" -ne 0 ]; then
    [ "$rc" -eq 2 ] && status=FAIL || status=ERR
    printf '%-30s %-6s %-8s %-6s %6s  %s\n' "$label" "$status" - - - "$note"
    fail=$((fail+1)); continue
  fi

  files=$(git -C "$root" diff --name-only HEAD 2>/dev/null | grep -cvxF -f "$base_files")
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
    rename_with "$new_name" "$old_name"; rc=$?
    if [ "$rc" -eq 0 ]; then
      if [ "$(git -C "$root" diff HEAD 2>/dev/null | cksum)" = "$base_diff" ]; then rt=RT_OK; else rt=RT_DIFF; fi
    elif [ "$rc" -eq 2 ]; then
      rt=RT_IGN
    else
      rt=RT_ERR
    fi
    if [ "$rt" = RT_OK ]; then rt_ok=$((rt_ok+1)); else rt_bad=$((rt_bad+1)); fi
  fi

  printf '%-30s %-6s %-8s %-6s %6s  %s\n' "$label" "$result" "$rt" "$rg_delta" "$files" "$note"
done

echo "------------------------------------------------------------------------------------"
echo "$EVAL_TOOL  build:  $pass PASS / $fail FAIL / $skip SKIP    round-trip: $rt_ok RT_OK / $rt_bad not-clean"
[ "$fail" -eq 0 ]
