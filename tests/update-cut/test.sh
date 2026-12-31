#!/usr/bin/env bash
# Tests a power cut while wob-update.exe does its last steps. It records every write of one update, and cuts that
# recording at many moments. As on a real disk, a write that was not flushed can be lost.
# Passes when Windows starts after each cut, with the old driver or with the new one. After "installed", it has to be the
# new one. New programs never run with the old driver, because then that version would not be offered again.
# Usage: tests/update-cut/test.sh VM [CUTS]
# Needs tools/lab/btrfs-progs/build.sh once.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/../update-install/release.sh"
VM="${1:?usage: test.sh VM [CUTS]}"
CUTS="${2:-4}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-update-cut}"
mkdir -p "$RUN/job"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cp "$HERE/job/run.ps1" "$HERE/../update/job/server.ps1" "$HERE/../snapshot-attack/job/tool.ps1" "$RUN/job/"
build_programs
echo setup >"$RUN/job/mode.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
cp "$RUN/vm/out/btrfs.sys" "$RUN/new/running.sys"
sign_driver "$LAB/cache/test-signing" running.sys good.sys 0.2.0
release 0.2.0 good.sys
give_releases 0.2.0

# mode NAME: what the next start is for.
mode() {
    rm -f "$RUN/vm/qmp.sock" "$RUN/vm/serial.log"
    mdel -i "$RUN/vm/job.img@@1M" ::/job/done 2>/dev/null || true
    echo "$1" | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/mode.txt
}
mode update
RECORD=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
vm=$!
until [ -s "$RUN/vm/writes.raw" ] && [ -e "$RUN/vm/serial.log" ]; do
    kill -0 "$vm" 2>/dev/null || die "the VM did not start, see $RUN/vm.log"
    sleep 0.1
done
python3 -I "$HERE/../hard-cut/watch.py" "$RUN/vm/serial.log" "$RUN/vm/writes.raw" "$RUN/steps.txt" &
watch=$!
for ((t = 0; t < 1500; t++)); do
    ! grep -q ACK "$RUN/steps.txt" 2>/dev/null || break
    sleep 0.2
done
python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
wait "$vm" || true
kill "$watch"
wait "$watch" || true
grep -q ACK "$RUN/steps.txt" || die "FAIL: the update did not end, see $RUN/vm/serial.log"
from="$(awk '$3 == "START" { print $1 }' "$RUN/steps.txt")" to="$(awk '$3 == "ACK" { print $1 }' "$RUN/steps.txt")"
echo "the last steps are entries $from to $to of the log"

failed=0
for ((i = 0; i <= CUTS; i++)); do
    # The last cut is right after "installed". The others are spread over the steps before it.
    entry=$((from + (to - from) * i / CUTS))
    "$ROOT/tools/lab/lose-writes.sh" "$RUN/vm" "$i" "$entry" >"$RUN/lost-$i.txt" 2>&1
done
for ((i = 0; i <= CUTS; i++)); do
    entry=$((from + (to - from) * i / CUTS))
    mv "$RUN/vm/cut-$entry.qcow2" "$RUN/vm/disk.qcow2"
    mode check
    rm -f "$RUN/vm/out/cut.txt"
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >"$RUN/start-$i.log" 2>&1 || true
    said="$(tr -d '\r' <"$RUN/vm/out/cut.txt" 2>/dev/null || echo 'Windows did not start')"
    good=ok
    case "$said" in
    *'driver=btrfs-0.2.0.sys version=0.2.0 new=4 restart=False') ;;
    *'version=0.1.0 new=0 restart=False') [ "$i" -lt "$CUTS" ] || good=FAIL ;;
    *) good=FAIL ;;
    esac
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$i.txt" 2>&1 || good='FAIL: btrfs check,'
    echo "$good: cut at $entry: $said"
    [ "$good" = ok ] || failed=1
done
[ "$failed" = 0 ] || die "FAIL: see above"
echo "PASS: after each cut, Windows starts with the old driver or the new one"
