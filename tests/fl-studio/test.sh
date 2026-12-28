#!/usr/bin/env bash
# Installs the FL Studio trial from the internet, plays a demo song and exports it, then does both again after a restart.
# Passes when every step works, the song is heard, and the btrfs disk is clean. Run it on an NTFS VM too, to compare.
# Usage: tests/fl-studio/test.sh VM      (needs the internet; screenshots and sound.wav go in the run's folder)
# A VM that already has FL Studio skips the installation.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-fl-studio}"
mkdir -p "$RUN"

INTERNET=1 SOUND="$RUN/sound.wav" RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 &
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
# The song plays for 20 seconds, twice.
python3 -I "$HERE/sound.py" "$RUN/sound.wav" 30 || die "FAIL: the song was not heard, see $RUN/sound.wav"
echo "PASS: FL Studio plays and exports a song, also after a restart"
