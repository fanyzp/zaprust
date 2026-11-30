#!/bin/sh
# ZapRust installer for rpm-based Linux distributions.
#
# Idempotent: running it again installs nothing twice.
#   not installed        -> installs the latest release
#   older version        -> updates to the latest release
#   same version         -> repairs: verifies the installed
#                           files against the package and
#                           reinstalls when any file differs
#
# The release RPM is downloaded from the GitHub release and
# its sha256 is checked against the release SHA256SUMS
# before anything is installed.

set -eu

REPO="fanyzp/zaprust"
RPM_NAME="zaprust-linux-x86_64.rpm"
DOWNLOAD_BASE="https://github.com/$REPO/releases/latest/download"

say() { printf '%s\n' "$*"; }
die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

# --- platform check -------------------------------------------------

command -v rpm >/dev/null 2>&1 || die "rpm not found: this installer is for rpm-based distributions (Fedora, RHEL, openSUSE)."

if command -v dnf >/dev/null 2>&1; then
    PKG_MGR="dnf"
elif command -v yum >/dev/null 2>&1; then
    PKG_MGR="yum"
else
    PKG_MGR=""
fi

if command -v curl >/dev/null 2>&1; then
    fetch() { curl -fsSL -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
    fetch() { wget -q -O "$2" "$1"; }
else
    die "curl or wget is required to download the release."
fi

SUDO=""
if [ "$(id -u)" -ne 0 ]; then
    command -v sudo >/dev/null 2>&1 || die "root or sudo is required to install the package."
    SUDO="sudo"
fi

# --- current state ----------------------------------------------------

installed_version=""
if rpm -q zaprust >/dev/null 2>&1; then
    installed_version=$(rpm -q --qf '%{VERSION}' zaprust)
fi

# --- download and verify ----------------------------------------------

workdir=$(mktemp -d)
trap 'rm -rf "$workdir"' EXIT INT TERM

say "Downloading the latest ZapRust release..."
fetch "$DOWNLOAD_BASE/$RPM_NAME" "$workdir/$RPM_NAME"
fetch "$DOWNLOAD_BASE/SHA256SUMS" "$workdir/SHA256SUMS"

expected=$(awk -v f="$RPM_NAME" '$2 == f { print $1 }' "$workdir/SHA256SUMS")
[ -n "$expected" ] || die "SHA256SUMS does not list $RPM_NAME; refusing to install."
actual=$(sha256sum "$workdir/$RPM_NAME" | awk '{ print $1 }')
[ "$actual" = "$expected" ] || die "sha256 mismatch for $RPM_NAME; refusing to install."
say "Checksum verified."

release_version=$(rpm -qp --qf '%{VERSION}' "$workdir/$RPM_NAME")

install_pkg() {
    if [ -n "$PKG_MGR" ]; then
        $SUDO "$PKG_MGR" install -y "$workdir/$RPM_NAME"
    else
        $SUDO rpm -Uvh "$workdir/$RPM_NAME"
    fi
}

# --- act on the state ---------------------------------------------------

if [ -z "$installed_version" ]; then
    say "ZapRust is not installed. Installing $release_version..."
    install_pkg
    say "Installed ZapRust $release_version."
elif [ "$installed_version" = "$release_version" ]; then
    say "ZapRust $release_version is already installed. Verifying installed files..."
    if rpm -V zaprust >/dev/null 2>&1; then
        say "All installed files match the package. Nothing to do."
    else
        say "Some installed files differ from the package. Repairing..."
        if [ -n "$PKG_MGR" ]; then
            $SUDO "$PKG_MGR" reinstall -y zaprust || install_pkg
        else
            $SUDO rpm -Uvh --force "$workdir/$RPM_NAME"
        fi
        say "Repaired ZapRust $release_version."
    fi
else
    say "Updating ZapRust $installed_version to $release_version..."
    install_pkg
    say "Updated ZapRust to $release_version."
fi
