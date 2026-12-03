#!/usr/bin/env bash
# Assembles WhatsHeaven.app from the release binary, the
# Info.plist in this folder, and the generated icon. Called by
# the macos-arm64 job in build.yml after
# cargo build --release -p app.
#
# Usage: assemble-app.sh <binary> <version> <app-dir>
# Example: assemble-app.sh target/release/whatsheaven 1.0.0 build/WhatsHeaven.app
#
# The bundle layout is the standard one:
#   WhatsHeaven.app/Contents/MacOS/whatsheaven   (the binary)
#   WhatsHeaven.app/Contents/Resources/AppIcon.icns
#   WhatsHeaven.app/Contents/Info.plist
# No Frameworks or PlugIns are bundled today; the app is a single
# static-ish Rust binary, matching how the Linux and Windows jobs
# ship one binary. If a future dependency needs a dylib, it lands
# in Contents/Frameworks and this script gains a copy step then.
set -euo pipefail

binary="${1:?usage: assemble-app.sh <binary> <version> <app-dir>}"
version="${2:?usage: assemble-app.sh <binary> <version> <app-dir>}"
app="${3:?usage: assemble-app.sh <binary> <version> <app-dir>}"

test -f "$binary"
test -f packaging/macos/Info.plist

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

install -m 0755 "$binary" "$app/Contents/MacOS/whatsheaven"

# Same placeholder style as the RPM spec: @VERSION@ for the short
# version string, @BUILD@ for the build string. Both take the
# workspace version today; the build string can gain a commit
# suffix later without touching the plist keys.
sed -e "s/@VERSION@/$version/g" -e "s/@BUILD@/$version/g" \
  packaging/macos/Info.plist > "$app/Contents/Info.plist"

bash packaging/macos/make-icns.sh packaging/icon.png \
  "$app/Contents/Resources/AppIcon.icns"

# The bundled spell-check dictionaries carry license terms that
# must ship with the binary (see crates/app/assets/dicts/
# NOTICE.md). The raw binary and the Linux and Windows packages
# carry the texts beside the binary; inside the bundle they
# belong in Contents/Resources, so a drag-installed app from
# the DMG carries them too.
mkdir -p "$app/Contents/Resources/dict-licenses"
for f in NOTICE.md README-en_US.txt LICENSE-id_ID; do
  install -m 0644 "crates/app/assets/dicts/$f" \
    "$app/Contents/Resources/dict-licenses/$f"
done

# Fail loudly if the plist is malformed; a broken Info.plist
# makes macOS refuse the bundle at first launch, which is exactly
# the class of error this script exists to catch early.
plutil -lint "$app/Contents/Info.plist"
find "$app" -type f -print
