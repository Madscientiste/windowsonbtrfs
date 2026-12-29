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
mkdir -p "$RUN/job"
TMP="$(mktemp -d -p "$RUN")"
trap 'rm -rf "$TMP" "$RUN/vm/disk.qcow2"' EXIT
disk="$TMP/linux.raw"

echo "[1/5] Making the Linux disk"
"$HERE/make-disk.sh" "$disk" "$RUN/linux.log"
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
