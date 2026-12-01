#!/usr/bin/env python3
"""Summarize H2 frame logs: lines of "<scenario> <duration_us>".
Prints per-scenario count, p50, p95, p99 and max in milliseconds."""
import sys
from collections import defaultdict


def pct(sorted_vals, q):
    if not sorted_vals:
        return 0.0
    idx = min(len(sorted_vals) - 1, int(round(q * (len(sorted_vals) - 1))))
    return sorted_vals[idx]


def main(paths):
    data = defaultdict(list)
    for path in paths:
        with open(path) as fh:
            for line in fh:
                parts = line.split()
                if len(parts) == 2:
                    try:
                        data[parts[0]].append(int(parts[1]))
                    except ValueError:
                        pass
    for scenario in sorted(data):
        vals = sorted(data[scenario])
        print(
            f"{scenario}: frames={len(vals)} "
            f"p50={pct(vals, 0.50) / 1000:.3f}ms "
            f"p95={pct(vals, 0.95) / 1000:.3f}ms "
            f"p99={pct(vals, 0.99) / 1000:.3f}ms "
            f"max={vals[-1] / 1000:.3f}ms"
        )


if __name__ == "__main__":
    main(sys.argv[1:])
