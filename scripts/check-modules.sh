#!/bin/sh
# Module boundary fences. See MODULES.md and scripts/check_modules.py.
# Usage: scripts/check-modules.sh [--ratchet <git-ref>]
set -eu
cd "$(dirname "$0")/.."
exec python3 scripts/check_modules.py "$@"
