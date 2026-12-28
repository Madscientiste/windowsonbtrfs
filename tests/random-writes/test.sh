#!/usr/bin/env bash
# Random-writes test: four programs change files at random and keep a copy in memory to compare with.
# Passes when every file is right, before and after a reboot, and the btrfs disk is clean.
# Usage: tests/random-writes/test.sh VM [SECONDS]
#   SEED=N makes the same random choices again. How the programs overlap still differs.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [SECONDS]}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-random-writes}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
echo "${2:-40}" >"$RUN/job/seconds.txt"
[ -z "${SEED:-}" ] || echo "$SEED" >"$RUN/job/seed.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || die "the VM did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: a file has the wrong content"
[ "$(grep -c '^PASS.*after a reboot' "$RUN/results.txt")" -ge 4 ] || die "FAIL: not every file was compared"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: random writes"
