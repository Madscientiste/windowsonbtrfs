#!/usr/bin/env bash
# Recovery test: takes snapshots, breaks Windows on purpose, then picks a snapshot in the menu and keeps it.
# Passes when the broken Windows does not start, the snapshot does and becomes the normal Windows, the
# snapshot itself never changes, and the disk is clean after.
# Usage: tests/snapshot/test.sh VM      (a VM from tools/lab/update-driver.sh)
# Needs tools/lab/btrfs-progs/build.sh once. Screenshots of the menu go in the run's folder.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-snapshot}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
"$ROOT/apps/recovery/build.sh" "$RUN/job/snapshot.exe"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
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
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    python3 "$HERE/keys.py" "$RUN/vm" "$RUN/$name" "$@"
}

start broken ret
for _ in $(seq 90); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
done
if kill -0 "$pid" 2>/dev/null; then
    "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/broken-after.png"
    python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    echo "the broken Windows did not start (screen: $RUN/broken-after.png)"
fi
wait "$pid" || true
! grep -aq '^state:' "$RUN/vm/out/results.txt" || die "the broken Windows started: the test breaks too little"

# results NAME: what the last start added to the results.
results() {
    tr -d '\r' <"$RUN/vm/out/results.txt" | tail -n +$((seen + 1)) | tee "$RUN/$1.txt"
    seen=$((seen + $(wc -l <"$RUN/$1.txt")))
    grep -aq '^LOADER-START microsoft' "$RUN/vm/serial.log" || die "FAIL: Microsoft's loader did not start this Windows"
    ! grep -aq '^LOADER-START own' "$RUN/vm/serial.log" || die "FAIL: Microsoft's loader gave up, and ours took over"
}

# The place and age of the snapshot's tree. btrfs never writes over a tree, so the same place means no change.
fingerprint() {
    local id
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" "$BTRFS" inspect-internal dump-tree -t root {} >"$RUN/roots.txt"
    id="$(awk '/^\titem/ { id = substr($4, 2) } /root backref/ && / 18\.30 Daily$/ && !/Copy of/ { print id }' "$RUN/roots.txt")"
    grep -A1 "key ($id ROOT_ITEM" "$RUN/roots.txt" | grep -o 'generation.*bytenr [0-9]*' ||
        die "the snapshot is not on the disk; see $RUN/roots.txt"
}
BTRFS="$LAB/tools/btrfs-progs-lab/btrfs"
seen=$(wc -l <"$RUN/first.txt")
before="$(fingerprint)"

# "Snapshots" is the last line, so one step up from the first. It opens on the newest one. From there, "Daily" is third from the end.
start snapshot up ret up up up ret
wait "$pid" || die "the snapshot did not finish; see $RUN/vm.log"
results second
grep -qx 'state: before' "$RUN/second.txt" || die "FAIL: this is not the snapshot"
grep -q '^root: ' "$RUN/second.txt" && ! grep -q '^root:.*ReadOnly' "$RUN/second.txt" || die "FAIL: C: still says that it is read-only, as the snapshot is"
grep -qx 'write: changed in the copy' "$RUN/second.txt" || die "FAIL: the copy can't be written"
grep -qx 'keep: kept' "$RUN/second.txt" || die "FAIL: the copy can't become the normal Windows"

start kept ret
wait "$pid" || die "the kept Windows did not finish; see $RUN/vm.log"
results third
grep -qx 'state: changed in the copy' "$RUN/third.txt" || die "FAIL: the kept Windows is not the one that starts"

start again up ret up up up ret
wait "$pid" || die "the snapshot did not finish the second time; see $RUN/vm.log"
results fourth
grep -qx 'state: before' "$RUN/fourth.txt" || die "FAIL: the snapshot changed when it was started"
[ "$(fingerprint)" = "$before" ] || die "FAIL: something wrote in the snapshot"

"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: a snapshot replaced the broken Windows, never changed itself, and the disk is clean"
