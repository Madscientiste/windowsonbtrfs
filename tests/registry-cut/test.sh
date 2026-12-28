#!/usr/bin/env bash
# Registry-cut test: stops a VM dead while it writes a big value in the SYSTEM registry, starts it again,
# and checks that Windows still reads the last value it had called safe, whole.
# Usage: tests/registry-cut/test.sh VM [CUTS]
#   WAIT=40 waits 40 s before each cut. By then Windows has the changes in its log and copies them into the
#   registry file, so the start after the cut needs the boot loader to replay the log.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [CUTS]}"
CUTS="${2:-3}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-registry-cut}"
mkdir -p "$RUN/job" "$RUN/vm"
cp "$HERE/job/run.ps1" "$RUN/job/"
echo 0 >"$RUN/job/round.txt"
last=0
failed=0

for ((round = 0; round <= CUTS; round++)); do
    serial="$RUN/vm/serial.log"
    : >"$serial" # or the count below would read the last round's log
    if [ "$round" = 0 ]; then
        RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
    else
        echo "$round" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/round.txt
        [ "$round" != "$CUTS" ] || echo x | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/last.txt
        "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    fi
    pid=$!
    want=$((RANDOM % 12 + 2))
    for ((t = 0; t < 1500; t++)); do
        sleep 0.2
        [ "$round" != "$CUTS" ] || { kill -0 "$pid" 2>/dev/null && continue; break; }
        acks="$(grep -ac '^ACK' "$serial" 2>/dev/null || true)"
        [ "${acks:-0}" -lt "$want" ] || break
        kill -0 "$pid" 2>/dev/null || break
    done
    [ -z "${WAIT:-}" ] || [ "$round" = "$CUTS" ] || sleep "$WAIT"
    if kill -0 "$pid" 2>/dev/null; then
        [ "$t" -lt 1500 ] || { echo "round $round: stuck for 5 minutes"; "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png"; failed=1; }
        python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    fi
    wait "$pid" || true
    tr -d '\r' <"$serial" >"$RUN/serial-$round.log"
    # The cut can land inside a line, and "ACK 40" may be the start of "ACK 400".
    [ -z "$(tail -c 1 "$RUN/serial-$round.log")" ] || sed -i '$d' "$RUN/serial-$round.log"
    [ "$failed" = 0 ] || break

    seen="$(sed -n 's/^VALUE //p' "$RUN/serial-$round.log")"
    # One number means a whole value. It can be newer than the last one confirmed, never older.
    if [ "$round" = 0 ]; then
        echo "round 0: first start"
    elif [[ "$seen" =~ ^len\ [0-9]+\ ([0-9]+)x[0-9]+$ ]] && [ "${BASH_REMATCH[1]}" -ge "$last" ]; then
        echo "round $round: value $last was safe, Windows reads ${BASH_REMATCH[1]}: ok"
    else
        echo "round $round: value $last was safe, Windows reads '${seen:-nothing, the job did not run}': LOST"
        failed=1
    fi
    ack="$(sed -n 's/^ACK \([0-9]*\)$/\1/p' "$RUN/serial-$round.log" | tail -1)"
    last="${ack:-$last}"
    ! on_btrfs "$VM" || "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$round.txt" 2>&1 ||
        { echo "round $round: btrfs check: ERRORS, see $RUN/check-$round.txt"; failed=1; }
done
[ "$failed" = 0 ] || { echo "FAIL: see $RUN"; exit 1; }
echo "PASS: $CUTS cuts"
