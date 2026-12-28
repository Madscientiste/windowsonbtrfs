#!/usr/bin/env bash
# Shortens files while Windows still reads ahead in them. WinBtrfs 1.10 can freeze Windows there.
# Passes when no program gets stuck, every byte is right, and the btrfs disk is clean.
# Usage: tests/shrink-while-reading/test.sh VM [SECONDS]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [SECONDS]}"
SECONDS_IN_VM="${2:-40}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%H%M%S)-shrink}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
echo "$SECONDS_IN_VM" >"$RUN/job/seconds.txt"
RUN_DIR="$RUN/vm" RUN_TIMEOUT="$((SECONDS_IN_VM + 200))s" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 ||
    die "FAIL: Windows is frozen or crashed; see $RUN/vm.log"
cat "$RUN/vm/out/results.txt" || die "FAIL: see $RUN/vm/out"
grep -q '^PASS' "$RUN/vm/out/results.txt" || die "FAIL: a program got stuck or read a wrong byte"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: shrink while reading"
