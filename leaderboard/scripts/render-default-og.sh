#!/usr/bin/env sh
# Re-renders public/default-og.png from scripts/default-og.html with headless Edge/Chrome.
# Usage: BROWSER="/path/to/msedge-or-chrome" sh scripts/render-default-og.sh
set -e
cd "$(dirname "$0")/.."
BROWSER="${BROWSER:-/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe}"
SRC="file:///$(cd scripts && pwd -W 2>/dev/null || pwd)/default-og.html"
"$BROWSER" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
  --window-size=1200,630 --screenshot="$(pwd)/public/default-og.png" "$SRC"
