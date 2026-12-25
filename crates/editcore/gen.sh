#!/bin/sh
# Regenerate the Rust edit core (leanto/) from the Lean model in spec/.
# Needs elan
# (Lean v4.36.0, spec/lean-toolchain); building this crate does not.
#   leanto pinned in spec/lakefile.toml (v0.11.1) already has `--to rs`.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
cd "$root/spec"
lake build
rm -rf "$here/leanto"
lake exe leanto gen RnavCore --to rs --out "$here/leanto" --proofs Specs Proofs
# Not generated: keeps `cargo fmt` off the generated code, so it stays
# byte-for-byte what leanto wrote (and this check stays meaningful).
printf 'disable_all_formatting = true\n' > "$here/leanto/rustfmt.toml"
if [ "${1:-}" = "--check" ]; then
  # Anything added, changed or deleted under leanto/ (staged or not) fails.
  cd "$root" && st=$(git status --porcelain --untracked-files=all -- crates/editcore/leanto)
  [ -z "$st" ] || { echo "$st"; git diff -- crates/editcore/leanto | head -40; exit 1; }
fi
