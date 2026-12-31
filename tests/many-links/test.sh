#!/usr/bin/env bash
# Many-links test: hundreds of hard links to one file no longer fit in one item of the disk index. Passes when each
# save ends, nothing is lost after a restart, and a real Linux finds a sound disk.
# Usage: tests/many-links/test.sh VM
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-many-links}"
mkdir -p "$RUN"
check() { "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$1.txt" 2>&1 || die "FAIL: btrfs check $1, see $RUN/check-$1.txt"; }

# A save that never ends also keeps Windows from stopping.
RUN_DIR="$RUN/vm" RUN_TIMEOUT="${RUN_TIMEOUT:-10m}" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 || true
[ -f "$RUN/vm/out/results.txt" ] || die "FAIL: no results, see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/results.txt"
cat "$RUN/results.txt"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: $(grep -c '^FAIL' "$RUN/results.txt") of $(wc -l <"$RUN/results.txt") checks"
[ "$(tail -n 1 "$RUN/results.txt")" = "PASS all three starts" ] || die "FAIL: Windows did not finish, see $RUN/vm.log"
check after-windows
"$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$HERE/linux.sh" >"$RUN/linux.log" 2>&1 || die "FAIL: Linux, see $RUN/linux.log"
check after-linux
echo "PASS: $(wc -l <"$RUN/results.txt") checks in Windows, and Linux read and deleted the links"
