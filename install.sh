#!/bin/sh
# workwrapped installer: curl -fsSL https://raw.githubusercontent.com/jagritvats/workwrapped/main/install.sh | sh
#
# Env overrides:
#   WORKWRAPPED_VERSION      tag to install (default: latest release), e.g. v0.2.0
#   WORKWRAPPED_INSTALL_DIR  where to put the binary (default: ~/.local/bin)
#   WORKWRAPPED_DOWNLOAD_BASE  mirror URL holding the release assets (default: GitHub Releases)
set -eu
# Release assets (see .github/workflows/release.yml): workwrapped-<rust-target>[.exe] + .sha256

REPO="jagritvats/workwrapped"
BIN="workwrapped"
INSTALL_DIR="${WORKWRAPPED_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${WORKWRAPPED_VERSION:-latest}"

say() { printf '  %s\n' "$*"; }
die() { printf '  error: %s\n' "$*" >&2; exit 1; }

need() { command -v "$1" >/dev/null 2>&1; }

fetch() { # fetch URL OUTFILE
  if need curl; then
    curl -fsSL --retry 3 -o "$2" "$1"
  elif need wget; then
    wget -q -O "$2" "$1"
  else
    die "need curl or wget"
  fi
}

os="$(uname -s)"
arch="$(uname -m)"
case "$os" in
  # Static musl build: runs on any distro (glibc or musl/Alpine).
  Linux)  os_part="unknown-linux-musl" ;;
  Darwin) os_part="apple-darwin" ;;
  *) die "unsupported OS '$os' (Windows: irm https://raw.githubusercontent.com/$REPO/main/install.ps1 | iex)" ;;
esac
case "$arch" in
  x86_64|amd64) arch_part="x86_64" ;;
  arm64|aarch64|armv8*) arch_part="aarch64" ;;
  *) die "unsupported architecture '$arch' (build from source: cargo install --git https://github.com/$REPO)" ;;
esac
# Apple Silicon running a Rosetta shell still wants the native binary.
if [ "$os" = "Darwin" ] && [ "$arch_part" = "x86_64" ] && \
   [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = "1" ]; then
  arch_part="aarch64"
fi
target="$arch_part-$os_part"

asset="$BIN-$target"
if [ -n "${WORKWRAPPED_DOWNLOAD_BASE:-}" ]; then
  base="${WORKWRAPPED_DOWNLOAD_BASE%/}"
elif [ "$VERSION" = "latest" ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  base="https://github.com/$REPO/releases/download/$VERSION"
fi

tmp="$(mktemp -d 2>/dev/null || mktemp -d -t workwrapped)"
trap 'rm -rf "$tmp"' EXIT INT TERM

say "downloading $asset ($VERSION)"
fetch "$base/$asset" "$tmp/$BIN" || die "download failed: $base/$asset"

if fetch "$base/$asset.sha256" "$tmp/$BIN.sha256" 2>/dev/null; then
  expected="$(cut -d' ' -f1 < "$tmp/$BIN.sha256")"
  if need sha256sum; then
    actual="$(sha256sum "$tmp/$BIN" | cut -d' ' -f1)"
  elif need shasum; then
    actual="$(shasum -a 256 "$tmp/$BIN" | cut -d' ' -f1)"
  else
    actual="$expected"
    say "(no sha256 tool found; skipping checksum check)"
  fi
  [ "$expected" = "$actual" ] || die "checksum mismatch for $asset"
  say "checksum ok"
else
  say "(no checksum published for $asset; skipping check)"
fi

mkdir -p "$INSTALL_DIR"
chmod +x "$tmp/$BIN"
mv "$tmp/$BIN" "$INSTALL_DIR/$BIN"
# Downloaded binaries on macOS carry a quarantine flag; this one was fetched by curl,
# but clear it just in case.
if [ "$os" = "Darwin" ] && need xattr; then
  xattr -d com.apple.quarantine "$INSTALL_DIR/$BIN" 2>/dev/null || true
fi

say "installed $INSTALL_DIR/$BIN"
case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) say "add it to your PATH:  export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac
say ""
say "now just run:  $BIN"
