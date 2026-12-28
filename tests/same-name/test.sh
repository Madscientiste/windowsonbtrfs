#!/usr/bin/env bash
# Creates the same file from four programs at once, many times. WinBtrfs 1.10 can create it twice.
# Passes when exactly one program succeeds each time, and the btrfs disk is clean.
# Usage: tests/same-name/test.sh VM [SECONDS]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [SECONDS]}"
SECONDS_IN_VM="${2:-20}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%H%M%S)-same}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
echo "$SECONDS_IN_VM" >"$RUN/job/seconds.txt"
RUN_DIR="$RUN/vm" RUN_TIMEOUT="$((SECONDS_IN_VM + 200))s" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 ||
    die "FAIL: Windows is frozen or crashed; see $RUN/vm.log"
cat "$RUN/vm/out/results.txt" || die "FAIL: see $RUN/vm/out"
grep -q '^PASS' "$RUN/vm/out/results.txt" || die "FAIL: a name was created twice, or not at all"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: same name"
