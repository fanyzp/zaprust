#!/usr/bin/env bash
# Builds AppIcon.icns from the icon assets already in the repo.
# Source image: packaging/icon.png, verified 1024x1024, which is
# the largest size an .icns needs. The packaging/icons/ sets top
# out at 512 (plate and white variants), so icon.png is the only
# existing asset that can feed the full iconset without upscaling.
#
# Runs only on macOS: it uses sips and iconutil, both shipped with
# the OS and present on GitHub macos-latest runners. It is called
# by assemble-app.sh, never on Linux or Windows.
#
# Usage: make-icns.sh [source-png] [output-icns]
set -euo pipefail

src="${1:-packaging/icon.png}"
out="${2:-build/AppIcon.icns}"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "make-icns.sh: sips and iconutil only exist on macOS; skipping on $(uname -s)" >&2
  exit 1
fi
test -f "$src"

iconset="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$iconset" "$(dirname "$out")"

# The ten sizes iconutil expects: 16, 32, 64, 128, 256, 512 plus
# their @2x retina partners (32, 64, 256, 512, 1024 pixels).
for spec in "16:icon_16x16.png" "32:icon_16x16@2x.png" \
            "32:icon_32x32.png" "64:icon_32x32@2x.png" \
            "128:icon_128x128.png" "256:icon_128x128@2x.png" \
            "256:icon_256x256.png" "512:icon_256x256@2x.png" \
            "512:icon_512x512.png" "1024:icon_512x512@2x.png"; do
  px="${spec%%:*}"
  name="${spec##*:}"
  sips -z "$px" "$px" "$src" --out "$iconset/$name" >/dev/null
done

iconutil -c icns "$iconset" -o "$out"
ls -la "$out"
