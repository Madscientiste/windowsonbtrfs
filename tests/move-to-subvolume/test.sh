#!/usr/bin/env bash
# Move-to-subvolume test: Windows moves files and folders into another btrfs subvolume, and back, with restarts between.
# The driver must refuse each move as if the subvolume were another disk. Explorer, File.Move and "move" must then copy.
# Passes when all files arrive whole, nothing stays at the old place, and the disk is sound.
# Usage: tests/move-to-subvolume/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-move-to-subvolume}"
mkdir -p "$RUN/job"
cp "$HERE"/job/* "$HERE/../kernel-marks/job/Marks.cs" "$RUN/job/"
code=0
RUN_DIR="$RUN/vm" RUN_TIMEOUT="${RUN_TIMEOUT:-10m}" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || code=$?
cat "$RUN/vm/out/results.txt" || true
[ "$code" = 0 ] || die "FAIL: Windows is frozen, or a step failed; see $RUN/vm.log"
! grep -q "^FAIL" "$RUN/vm/out/results.txt" || die "FAIL: a move did not end as it should"
[ "$(grep -c "^PASS" "$RUN/vm/out/results.txt")" = 30 ] || die "FAIL: the test did not run to its end"
"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: move to a subvolume"
