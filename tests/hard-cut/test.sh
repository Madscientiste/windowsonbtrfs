#!/usr/bin/env bash
# Hard power cut test: a real disk may lose, or save in any order, every write that was not flushed yet. This
# records all writes of a VM once, then cuts that recording at many moments and throws such writes away.
# After each cut the btrfs disk has to be sound, and Linux has to find every write that Windows had called safe.
# At the end Windows itself starts from one more cut, and has to find them too.
# Usage: tests/hard-cut/test.sh VM [CUTS]
# SEED=N repeats the same choice of moments. RECORDING=RUNDIR cuts an older recording again.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [CUTS]}"
CUTS="${2:-12}"
SAFE="$HERE/../safe-write-cut" # the programs that write, and the rules of their files
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-hard-cut}"
RANDOM="${SEED:-$$}"
mkdir -p "$RUN"
FROM="${RECORDING:-$RUN}"

record() {
    mkdir -p "$RUN/job"
    cp "$SAFE/job/"* "$RUN/job/"
    echo 0 >"$RUN/job/round.txt"
    RECORD=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
    local vm=$! watch t
    until [ -s "$RUN/vm/writes.raw" ] && [ -e "$RUN/vm/serial.log" ]; do
        kill -0 "$vm" 2>/dev/null || die "the VM did not start, see $RUN/vm.log"
        sleep 0.1
    done
    without_place python3 -I "$HERE/watch.py" "$RUN/vm/serial.log" "$RUN/vm/writes.raw" "$RUN/safe-at.txt" &
    watch=$!
    for ((t = 0; t < 1500; t++)); do
        sleep 0.2
        [ "$(grep -c START "$RUN/safe-at.txt" || true)" != 3 ] || break
        kill -0 "$vm" 2>/dev/null || die "Windows stopped by itself, see $RUN/vm.log"
    done
    [ "$t" -lt 1500 ] || { "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/stuck.png"; python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true; die "stuck, see $RUN/stuck.png"; }
    sleep 25
    python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    wait "$vm" || true
    kill "$watch"
    wait "$watch" || true
}

# safe_at ENTRY: the writes that Windows had called safe by then.
safe_at() {
    awk -v at="$1" '$1 <= at && $3 == "START" { from[$2] = $4 } $1 <= at && $3 == "ACK" { to[$2] = $4 }
        END { for (f in to) print f, from[f], to[f] }' "$FROM/safe-at.txt"
}

# try ENTRY NAME [SAFE]: cuts there. Prints what is wrong, or "no error". SAFE: expect what was safe at that entry.
try() {
    local entry="$1" dir="$RUN/$2" disk
    mkdir -p "$dir"
    safe_at "${3:-$entry}" >"$dir/safe.txt"
    disk="$FROM/vm/cut-$entry.qcow2"
    "$ROOT/tools/lab/lose-writes.sh" "$FROM/vm" "$entry" "$entry" >"$dir/lost.txt" 2>&1 || { echo "the cut itself failed, see $dir/lost.txt"; return; }
    if ! "$ROOT/tools/lab/check-disk.sh" "$disk" >"$dir/check.txt" 2>&1; then
        echo "btrfs check found errors, see $dir/check.txt"
    elif ! "$ROOT/tools/lab/linux-vm.sh" "$disk" "$SAFE/linux.sh" "$dir/files.tar" >"$dir/linux.txt" 2>&1; then
        echo "Linux could not read the disk, see $dir/linux.txt"
    elif ! python3 -I "$SAFE/check.py" "$dir/files.tar" "$dir/safe.txt" >"$dir/files.txt"; then
        echo "safe writes were lost, see $dir/files.txt"
    elif ! "$ROOT/tools/lab/check-disk.sh" "$disk" >"$dir/check-linux.txt" 2>&1; then
        echo "btrfs check found errors after Linux, see $dir/check-linux.txt"
    else
        echo "no error"
    fi
    # Only their space matters, and the entry number is enough to make them again.
    truncate -s 0 "$disk" "$dir/files.tar"
}

