#!/usr/bin/env bash
# setup.sh — materialize the real-repo corpus for the build-based rename
# oracle (rename_correctness.sh). Reads repos.json and shallow-clones each
# repo into a corpus dir outside your project tree. The `self` entry (rnav) is
# not cloned — the harness uses rnav's actual checkout.
#
# Corpus dir: ~/.cache/rnav-eval-corpus, override with RNAV_EVAL_CORPUS. Not
# /tmp: macOS deletes /tmp files untouched for ~3 days, which empties the
# clones (and the dependency installs on top of them) mid-project. The clones
# are large (tens of GB for all of them) and the build oracle additionally
# needs each language's toolchain, so clone only what you intend to run:
#
#   ./setup.sh                 # clone everything in repos.json
#   ./setup.sh tokio react     # clone a named subset
#
# Pinning: a repo with a "commit" in repos.json is fetched at exactly that
# commit (shallow), so the tuples written against it keep working; one
# without tracks its default-branch HEAD.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CORPUS_DIR="${RNAV_EVAL_CORPUS:-$HOME/.cache/rnav-eval-corpus}"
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
while IFS=$'\t' read -r name url shallow commit; do
  [ "$url" = "self" ] && continue
  wanted "$name" || continue
  dest="$CORPUS_DIR/$name"
  if git -C "$dest" rev-parse -q --verify HEAD >/dev/null 2>&1; then
    echo "✓ $name already present at $dest"
    continue
  fi
  rm -rf "$dest" # a broken leftover (e.g. emptied by a /tmp cleaner)
  depth=""
  [ "$shallow" = "true" ] && depth="--depth 1"
  if [ -n "$commit" ]; then
    echo "↓ fetching $name @ ${commit:0:12} -> $dest"
    git init -q "$dest"
    git -C "$dest" remote add origin "$url"
    # shellcheck disable=SC2086
    git -C "$dest" fetch -q $depth origin "$commit"
    git -C "$dest" checkout -q FETCH_HEAD
  else
    echo "↓ cloning $name -> $dest"
    # shellcheck disable=SC2086
    git clone $depth "$url" "$dest"
  fi
  count=$((count + 1))
done < <(jq -r '.[] | [.name, .url, (.shallow|tostring), (.commit // "")] | @tsv' "$REPOS_JSON")

echo "---"
echo "cloned $count repo(s) into $CORPUS_DIR"
echo "run the oracle with:  ./rename_correctness.sh        (all installed langs)"
echo "                      EVAL_LANGS='go rust' ./rename_correctness.sh"
