#!/usr/bin/env bash
# Tests wob-snapshot.exe: take, list, the daily run and its task, delete, and keep. Windows starts three times: the normal
# one, a daily snapshot from the boot menu, and then the Windows that was kept.
# Passes when each step does what it says, nothing else is deleted, the menu leaves out a system that a normal user made,
# and the disk is clean after.
# Usage: tests/snapshot-manager/test.sh VM      (a VM from tools/lab/update-driver.sh)
# Needs tools/lab/btrfs-progs/build.sh once.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/starts.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-snapshot-manager}"
mkdir -p "$RUN/job"
cp "$HERE/job/"*.ps1 "$HERE/../snapshot-attack/job/"{tool.ps1,btrfs.cs} "$RUN/job/"
"$ROOT/apps/recovery/build.sh" "$RUN/job/wob-snapshot.exe"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
check first
# "Snapshots" is the last line of the menu, and its page opens on the newest one: the daily one that the task took. The
# one of the user "bob" has a newer date.
start second up ret ret
check second
start third ret
check third
echo "PASS: snapshots are taken, listed, deleted and kept, and the disk is clean after each start"
