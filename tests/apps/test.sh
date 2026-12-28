#!/usr/bin/env bash
# Installs Chrome, VS Code and VLC in a throwaway Windows, uses each one, restarts Windows and uses them again.
# Passes when every step works and the btrfs disk is clean. Run it on an NTFS VM too, to compare.
# Usage: tests/apps/test.sh VM      (needs ffmpeg and the internet; screenshots go in the run's folder)
# Its Windows has internet, but can't reach this computer or private networks (tools/lab/internet.py).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-apps}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
ffmpeg -loglevel error -f lavfi -i testsrc2=size=1280x720:rate=30 -f lavfi -i sine=frequency=440 -t 40 \
    -pix_fmt yuv420p -c:v libx264 -preset veryfast "$RUN/job/video.mp4"
{ ip -4 -o addr | awk '{ sub("/.*", "", $4); print $4 }'; echo localhost; } >"$RUN/job/refused.txt"

INTERNET=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
pid=$!
shots=0
while kill -0 "$pid" 2>/dev/null; do
    mapfile -t names < <(sed -n 's/^SHOT \([^\r]*\).*/\1/p' "$RUN/vm/serial.log" 2>/dev/null)
    while [ "$shots" -lt "${#names[@]}" ]; do
        "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/$((shots + 1))-${names[$shots]}.png" || true
        shots=$((shots + 1))
    done
    sleep 0.5
done
wait "$pid" || die "the run did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
grep -qx finished "$RUN/results.txt" || die "FAIL: the job stopped early; see $RUN/vm/out"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
! grep -q '^FAILED' "$RUN/results.txt" || die "FAIL: see the steps above, and the screenshots in $RUN"
echo "PASS: the three apps install, work, and still work after a restart"
