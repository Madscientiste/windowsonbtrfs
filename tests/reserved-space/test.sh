#!/usr/bin/env bash
# Deletes files that had space reserved beyond their size, some while they are still open, and cuts the power.
# Passes when the disk check finds no space that belongs to a deleted file.
# Usage: tests/reserved-space/test.sh VM
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-reserved-space}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
serial="$RUN/vm/serial.log"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
pid=$!
until grep -aq '^CUT' "$serial" 2>/dev/null; do
    kill -0 "$pid" 2>/dev/null || die "Windows stopped by itself; see $RUN/vm.log and $RUN/vm/out"
    sleep 0.5
done
python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
wait "$pid" || true
check() {
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$1.txt" 2>&1 ||
        die "FAIL: $2: $(grep -c '^ref mismatch' "$RUN/check-$1.txt") pieces of lost space, see $RUN/check-$1.txt"
}
check cut "after the deletes"
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "the second start failed; see $RUN/vm.log"
grep -aq '^DONE' "$serial" || die "the second start did not finish; see $RUN/vm.log"
check after "after the next start"
echo "PASS: deleted files give all their space back"
