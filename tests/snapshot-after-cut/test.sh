#!/usr/bin/env bash
# Cuts the power while Windows writes safely, so its last writes are only in the driver's log. Then starts a
# snapshot from the menu. The driver copies the snapshot, and must not write that copy over the log.
# Passes when the snapshot starts, the other Windows has every safe write, and the disk is clean.
# It can't prove the order inside the driver: a driver that copies before it reads the log only fails when the
# copy happens to land on the log. Three runs with such a driver passed.
# Usage: tests/snapshot-after-cut/test.sh VM      (a VM from tools/lab/update-driver.sh)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-snapshot-after-cut}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
"$ROOT/apps/recovery/build.sh" "$RUN/job/snapshot.exe"
serial="$RUN/vm/serial.log"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
pid=$!
until grep -aq '^ACK' "$serial" 2>/dev/null; do
    kill -0 "$pid" 2>/dev/null || die "Windows stopped by itself; see $RUN/vm.log"
    sleep 0.2
done
sleep "$((RANDOM % 8 + 2)).$((RANDOM % 10))"
python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
wait "$pid" || true
mv "$serial" "$RUN/serial-cut.log"
# The cut can fall in the middle of a line, so the last one doesn't count.
tr -d '\r' <"$RUN/serial-cut.log" | sed '$d' |
    awk '$1 == "ACK" { last[$2] = $3 } END { for (f in last) print f, last[f] }' >"$RUN/safe.txt"
echo "$(awk '$2 > n { n = $2 } END { print n + 0 }' "$RUN/safe.txt") safe writes before the cut"
root="$("$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" btrfs inspect-internal dump-super {} | awk '$1 == "log_root" { print $2 }')"
[ "${root:-0}" != 0 ] || die "the cut left no log on the disk, so this run proves nothing: start it again"

"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
pid=$!
# "Snapshots" is one step up from the first line, and opens on the newest one.
python3 "$HERE/../snapshot/keys.py" "$RUN/vm" "$RUN/snapshot" up ret ret
wait "$pid" || die "FAIL: the snapshot did not start; see $RUN/vm.log"
tr -d '\r' <"$serial" | grep -aqx 'STATE before' || die "FAIL: this is not the snapshot; see $serial"

"$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$HERE/linux.sh" >"$RUN/linux.log" 2>&1 || die "FAIL: Linux, see $RUN/linux.log"
tr -d '\r' <"$RUN/linux.log" >"$RUN/found.txt"
grep -aqx 'STATE after' "$RUN/found.txt" || die "FAIL: the other Windows is not the one that was cut; see $RUN/linux.log"
awk '$1 == "FILE" { found[$2] = $3 }
    FNR == NR { next }
    { files++; if (!($1 in found) || found[$1] == "broken" || found[$1] + 0 < $2) { print "file " $1 " holds " found[$1] ", and " $2 " was safe"; bad++ } }
    END { exit bad > 0 || files == 0 }' "$RUN/found.txt" "$RUN/safe.txt" || die "FAIL: safe writes are lost"
"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: the snapshot started, and no safe write of the other Windows is lost"
