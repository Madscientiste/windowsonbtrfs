#!/usr/bin/env bash
# File transactions: a group of file changes that all happen, or none does.
# Passes when a commit leaves the same files as the changes without a transaction, and a rollback
# or a dead program leaves every file as it was. Run it on the NTFS VM too: it has to pass there.
# Usage: tests/transactions/test.sh VM
# TEST_BUILD=1 for a driver built with DEFINE=TXF_TEST: then no case may be skipped.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%H%M%S)-txf}"
mkdir -p "$RUN"
# The disks go when the test ends, the logs stay. KEEP=1 keeps the disks, to look at a failure.
trap '[ -n "${KEEP:-}" ] || rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm"' EXIT
RUN_DIR="$RUN/vm" RUN_TIMEOUT=10m "$ROOT/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 ||
    die "FAIL: Windows is frozen or crashed; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/results.txt" || die "FAIL: see $RUN/vm/out"
cat "$RUN/results.txt"
! grep -q '^FAIL\|^undo folders left: .' "$RUN/results.txt" || die "FAIL: see above"
# A case may be skipped where it can't run. On btrfs that is only the one that needs a test build of the driver.
[ "$(grep -c '^PASS\|^SKIP' "$RUN/results.txt")" = 15 ] || die "FAIL: some cases did not run"
if [[ "$VM" == *btrfs* ]]; then
    ! grep '^SKIP' "$RUN/results.txt" | grep -qv 'a failed transaction' || die "FAIL: a case was skipped on btrfs"
fi
if [ -n "${TEST_BUILD:-}" ]; then
    ! grep -q '^SKIP' "$RUN/results.txt" || die "FAIL: a case was skipped on a test build of the driver"
    # The case "read, write, rollback" is about the short way of a write through the cache.
    grep -aq 'TXF fast write sent the normal way' "$RUN/vm/serial.log" || die "FAIL: no write came by the cache's short way"
fi
if [[ "$VM" == *btrfs* ]]; then
    "$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: transactions"
