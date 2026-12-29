#!/usr/bin/env bash
# Windows hibernates with a Linux disk in the computer. Then Linux starts and changes its own disk, and Windows wakes up.
# Windows only reads that disk, so its session must go on, and it must show what Linux wrote. Before that, an
# administrator tries to write to the bare disk, and removes the driver's general read-only rule: nothing may be written.
# Usage: tests/linux-disk-asleep/test.sh VM   (a VM on btrfs that can hibernate)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-linux-disk-asleep}"
export MEM="${MEM:-4G}" RUN_TIMEOUT="${RUN_TIMEOUT:-8m}"
mkdir -p "$RUN"
TMP="$(mktemp -d -p "$RUN")"
trap 'rm -rf "$TMP" "$RUN/vm/disk.qcow2"' EXIT
disk="$TMP/linux.raw"

mkdir "$TMP/files"
echo "from Linux" >"$TMP/files/notes.txt"
echo "still here" >"$TMP/files/old-name.txt"
head -c 60000000 /dev/zero >"$TMP/files/big.bin"
truncate -s 1G "$TMP/part.raw"
mkfs.btrfs -q -L linuxdata --rootdir "$TMP/files" "$TMP/part.raw"
truncate -s 1100M "$disk"
echo 'start=1MiB, size=1GiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4' | sfdisk -q --label gpt "$disk"
dd if="$TMP/part.raw" of="$disk" bs=1M seek=1 conv=notrunc,sparse status=none
same() { [ "$1" = "$(sha256sum <"$disk")" ] || die "FAIL: Windows changed the Linux disk $2"; }
before="$(sha256sum <"$disk")"

ASLEEP=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" "$disk" >"$RUN/vm.log" 2>&1 || die "the VM did not stop by itself; see $RUN/vm.log"
log() { mtype -i "$RUN/vm/job.img@@1M" ::/out/log.txt 2>/dev/null | tr -d '\r'; }
[ "$(log | tail -n 1)" = READY ] || die "Windows did not hibernate: $(log | tail -n 1)"
same "$before" "before it slept"

qemu-img create -q -f qcow2 -F raw -b "$disk" "$TMP/linux.qcow2"
"$ROOT/tools/lab/linux-vm.sh" "$TMP/linux.qcow2" "$HERE/linux.sh" >"$RUN/linux.txt" 2>&1 || die "Linux could not change its disk; see $RUN/linux.txt"
qemu-img commit -q "$TMP/linux.qcow2"
before="$(sha256sum <"$disk")"

"$ROOT/tools/lab/vm.sh" again "$RUN/vm" "$disk" >>"$RUN/vm.log" 2>&1 || die "Windows did not finish after waking up; see $RUN/vm.log"
same "$before" "after it woke up"
log >"$RUN/found.txt"
diff "$HERE/expected.txt" "$RUN/found.txt" || die "FAIL: < is what was expected, > is what happened"
echo "PASS: Windows went on after Linux changed its own disk, and shows the changes"
