#!/bin/sh
# workwrapped installer: curl -fsSL https://raw.githubusercontent.com/jagritvats/workwrapped/main/install.sh | sh
#
# Env overrides:
#   WORKWRAPPED_VERSION        tag to install (default: latest release), e.g. v0.2.1 or 0.2.1
#   WORKWRAPPED_INSTALL_DIR    where to put the binary (default: ~/.local/bin)
#   WORKWRAPPED_DOWNLOAD_BASE  mirror URL holding the release assets (default: GitHub Releases)
#   WORKWRAPPED_SKIP_CHECKSUM  set to 1 to install even if no checksum can be fetched
#
# Everything runs from main(), called on the last line: if `curl | sh` is cut off
# mid-download, the shell never reaches that line and nothing runs.
set -eu
# Release assets (see .github/workflows/release.yml): workwrapped-<rust-target>[.exe],
# one .sha256 per binary, and SHA256SUMS.txt.

REPO="jagritvats/workwrapped"
BIN="workwrapped"

say() { printf '  %s\n' "$*"; }
die() { printf '  error: %s\n' "$*" >&2; exit 1; }

need() { command -v "$1" >/dev/null 2>&1; }

fetch() { # fetch URL OUTFILE
  if need curl; then
    curl -fsSL --retry 3 --connect-timeout 15 --max-time 300 -o "$2" "$1"
  elif need wget; then
    wget -q --tries=3 --connect-timeout=15 --timeout=60 -O "$2" "$1"
  else
    die "need curl or wget"
  fi
}

# Tag the /releases/latest page redirects to (e.g. v0.2.1); empty if unknown.
resolve_latest() {
  url=""
  if need curl; then
    url="$(curl -fsSLI --connect-timeout 15 --max-time 30 -o /dev/null -w '%{url_effective}' \
      "https://github.com/$REPO/releases/latest" 2>/dev/null)" || url=""
  elif need wget; then
    url="$(wget -q -S --spider --connect-timeout=15 --timeout=30 --tries=1 \
      "https://github.com/$REPO/releases/latest" 2>&1 \
      | sed -n 's/^ *[Ll]ocation: *//p' | tr -d '\r' | tail -n 1)" || url=""
  fi
  case "$url" in
    */releases/tag/*) printf '%s\n' "${url##*/releases/tag/}" ;;
    *) ;;
  esac
}

sha256_of() {
  if need sha256sum; then
    sha256sum "$1" | cut -d' ' -f1
  elif need shasum; then
    shasum -a 256 "$1" | cut -d' ' -f1
  elif need openssl; then
    openssl dgst -sha256 "$1" | sed 's/^.*= *//'
  fi
}

main() {
  INSTALL_DIR="${WORKWRAPPED_INSTALL_DIR:-$HOME/.local/bin}"
  VERSION="${WORKWRAPPED_VERSION:-latest}"
  case "$VERSION" in
    latest|v*) ;;
    *) VERSION="v$VERSION" ;;
  esac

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
  else
    if [ "$VERSION" = "latest" ]; then
      # Pin the tag up front so the binary and its checksum come from the same release.
      resolved="$(resolve_latest)"
      [ -n "$resolved" ] && VERSION="$resolved"
    fi
    if [ "$VERSION" = "latest" ]; then
      base="https://github.com/$REPO/releases/latest/download"
    else
      base="https://github.com/$REPO/releases/download/$VERSION"
    fi
  fi

  tmp="$(mktemp -d 2>/dev/null || mktemp -d -t workwrapped)"
  trap 'rm -rf "$tmp"' EXIT INT TERM

  say "downloading $asset ($VERSION)"
  fetch "$base/$asset" "$tmp/$BIN" || die "download failed: $base/$asset"

  # Fail closed: the per-binary .sha256, else the combined SHA256SUMS.txt, else abort.
  expected=""
  if fetch "$base/$asset.sha256" "$tmp/$BIN.sha256" 2>/dev/null; then
    expected="$(cut -d' ' -f1 < "$tmp/$BIN.sha256")"
  elif fetch "$base/SHA256SUMS.txt" "$tmp/SHA256SUMS.txt" 2>/dev/null; then
    expected="$(awk -v a="$asset" '{ n = $2; sub(/^\*/, "", n); if (n == a) { print $1; exit } }' "$tmp/SHA256SUMS.txt")"
  fi
  if [ -z "$expected" ]; then
    if [ "${WORKWRAPPED_SKIP_CHECKSUM:-}" = "1" ]; then
      say "(no checksum found for $asset; WORKWRAPPED_SKIP_CHECKSUM=1, installing unverified)"
    else
      die "couldn't fetch a checksum for $asset (tried $asset.sha256 and SHA256SUMS.txt); set WORKWRAPPED_SKIP_CHECKSUM=1 to install anyway"
    fi
  else
    actual="$(sha256_of "$tmp/$BIN")"
    if [ -z "$actual" ]; then
      [ "${WORKWRAPPED_SKIP_CHECKSUM:-}" = "1" ] \
        || die "no sha256 tool found (sha256sum, shasum or openssl); set WORKWRAPPED_SKIP_CHECKSUM=1 to install anyway"
      say "(no sha256 tool found; WORKWRAPPED_SKIP_CHECKSUM=1, installing unverified)"
    else
      [ "$expected" = "$actual" ] || die "checksum mismatch for $asset"
      say "checksum ok"
    fi
  fi

  mkdir -p "$INSTALL_DIR"
  chmod +x "$tmp/$BIN"
  mv "$tmp/$BIN" "$INSTALL_DIR/$BIN"
  # Downloaded binaries on macOS carry a quarantine flag; this one was fetched by curl,
  # but clear it just in case.
  if [ "$os" = "Darwin" ] && need xattr; then
    xattr -d com.apple.quarantine "$INSTALL_DIR/$BIN" 2>/dev/null || true
  fi

  say "installed $INSTALL_DIR/$BIN ($VERSION)"
  case ":$PATH:" in
    *":$INSTALL_DIR:"*) ;;
    *) say "add it to your PATH:  export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
  esac
  say ""
  say "now just run:  $BIN"
}

main "$@"
