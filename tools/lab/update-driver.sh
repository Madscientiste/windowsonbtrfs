#!/usr/bin/env bash
# Make a base VM that uses our build of the btrfs driver, on top of one from tests/install/test.sh or tools/lab/to-btrfs.sh.
# Usage: tools/lab/update-driver.sh VM   (needs system/driver/build.sh and system/bootloader/build.sh first)
# BUILD=NAME takes the driver and the loader that were built with the same BUILD.
# DRIVER_DIR and LOADER_DIR take them from other folders.
# DRIVER_NAME gives the file a fixed name in Windows, for tools/lab/swap-driver.sh.
# Output: base VM named VM-patched, or VM-NAME with BUILD=NAME. It only stores its difference with VM, so keep both.
# With BUILD=NAME, running it again replaces that VM.
set -euo pipefail
. "$(dirname "$0")/env.sh"
VM="${1:?usage: update-driver.sh VM}"
BASE="$LAB/vms/$VM"
NEW_VM="$VM-${BUILD:-patched}"
DST="$LAB/vms/$NEW_VM"
SYS="${DRIVER_DIR:-$LAB/winbtrfs${BUILD:+-$BUILD}}/btrfs.sys"
[ -f "$BASE/freeldr.ini" ] || die "$VM has no freeldr.ini, so it does not start from btrfs"
[ -f "$SYS" ] || die "no driver at $SYS: run ${BUILD:+BUILD=$BUILD }system/driver/build.sh first"
LOADER="${LOADER_DIR:-$LAB/bootloader${BUILD:+-$BUILD}}/quibble.efi"
[ -f "$LOADER" ] || die "no boot loader at $LOADER: run ${BUILD:+BUILD=$BUILD }system/bootloader/build.sh first"
can_replace "$NEW_VM"

TMP="$(mktemp -d -p "$LAB" patch-driver.XXXX)"
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/job" "$TMP/new"
cp "$SYS" "$ROOT/tools/lab/answer/lab-runner.ps1" "$ROOT/tools/lab/loaded-driver.cs" "$TMP/job/"
[ -z "${DRIVER_NAME:-}" ] || echo "$DRIVER_NAME" >"$TMP/job/name.txt"
# With Secure Boot on, Windows accepts our build because of the policy on its boot partition, and refuses test mode.
[ ! -e "$BASE/secure-boot" ] || cp "$BASE/secure-boot" "$TMP/job/"
cat >"$TMP/job/run.ps1" <<'PS'
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
# The driver in use can't be replaced or renamed, so each build goes beside it, under its own name.
$name = "btrfs-lab-$((Get-FileHash "$job\btrfs.sys").Hash.Substring(0, 8)).sys"
if (Test-Path "$job\name.txt") { $name = Get-Content "$job\name.txt" }
$sys = "C:\Windows\System32\drivers\$name"
Copy-Item "$job\btrfs.sys" $sys
if ((Get-FileHash $sys).Hash -ne (Get-FileHash "$job\btrfs.sys").Hash) { throw 'the copy differs' }
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs ImagePath "system32\drivers\$name"
# The installer sets this too. Without it, Windows looks for its disk only once.
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\Pnp PollBootPartitionTimeout 30000 -Type DWord
# As the installer does: Microsoft's loader has to load the driver.
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs Start 0
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs Group 'Boot File System'
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs ObjectName '\FileSystem\CsvFs'
# The job runner then says which driver Windows has loaded.
Add-Type -Path "$job\loaded-driver.cs" -OutputAssembly C:\lab\loaded-driver.dll
# It came from a disc, so it is read-only.
Copy-Item -Force "$job\lab-runner.ps1" C:\lab\lab-runner.ps1
$settings = 'recoveryenabled no', 'bootstatuspolicy IgnoreAllFailures'
if (-not (Test-Path "$job\secure-boot")) { $settings += 'testsigning on' }
foreach ($setting in $settings) {
    cmd /c "bcdedit /set {current} $setting" | Out-File -Append "$Out\bcd.txt"
    if ($LASTEXITCODE) { throw "bcdedit refused $setting" }
}
PS
HYPERV=0 RUN_DIR="$TMP/run" "$ROOT/tools/lab/vm.sh" run "$VM" "$TMP/job"
tr -d '\0' <"$TMP/run/out/status.txt" | grep -q exit-ok || die "the driver was not installed"

mv "$TMP/run/disk.qcow2" "$TMP/run/vars.fd" "$TMP/run/tpm" "$TMP/new/"
[ -z "${BUILD:-}" ] || echo "$BUILD" >"$TMP/new/build"
if [ -e "$BASE/secure-boot" ]; then
    cp "$BASE/secure-boot" "$BASE/freeldr.ini" "$TMP/new/"
else
    # Our build has a test signature. Windows accepts it from the boot loader, but later only in test mode.
    # The backup entry stays on our own loader.
    sed '/^Options=\/TESTSIGNING/d; /^\[Backup\]/,$ s|^SystemPath=.*|&\nOptions=/TESTSIGNING|; t; /^SystemPath=/a Options=/TESTSIGNING /MSLOADER' "$BASE/freeldr.ini" >"$TMP/new/freeldr.ini"
fi
chmod a-w "$TMP/new/disk.qcow2" "$TMP/new/vars.fd"
[ -z "${DRIVER_NAME:-}" ] || cat "${LOADER%/*}"/{quibble,btrfs}.efi | sha256sum >"$TMP/new/loader" # so that a swap can keep it
# The new VM is not in .lab/vms yet, so the old one stays if this fails.
"$ROOT/tools/lab/update-bootloader.sh" "../$(basename "$TMP")/new"
cp "$BASE/os.txt" "$TMP/new/"
[ -z "${BUILD:-}" ] || make_room "$NEW_VM"
mv -T "$TMP/new" "$DST"
echo "Base VM ready: $DST"
