#!/usr/bin/env bash
# Make a base VM that uses our build of the btrfs driver, on top of one from lab/to-btrfs.sh.
# Usage: lab/patch-driver.sh VM   (needs lab/build-winbtrfs.sh first)
# Output: base VM named VM-patched. It only stores its difference with VM, so keep both.
set -euo pipefail
. "$(dirname "$0")/env.sh"
VM="${1:?usage: patch-driver.sh VM}"
BASE="$LAB/vms/$VM"
DST="$BASE-patched"
SYS="$LAB/winbtrfs/btrfs.sys"
[ -f "$BASE/freeldr.ini" ] || die "$VM was not made by lab/to-btrfs.sh"
[ -f "$SYS" ] || die "run lab/build-winbtrfs.sh first"
[ ! -e "$DST" ] || die "$DST already exists"

TMP="$(mktemp -d -p "$LAB" patch-driver.XXXX)"
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/job" "$TMP/new"
cp "$SYS" "$TMP/job/"
cat >"$TMP/job/run.ps1" <<'PS'
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
# The driver in use can't be replaced or renamed, so ours goes beside it.
$sys = 'C:\Windows\System32\drivers\btrfs-lab.sys'
Copy-Item "$job\btrfs.sys" $sys
if ((Get-FileHash $sys).Hash -ne (Get-FileHash "$job\btrfs.sys").Hash) { throw 'the copy differs' }
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs ImagePath 'system32\drivers\btrfs-lab.sys'
PS
HYPERV=0 RUN_DIR="$TMP/run" "$ROOT/lab/vm.sh" run "$VM" "$TMP/job"
tr -d '\0' <"$TMP/run/out/status.txt" | grep -q exit-ok || die "the driver was not installed"

mv "$TMP/run/disk.qcow2" "$TMP/run/vars.fd" "$TMP/run/tpm" "$TMP/new/"
cp "$BASE/os.txt" "$TMP/new/"
# Our build has a test signature, which Windows only accepts in test mode.
sed '/^SystemPath=/a Options=/TESTSIGNING' "$BASE/freeldr.ini" >"$TMP/new/freeldr.ini"
mv "$TMP/new" "$DST"
chmod a-w "$DST/disk.qcow2" "$DST/vars.fd"
"$ROOT/lab/update-quibble.sh" "$VM-patched"
echo "Base VM ready: $DST"
