#!/usr/bin/env bash
# Failing disk test: an NVMe disk refuses every write for a while, as after a loose contact or a reset.
# 1. The disk comes back after 15 seconds. Programs wait, no save fails, and C: stays writable.
# 2. The disk stays away. A program must get an error for its save, and nothing that was called safe may be lost.
# 3. One sector stays bad, and every other write works. A program must still get an error, instead of waiting for ever.
# Windows itself waits long enough for a SATA disk, so the test uses NVMe, where it gives up at once.
# Usage: tests/failing-disk/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-failing-disk}"
qmp() { python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" "$@"; }
serial="$RUN/vm/serial.log"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
echo 0 >"$RUN/job/round.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1

# start ROUND: starts Windows on NVMe, and waits until it has saved a few files.
start() {
    # Windows skips the job when this file exists. After a power cut it does not.
    ! mdir -i "$RUN/vm/job.img@@1M" ::/job/done >/dev/null 2>&1 || mdel -i "$RUN/vm/job.img@@1M" ::/job/done
    echo "$1" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/round.txt
    : >"$serial"
    DISK_BUS=nvme FAILABLE=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    for ((t = 0; t < 600; t++)); do
        sleep 0.5
        ! grep -aq '^SAFE 5' "$serial" || return 0
        kill -0 "$pid" 2>/dev/null || die "round $1: Windows stopped by itself, see $RUN/vm.log"
    done
    qmp screenshot "$RUN/stuck.png"
    qmp quit
    die "round $1: the job never started, see $RUN/stuck.png"
}
# check ROUND: what Linux finds after it.
check() {
    cp "$serial" "$RUN/serial-$1.log"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$1.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check-$1.txt"
    "$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$HERE/linux.sh" >"$RUN/linux-$1.log" 2>&1
    python3 -I "$HERE/verify.py" "$RUN/serial-$1.log" "$RUN/linux-$1.log" "$1"
}

start 1
qmp fail-writes on
sleep 15
qmp fail-writes off
wait "$pid" || true
grep -aq '^END failed=0' "$serial" ||
    die "FAIL: saves failed while the disk was away for 15 seconds: $(grep -a '^FAILED\|^END' "$serial" | tr -d '\r')"
check 1

# refused ROUND [SECTOR]: refuses writes until a program gets an error, then cuts the power.
refused() {
    start "$1"
    qmp fail-writes on "${@:2}"
    for ((t = 0; t < 120; t++)); do
        sleep 1
        ! grep -aq '^FAILED' "$serial" || break
    done
    sleep 5
    qmp quit
    wait "$pid" || true
    grep -aq '^FAILED' "$serial" || die "FAIL: round $1: Windows never told the program that its save failed"
    check "$1"
}

refused 2
partition="$(sed -n 's/^.*STARTS AT \([0-9]*\).*$/\1/p' "$RUN/linux-2.log")"
refused 3 "$((partition + 64 * 2048))" # btrfs keeps its spare superblock at 64 MB
echo "PASS: a short failure costs nothing, and safe files survive a long one and a bad sector."
