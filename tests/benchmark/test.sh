#!/usr/bin/env bash
# Light benchmarks of the same Windows in several VMs, by turns, with nothing else running.
# Usage: tests/benchmark/test.sh ROUNDS VM VM...   (the others are compared with the first)
# Result: .lab/runs/<time>-benchmark/report.md, with the median of the rounds
#
# What a VM writes stays in memory (3 GB or so), so other work on the host's disk doesn't
# count. The numbers compare drivers. They are not the speed of a real disk.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
ROUNDS="${1:?usage: test.sh ROUNDS VM VM...}"
shift
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-benchmark}"
export HYPERV="${HYPERV:-0}" # Quibble can hang with them, and every VM must match

ZIP="$LAB/cache/diskspd/diskspd-2.3.zip"
fetch https://github.com/microsoft/diskspd/releases/download/v2.3/DiskSpd.ZIP \
    18609981e8b04b4f645f1fd182ad0541615fe71722de36a9a933c54f747218a3 "$ZIP"
[ -d "$LAB/cache/diskspd/x" ] || python3 -I -m zipfile -e "$ZIP" "$LAB/cache/diskspd/x"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$LAB/cache/diskspd/x/amd64/diskspd.exe" "$RUN/job/"
touch "$RUN/job/no-report"

MEM_DIR="$(mktemp -d -p /dev/shm lab-bench.XXXX)"
trap 'rm -rf "$MEM_DIR"' EXIT

for ((i = 1; i <= ROUNDS; i++)); do
    for vm in "$@"; do
        dir="$RUN/$vm-$i"
        start="$(date +%s%N)"
        DISK_DIR="$MEM_DIR" RUN_DIR="$dir" "$ROOT/tools/lab/vm.sh" run "$vm" "$RUN/job" >"$dir.log" 2>&1 &
        pid=$!
        until grep -aqs '^DESKTOP' "$dir/serial.log"; do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
        ms=$((($(date +%s%N) - start) / 1000000))
        if wait "$pid" && tr -d '\0' <"$dir/out/status.txt" | grep -q exit-ok; then
            printf 'power on to desktop (s)\t%d.%03d\n' $((ms / 1000)) $((ms % 1000)) >>"$dir/out/results.tsv"
            echo "round $i on $vm: done"
        else
            echo "round $i on $vm: FAILED, see $dir.log and $dir/out/error.txt"
        fi
        : >"$MEM_DIR/disk.qcow2" # the next VM starts from a new one
    done
done
python3 -I "$HERE/report.py" "$RUN" "$@" | tee "$RUN/report.md"
