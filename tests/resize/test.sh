#!/usr/bin/env bash
# Resize test: shrinks C: while two programs write files, restarts, grows C: back, restarts again.
# Linux then checks the whole btrfs, and that the partition table is as it was.
# Usage: tests/resize/test.sh VM [GIB]     (GIB: the new size of C:, 25 by default)
# On the lab VMs, 25 GiB is below the last data, so the driver has to move about 1.4 GB.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../lab/env.sh"
. "$HERE/lib.sh"
VM="${1:?usage: test.sh VM [GIB]}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-resize}"
start_run "${2:-25}"

failed=0
RUN_DIR="$RUN/vm" "$ROOT/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || failed=1
tr -d '\0\r' <"$RUN/vm/out/results.txt" 2>/dev/null | tee "$RUN/results.txt" || true
grep -q '^DONE' "$RUN/results.txt" && ! grep -q '^FAIL' "$RUN/results.txt" || { echo "FAIL: see $RUN/vm.log"; failed=1; }

check_disk "$RUN/vm/disk.qcow2" || failed=1
[ "$(partitions "$LAB/vms/$VM/disk.qcow2")" = "$(partitions "$RUN/vm/disk.qcow2")" ] ||
    { echo "FAIL: the partition table changed"; failed=1; }
[ "$failed" = 0 ] || exit 1
echo "PASS: C: shrank to ${2:-25} GiB and grew back, and the disk is clean"
