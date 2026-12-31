#!/usr/bin/env bash
# Puts WoB Manager on a Windows that is on btrfs already, with its setup file. Then tests it with real snapshots: take,
# delete, the settings and keep, by its controls and by keyboard. Windows starts three times: the normal one, a snapshot from the boot menu, then the Windows that was kept.
# Passes when wob-snapshot.exe sees each change, the window never freezes, and the disk is clean after.
# Usage: tests/manager/test.sh VM      (a VM from tools/lab/update-driver.sh)
# Needs tools/lab/btrfs-progs/build.sh once. Pictures of the window go in vm/out in the run's folder.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/../snapshot-manager/starts.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-manager}"
mkdir -p "$RUN/job"
cp "$HERE/job/"*.ps1 "$HERE/../snapshot-attack/job/tool.ps1" "$RUN/job/"
WOB_VERSION=1.0.0 "$ROOT/apps/setup/build.sh" "$RUN/job/WoB-Manager-Setup.exe"
objdump -p "$RUN/job/WoB-Manager-Setup.exe" | sed -n 's/^\tDLL Name: //p' >"$RUN/job/libraries.txt"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
check first
# "Snapshots" is the last line of the menu, and its page opens on the newest one.
start second up ret ret
check second
start third ret
check third
echo "PASS: the window takes, deletes and keeps snapshots, and the disk is clean after each start"
