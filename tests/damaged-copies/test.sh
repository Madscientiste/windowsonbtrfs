#!/usr/bin/env bash
# Damaged copies test: btrfs keeps two copies of its index, and spare superblocks (the block that the rest is found
# from). This damages the first copy of every index block, and then the first superblock.
# The boot loader and the driver must use the other copies: Windows starts, and every file is right.
# Before that, the second superblock is a newer one of another btrfs, which nobody may use.
# Usage: tests/damaged-copies/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-damaged-copies}"
mkdir -p "$RUN"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1
grep -aq '^MADE' "$RUN/vm/serial.log" || die "Windows did not make the files"

round=1
for what in leftover index superblock; do
    round=$((round + 1))
    WRITE=1 "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" python3 -I "$HERE/damage.py" {} "$what"
    echo "$round" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/check.txt
    : >"$RUN/vm/serial.log"
    NEW_JOB=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    for ((t = 0; t < ${LIMIT:-600}; t++)); do
        kill -0 "$pid" 2>/dev/null || break
        sleep 1
    done
    if kill -0 "$pid" 2>/dev/null; then
        "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png" || true
        python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
        die "FAIL: $what damaged: Windows did not finish, see $RUN/stuck.png"
    fi
    wait "$pid" || die "FAIL: $what damaged: Windows stopped, see $RUN/vm.log"
    grep -a '^FILES' "$RUN/vm/serial.log" || die "FAIL: $what damaged: the check did not run"
    grep -aq '^FILES 0 wrong before, 0 wrong after' "$RUN/vm/serial.log" || die "FAIL: $what damaged: a file changed"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$what.txt" 2>&1 ||
        die "FAIL: $what damaged: btrfs check, see $RUN/check-$what.txt"
done
echo "PASS: Windows used the other copies, and not the one of another btrfs"
