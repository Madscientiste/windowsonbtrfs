#!/usr/bin/env bash
# Tries a whole release as one user has it, before the maintainer makes a real one. tools/release-files.sh makes the real
# files, a throwaway key signs them, and a small server in the VM plays GitHub. The boot loader of the VM stays.
# Windows starts four times: with its old driver, with the new one, out of hibernation, and from "Before the update".
# Passes when the setup file and the button bring the new driver, it takes a snapshot and hibernates with this boot loader,
# and the snapshot from before the update runs the old driver, which gets the same offer again.
# Usage: tests/first-release/test.sh VM      (a VM with the driver and the boot loader that people have now)
# Needs tools/lab/btrfs-progs/build.sh and system/bootloader/build.sh once.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/../snapshot-manager/starts.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-first-release}"
VERSION=1.0.0
mkdir -p "$RUN/release" "$RUN/job/releases/v$VERSION"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cp "$HERE/job/run.ps1" "$HERE/../update/job/server.ps1" "$HERE/../snapshot-attack/job/tool.ps1" "$HERE/../manager/job/window.ps1" \
    "$RUN/job/"

SIGN="$HERE/../update/sign.py"
WOB_UPDATE_TEST_KEY="$("$SIGN" key "$TMP/key.pem")"
export WOB_UPDATE_TEST_KEY WOB_UPDATE_TEST_SERVER=8080
echo 'The first version with updates.' >"$RUN/release/changes.txt"
"$ROOT/tools/release-files.sh" "$VERSION" "$RUN/release"
"$SIGN" sign "$TMP/key.pem" "$RUN/release/files/update.json"
mv "$RUN/release/files/WoB-Manager-Setup.exe" "$RUN/job/"
cp "$RUN/release/files/"*.{exe,sys,json,minisig} "$RUN/job/releases/v$VERSION/"
echo "$VERSION" >"$RUN/job/list.txt"

# The window restarts Windows in the middle, and the job goes on there. Then it sleeps, and goes on when Windows wakes up.
ASLEEP=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
grep -q '^going to sleep' "$RUN/vm/out/results.txt" || die "FAIL: Windows did not fall asleep, see $RUN/vm.log"
start third
check second
# "Snapshots" is the last line of the menu. The newest one is from after the update.
start fourth up ret down ret
check fourth
echo "PASS: a user gets the new driver with two clicks, and can go back"
