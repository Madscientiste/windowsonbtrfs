#!/usr/bin/env bash
# Defender test: Windows Defender must find a harmless test virus on C:, however it arrives there. Programs that change
# a file while Defender scans it must see no error.
# Usage: tests/defender/test.sh VM   (run it on the NTFS VM too: both must pass)
# LATE=1 wants a driver that never waits for a scan (DEFINE=SCAN_TRIES=0 system/driver/build.sh). It must drop the
# content of a cancelled transaction when the scan ends.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-defender}"
mkdir -p "$RUN"
cp -rT "$HERE/job" "$RUN/job"
[ -z "${LATE:-}" ] || echo late >"$RUN/job/late.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || die "FAIL: the run broke, see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/serial.log" | grep -a '^DEFENDER ' >"$RUN/results.txt" || true
cat "$RUN/results.txt"
grep -q '^DEFENDER done' "$RUN/results.txt" || die "FAIL: the job did not finish"
! grep -q '^DEFENDER FAIL' "$RUN/results.txt" || die "FAIL: $(grep -c '^DEFENDER FAIL' "$RUN/results.txt") checks failed"
echo "PASS: $(grep -c '^DEFENDER PASS' "$RUN/results.txt") checks"
