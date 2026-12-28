#!/usr/bin/env bash
# Power cut during a shrink of C:. Then Windows starts again: its files must be whole, and the partition
# must not be smaller than the file system. The same shrink then runs to its end. Linux checks the
# whole btrfs after the cut, and at the end.
# Usage: tests/resize-cut/test.sh VM [GIB] [WHEN]
#   GIB: the new size of C:, 25 by default. On win11-btrfs, the last data lies past 25 GiB.
#   WHEN: "move" cuts up to 2 seconds after the driver starts to move data (the default).
#         "partition" cuts right after wob-resize says that the partition changes.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/../resize/lib.sh"
VM="${1:?usage: test.sh VM [GIB] [move|partition]}"
WHEN="${3:-move}"
case "$WHEN" in
    move) mark='The driver moves the data' ;;
    partition) mark='The partition becomes' ;;
    *) echo "WHEN is move or partition, not $WHEN"; exit 1 ;;
esac
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-resize-cut}"
start_run "${2:-25}"
echo x >"$RUN/job/cut.txt"
[ "$WHEN" = move ] || echo x >"$RUN/job/pause.txt"
serial="$RUN/vm/serial.log"
fail() { echo "FAIL: $*"; exit 1; }
line() { tr -d '\r' <"$serial" | sed -n "s/^$1 //p" | tail -1; }

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
pid=$!
# The cut comes at a random time, up to 2 seconds after the mark. In "partition", wob-resize waits
# 3 seconds after it wrote the new table, so the cut lands during that write or just after it.
delay="$(printf '0.%03d' $((RANDOM % 1000)))"
[ $((RANDOM % 2)) = 0 ] || delay="1${delay#0}"
for ((t = 0; t < 36000; t++)); do
    sleep 0.05
    kill -0 "$pid" 2>/dev/null || fail "Windows stopped before the cut; see $RUN/vm.log"
    ! grep -aq "^RESIZE .*$mark" "$serial" 2>/dev/null || break
    ! grep -aq '^RESIZE-EXIT' "$serial" 2>/dev/null || fail "the shrink ended without the line \"$mark\": give a smaller size"
done
[ "$t" -lt 36000 ] || { "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png"; fail "the shrink did not get there in 30 minutes"; }
sleep "$delay"
python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
wait "$pid" || true
tr -d '\r' <"$serial" >"$RUN/serial-1.log"
echo "cut $delay s after \"$mark\", $(grep -c '"progress"' "$RUN/serial-1.log") progress reports"
! grep -q '^RESIZE .*"event":"\(done\|error\)"' "$RUN/serial-1.log" || fail "the shrink ended before the cut"
check_disk "$RUN/vm/disk.qcow2" || exit 1
target="$(line TARGET)"
[ -n "$target" ] || fail "the job said no target size"

echo "$target" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/target.txt
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || fail "the second start failed; see $RUN/vm.log"
tr -d '\r' <"$serial" >"$RUN/serial-2.log"
grep -E '^(FILES-BAD|AFTER|AGAIN|END)' "$RUN/serial-2.log"
[ "$(line FILES-BAD)" = 0 ] || fail "files were damaged"
read -r fs part <<<"$(line AFTER)"
[ "$fs" -le "$part" ] || fail "after the cut, the file system is $fs bytes, but its partition $part"
[ "$(line AGAIN-EXIT)" = 0 ] || fail "the shrink after the cut failed"
[ "$(line END)" = "$target $target" ] || fail "after the second shrink, the sizes are $(line END), not $target"
check_disk "$RUN/vm/disk.qcow2" || exit 1
same_table "$LAB/vms/$VM/disk.qcow2" "$RUN/vm/disk.qcow2" || fail "another partition changed"
echo "PASS: the power was cut during a shrink ($WHEN), and the disk stayed whole"
