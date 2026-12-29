#!/usr/bin/env bash
# Makes the disk of a Linux: a btrfs on two partitions, with the files of linux.sh, left by a crash.
# Usage: tests/linux-disks/make-disk.sh DISK.raw LOG   (LOG gets what the Linux printed, and the line PHOTOS HASH)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
disk="${1:?usage: make-disk.sh DISK.raw LOG}"
log="${2:?usage: make-disk.sh DISK.raw LOG}"
TMP="$(mktemp -d -p "$(dirname "$disk")")"
trap 'rm -rf "$TMP"' EXIT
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
"$ROOT/tools/lab/linux-vm.sh" "$TMP/linux.qcow2" "$HERE/linux.sh" "$TMP/tools.raw" >"$log" 2>&1 || true
grep -aq '^READY' "$log" || die "Linux did not make its files, see $log"
qemu-img commit -q "$TMP/linux.qcow2"
rm "$TMP/linux.qcow2"
