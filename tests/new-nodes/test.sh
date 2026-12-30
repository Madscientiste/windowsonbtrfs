#!/usr/bin/env bash
# New-nodes test: three threads create pipes for Linux, while a fourth one takes snapshots. Each snapshot saves the disk.
# Passes when no snapshot holds a file without its name, by Linux's own check of the disk.
# Usage: tests/new-nodes/test.sh VM [SECONDS]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [SECONDS]}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-new-nodes}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
echo "${2:-20}" >"$RUN/job/seconds.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || die "the VM did not finish; see $RUN/vm.log"
result="$(tr -d '\r' <"$RUN/vm/out/results.txt")"
[[ $result == DONE* ]] || die "$result"
"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: ${result#DONE }"
