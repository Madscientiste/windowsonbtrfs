#!/usr/bin/env bash
# Power cuts while C: grows into the free space behind it. It records every write of one grow, and cuts that recording at
# many moments. As on a real disk, a write that was not flushed can be lost.
# Passes when the btrfs is whole and fits in its partition after each cut. Windows starts once for each pair of sizes that
# a cut left, and there the same grow must run to its end.
# Usage: tests/grow-cut/test.sh VM [CUTS]      (the VM needs free space behind C:, as win11-btrfs has)
# Needs tools/lab/btrfs-progs/build.sh once.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/../resize/lib.sh"
VM="${1:?usage: test.sh VM [CUTS]}"
CUTS="${2:-10}"
[ "$CUTS" -ge 4 ] || die "CUTS is at least 4"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-grow-cut}"
start_run 0
cp "$HERE/job/run.ps1" "$RUN/job/"

RECORD=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
vm=$!
until [ -s "$RUN/vm/writes.raw" ] && [ -e "$RUN/vm/serial.log" ]; do
    kill -0 "$vm" 2>/dev/null || die "the VM did not start, see $RUN/vm.log"
    sleep 0.1
done
python3 -I "$HERE/../hard-cut/watch.py" "$RUN/vm/serial.log" "$RUN/vm/writes.raw" "$RUN/steps.txt" &
watch=$!
for ((t = 0; t < 6000; t++)); do
    ! grep -q ACK "$RUN/steps.txt" 2>/dev/null || break
    ! grep -aq '"error"' "$RUN/vm/serial.log" || break
    kill -0 "$vm" 2>/dev/null || break
    sleep 0.2
done
python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
wait "$vm" || true
kill "$watch"
wait "$watch" || true
grep -q ACK "$RUN/steps.txt" || die "FAIL: C: did not grow, see $RUN/vm/serial.log"
from="$(awk '$3 == "START" { print $1 }' "$RUN/steps.txt")" to="$(awk '$3 == "ACK" { print $1 }' "$RUN/steps.txt")"
half="$(python3 -I "$ROOT/tools/lab/lose-writes.py" table "$RUN/vm/writes.raw" "$from")"
echo "the grow is entries $from to $to of the log, and the partition is larger from $half on"

failed=0
declare -A first=()
for ((i = 1; i <= CUTS; i++)); do
    # The first is right after the new partition table is safe, and the last is right after "done".
    entry=$((i == 1 ? half : from + (to - from) * (i - 2) / (CUTS - 2)))
    "$ROOT/tools/lab/lose-writes.sh" "$RUN/vm" "$i" "$entry" >"$RUN/lost-$i.txt" 2>&1
    cut="$RUN/vm/cut-$entry.qcow2" good=ok
    "$ROOT/tools/lab/check-disk.sh" "$cut" btrfs check --readonly {} >"$RUN/check-$i.txt" 2>&1 || good='FAIL: btrfs check,'
    read -r fs part <<<"$(sizes "$cut")"
    [ "$fs" -le "$part" ] || good='FAIL: larger than its partition,'
    same_table "$LAB/vms/$VM/disk.qcow2" "$cut" >/dev/null || good='FAIL: another partition changed,'
    echo "$good: cut $i at $entry: file system $fs, partition $part"
    [ "$good" = ok ] || failed=1
    [ -n "${first["$fs $part"]:-}" ] || first["$fs $part"]="$cut"
done
[ "${#first[@]}" = 3 ] || die "FAIL: the cuts left ${#first[@]} pairs of sizes, and not 3: before the grow, halfway and after it"

echo x | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/after-cut.txt
for left in "${!first[@]}"; do
    mv "${first[$left]}" "$RUN/vm/disk.qcow2"
    echo 'Windows did not start' >"$RUN/vm/out/after.txt"
    NEW_JOB=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || true
    said="$(tr -d '\r' <"$RUN/vm/out/after.txt")"
    good=ok
    [[ "$said" =~ ^bad=0\ exit=0\ file-system=([0-9]+)\ partition=([0-9]+)\ free=([0-9]+)$ &&
        "${BASH_REMATCH[1]}" = "${BASH_REMATCH[2]}" && "${BASH_REMATCH[3]}" -lt 1048576 ]] || good=FAIL
    check_disk "$RUN/vm/disk.qcow2" || good=FAIL
    same_table "$LAB/vms/$VM/disk.qcow2" "$RUN/vm/disk.qcow2" || good='FAIL: the partition table,'
    echo "$good: after a cut that left $left: $said"
    [ "$good" = ok ] || failed=1
done
[ "$failed" = 0 ] || die "FAIL: see above"
echo "PASS: after each cut C: was whole, and the grow ended"
