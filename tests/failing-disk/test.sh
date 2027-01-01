#!/usr/bin/env bash
# Failing disk test: an NVMe disk refuses every write for a while, as after a loose contact or a reset.
# 1. The disk comes back after 15 seconds. Programs wait, no save fails, and C: stays writable.
# 2. The disk stays away. A program must get an error for its save, and nothing that was called safe may be lost.
# 3. One sector stays bad, and every other write works. A program must still get an error, instead of waiting for ever.
# 4. The disk refuses a flush, and says yes to the next one. It may have dropped data, so the program must get an error.
# After each error, Windows must also say no when a program asks again if its file is safe.
# Before all that, a second disk fails. Windows must not say that this volume is saved, and must still let go of it.
# Windows itself waits long enough for a SATA disk, so the test uses NVMe, where it gives up at once.
# Usage: tests/failing-disk/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-failing-disk}"
qmp() { python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" "$@"; }
serial="$RUN/vm/serial.log"
mkdir -p "$RUN/job" "$RUN/root"
cp "$HERE"/job/*.ps1 "$RUN/job/"
# Without copy-on-write, new content of this file goes to the place of the old one.
yes 'the old content' | head -c 65536 >"$RUN/root/fixed.bin" || true
truncate -s 1G "$RUN/data.img"
mkfs.btrfs -q -L LABDATA --inode-flags nodatacow:fixed.bin --rootdir "$RUN/root" "$RUN/data.img"
btrfs inspect-internal dump-super "$RUN/data.img" | awk '$1 == "fsid" { print $2 }' >"$RUN/job/uuid.txt"
echo 0 >"$RUN/job/round.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1

# start ROUND [LINE]: starts Windows on NVMe, and waits until it has saved a few files, or until it says LINE.
start() {
    echo "$1" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/round.txt
    : >"$serial"
    NEW_JOB=1 DISK_BUS=nvme FAILABLE=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    for ((t = 0; t < 1500; t++)); do
        sleep 0.2
        ! grep -aq "${2:-^SAFE 5}" "$serial" || return 0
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

# The second disk. QEMU refuses the writes to one sector of fixed.bin from the start, and all of them after REFUSE.
place="$(grep -abo -m 1 'the old content' "$RUN/data.img" | head -1 | cut -d: -f1 || true)"
error=inject-error.0
refuse="event=none,$error.iotype=write,$error.errno=5,$error.once=off"
QEMU_ARGS="-blockdev driver=file,node-name=data,filename=$RUN/data.img
    -blockdev driver=blkdebug,node-name=bad-sector,image=data,$error.$refuse,$error.sector=$((place / 512))
    -blockdev driver=blkdebug,node-name=bad-disk,image=data,$error.$refuse
    -blockdev driver=raw,node-name=second,file=bad-sector -device nvme,serial=data,drive=second" start data '^REFUSE'
qmp cmd blockdev-reopen '{"options": [{"driver": "raw", "node-name": "second", "file": "bad-disk"}]}' >/dev/null
for ((t = 0; t < 300; t++)); do
    ! grep -aq '^END' "$serial" || break
    sleep 1
done
qmp quit
wait "$pid" || true
cp "$serial" "$RUN/serial-data.log"
grep -a '^[A-Z-]* \(yes\|no\)\|^MOUNTED' "$serial" || true
# 19 is the error "the media is write protected".
for answer in 'FLUSH no' 'LOCK no, error 19' 'DISMOUNT yes' 'READONLY-LOCK yes'; do
    grep -aq "^$answer" "$serial" || wrong="${wrong:-}; $answer"
done
[ -z "${wrong:-}" ] || die "FAIL: the second disk failed, and Windows did not answer: ${wrong#; }"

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
