#!/usr/bin/env bash
# Power cuts in the middle of file transactions. A transaction is a group of file changes that
# all happen, or none does. After each cut, every folder must hold all the changes of its
# transaction or none of them, and all of them once Windows said that the transaction was confirmed.
# On btrfs, at least one cut must leave half of a transaction on the disk, for the next start to undo.
# Checks the whole btrfs disk after each cut. On the NTFS VM only the first cut can be checked:
# after the second one, Windows stops on its repair screen there.
# Usage: tests/transactions-cut/test.sh VM [CUTS]
# It is milder than a real power cut: the host still keeps writes the VM never flushed.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../lab/env.sh"
VM="${1:?usage: test.sh VM [CUTS]}"
CUTS="${2:-10}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-transactions-cut}"
mkdir -p "$RUN/job"
# The disks go when the test ends, the logs stay. KEEP=1 keeps the disks, to look at a failure.
trap '[ -n "${KEEP:-}" ] || rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm"' EXIT
cp "$HERE/job/run.ps1" "$HERE/../transactions/job/Txf.cs" "$RUN/job/"
echo 0 >"$RUN/job/round.txt"
: >"$RUN/job/sets.txt"
: >"$RUN/sets.txt"
failed=0
inside=0
half=0

for ((round = 0; round <= CUTS; round++)); do
    if [ "$round" = 0 ]; then
        RUN_DIR="$RUN/vm" "$ROOT/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
    else
        echo "$round" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/round.txt
        mcopy -o -i "$RUN/vm/job.img@@1M" "$RUN/sets.txt" ::/job/sets.txt
        [ "$round" != "$CUTS" ] || echo x | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/last.txt
        "$ROOT/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    fi
    pid=$!
    want=$((RANDOM % 6 + 2))
    serial="$RUN/vm/serial.log"
    rm -f "$serial" # or the count below would read the last round's log
    for ((t = 0; t < 12000; t++)); do
        sleep 0.05
        [ "$round" != "$CUTS" ] || { kill -0 "$pid" 2>/dev/null && continue; break; }
        begun="$(grep -ac '^BEGIN' "$serial" 2>/dev/null || true)"
        [ "${begun:-0}" -lt "$want" ] || break
        kill -0 "$pid" 2>/dev/null || break
    done
    if kill -0 "$pid" 2>/dev/null; then
        [ "$t" -lt 12000 ] || { echo "round $round: stuck for 10 minutes"; "$ROOT/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png"; failed=1; }
        # A moment later, so that the cut lands at another place of the transaction each time.
        sleep "0.$((RANDOM % 10))"
        python3 -I "$ROOT/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    elif [ "$round" != "$CUTS" ]; then
        echo "round $round: Windows stopped by itself before the cut; see $RUN/vm.log"
        failed=1
    fi
    wait "$pid" || true
    tr -d '\r' <"$serial" >"$RUN/serial-$round.log"
    # The cut can land inside a line.
    [ -z "$(tail -c 1 "$RUN/serial-$round.log")" ] || sed -i '$d' "$RUN/serial-$round.log"
    [ "$failed" = 0 ] || break

    grep -aq '^CHECK-DONE' "$RUN/serial-$round.log" || { echo "round $round: the job did not run"; failed=1; break; }
    bad="$(grep -ac '^CHECK [0-9]* bad\|^UNDO-LEFT' "$RUN/serial-$round.log" || true)"
    checked="$(grep -ac '^CHECK [0-9]* ' "$RUN/serial-$round.log" || true)"
    [ "$checked" = "$(grep -c . "$RUN/sets.txt" || true)" ] || { echo "round $round: not every folder was checked"; failed=1; }
    echo "round $round: $checked folders checked, $bad half-done or left over"
    [ "$bad" = 0 ] || failed=1

    # The folders of this round, for the check of the next one.
    sed -n 's/^BEGIN \([0-9]*\)$/\1/p' "$RUN/serial-$round.log" | while read -r n; do
        if grep -aq "^DONE $n\$" "$RUN/serial-$round.log"; then echo "$n done"; else echo "$n open"; fi
    done >"$RUN/sets.txt"
    inside=$((inside + $(grep -c ' open$' "$RUN/sets.txt" || true)))

    if [[ "$VM" == *btrfs* ]]; then
        if "$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$round.txt" 2>&1; then
            echo "round $round: btrfs check: no error"
        else
            echo "round $round: btrfs check: ERRORS, see $RUN/check-$round.txt"
            failed=1
        fi
        # The driver's notes of changes that the next start has to undo.
        notes="$("$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" btrfs inspect-internal dump-tree {} | grep -c 'name: trusted\.txf\.[0-9a-f]\{8\}$' || true)"
        echo "round $round: $notes undo notes on the disk at the cut"
        [ "$notes" = 0 ] || half=$((half + 1))
    fi
    [ "$failed" = 0 ] || break
done
[ "$failed" = 0 ] || { echo "FAIL: see $RUN"; exit 1; }
# Without a cut that found half of a transaction on the disk, the repair at the next start never ran.
if [[ "$VM" == *btrfs* ]] && [ "$half" = 0 ]; then
    echo "FAIL: no power cut left a half-done transaction on the disk; run it again, or with more cuts"
    exit 1
fi
echo "PASS: $CUTS power cuts, $inside inside a transaction, $half with a half-done transaction on the disk"
