#!/usr/bin/env bash
# Builds the drag-install DMG: WhatsHeaven.app plus a symlink to
# /Applications, so the mounted image shows the standard
# "drag the app onto Applications" layout. No background image or
# window geometry scripting; that polish needs a real Mac to
# verify and is listed as an open question in the item record.
#
# Usage: make-dmg.sh <app-dir> <output-dmg>
# Example: make-dmg.sh build/WhatsHeaven.app dist/WhatsHeaven-macos-arm64.dmg
#
# Runs only on macOS (hdiutil). Called by the macos-arm64 job in
# build.yml after assemble-app.sh and after the signing step, so
# the DMG wraps the signed and stapled bundle when secrets exist,
# and the unsigned bundle when they do not.
set -euo pipefail

app="${1:?usage: make-dmg.sh <app-dir> <output-dmg>}"
out="${2:?usage: make-dmg.sh <app-dir> <output-dmg>}"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "make-dmg.sh: hdiutil only exists on macOS; skipping on $(uname -s)" >&2
  exit 1
fi
test -d "$app"

stage="$(mktemp -d)/dmg"
mkdir -p "$stage" "$(dirname "$out")"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"

rm -f "$out"
hdiutil create -volname "WhatsHeaven" -srcfolder "$stage" \
  -ov -format UDZO "$out"
ls -la "$out"
