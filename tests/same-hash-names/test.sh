#!/usr/bin/env bash
# Same-hash test: programs make names that share one hash, until btrfs has no room for one more.
# Passes when each request too many gets an error, C: stays writable, and a real Linux finds a sound disk.
# Usage: tests/same-hash-names/test.sh VM
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-same-hash-names}"
mkdir -p "$RUN"
check() { "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$1.txt" 2>&1 || die "FAIL: btrfs check $1, see $RUN/check-$1.txt"; }

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 || die "the VM did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/results.txt"
cat "$RUN/results.txt"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: $(grep -c '^FAIL' "$RUN/results.txt") of $(wc -l <"$RUN/results.txt") checks"
check after-windows
"$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$HERE/linux.sh" >"$RUN/linux.log" 2>&1 || die "FAIL: Linux, see $RUN/linux.log"
check after-linux
echo "PASS: $(wc -l <"$RUN/results.txt") checks in Windows, and Linux read, moved and deleted the names"
