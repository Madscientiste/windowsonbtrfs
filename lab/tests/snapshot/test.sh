#!/usr/bin/env bash
# Recovery test: takes snapshots, breaks Windows on purpose, then picks a snapshot in the menu.
# Passes when the broken Windows does not start, the snapshot does, and the disk is clean after.
# Usage: lab/tests/snapshot/test.sh VM      (a VM from lab/patch-driver.sh)
# Needs lab/build-btrfs-progs.sh once. Screenshots of the menu go in the run's folder.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-snapshot}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
"$ROOT/lab/snapshot/build.sh" "$RUN/job/snapshot.exe"

RUN_DIR="$RUN/vm" "$ROOT/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/first.txt"
cat "$RUN/first.txt"
grep -q '^broken' "$RUN/first.txt" || die "Windows was not broken; see $RUN/vm.log"

# start NAME [KEY]...: starts the VM, waits for the menu, presses the keys.
start() {
    local name="$1"
    shift
    rm -f "$RUN/vm/qmp.sock"
    # The first run left this marker, which tells the runner that the job is over.
    mdel -i "$RUN/vm/job.img@@1M" ::/job/done 2>/dev/null || true
    "$ROOT/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    python3 "$HERE/keys.py" "$RUN/vm" "$RUN/$name" "$@"
}

start broken ret
for _ in $(seq 90); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
done
if kill -0 "$pid" 2>/dev/null; then
    "$ROOT/lab/vm.sh" shot "$RUN/vm" "$RUN/broken-after.png"
    python3 -I "$ROOT/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    echo "the broken Windows did not start (screen: $RUN/broken-after.png)"
fi
wait "$pid" || true
! grep -aq '^state:' "$RUN/vm/out/results.txt" || die "the broken Windows started: the test breaks too little"

start snapshot down ret
wait "$pid" || die "the snapshot did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" | tail -n +$(($(wc -l <"$RUN/first.txt") + 1)) | tee "$RUN/second.txt"
grep -qx 'state: before' "$RUN/second.txt" || die "FAIL: this is not the snapshot"
grep -qx 'write: written in the snapshot' "$RUN/second.txt" || die "FAIL: the snapshot can't be written"
"$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: Windows is back from a snapshot, and the disk is clean"
