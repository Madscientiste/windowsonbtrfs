#!/usr/bin/env bash
# Turns Windows' hypervisor on with Secure Boot on, by "wob-update hypervisor on". Windows starts eight times: to get the
# new boot loader, to turn it on, with it, with memory integrity, from the snapshot from before, to turn it off, without
# it, and with it once more.
# A partition before the boot partition was deleted, so the numbers have a gap. Microsoft's loader then tells Windows a wrong
# boot partition.
# Passes when Microsoft's loader starts Windows only while it is on, and our own loader starts everything else.
# Usage: tests/hypervisor/test.sh VM      (a VM with Secure Boot from tools/lab/secure-boot.sh)
# The new loader is the build of BUILD=NAME, and has to be another one than the VM's.
# KEEP=1 keeps the disk, the firmware's settings and the TPM of the last start, for another test on it.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
. "$HERE/../loader-update/pc.sh"
VM="${1:?usage: test.sh VM}"
NEW="$LAB/bootloader${BUILD:+-$BUILD}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-hypervisor}"
PC="$LAB/vms/$VM-with-key"
mkdir -p "$RUN/job"
mkdir "$PC"
end() {
    rm -rf "$RUN/linux.img" "$RUN/linux"
    [ -n "${KEEP:-}" ] || rm -rf "$PC" "$RUN/vm/disk.qcow2" "$RUN/vm/job.img"
}
trap end EXIT

pc_with_key "$VM" "$VM-with-key" "$RUN"
PART=disk WRITE=1 "$ROOT/tools/lab/check-disk.sh" "$PC/disk.qcow2" sfdisk --quiet --delete {} 2
TESTS=1 "$ROOT/apps/updater/build.sh" "$RUN/job/loader-test.exe"
"$ROOT/apps/updater/build.sh" "$RUN/job/wob-update.exe"
"$ROOT/apps/recovery/build.sh" "$RUN/job/wob-snapshot.exe"
"$ROOT/apps/logs/build.sh" >/dev/null
cp "$ROOT/target/x86_64-pc-windows-gnu/release/wob-logs.exe" "$RUN/job/"
cp "$HERE/job/run.ps1" "$HERE/../snapshot-attack/job/tool.ps1" "$NEW/btrfs.efi" "$RUN/job/"
cp "$NEW/quibble.efi" "$RUN/job/loader.efi"

NESTED=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM-with-key" "$RUN/job" "$RUN/linux.img" >"$RUN/vm.log" 2>&1 ||
    die "Windows did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
grep -qx 'last done' "$RUN/results.txt" || die "FAIL: the last start did not finish"
"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: see above"
echo "PASS: the hypervisor turns on and off with Secure Boot on, and a snapshot from before still starts"
