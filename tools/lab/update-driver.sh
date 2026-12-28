#!/usr/bin/env bash
# Make a base VM that uses our build of the btrfs driver, on top of one from tests/install/test.sh or tools/lab/to-btrfs.sh.
# Usage: tools/lab/update-driver.sh VM [--experimental]   (needs system/driver/build.sh first, with the same option)
# BUILD=NAME takes the driver and the loader that were built with the same BUILD.
# Output: base VM named VM-patched, or VM-patched-experimental. It only stores its difference with VM, so keep both.
set -euo pipefail
. "$(dirname "$0")/env.sh"
VM="${1:?usage: update-driver.sh VM [--experimental]}"
set -- "$VM" "${2:-}"
BASE="$LAB/vms/$VM"
DST="$BASE-patched${2#-}"
SYS="$LAB/winbtrfs${2#-}${BUILD:+-$BUILD}/btrfs.sys"
[ -f "$BASE/freeldr.ini" ] || die "$VM has no freeldr.ini, so it does not start from btrfs"
[ -f "$SYS" ] || die "run system/driver/build.sh first"
[ ! -e "$DST" ] || die "$DST already exists"

TMP="$(mktemp -d -p "$LAB" patch-driver.XXXX)"
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/job" "$TMP/new"
cp "$SYS" "$TMP/job/"
cat >"$TMP/job/run.ps1" <<'PS'
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
# The driver in use can't be replaced or renamed, so each build goes beside it, under its own name.
$name = "btrfs-lab-$((Get-FileHash "$job\btrfs.sys").Hash.Substring(0, 8)).sys"
$sys = "C:\Windows\System32\drivers\$name"
Copy-Item "$job\btrfs.sys" $sys
if ((Get-FileHash $sys).Hash -ne (Get-FileHash "$job\btrfs.sys").Hash) { throw 'the copy differs' }
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs ImagePath "system32\drivers\$name"
# The installer sets this too. Without it, Windows looks for its disk only once.
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\Pnp PollBootPartitionTimeout 30000 -Type DWord
# As the installer does: Microsoft's loader has to load the driver, and accepts its test signature only in test mode.
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs Start 0
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs Group 'Boot File System'
foreach ($setting in 'testsigning on', 'recoveryenabled no', 'bootstatuspolicy IgnoreAllFailures') {
    cmd /c "bcdedit /set {current} $setting" | Out-File -Append "$Out\bcd.txt"
    if ($LASTEXITCODE) { throw "bcdedit refused $setting" }
}
PS
HYPERV=0 RUN_DIR="$TMP/run" "$ROOT/tools/lab/vm.sh" run "$VM" "$TMP/job"
tr -d '\0' <"$TMP/run/out/status.txt" | grep -q exit-ok || die "the driver was not installed"

mv "$TMP/run/disk.qcow2" "$TMP/run/vars.fd" "$TMP/run/tpm" "$TMP/new/"
cp "$BASE/os.txt" "$TMP/new/"
# Our build has a test signature. Windows accepts it from the boot loader, but later only in test mode.
# The backup entry stays on our own loader.
sed '/^Options=\/TESTSIGNING/d; /^\[Backup\]/,$ s|^SystemPath=.*|&\nOptions=/TESTSIGNING|; t; /^SystemPath=/a Options=/TESTSIGNING /MSLOADER' "$BASE/freeldr.ini" >"$TMP/new/freeldr.ini"
mv "$TMP/new" "$DST"
chmod a-w "$DST/disk.qcow2" "$DST/vars.fd"
"$ROOT/tools/lab/update-bootloader.sh" "$(basename "$DST")"
echo "Base VM ready: $DST"
