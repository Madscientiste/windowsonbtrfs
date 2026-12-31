#!/usr/bin/env bash
# Move-to-subvolume test: Windows moves a folder with files into another btrfs subvolume, and back, with restarts between.
# It also moves files with one more name outside what moves, which Windows must refuse, and moves during transactions.
# Passes when each file, stream and hard link keeps its content, nothing freezes, and the disk is sound.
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
[ "$(grep -c '^PASS' "$RUN/vm/out/results.txt")" = 10 ] || die "FAIL: a file did not keep its content"
"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: move to a subvolume"
