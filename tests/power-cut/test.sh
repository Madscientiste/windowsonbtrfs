#!/usr/bin/env bash
# Power-cut test: stops a VM dead while it writes, starts it again, and checks that no file
# Windows had called safe is lost. Checks the whole btrfs disk after each cut.
# Usage: tests/power-cut/test.sh VM [CUTS]
# It is milder than a real power cut: the host still keeps writes the VM never flushed. tests/hard-cut loses them.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [CUTS]}"
CUTS="${2:-5}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-power-cut}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
echo 0 >"$RUN/job/round.txt"
: >"$RUN/acked.txt"
failed=0
losses=0

for ((round = 0; round <= CUTS; round++)); do
    if [ "$round" = 0 ]; then
        RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
    else
        echo "$round" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/round.txt
        [ "$round" != "$CUTS" ] || echo x | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/last.txt
        "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    fi
    pid=$!
    want=$((RANDOM % 150 + 20))
    serial="$RUN/vm/serial.log"
    rm -f "$serial" # or the count below would read the last round's log
    for ((t = 0; t < 1500; t++)); do
        sleep 0.2
        [ "$round" != "$CUTS" ] || { kill -0 "$pid" 2>/dev/null && continue; break; }
        acks="$(grep -ac '^ACK' "$serial" 2>/dev/null || true)"
        [ "${acks:-0}" -lt "$want" ] || break
        kill -0 "$pid" 2>/dev/null || break
    done
    if kill -0 "$pid" 2>/dev/null; then
        [ "$t" -lt 1500 ] || { echo "round $round: stuck for 5 minutes"; "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png"; failed=1; }
        python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    elif [ "$round" != "$CUTS" ]; then
        echo "round $round: Windows stopped by itself before the cut; see $RUN/vm.log and out/error.txt"
        failed=1
    fi
    wait "$pid" || true
    tr -d '\r' <"$serial" >"$RUN/serial-$round.log"
    # The cut can land inside a line, and "ACK 40" may be the start of "ACK 400123".
    [ -z "$(tail -c 1 "$RUN/serial-$round.log")" ] || sed -i '$d' "$RUN/serial-$round.log"
    [ "$failed" = 0 ] || break

    # Every file acknowledged in an earlier round has to be there, with the right content.
    grep -aq '^CHECK-DONE' "$RUN/serial-$round.log" || { echo "round $round: the job did not run"; failed=1; break; }
    lost="$(comm -23 <(sort "$RUN/acked.txt") <(sed -n 's/^CHECK \([0-9]*\) ok$/\1/p' "$RUN/serial-$round.log" | sort))"
    echo "round $round: $(wc -l <"$RUN/acked.txt") safe files expected, $(grep -c . <<<"$lost" || true) lost or damaged"
    if [ -n "$lost" ]; then
        echo "$lost" >"$RUN/lost-$round.txt"
        # Expect them no more, so each round only counts what its own cut lost.
        comm -23 <(sort "$RUN/acked.txt") <(echo "$lost") >"$RUN/kept.txt"
        mv "$RUN/kept.txt" "$RUN/acked.txt"
        losses=$((losses + 1))
    fi
    sed -n 's/^ACK \([0-9]*\)$/\1/p' "$RUN/serial-$round.log" >>"$RUN/acked.txt"
    if on_btrfs "$VM"; then
        if "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$round.txt" 2>&1; then
            echo "round $round: btrfs check: no error"
        else
            echo "round $round: btrfs check: ERRORS, see $RUN/check-$round.txt"
            failed=1
        fi
    fi
done
[ "$failed" = 0 ] && [ "$losses" = 0 ] || { echo "FAIL: files lost after $losses of $CUTS cuts"; exit 1; }
echo "PASS: $CUTS power cuts"
