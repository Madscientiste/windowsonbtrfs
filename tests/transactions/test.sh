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
# With a test build of the driver, the job leaves rollbacks that stopped and starts Windows a second time.
RUN_DIR="$RUN/vm" RUN_TIMEOUT=15m "$ROOT/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 ||
    die "FAIL: Windows is frozen or crashed; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/results.txt" || die "FAIL: see $RUN/vm/out"
[ ! -f "$RUN/vm/out/results2.txt" ] || tr -d '\r' <"$RUN/vm/out/results2.txt" >>"$RUN/results.txt"
cat "$RUN/results.txt"
! grep -q '^FAIL\|^undo folders left: .' "$RUN/results.txt" || die "FAIL: see above"
# A case may be skipped where it can't run. On btrfs those are only the ones that need a test build of the driver.
[ "$(grep -c '^PASS\|^SKIP' "$RUN/results.txt")" -ge 26 ] || die "FAIL: some cases did not run"
if on_btrfs "$VM"; then
    ! grep '^SKIP' "$RUN/results.txt" | grep -qv 'a failed transaction\|a rollback that stops' || die "FAIL: a case was skipped on btrfs"
fi
if [ -n "${TEST_BUILD:-}" ]; then
    ! grep -q '^SKIP' "$RUN/results.txt" || die "FAIL: a case was skipped on a test build of the driver"
    [ "$(grep -c '^PASS  after a restart' "$RUN/results.txt")" = 2 ] || die "FAIL: the stopped rollbacks were not checked after a restart"
    # The case "read, write, rollback" is about the short way of a write through the cache.
    grep -aq 'TXF fast write sent the normal way' "$RUN/vm/serial.log" || die "FAIL: no write came by the cache's short way"
    # The case "other programs wait as long as the transaction runs" is about files that the driver forgot.
    grep -aq 'TXF mark put back' "$RUN/vm/serial.log" || die "FAIL: the driver did not forget a file of the long transaction"
    # Two rollbacks stop on purpose, one of them for low memory after 5 tries. A third one works at its third try.
    [ "$(grep -ac 'TXF undo failed' "$RUN/vm/serial.log")" = 2 ] || die "FAIL: not exactly two undo steps failed, see $RUN/vm/serial.log"
    [ "$(grep -ac 'TXF undo tried again' "$RUN/vm/serial.log")" = 6 ] || die "FAIL: not exactly six undo steps were tried again, see $RUN/vm/serial.log"
    # The second start leaves both stopped rollbacks alone.
    [ "$(grep -ac 'TXF failed folder left alone' "$RUN/vm/serial.log")" = 2 ] || die "FAIL: the second start did not leave both failed undo folders alone"
fi
if on_btrfs "$VM"; then
    "$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: transactions"