[ -n "${RECORDING:-}" ] || record
python3 -I "$ROOT/tools/lab/lose-writes.py" info "$FROM/vm/writes.raw"
last="$(awk 'END { print $1 }' "$FROM/safe-at.txt")"
first="$(awk '$3 == "ACK" { print $1; exit }' "$FROM/safe-at.txt")"
[ "$last" -gt "$first" ] || die "Windows called nothing safe"

# Both of these have to fail, or this test sees nothing: a disk that ignores flushes, and a cut that is far too
# early for the writes that are expected on it.
FORGET=300 try "$last" ignored-flushes >"$RUN/trap-1.txt" &
try "$first" too-early "$last" >"$RUN/trap-2.txt" &
wait
# When every write after the last kept flush is lost, the disk is sound but old, and only the files tell.
grep -qE 'btrfs check found|safe writes were lost' "$RUN/trap-1.txt" || die "FAIL: the test did not notice a disk that ignores flushes"
grep -q 'safe writes were lost' "$RUN/trap-2.txt" || die "FAIL: the test did not notice that safe writes were missing"
echo "Both traps are noticed: a disk that ignores flushes, and missing safe writes"

failed=0
logs=0
for ((i = 1; i <= CUTS; i += 3)); do
    names=()
    for ((j = i; j < i + 3 && j <= CUTS; j++)); do
        entry=$((first + (RANDOM * 32768 + RANDOM) % (last - first + 1)))
        names+=("cut-$j-at-$entry")
        try "$entry" "cut-$j-at-$entry" >"$RUN/result-cut-$j-at-$entry.txt" &
    done
    wait
    for name in "${names[@]}"; do
        wrong="$(cat "$RUN/result-$name.txt")"
        echo "$name: $(cat "$RUN/$name/lost.txt"): ${wrong:-the check itself stopped}"
        [ "$wrong" = "no error" ] || failed=$((failed + 1))
        ! grep -aqs '^LOG-REPLAYED' "$RUN/$name/linux.txt" || logs=$((logs + 1))
    done
done
[ "$failed" = 0 ] || die "FAIL: $failed of $CUTS cuts lost or damaged something"

entry=$((first + (RANDOM * 32768 + RANDOM) % (last - first + 1)))
"$ROOT/tools/lab/lose-writes.sh" "$FROM/vm" "$entry" "$entry"
mv "$FROM/vm/cut-$entry.qcow2" "$FROM/vm/disk.qcow2"
safe_at "$entry" >"$RUN/windows-safe.txt"
for file in round.txt last.txt; do echo 1 | mcopy -o -i "$FROM/vm/job.img@@1M" - "::/job/$file"; done
mdel -i "$FROM/vm/job.img@@1M" ::/job/done 2>/dev/null || true # an earlier test of this recording left it
mcopy -o -i "$FROM/vm/job.img@@1M" "$RUN/windows-safe.txt" ::/job/safe.txt
"$ROOT/tools/lab/vm.sh" again "$FROM/vm" >"$RUN/windows.log" 2>&1 || die "FAIL: Windows did not finish, see $RUN/windows.log"
tr -d '\r' <"$FROM/vm/serial.log" >"$RUN/windows-serial.log"
grep -aq '^CHECK-DONE' "$RUN/windows-serial.log" || die "FAIL: Windows did not check its files, see $RUN/windows-serial.log"
! grep -aE '^(BAD|ERROR)' "$RUN/windows-serial.log" || die "FAIL: Windows lost or damaged a safe write"
"$ROOT/tools/lab/check-disk.sh" "$FROM/vm/disk.qcow2" >"$RUN/windows-check.txt" 2>&1 || die "FAIL: btrfs check after Windows, see $RUN/windows-check.txt"
echo "PASS: $CUTS cuts, $logs with a log on the disk, and Windows started after one more"
