#!/usr/bin/env bash
# Updates the boot loader from Windows, with Secure Boot on. The key of the PC is on a Linux disk, as sbctl keeps it.
# Passes when nothing changes without the key, and Windows then starts with the new loader, signed with that key. After that
# start, "wob-update check" also puts it in the place of our older bootx64.efi, but never in the place of Microsoft's.
# Usage: tests/loader-update/test.sh VM      (a VM with Secure Boot from tools/lab/secure-boot.sh)
# The new loader is the build of BUILD=NAME, and has to be another one than the VM's.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
. "$HERE/pc.sh"
VM="${1:?usage: test.sh VM}"
NEW="$LAB/bootloader${BUILD:+-$BUILD}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-loader-update}"
PC="$LAB/vms/$VM-with-key" # the same VM, and its firmware also trusts the new key
mkdir -p "$RUN/job"
mkdir "$PC"
trap 'rm -rf "$PC" "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/linux.img" "$RUN/linux"' EXIT

pc_with_key "$VM" "$VM-with-key" "$RUN"

TESTS=1 "$ROOT/apps/updater/build.sh" "$RUN/job/loader-test.exe"
"$ROOT/apps/updater/build.sh" "$RUN/job/wob-update.exe"
cp "$HERE/job/run.ps1" "$RUN/job/"
cp "$NEW/quibble.efi" "$RUN/job/loader.efi"
cp "$NEW/btrfs.efi" "$RUN/job/"
loader_version "$NEW/quibble.efi" >"$RUN/job/version.txt"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM-with-key" "$RUN/job" "$RUN/linux.img" >"$RUN/vm.log" 2>&1 ||
    die "Windows did not finish; see $RUN/vm.log"
tr -d '\r' <"$RUN/vm/out/results.txt" | tee "$RUN/results.txt"
grep -qx 'second done' "$RUN/results.txt" || die "FAIL: the second start did not finish"
! grep -q '^FAIL' "$RUN/results.txt" || die "FAIL: see above"
echo "PASS: Windows signed the new boot loader with the key of the PC, and started with it"
