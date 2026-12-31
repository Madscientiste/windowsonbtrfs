#!/usr/bin/env bash
# Safe-write cut test: stops a VM dead while programs overwrite parts of their files, starts it again,
# and checks that no part that Windows had called safe is lost. Also checks the btrfs disk after each cut.
# A real Linux kernel then replays the driver's log on a copy of the disk, and has to find the same writes.
# Usage: tests/safe-write-cut/test.sh VM [CUTS]
# It says how many cuts left a log on the disk. With none, the driver's log was not tested, and that is no pass.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [CUTS]}"
CUTS="${2:-4}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-safe-write-cut}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
echo 0 >"$RUN/job/round.txt"
: >"$RUN/safe.txt"
logs=0

for ((round = 0; round <= CUTS; round++)); do
    serial="$RUN/vm/serial.log"
    if [ "$round" = 0 ]; then
        RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
    else
        rm -f "$serial" # or the count below would read the last round's log
        echo "$round" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/round.txt
        mcopy -o -i "$RUN/vm/job.img@@1M" "$RUN/safe.txt" ::/job/safe.txt
        [ "$round" != "$CUTS" ] || echo x | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/last.txt
        "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    fi
    pid=$!
    if [ "$round" != "$CUTS" ]; then
        for ((t = 0; t < 1500; t++)); do
            sleep 0.2
            [ "$(grep -ac '^START' "$serial" 2>/dev/null || true)" != 3 ] || break
            kill -0 "$pid" 2>/dev/null || die "round $round: Windows stopped by itself; see $RUN/vm.log"
        done
        [ "$t" -lt 1500 ] || { "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png"; python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true; die "round $round: stuck, see $RUN/stuck.png"; }
        sleep "$((RANDOM % 20 + 3)).$((RANDOM % 10))"
        python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    fi
    wait "$pid" || true
    tr -d '\r' <"$serial" >"$RUN/serial-$round.log"
    # The cut can fall in the middle of a line, so the last one doesn't count.
    [ "$round" = "$CUTS" ] || sed -i '$d' "$RUN/serial-$round.log"
    grep -aq '^CHECK-DONE' "$RUN/serial-$round.log" || die "round $round: the job did not run"
    ! grep -aE '^(BAD|ERROR)' "$RUN/serial-$round.log" || die "FAIL: round $round lost or damaged a safe write"
    [ "$round" != "$CUTS" ] || break
    awk -v out="$RUN/safe.txt" '$1 == "START" { from[$2] = $3 } $1 == "ACK" { to[$2] = $3 }
        END { for (f in to) { print f, from[f], to[f] >>out; printf "%s: %d safe writes  ", f, to[f] - from[f] + 1 } print "" }' "$RUN/serial-$round.log"
    if on_btrfs "$VM"; then
        "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$round.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check-$round.txt"
        root="$("$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" btrfs inspect-internal dump-super {} | awk '$1 == "log_root" { print $2 }')"
        [ "$root" != 0 ] || continue
        logs=$((logs + 1))
        # Linux replays the log too, on a copy. It has to find the same safe writes.
        copy="${DISK_DIR:-$RUN}/linux"
        qemu-img create -q -f qcow2 -b "$(realpath "$RUN/vm/disk.qcow2")" -F qcow2 "$copy.qcow2"
        "$ROOT/tools/lab/linux-vm.sh" "$copy.qcow2" "$HERE/linux.sh" "$copy.out" >"$RUN/linux-$round.log" 2>&1 || die "FAIL: Linux, see $RUN/linux-$round.log"
        grep -aq '^LOG-REPLAYED' "$RUN/linux-$round.log" || die "FAIL: Linux did not replay the log, see $RUN/linux-$round.log"
        python3 -I "$HERE/check.py" "$copy.out" "$RUN/safe.txt" || die "FAIL: Linux lost or damaged a safe write"
        "$ROOT/tools/lab/check-disk.sh" "$copy.qcow2" >"$RUN/check-linux-$round.txt" 2>&1 || die "FAIL: btrfs check after Linux, see $RUN/check-linux-$round.txt"
    fi
done
! on_btrfs "$VM" || [ "$logs" != 0 ] || die "no cut left a log on the disk, so this run proves nothing"
echo "PASS: $CUTS cuts, $logs with a log on the disk"
