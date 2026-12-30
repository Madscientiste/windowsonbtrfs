#!/usr/bin/env bash
# Growing-file test: two threads make the same file longer at the same moment, over and over.
# Passes when the file always has the longer size. With the shorter one, the end of the file is lost.
# The bad moment is very short: use a driver from DEFINE=SLOW_SIZE=20 system/driver/build.sh, which waits there.
# Usage: tests/growing-file/test.sh VM [SECONDS]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [SECONDS]}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-growing-file}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
echo "${2:-60}" >"$RUN/job/seconds.txt"
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || die "the VM did not finish; see $RUN/vm.log"
result="$(tr -d '\r' <"$RUN/vm/out/results.txt")"
[[ $result == PASS* ]] || die "$result"
echo "$result"
