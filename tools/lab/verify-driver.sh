#!/usr/bin/env bash
# Make a base VM where Windows watches our btrfs driver (Microsoft's Driver Verifier). Windows then stops
# at once when the driver uses memory that isn't its own, or leaks some. Run any test on that VM.
# Usage: tools/lab/verify-driver.sh VM     (a VM from tools/lab/update-driver.sh)
# BUILD=NAME replaces the VM that the same BUILD made before.
# Output: base VM named VM-verify. It is slower, and only stores its difference with VM, so keep both.
set -euo pipefail
. "$(dirname "$0")/env.sh"
VM="${1:?usage: verify-driver.sh VM}"
BASE="$LAB/vms/$VM"
DST="$BASE-verify"
[ -f "$BASE/freeldr.ini" ] || die "$VM was not made by tools/lab/update-driver.sh"
can_replace "$VM-verify"

TMP="$(mktemp -d -p "$LAB" verify-driver.XXXX)"
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/job" "$TMP/new"
cat >"$TMP/job/run.ps1" <<'PS'
param([string]$Out)
$ErrorActionPreference = 'Stop'
$driver = Split-Path -Leaf (Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs).ImagePath
$key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'
Set-ItemProperty $key VerifyDrivers $driver
# 1: a guarded page for each piece of memory. 8: leaks.
Set-ItemProperty $key VerifyDriverLevel 9 -Type DWord
PS
HYPERV=0 RUN_DIR="$TMP/run" "$ROOT/tools/lab/vm.sh" run "$VM" "$TMP/job"
tr -d '\0' <"$TMP/run/out/status.txt" | grep -q exit-ok || die "the setting was not made"

mv "$TMP/run/disk.qcow2" "$TMP/run/vars.fd" "$TMP/run/tpm" "$TMP/new/"
cp "$BASE/os.txt" "$BASE/freeldr.ini" "$TMP/new/"
[ -z "${BUILD:-}" ] || { echo "$BUILD" >"$TMP/new/build" && make_room "$VM-verify"; }
mv -T "$TMP/new" "$DST"
chmod a-w "$DST/disk.qcow2" "$DST/vars.fd"
echo "Base VM ready: $DST"
