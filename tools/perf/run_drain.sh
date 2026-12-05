#!/bin/sh
# H1/H5 drain runner: builds the drain bench once (release), then
# runs each size 5 times on disk and 5 times on tmpfs (/dev/shm).
# Usage: run_drain.sh [target_dir]
# H5 variants are NOT this script: they are temporary local edits
# on the measurement box (store pragmas, or profile overrides in
# the root Cargo.toml), re-run through this script, then reverted.
# Nothing in this script adopts an optimization.
set -eu
export CARGO_TARGET_DIR="${1:-$PWD/target-properf}"
cargo test -p store --release --test perf_drain_bench --no-run
BIN=$(find "$CARGO_TARGET_DIR/release" -name 'perf_drain_bench-*' -type f ! -name '*.d' -exec ls -t {} + | head -1)
echo "bench binary: $BIN"
for n in 20000 100000; do
    for variant in disk tmpfs; do
        if [ "$variant" = tmpfs ]; then dir=/dev/shm; else dir=/tmp; fi
        for run in 1 2 3 4 5; do
            PERF_DRAIN_N=$n PERF_DRAIN_DIR=$dir PERF_DRAIN_LABEL=$variant \
                "$BIN" --ignored --nocapture --exact bench_drain 2>/dev/null \
                | grep '^drain\[' || true
        done
    done
done
