#!/usr/bin/env bash
# List-while-deleting test: a normal user lists a folder in four threads for a minute, while other threads make, rename and
# delete junctions, symbolic links, folders and pipes in it.
# Passes when all of them keep going, each list has the right links, and the btrfs disk is clean.
# Usage: tests/list-while-deleting/test.sh VM
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-list-while-deleting}"
mkdir -p "$RUN"
code=0
RUN_DIR="$RUN/vm" RUN_TIMEOUT="${RUN_TIMEOUT:-5m}" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 || code=$?
cat "$RUN/vm/out/results.txt" || true
[ "$code" = 0 ] || die "FAIL: Windows is frozen, or a list was wrong; see $RUN/vm.log"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: list while deleting"
