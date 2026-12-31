#!/usr/bin/env bash
# Tests what a normal user can do to wob-snapshot.exe, which has all rights. The user "bob" plants links and makes own
# subvolumes, as the driver allows.
# Passes when nothing outside a snapshot changes, and nothing of bob counts as a snapshot of ours.
# Usage: tests/snapshot-attack/test.sh VM      (a VM from tools/lab/update-driver.sh)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-snapshot-attack}"
mkdir -p "$RUN/job"
cp "$HERE"/job/* "$RUN/job/"
"$ROOT/apps/recovery/build.sh" "$RUN/job/wob-snapshot.exe"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
grep -qx 'all done' "$RUN/results.txt" || die "FAIL: the test did not finish, see $RUN/vm.log"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: see above"
"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: a normal user can't trick the snapshot program"
