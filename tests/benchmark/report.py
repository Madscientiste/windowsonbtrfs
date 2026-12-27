#!/usr/bin/env python3
"""Turn the results of a benchmark run into a Markdown table. Usage: report.py RUN VM VM..."""
import pathlib
import statistics
import sys

run, vms = pathlib.Path(sys.argv[1]), sys.argv[2:]
results = {vm: {} for vm in vms}
for vm in vms:
    # The digit alone keeps "win11-1" apart from "win11-btrfs-1".
    for file in sorted(run.glob(f"{vm}-[0-9]/out/results.tsv")):
        for line in file.read_text().splitlines():
            name, value = line.split("\t")
            results[vm].setdefault(name, []).append(float(value))

print("| Test | " + " | ".join(vms) + " |\n" + "| --- " * (len(vms) + 1) + "|")
for name in results[vms[0]]:
    first = statistics.median(results[vms[0]][name])
    cells = []
    for vm in vms:
        values = results[vm].get(name)
        if not values:
            cells.append("no result")
            continue
        mid = statistics.median(values)
        cell = f"{mid:g} ({min(values):g} to {max(values):g})"
        if vm != vms[0]:
            better = mid < first if "(s)" in name else mid > first
            ratio = max(mid, first) / max(min(mid, first), 1e-9)
            cell += ", about the same" if ratio < 1.15 else f", {ratio:.1f} times {'faster' if better else 'slower'}"
        cells.append(cell)
    print(f"| {name} | " + " | ".join(cells) + " |")
