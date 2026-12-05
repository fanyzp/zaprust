#!/bin/sh
# H4 RSS snapshot: reads smaps_rollup for a running whatsheaven pid.
# Usage: rss_snapshot.sh <pid> <label>
# Defined points (see research-perf baseline): after 1 min idle,
# after a 20k sync/drain, after scrolling 200 media items.
# Also prints the egui texture note: the app does not expose atlas
# statistics through an API, so atlas size is reported as
# unavailable rather than guessed (see baseline methodology).
set -eu
pid="$1"
label="${2:-snapshot}"
echo "rss_snapshot label=$label pid=$pid time=$(date -Is)"
if [ -r "/proc/$pid/smaps_rollup" ]; then
    grep -E '^(Rss|Pss|Private_Clean|Private_Dirty|Shared_Clean|Shared_Dirty|Anonymous|Swap):' \
        "/proc/$pid/smaps_rollup" || true
else
    echo "smaps_rollup unavailable for pid $pid"
fi
echo "egui_texture_atlas_stats: unavailable (no app API exposes them)"
