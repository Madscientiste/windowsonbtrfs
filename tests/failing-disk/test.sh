#!/usr/bin/env bash
# Failing disk test: an NVMe disk refuses every write for a while, as after a loose contact or a reset.
# 1. The disk comes back after 15 seconds. Programs wait, no save fails, and C: stays writable.
# 2. The disk stays away. A program must get an error for its save, and nothing that was called safe may be lost.
# 3. One sector stays bad, and every other write works. A program must still get an error, instead of waiting for ever.
# 4. The disk refuses a flush, and says yes to the next one. It may have dropped data, so the program must get an error.
# After each error, Windows must also say no when a program asks again if its file is safe.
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
    for ((t = 0; t < 1500; t++)); do
        sleep 0.2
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

# refused ROUND WHAT: refuses something until a program gets an error, then cuts the power.
refused() {
    start "$1"
    qmp "${@:2}"
    for ((t = 0; t < 120; t++)); do
        sleep 1
        ! grep -aq '^FAILED\|^END' "$serial" || break
    done
    sleep 5
    qmp quit
    wait "$pid" || true
    grep -aq '^FAILED' "$serial" || die "FAIL: round $1: Windows never told the program that its save failed"
    if ! grep -aq '^ASKED no' "$serial" || grep -aq '^ASKED yes' "$serial"; then
        die "FAIL: round $1: a save failed, and Windows then called a file safe"
    fi
    check "$1"
}

refused 2 fail-writes on
partition="$(sed -n 's/^.*STARTS AT \([0-9]*\).*$/\1/p' "$RUN/linux-2.log")"
refused 3 fail-writes on "$((partition + 64 * 2048))" # btrfs keeps its spare superblock at 64 MB
refused 4 fail-flushes 1
echo "PASS: a short failure costs nothing, and safe files survive a long one, a bad sector and a refused flush."
