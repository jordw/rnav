#!/usr/bin/env bash
# compare.sh — line up an rnav run and a ripgrep-baseline run of
# rename_correctness.sh, target by target.
#
#   EVAL_TOOL=rnav ./rename_correctness.sh > rnav.log
#   EVAL_TOOL=rg   ./rename_correctness.sh > rg.log
#   ./compare.sh rnav.log rg.log
#
# Prints every target where the two disagree, then pass counts per language.
# The grep columns are occurrences of the old name removed: rg's is higher
# where it also rewrote comments and strings.
set -euo pipefail
[ $# -eq 2 ] || { echo "usage: compare.sh <rnav.log> <rg.log>" >&2; exit 2; }

awk '
  # result rows: label result rt grep files [notes...]
  FNR == 1 { file++ }
  $1 ~ /^[a-z]+:/ && NF >= 5 {
    label = $1; ok = ($2 == "PASS" && $3 == "RT_OK")
    note = ""; for (i = 6; i <= NF; i++) note = note (i > 6 ? " " : "") $i
    if (file == 1) { a[label] = $2 " " $3; ag[label] = $4; aok[label] = ok; an[label] = note; order[++n] = label }
    else           { b[label] = $2 " " $3; bg[label] = $4; bok[label] = ok; bn[label] = note }
  }
  END {
    printf "%-38s %-14s %-14s %s\n", "target", "rnav", "rg", "rg note"
    for (i = 1; i <= n; i++) {
      l = order[i]; if (!(l in b)) continue
      lang = l; sub(/:.*/, "", lang); langs[lang] = 1
      total[lang]++; ra[lang] += aok[l]; rb[lang] += bok[l]
      if (aok[l] && bok[l]) extra[lang] += bg[l] - ag[l]   # both renamed cleanly: compare reach
      if (aok[l] != bok[l]) printf "%-38s %-14s %-14s %s\n", l, a[l], b[l], (bok[l] ? an[l] : bn[l])
    }
    printf "\n%-6s %8s %8s %8s %18s\n", "lang", "targets", "rnav ok", "rg ok", "rg extra rewrites"
    for (lang in langs) {
      printf "%-6s %8d %8d %8d %18d\n", lang, total[lang], ra[lang], rb[lang], extra[lang]
      T += total[lang]; A += ra[lang]; B += rb[lang]; E += extra[lang]
    }
    printf "%-6s %8d %8d %8d %18d\n", "all", T, A, B, E
  }
' "$1" "$2"
