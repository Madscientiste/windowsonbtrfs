#!/usr/bin/env bash
# Tests snapshot.exe: take, list, the daily run and its task, delete, and keep. Windows starts three times: the normal
# one, a daily snapshot from the boot menu, and then the Windows that was kept.
# Passes when each step does what it says, nothing else is deleted, and the disk is clean after.
# Usage: tests/snapshot-manager/test.sh VM      (a VM from tools/lab/update-driver.sh)
# Needs tools/lab/btrfs-progs/build.sh once.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-snapshot-manager}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$HERE/../snapshot-attack/job/tool.ps1" "$RUN/job/"
"$ROOT/apps/recovery/build.sh" "$RUN/job/snapshot.exe"

# check NAME: stops if the last start did not reach its end, or a step failed.
check() {
    tr -d '\r' <"$RUN/vm/out/results.txt" | tail -n +$((seen + 1)) | tee "$RUN/$1.txt"
    seen=$((seen + $(wc -l <"$RUN/$1.txt")))
    grep -qx "$1 done" "$RUN/$1.txt" || die "FAIL: the $1 start did not finish, see $RUN/vm.log"
    ! grep -q '^FAIL' "$RUN/$1.txt" || die "FAIL: see above"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/$1-check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/$1-check.txt"
}

# start NAME [KEY]...: starts the VM again, and presses the keys in the boot menu.
start() {
    rm -f "$RUN/vm/qmp.sock"
    mdel -i "$RUN/vm/job.img@@1M" ::/job/done 2>/dev/null || true
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    python3 "$HERE/../snapshot/keys.py" "$RUN/vm" "$RUN/$1" "${@:2}"
    wait $! || die "Windows did not finish; see $RUN/vm.log"
}

seen=0
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
check first
# "Snapshots" is the last line of the menu, and its page opens on the newest one: the daily one that the task took.
start second up ret ret
check second
start third ret
check third
echo "PASS: snapshots are taken, listed, deleted and kept, and the disk is clean after each start"
