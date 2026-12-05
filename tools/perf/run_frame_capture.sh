#!/bin/sh
# H2 frame capture driver: runs the demo app under Xvfb and records
# per-frame ui() durations via the profiling harness.
# Usage: run_frame_capture.sh <binary> <outdir> [seconds]
#
# Automated scenarios (each a separate launch, labelled through
# WHATSHEAVEN_SCENARIO): idle (no input), open_chat (one xdotool
# click on the first chat row), scroll (click, then repeated wheel
# flings for 10 s), typing (click composer, type a long message),
# sync_scroll (fake-backend launch, click, wheel flings).
# If xdotool is absent, only the idle scenario runs and the others
# are reported as not automated.
set -u
bin="$1"
out="${2:-frame-logs}"
secs="${3:-70}"
mkdir -p "$out"
export WHATSHEAVEN_PROFILE=1

run_scenario() {
    name="$1"; mode="$2"; extra="$3"
    log="$out/$name.frames"
    : > "$log"
    WHATSHEAVEN_SCENARIO="$name" WHATSHEAVEN_FRAME_LOG="$log" \
        WHATSHEAVEN_PROFILE_LOG="$out/$name.startup" \
        "$bin" $extra --demo &
    pid=$!
    sleep 8
    if [ "$mode" != "idle" ] && command -v xdotool >/dev/null 2>&1; then
        # First chat row in the default 1440x900 demo window.
        DISPLAY="${DISPLAY:-:99}" xdotool mousemove 400 220 click 1 || true
        sleep 3
        case "$mode" in
            scroll|sync_scroll)
                end=$(( $(date +%s) + 10 ))
                while [ "$(date +%s)" -lt "$end" ]; do
                    DISPLAY="${DISPLAY:-:99}" xdotool click 5 click 5 click 5 || true
                    sleep 0.3
                done
                ;;
            typing)
                DISPLAY="${DISPLAY:-:99}" xdotool mousemove 900 830 click 1 || true
                DISPLAY="${DISPLAY:-:99}" xdotool type --delay 12 \
                    "this is a long synthetic message typed by the frame capture driver to measure composer frame times under sustained input" || true
                ;;
        esac
    fi
    # Remaining time lets the idle tail accumulate (idle scenario
    # runs the full window: 60 s of it after startup settles).
    sleep "$secs"
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    echo "scenario $name done: $(wc -l < "$log") frames"
}

if [ ! -S /tmp/.X11-unix/X99 ]; then
    Xvfb :99 -screen 0 1440x900x24 &
    sleep 2
fi
export DISPLAY=:99

run_scenario idle idle ""
if command -v xdotool >/dev/null 2>&1; then
    run_scenario open_chat open ""
    run_scenario scroll scroll ""
    run_scenario typing typing ""
    run_scenario sync_scroll scroll "--fake-backend"
else
    echo "xdotool absent: open_chat/scroll/typing/sync_scroll not automated"
fi
python3 "$(dirname "$0")/summarize_frames.py" "$out"/*.frames || true
