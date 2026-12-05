#!/bin/sh
# Regenerate the Rust edit core (leanto/) from the Lean model in spec/, the
# same sources and proofs that generate internal/editcore (Go). Needs elan
# (Lean v4.36.0, spec/lean-toolchain); building this crate does not.
#   leanto pinned in spec/lakefile.toml (e53db8e) already has `--to rs`.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
cd "$root/spec"
lake build
rm -rf "$here/leanto"
lake exe leanto gen RnavCore --to rs --out "$here/leanto" --no-codecs
if [ "${1:-}" = "--check" ]; then
  cd "$root" && git add -N rust/crates/editcore/leanto && git diff --exit-code -- rust/crates/editcore/leanto
fi
