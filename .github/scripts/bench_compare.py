#!/usr/bin/env python3
"""Compares two builds of the reactive core's benchmarks.

    bench_compare.py ROUNDS OLD NEW

Runs the two programs in turns, so a machine that gets slower meanwhile slows
both, and prints a table of medians in Markdown. Never fails because of a
time: shared machines are too noisy for that.
"""

import collections
import re
import statistics
import subprocess
import sys

UNITS = {"ns": 1e-3, "µs": 1, "us": 1, "ms": 1e3, "s": 1e6}
ARGS = "--bench --noplot --discard-baseline --sample-size 20 --warm-up-time 0.2 --measurement-time 0.6"
SLOWER = 15  # percent


def measure(program):
    run = subprocess.run([program, *ARGS.split()], check=True, capture_output=True, text=True)
    name = None
    for line in run.stdout.splitlines():
        found = re.match(r"(.*?)\s*time:\s+\[\S+ \S+ (\S+) (\S+) \S+ \S+\]", line)
        if found:
            # A long name is on the line before.
            yield found[1] or name, float(found[2]) * UNITS[found[3]]
        name = line.strip()


def main():
    rounds, old, new = int(sys.argv[1]), sys.argv[2], sys.argv[3]
    times = {old: collections.defaultdict(list), new: collections.defaultdict(list)}
    for turn in range(rounds):
        for program in (old, new) if turn % 2 == 0 else (new, old):
            for name, time in measure(program):
                times[program][name].append(time)
    if not times[new]:
        sys.exit("no benchmark was measured")
    print("| Benchmark | Last release | Now | |\n|---|--:|--:|--:|")
    for name, now in times[new].items():
        now = statistics.median(now)
        if name not in times[old]:
            print(f"| {name} | | {now:.1f} µs | new |")
            continue
        before = statistics.median(times[old][name])
        change = 100 * (now / before - 1)
        mark = " ⚠️ slower" if change > SLOWER else ""
        print(f"| {name} | {before:.1f} µs | {now:.1f} µs | {change:+.0f}%{mark} |")


main()
