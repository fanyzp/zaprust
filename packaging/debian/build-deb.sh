#!/usr/bin/env bash
# Builds the Debian package: the release binary, the desktop
# entry, the hicolor plate icon set, and the dictionary license
# notices, in the same layout the RPM spec installs. Called by
# the linux-x86_64 job in build.yml after
# cargo build --release -p app.
#
# Usage: build-deb.sh <binary> <version> <output-deb>
# Example: build-deb.sh target/release/whatsheaven 1.0.0 dist/whatsheaven_1.0.0_amd64.deb
#
# build-deb.sh --print-deb-version <version> prints the Debian
# Version for a Cargo version and exits; it exists so the version
# conversion can be checked without building a package, see
# packaging/debian/test-deb-version.sh.
#
# The package layout is the standard one:
#   usr/bin/whatsheaven
#   usr/share/applications/whatsheaven.desktop
#   usr/share/icons/hicolor/<size>x<size>/apps/whatsheaven.png
#   usr/share/licenses/whatsheaven/dicts/<notice and licenses>
#   DEBIAN/control (from packaging/debian/control)
# The icon set is the plate set desktop_install installs for
# bare-binary users: 16, 24, 32, 48, 64, 128, 256, and 512.
# The control Depends list is the union of the libraries the
# release binary links (checked with readelf and ldd) and the
# sonames it loads at runtime through dlopen (checked in its
# strings), mapped to Debian package names; it lives in this
# script because it is a property of the built binary, not of
# the package metadata. Measured on the 1.0.0 release binary:
# linked are libudev, libstdc++, libasound, and libcrypto;
# dlopened are libdbus-1, libwayland-client, libwayland-egl,
# libxcb, libxkbcommon, libxkbcommon-x11, libGL, and libEGL.
# libgtk-3, libopus, and libpipewire appear in the CI system
# package list but in neither set (opus is linked statically),
# so they are not runtime dependencies of the package.
set -euo pipefail

# Convert a Cargo version to the Debian Version: every '-' becomes
# '~', so a prerelease such as 1.0.1-rc.1 sorts before its final
# release 1.0.1 ('~' sorts before anything, even the end of the
# string, per Debian Policy 5.6.12). Without this the raw spelling
# becomes upstream 1.0.1 with Debian revision rc.1, which sorts
# after 1.0.1. The RPM path does the same conversion for the same
# reason (see build.yml). The output file name keeps the raw Cargo
# version; only the control Version is converted. The '~' stays
# quoted: unquoted, bash would expand it to $HOME in the
# replacement.
to_deb_version() { printf '%s' "${1//-/"~"}"; }

if [ "${1:-}" = "--print-deb-version" ]; then
  version="${2:?usage: build-deb.sh --print-deb-version <version>}"
  printf '%s\n' "$(to_deb_version "$version")"
  exit 0
fi

binary="${1:?usage: build-deb.sh <binary> <version> <output-deb>}"
version="${2:?usage: build-deb.sh <binary> <version> <output-deb>}"
out="${3:?usage: build-deb.sh <binary> <version> <output-deb>}"

deb_version="$(to_deb_version "$version")"

test -f "$binary"
test -f packaging/debian/control
test -f packaging/whatsheaven.desktop

case "$(dpkg --print-architecture)" in
  amd64) arch="amd64" ;;
  *) echo "build-deb.sh: unsupported host architecture $(dpkg --print-architecture)" >&2; exit 1 ;;
esac

depends="libasound2, libc6, libdbus-1-3, libegl1, libgcc-s1, libgl1, libssl3, libstdc++6, libudev1, libwayland-client0, libwayland-egl1, libxcb1, libxkbcommon0, libxkbcommon-x11-0"

stage="$(mktemp -d)/pkg"
trap 'rm -rf "$(dirname "$stage")"' EXIT
mkdir -p "$stage/DEBIAN" "$stage/usr/bin" \
  "$stage/usr/share/applications" \
  "$stage/usr/share/licenses/whatsheaven/dicts"
for size in 16 24 32 48 64 128 256 512; do
  mkdir -p "$stage/usr/share/icons/hicolor/${size}x${size}/apps"
  install -m 0644 "packaging/icons/whatsheaven-plate-${size}.png" \
    "$stage/usr/share/icons/hicolor/${size}x${size}/apps/whatsheaven.png"
done
install -m 0755 "$binary" "$stage/usr/bin/whatsheaven"
install -m 0644 packaging/whatsheaven.desktop \
  "$stage/usr/share/applications/whatsheaven.desktop"
for f in NOTICE.md README-en_US.txt LICENSE-id_ID; do
  install -m 0644 "crates/app/assets/dicts/$f" \
    "$stage/usr/share/licenses/whatsheaven/dicts/$f"
done
sed -e "s/@VERSION@/$deb_version/g" -e "s/@ARCH@/$arch/g" \
  -e "s/@DEPENDS@/$depends/g" \
  packaging/debian/control > "$stage/DEBIAN/control"
chmod 0644 "$stage/DEBIAN/control"

mkdir -p "$(dirname "$out")"
dpkg-deb --build --root-owner-group "$stage" "$out"
ls -la "$out"
