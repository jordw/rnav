#!/usr/bin/env bash
# setup.sh — materialize the real-repo corpus for the build-based rename
# oracle (rename_correctness.sh). Reads repos.json and shallow-clones each
# repo into an EPHEMERAL corpus dir under /tmp (overridable), so the giants
# never pollute your real project tree. The `self` entry (rnav) is not cloned
# — the harness uses rnav's actual checkout.
#
# Corpus dir (default /tmp/rnav-eval-corpus, override with RNAV_EVAL_CORPUS):
# treat it as throwaway. macOS reaps /tmp files untouched for ~3 days, and a
# restart may clear it — that's fine, just re-run setup.sh. The clones are
# large (tens of GB for all of them) and the build oracle additionally needs
# each language's toolchain, so clone only what you intend to run:
#
#   ./setup.sh                 # clone everything in repos.json
#   ./setup.sh tokio react     # clone a named subset
#
# Pinning: shallow clones track each repo's default-branch HEAD. For
# reproducible numbers, check out a fixed commit per repo after cloning.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CORPUS_DIR="${RNAV_EVAL_CORPUS:-/tmp/rnav-eval-corpus}"
REPOS_JSON="$HERE/repos.json"

command -v jq >/dev/null 2>&1 || { echo "setup.sh needs jq to read repos.json" >&2; exit 1; }
mkdir -p "$CORPUS_DIR"

want=("$@")
wanted() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

count=0
while IFS=$'\t' read -r name url shallow; do
  [ "$url" = "self" ] && continue
  wanted "$name" || continue
  dest="$CORPUS_DIR/$name"
  if [ -d "$dest/.git" ]; then
    echo "✓ $name already present at $dest"
    continue
  fi
  depth=""
  [ "$shallow" = "true" ] && depth="--depth 1"
  echo "↓ cloning $name -> $dest"
  # shellcheck disable=SC2086
  git clone $depth "$url" "$dest"
  count=$((count + 1))
done < <(jq -r '.[] | [.name, .url, (.shallow|tostring)] | @tsv' "$REPOS_JSON")

echo "---"
echo "cloned $count repo(s) into $CORPUS_DIR"
echo "run the oracle with:  ./rename_correctness.sh        (all installed langs)"
echo "                      EVAL_LANGS='go rust' ./rename_correctness.sh"
