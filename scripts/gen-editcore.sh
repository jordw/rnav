#!/bin/sh
# Regenerate internal/editcore from the Lean model in spec/ (spec/README.md).
#
# Needs elan (spec/lean-toolchain pins Lean v4.36.0, the one leanto supports);
# rnav's own build and tests never do. The generated Go is committed: after
# changing spec/RnavCore, run this and commit the result. `--check` fails if
# the committed code differs from what the Lean generates (for CI).
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/internal/editcore"
cd "$root/spec"
lake build
lake exe leanto gen RnavCore --to go --out "$out" \
  --module github.com/jordw/rnav/internal/editcore --no-codecs
# leanto writes a go.mod for a standalone module; editcore is a package tree
# inside rnav's module (so go.mod gains nothing), so drop it.
rm -f "$out/go.mod"
gofmt -l "$out" >/dev/null
if [ "${1:-}" = "--check" ]; then
  cd "$root"
  git add -N internal/editcore
  git diff --exit-code -- internal/editcore
fi
