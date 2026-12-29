#!/usr/bin/env bash
# Linux disks test: a second disk holds a Linux btrfs that spans two partitions, with Linux's owners and modes, two
# subvolumes, names that Windows refuses, a link to a full path, and a log left by a crash. Windows has Readonly=1, as
# our installer sets it. Windows must show the btrfs as one drive, read its files, refuse every write, and keep private
# files private. The disk must be byte for byte the same afterwards, and Linux must still replay its log.
# Usage: tests/linux-disks/test.sh VM   (a VM made by our installer, or one with Readonly=1 for the driver)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-linux-disks}"
use_btrfs_progs
mkdir -p "$RUN/job"
TMP="$(mktemp -d -p "$RUN")"
trap 'rm -rf "$TMP" "$RUN/vm/disk.qcow2"' EXIT
MIB=$((1 << 20))
disk="$TMP/linux.raw"

echo "[1/5] Making the Linux disk"
truncate -s 1536M "$TMP/p1.raw" "$TMP/p2.raw"
mkfs.btrfs -q -L linuxdata -d single -m raid1 "$TMP/p1.raw" "$TMP/p2.raw"
truncate -s 3100M "$disk"
sfdisk -q "$disk" <<'PARTITIONS'
label: gpt
start=1MiB, size=1536MiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, uuid=8E3D3A1C-1D6B-4C55-9F3A-7E1B5C2D0A01
start=1537MiB, size=1536MiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, uuid=8E3D3A1C-1D6B-4C55-9F3A-7E1B5C2D0A02
PARTITIONS
dd if="$TMP/p1.raw" of="$disk" bs=1M seek=1 conv=notrunc,sparse status=none
dd if="$TMP/p2.raw" of="$disk" bs=1M seek=1537 conv=notrunc,sparse status=none
rm "$TMP/p1.raw" "$TMP/p2.raw"
qemu-img create -q -f qcow2 -F raw -b "$disk" "$TMP/linux.qcow2"
cp "$(command -v btrfs)" "$TMP/tools.raw" # linux.sh reads it from its second disk
"$ROOT/tools/lab/linux-vm.sh" "$TMP/linux.qcow2" "$HERE/linux.sh" "$TMP/tools.raw" >"$RUN/linux.log" 2>&1 || true
grep -aq '^READY' "$RUN/linux.log" || die "Linux did not make its files, see $RUN/linux.log"
qemu-img commit -q "$TMP/linux.qcow2"
rm "$TMP/linux.qcow2"
before="$(sha256sum <"$disk")"

echo "[2/5] Running Windows with the disk"
cp "$HERE"/job/*.ps1 "$RUN/job/"
sed -n 's/^PHOTOS //p' "$RUN/linux.log" >"$RUN/job/photos.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" "$disk" >"$RUN/vm.log" 2>&1 ||
    die "FAIL: the job in Windows, see $RUN/vm.log and $RUN/vm/out"

echo "[3/5] Comparing the disk with what Linux left"
[ "$before" = "$(sha256sum <"$disk")" ] || die "FAIL: Windows changed the Linux disk"

echo "[4/5] Letting Linux replay its log"
qemu-img create -q -f qcow2 -F raw -b "$disk" "$TMP/after.qcow2"
"$ROOT/tools/lab/linux-vm.sh" "$TMP/after.qcow2" "$HERE/after.sh" >"$RUN/after.log" 2>&1 || die "FAIL: Linux could not mount its disk again, see $RUN/after.log"
grep -aq '^LAST from Linux' "$RUN/after.log" || die "FAIL: Linux lost the file in its log, see $RUN/after.log"
grep -aq "^PHOTOS $(cat "$RUN/job/photos.txt")" "$RUN/after.log" || die "FAIL: the big file changed, see $RUN/after.log"

echo "[5/5] Checking what Windows saw"
iconv -f UTF-8 -t UTF-8 "$RUN/vm/out/results.txt" | tr -d '\r' >"$RUN/found.txt"
diff "$HERE/expected.txt" "$RUN/found.txt" || die "FAIL: < is what was expected, > is what Windows saw"
echo "PASS: Windows shows the Linux disk once, reads it, and left it as it was"
