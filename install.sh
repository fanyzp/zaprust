#!/bin/sh
# WhatsHeaven installer for rpm-based Linux distributions.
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
# before anything is installed. The SHA256SUMS file itself
# is verified first against its Ed25519 signature and the
# release public key embedded below (the same key the app's
# updater pins in crates/core/src/update.rs): checksums alone
# only prove the download was not corrupted, the signature
# is what proves the release came from the maintainer.

set -eu

REPO="t3z4/whatsheaven"
RPM_NAME="whatsheaven-linux-x86_64.rpm"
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

command -v openssl >/dev/null 2>&1 || die "openssl not found: it is required to verify the release signature."
command -v base64 >/dev/null 2>&1 || die "base64 not found: it is required to verify the release signature."

# The signature check below verifies Ed25519 through
# `openssl pkeyutl -rawin`, which OpenSSL only supports
# from 3.0 on: the 1.1.1 pkeyutl (the RHEL 8 default) has
# no Ed25519 support at all, so on such a system a valid
# release would fail the check and be blamed on the
# signature. Name the floor here, before any download.
openssl_major=$(openssl version | awk '{ split($2, v, "."); print v[1] }')
case $openssl_major in
    ''|*[!0-9]*) die "could not read the openssl version: OpenSSL 3.0 or newer is required to verify the release signature." ;;
esac
[ "$openssl_major" -ge 3 ] || die "openssl $(openssl version | awk '{ print $2 }') is too old to verify the release signature: OpenSSL 3.0 or newer is required (its pkeyutl verifies Ed25519)."

SUDO=""
if [ "$(id -u)" -ne 0 ]; then
    command -v sudo >/dev/null 2>&1 || die "root or sudo is required to install the package."
    SUDO="sudo"
fi

# --- current state ----------------------------------------------------

installed_version=""
if rpm -q whatsheaven >/dev/null 2>&1; then
    installed_version=$(rpm -q --qf '%{VERSION}' whatsheaven)
fi

# --- download and verify ----------------------------------------------

workdir=$(mktemp -d)
trap 'rm -rf "$workdir"' EXIT INT TERM

say "Downloading the latest WhatsHeaven release..."
fetch "$DOWNLOAD_BASE/$RPM_NAME" "$workdir/$RPM_NAME"
fetch "$DOWNLOAD_BASE/SHA256SUMS" "$workdir/SHA256SUMS"
fetch "$DOWNLOAD_BASE/SHA256SUMS.sig" "$workdir/SHA256SUMS.sig"

# The release signing public key (Ed25519), the same key the
# app pins as RELEASE_SIGNING_PUBKEY. Keep the two in step:
# rotating the key means updating both.
cat > "$workdir/release.pub.pem" <<'EOF'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAB7/mekZFdmm3+LDYd2Zyrkg/K3cOlDq256N6DXH5cxk=
-----END PUBLIC KEY-----
EOF
base64 -d "$workdir/SHA256SUMS.sig" > "$workdir/SHA256SUMS.sig.bin" 2>/dev/null \
    || die "SHA256SUMS.sig is not valid base64; refusing to install."
openssl pkeyutl -verify -pubin -inkey "$workdir/release.pub.pem" -rawin \
    -in "$workdir/SHA256SUMS" -sigfile "$workdir/SHA256SUMS.sig.bin" >/dev/null 2>&1 \
    || die "SHA256SUMS signature does not verify against the WhatsHeaven release key; refusing to install."
say "Release signature verified."

# Tolerate the full sha256sum format the core parser accepts:
# CRLF line endings, a `*` binary marker on the file name, and
# an uppercase hash.
expected=$(tr -d '\r' < "$workdir/SHA256SUMS" | awk -v f="$RPM_NAME" '{ n = $2; sub(/^\*/, "", n); if (n == f) { print tolower($1); exit } }')
[ -n "$expected" ] || die "SHA256SUMS does not list $RPM_NAME; refusing to install."
actual=$(sha256sum "$workdir/$RPM_NAME" | awk '{ print $1 }')
[ "$actual" = "$expected" ] || die "sha256 mismatch for $RPM_NAME; refusing to install."
say "Checksum verified."

release_version=$(rpm -qp --qf '%{VERSION}' "$workdir/$RPM_NAME")

# Anything that is not the same version is treated as an
# update below, so an installed copy that is NEWER than the
# latest release (a withdrawn release, a hand-installed build)
# must be refused here instead of being silently downgraded
# by the package manager call. sort -V orders the dotted
# versions this project ships, including the rpm tilde form
# of a prerelease.
if [ -n "$installed_version" ] && [ "$installed_version" != "$release_version" ]; then
    newest=$(printf '%s\n%s\n' "$installed_version" "$release_version" | sort -V | tail -n 1)
    [ "$newest" != "$installed_version" ] \
        || die "WhatsHeaven $installed_version is installed, which is newer than the latest release $release_version. Refusing to downgrade."
fi

install_pkg() {
    if [ -n "$PKG_MGR" ]; then
        $SUDO "$PKG_MGR" install -y "$workdir/$RPM_NAME"
    else
        $SUDO rpm -Uvh "$workdir/$RPM_NAME"
    fi
}

# --- remove the pre-rename package -------------------------------------

# Releases up to 1.0.0 shipped as the `whatshaven` package.
# The new package does not replace a differently named one
# by itself (the spec's Obsoletes only takes effect when a
# package manager resolves the install), so remove an
# installed copy explicitly before acting on the state.
if rpm -q whatshaven >/dev/null 2>&1; then
    say "Removing the old WhatsHaven package (the app was renamed to WhatsHeaven)..."
    if [ -n "$PKG_MGR" ]; then
        $SUDO "$PKG_MGR" remove -y whatshaven
    else
        $SUDO rpm -e whatshaven
    fi
fi

# --- act on the state ---------------------------------------------------

if [ -z "$installed_version" ]; then
    say "WhatsHeaven is not installed. Installing $release_version..."
    install_pkg
    say "Installed WhatsHeaven $release_version."
elif [ "$installed_version" = "$release_version" ]; then
    say "WhatsHeaven $release_version is already installed. Verifying installed files..."
    if rpm -V whatsheaven >/dev/null 2>&1; then
        say "All installed files match the package. Nothing to do."
    else
        say "Some installed files differ from the package. Repairing..."
        if [ -n "$PKG_MGR" ]; then
            $SUDO "$PKG_MGR" reinstall -y whatsheaven || install_pkg
        else
            $SUDO rpm -Uvh --force "$workdir/$RPM_NAME"
        fi
        say "Repaired WhatsHeaven $release_version."
    fi
else
    say "Updating WhatsHeaven $installed_version to $release_version..."
    install_pkg
    say "Updated WhatsHeaven to $release_version."
fi
