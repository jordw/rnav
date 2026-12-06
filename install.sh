#!/bin/sh
# Install rnav:  curl -fsSL https://raw.githubusercontent.com/jordw/rnav/main/install.sh | sh
#
# Downloads the latest release for this OS and CPU, checks its SHA-256, puts
# `rnav` in ~/.local/bin (or $RNAV_INSTALL_DIR), then runs `rnav install` so
# your agent knows about it. With no release for this platform, it builds
# from source with cargo if cargo is installed.
#
# Options (environment variables):
#   RNAV_VERSION=vX.Y.Z    a specific release (default: the latest)
#   RNAV_INSTALL_DIR=DIR   where to put the binary (default: ~/.local/bin)
#   RNAV_NO_AGENT=1        skip `rnav install` (the agent instructions)
set -eu

repo=jordw/rnav
dir=${RNAV_INSTALL_DIR:-$HOME/.local/bin}

say() { printf '%s\n' "$*"; }
die() { printf 'rnav install: %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

if have curl; then
  get() { curl -fsSL "$1"; }
  save() { curl -fsSL -o "$2" "$1"; }
elif have wget; then
  get() { wget -qO- "$1"; }
  save() { wget -qO "$2" "$1"; }
else
  die "needs curl or wget"
fi

case $(uname -s) in
  Linux) os=linux ;;
  Darwin) os=darwin ;;
  MINGW* | MSYS* | CYGWIN*) os=windows ;;
  *) die "unsupported OS $(uname -s); build from source: cargo install --locked --git https://github.com/$repo rnav" ;;
esac
case $(uname -m) in
  x86_64 | amd64) arch=amd64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) die "unsupported CPU $(uname -m); build from source: cargo install --locked --git https://github.com/$repo rnav" ;;
esac

from_source() {
  have cargo || die "$1, and cargo is not installed. Install Rust from https://rustup.rs and run this again."
  say "$1; building rnav from source with cargo (a few minutes)…"
  cargo install --quiet --locked --git "https://github.com/$repo" --root "$tmp/cargo" rnav >&2
  mkdir -p "$dir"
  cp "$tmp/cargo/bin/rnav$exe" "$dir/rnav$exe"
}

exe=""
[ "$os" = windows ] && exe=.exe
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

tag=${RNAV_VERSION:-}
if [ -z "$tag" ]; then
  tag=$(get "https://api.github.com/repos/$repo/releases/latest" 2>/dev/null |
    sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1) || true
fi

if [ -z "$tag" ]; then
  from_source "no rnav release published yet"
else
  name="rnav_${tag}_${os}_${arch}"
  ext=tar.gz
  [ "$os" = windows ] && ext=zip
  base="https://github.com/$repo/releases/download/$tag"
  say "Downloading rnav $tag for $os/$arch…"
  if ! save "$base/$name.$ext" "$tmp/$name.$ext" 2>/dev/null; then
    from_source "no $os/$arch build in release $tag"
  else
    save "$base/SHA256SUMS" "$tmp/SHA256SUMS" || die "could not download SHA256SUMS for $tag"
    want=$(grep " $name.$ext\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)
    if have sha256sum; then got=$(sha256sum "$tmp/$name.$ext" | cut -d' ' -f1)
    else got=$(shasum -a 256 "$tmp/$name.$ext" | cut -d' ' -f1); fi
    [ -n "$want" ] && [ "$want" = "$got" ] || die "checksum mismatch for $name.$ext"
    if [ "$ext" = zip ]; then (cd "$tmp" && unzip -q "$name.$ext"); else tar -xzf "$tmp/$name.$ext" -C "$tmp"; fi
    mkdir -p "$dir"
    cp "$tmp/$name/rnav$exe" "$dir/rnav$exe"
    chmod 0755 "$dir/rnav$exe"
  fi
fi

say "Installed $("$dir/rnav$exe" version) to $dir/rnav$exe"
case ":$PATH:" in
  *":$dir:"*) ;;
  *) say "Add $dir to your PATH, e.g.:  echo 'export PATH=\"$dir:\$PATH\"' >> ~/.profile" ;;
esac

if [ "${RNAV_NO_AGENT:-}" != 1 ]; then
  "$dir/rnav$exe" install
fi
