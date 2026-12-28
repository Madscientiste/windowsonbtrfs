#!/usr/bin/env bash
# File transactions: a group of file changes that all happen, or none does.
# Passes when a commit leaves the same files as the changes without a transaction, and a rollback
# or a dead program leaves every file as it was. Run it on the NTFS VM too: it has to pass there.
# Usage: tests/transactions/test.sh VM
# TEST_BUILD=1 for a driver built with DEFINE=TXF_TEST: then no case may be skipped.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%H%M%S)-txf}"
mkdir -p "$RUN"
# The disks go when the test ends, the logs stay. KEEP=1 keeps the disks, to look at a failure.
trap '[ -n "${KEEP:-}" ] || rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm" "$RUN/data.img" "$RUN/data-part.img" "$RUN"/restored.*' EXIT
# A second btrfs volume, which the job can lock and dismount. Windows without the driver leaves it alone.
# The job gets the released driver package too: it has the part that gives a btrfs volume its drive letter.
use_btrfs_progs
# Its files come from here: Windows has not read them, so its cache holds none of them open.
mkdir -p "$RUN/seed"
for name in lock dismount during; do
    head -c 13000 /dev/zero | tr '\0' "${name:0:1}" >"$RUN/seed/$name.txt"
done
truncate -s 1022M "$RUN/data-part.img"
mkfs.btrfs -q -L TXFDATA -U 5f3c1d2e-8a4b-4c6d-9e7f-0a1b2c3d4e5f --rootdir "$RUN/seed" "$RUN/data-part.img"
truncate -s 1G "$RUN/data.img"
printf 'label: gpt\nstart=2048, size=2093056, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n' | sfdisk --quiet "$RUN/data.img"
dd if="$RUN/data-part.img" of="$RUN/data.img" bs=1M seek=1 conv=notrunc,sparse status=none
# With a test build of the driver, the job leaves rollbacks that stopped and starts Windows a second time.
rm -rf "$RUN/job"
cp -r "$HERE/job" "$RUN/job"
pack_winbtrfs "$RUN/job/winbtrfs"
RUN_DIR="$RUN/vm" RUN_TIMEOUT=15m "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" "$RUN/data.img" >"$RUN/vm.log" 2>&1 ||
    die "FAIL: Windows is frozen or crashed; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/results.txt" || die "FAIL: see $RUN/vm/out"
[ ! -f "$RUN/vm/out/results2.txt" ] || tr -d '\r' <"$RUN/vm/out/results2.txt" >>"$RUN/results.txt"
cat "$RUN/results.txt"
! grep -q '^FAIL\|^undo folders left: .' "$RUN/results.txt" || die "FAIL: see above"
# A case may be skipped where it can't run. On btrfs those are only the ones that need a test build of the driver.
[ "$(grep -c '^PASS\|^SKIP' "$RUN/results.txt")" -ge 32 ] || die "FAIL: some cases did not run"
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
    # Three rollbacks stop on purpose, two of them for low memory after 5 tries: one on C:, and one on the
    # second volume, where the dismount comes in those tries. A fourth one works at its third try.
    [ "$(grep -ac 'TXF undo failed' "$RUN/vm/serial.log")" = 3 ] || die "FAIL: not exactly three undo steps failed, see $RUN/vm/serial.log"
    [ "$(grep -ac 'TXF undo tried again' "$RUN/vm/serial.log")" = 10 ] || die "FAIL: not exactly ten undo steps were tried again, see $RUN/vm/serial.log"
    # A mount leaves a stopped rollback alone: the second volume after its dismount, and all three at the second start.
    [ "$(grep -ac 'TXF failed folder left alone' "$RUN/vm/serial.log")" = 4 ] || die "FAIL: a mount did not leave a failed undo folder alone"
    # A file that a rollback gives its old blocks back gets their checksums too.
    ! grep -aq 'TXF file .* restored without checksums' "$RUN/vm/serial.log" || die "FAIL: a rollback left a file without checksums in memory"
fi
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
    dd if="$RUN/data.img" of="$RUN/data-part.img" bs=1M skip=1 count=1022 conv=sparse status=none
    btrfs check --readonly --check-data-csum "$RUN/data-part.img" >"$RUN/check-data.txt" 2>&1 ||
        die "FAIL: btrfs check of the second volume, see $RUN/check-data.txt"
    # Every transaction there ended in a rollback, so Linux must find its three files as it made them.
    RESTORED="$(mktemp -d -p "$RUN" restored.XXXX)"
    btrfs restore "$RUN/data-part.img" "$RESTORED" >"$RUN/restore.txt" 2>&1 || die "FAIL: see $RUN/restore.txt"
    for name in lock dismount during; do
        cmp -s "$RUN/seed/$name.txt" "$RESTORED/$name.txt" || die "FAIL: $name.txt on the second volume is not as Linux made it"
    done
fi
echo "PASS: transactions"
