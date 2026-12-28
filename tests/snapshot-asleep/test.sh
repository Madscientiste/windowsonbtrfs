#!/usr/bin/env bash
# A snapshot hibernates, the normal Windows then writes on the same disk, and the snapshot is picked again.
# It has to start fresh. If its old session came back, it would write with an old idea of the disk.
# Usage: tests/snapshot-asleep/test.sh VM
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-snapshot-asleep}"
export MEM="${MEM:-4G}" RUN_TIMEOUT="${RUN_TIMEOUT:-15m}" ASLEEP=1
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
"$ROOT/apps/recovery/build.sh" "$RUN/job/snapshot.exe"

# start NAME KEY...: starts the VM, presses the keys in the menu, waits until it is off, and checks the disk.
start() {
    local name="$1" pid
    shift
    mv -f "$RUN/vm/qmp.sock" "$RUN/vm/old.sock" 2>/dev/null || true # or keys.py would try the last start's socket
    mdel -i "$RUN/vm/job.img@@1M" ::/job/done 2>/dev/null || true
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    python3 "$HERE/../snapshot/keys.py" "$RUN/vm" "$RUN/$name" "$@"
    wait "$pid" || die "FAIL: $name did not finish, see $RUN/vm.log"
    tr -d '\0\r' <"$RUN/vm/serial.log" >"$RUN/$name-serial.txt"
    mtype -i "$RUN/vm/job.img@@1M" ::/out/results.txt | tr -d '\r' >"$RUN/results.txt"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/$name-check.txt" 2>&1 ||
        die "FAIL: btrfs check after $name, see $RUN/$name-check.txt"
}
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1

# "Snapshots" is one step up from the first line, and opens on the newest: first the snapshot, later its copy.
start asleep up ret ret
grep -qx 'start 2 in: snapshot' "$RUN/results.txt" || die "FAIL: the snapshot did not start, see $RUN"
! grep -q 'WOKE UP' "$RUN/results.txt" || die "the snapshot did not hibernate, so this test proves nothing"
start normal ret
grep -qx 'start 3 in: normal' "$RUN/results.txt" || die "FAIL: the normal Windows did not start, see $RUN"
start again up ret ret
cat "$RUN/results.txt"
! grep -q 'WOKE UP' "$RUN/results.txt" || die "FAIL: the old session came back on a disk that changed"
grep -qx 'start 4 in: snapshot, fresh: True' "$RUN/results.txt" ||
    die "FAIL: this is not the snapshot that hibernated, or it did not start; see $RUN/again-*.png"
grep -q '^LOADER-START own' "$RUN/again-serial.txt" || die "FAIL: our loader did not see the old session"
echo "PASS: the snapshot started fresh, and the disk is clean"
