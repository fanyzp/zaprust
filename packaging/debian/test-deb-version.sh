#!/usr/bin/env bash
# Checks the Cargo-to-Debian version conversion in build-deb.sh: a
# prerelease must sort before its final release in the control
# Version, while the output file name keeps the raw Cargo version.
#
# Usage: bash packaging/debian/test-deb-version.sh
# Run from the repo root. Needs only bash; the ordering checks
# also need dpkg and are skipped with a note when it is absent.
set -euo pipefail

cd "$(dirname "$0")/../.."

script="packaging/debian/build-deb.sh"

fail=0
check() {
  local input="$1" expected="$2" got
  got="$(bash "$script" --print-deb-version "$input")"
  if [ "$got" != "$expected" ]; then
    echo "FAIL: --print-deb-version $input -> '$got' (expected '$expected')" >&2
    fail=1
  else
    echo "ok: $input -> $got"
  fi
}

check "1.0.1" "1.0.1"
check "1.0.1-rc.1" "1.0.1~rc.1"
check "1.0.1-alpha.1" "1.0.1~alpha.1"
check "1.0.1-beta.2" "1.0.1~beta.2"
check "1.0.1-rc.1.2" "1.0.1~rc.1.2"

if command -v dpkg >/dev/null 2>&1; then
  for pre in 1.0.1-rc.1 1.0.1-alpha.1 1.0.1-beta.2; do
    deb="$(bash "$script" --print-deb-version "$pre")"
    if dpkg --compare-versions "$deb" lt "1.0.1"; then
      echo "ok: $deb sorts before 1.0.1"
    else
      echo "FAIL: $deb does not sort before 1.0.1" >&2
      fail=1
    fi
    # The raw spelling sorts after the final release; that is the
    # bug this conversion fixes, so the test asserts the premise
    # too and would stop discriminating if dpkg ever changed.
    if dpkg --compare-versions "$pre" gt "1.0.1"; then
      echo "ok: raw $pre sorts after 1.0.1 (the pre-fix behaviour)"
    else
      echo "FAIL: raw $pre does not sort after 1.0.1" >&2
      fail=1
    fi
  done
else
  echo "note: dpkg is not installed, skipping ordering checks"
  echo "note: '~' sorts before anything, even the end of the string (Debian Policy 5.6.12), so 1.0.1~rc.1 < 1.0.1 by construction"
fi

exit "$fail"
