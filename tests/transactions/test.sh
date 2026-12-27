#!/usr/bin/env bash
# File transactions: a group of file changes that all happen, or none does.
# Passes when a commit leaves the same files as the changes without a transaction, and a rollback
# or a dead program leaves every file as it was. Run it on the NTFS VM too: it has to pass there.
# Usage: tests/transactions/test.sh VM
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
[ "$(grep -c '^PASS' "$RUN/results.txt")" = 6 ] || die "FAIL: some cases did not run"
if [[ "$VM" == *btrfs* ]]; then
    "$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: transactions"
