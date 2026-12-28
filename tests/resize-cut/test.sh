#!/usr/bin/env bash
# Power cut during a shrink of C:. The power goes while the driver moves data. Then Windows starts
# again: its files must be whole, and the partition must not be smaller than the file system. The same
# shrink then runs to its end. Linux checks the whole btrfs after the cut, and at the end.
# Usage: tests/resize-cut/test.sh VM [GIB]     (GIB: the new size of C:, 25 by default)
# On the lab VMs, 25 GiB is below the last data, so the driver has to move about 1.4 GB.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../lab/env.sh"
. "$HERE/../resize/lib.sh"
VM="${1:?usage: test.sh VM [GIB]}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-resize-cut}"
start_run "${2:-25}"
echo x >"$RUN/job/cut.txt"
serial="$RUN/vm/serial.log"
fail() { echo "FAIL: $*"; exit 1; }
line() { tr -d '\r' <"$serial" | sed -n "s/^$1 //p" | tail -1; }

RUN_DIR="$RUN/vm" "$ROOT/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
pid=$!
# The cut comes at a random time, up to 2 seconds after the driver starts to move data.
delay="$(printf '0.%03d' $((RANDOM % 1000)))"
[ $((RANDOM % 2)) = 0 ] || delay="1${delay#0}"
for ((t = 0; t < 9000; t++)); do
    sleep 0.2
    kill -0 "$pid" 2>/dev/null || fail "Windows stopped before the cut; see $RUN/vm.log"
    ! grep -aq '^RESIZE .*The driver moves the data' "$serial" 2>/dev/null || break
    ! grep -aq '^RESIZE-EXIT' "$serial" 2>/dev/null || fail "the shrink ended without moving data: give a smaller size"
done
[ "$t" -lt 9000 ] || { "$ROOT/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png"; fail "the shrink did not start in 30 minutes"; }
sleep "$delay"
python3 -I "$ROOT/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
wait "$pid" || true
tr -d '\r' <"$serial" >"$RUN/serial-1.log"
echo "cut $delay s after the driver started to move data, $(grep -c '"progress"' "$RUN/serial-1.log") progress reports"
! grep -q '^RESIZE .*"event":"\(done\|error\)"' "$RUN/serial-1.log" || fail "the shrink ended before the cut"
check_disk "$RUN/vm/disk.qcow2" || exit 1
target="$(line TARGET)"
[ -n "$target" ] || fail "the job said no target size"

echo "$target" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/target.txt
"$ROOT/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || fail "the second start failed; see $RUN/vm.log"
tr -d '\r' <"$serial" >"$RUN/serial-2.log"
grep -E '^(FILES-BAD|AFTER|AGAIN|END)' "$RUN/serial-2.log"
[ "$(line FILES-BAD)" = 0 ] || fail "files were damaged"
read -r fs part <<<"$(line AFTER)"
[ "$fs" -le "$part" ] || fail "after the cut, the file system is $fs bytes, but its partition $part"
[ "$(line AGAIN-EXIT)" = 0 ] || fail "the shrink after the cut failed"
[ "$(line END)" = "$target $target" ] || fail "after the second shrink, the sizes are $(line END), not $target"
check_disk "$RUN/vm/disk.qcow2" || exit 1
# Only the size of C:, the one partition of the type "basic data", may change.
size_of_c() { awk '$3 == "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7" { $2 = "-" } 1'; }
diff <(partitions "$LAB/vms/$VM/disk.qcow2" | size_of_c) <(partitions "$RUN/vm/disk.qcow2" | size_of_c) ||
    fail "a partition moved"
echo "PASS: the power was cut during a shrink, and the disk stayed whole"
