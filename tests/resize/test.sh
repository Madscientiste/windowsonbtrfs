#!/usr/bin/env bash
# Resize test: shrinks C: while two programs write files, restarts, then grows C: into all the free
# space and fills it with files before the next restart. Linux then checks the whole btrfs, and that
# no other partition changed.
# Usage: tests/resize/test.sh VM [GIB]     (GIB: the new size of C:, 25 by default)
# On win11-btrfs, the last data lies past 25 GiB, so the driver has to move some.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/lib.sh"
VM="${1:?usage: test.sh VM [GIB]}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-resize}"
start_run "${2:-25}"

failed=0
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || failed=1
tr -d '\0\r' <"$RUN/vm/out/results.txt" 2>/dev/null | tee "$RUN/results.txt" || true
grep -q '^DONE' "$RUN/results.txt" && ! grep -q '^FAIL' "$RUN/results.txt" || { echo "FAIL: see $RUN/vm.log"; failed=1; }

check_disk "$RUN/vm/disk.qcow2" || failed=1
same_table "$LAB/vms/$VM/disk.qcow2" "$RUN/vm/disk.qcow2" || { echo "FAIL: another partition changed"; failed=1; }
[ "$failed" = 0 ] || exit 1
echo "PASS: C: shrank to ${2:-25} GiB and grew again, and the disk is clean"
