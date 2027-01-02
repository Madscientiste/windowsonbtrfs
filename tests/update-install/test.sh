#!/usr/bin/env bash
# Tests how wob-update.exe installs a version. A small server in the VM plays GitHub, and throwaway keys sign.
# Windows starts six times: to give us its driver, to update, with the new version, with a driver that can't start, from
# the snapshot "Before the update", and after a partition before C: was deleted.
# Passes when a wrong release changes nothing, the new driver and programs run after a restart, the way back works, and a
# new boot loader lands on the right partition.
# Usage: tests/update-install/test.sh VM      (a VM from tools/lab/update-driver.sh)
# Needs tools/lab/btrfs-progs/build.sh once.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/../snapshot-manager/starts.sh"
. "$HERE/release.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-update-install}"
mkdir -p "$RUN/job"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cp "$HERE/job/run.ps1" "$HERE/../update/job/server.ps1" "$HERE/../snapshot-attack/job/tool.ps1" "$HERE/../manager/job/window.ps1" \
    "$RUN/job/"

if [ -e "$LAB/vms/$VM/secure-boot" ]; then
    cp "$LAB/cache/secure-boot/db.key" "$RUN/job/"
    cp "$LAB/cache/secure-boot/db.crt" "$RUN/job/db.pem"
fi
build_programs
RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1
check first
cp "$RUN/vm/out/btrfs.sys" "$RUN/new/running.sys"
mkdir "$TMP/stranger"
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=Someone else" -addext extendedKeyUsage=codeSigning \
    -keyout "$TMP/stranger/key.pem" -out "$TMP/stranger/cert.pem" 2>/dev/null
python3 -I "$HERE/break.py" "$RUN/new/running.sys" "$RUN/new/no-start.sys"
sign_driver "$LAB/cache/test-signing" running.sys good.sys 0.2.0
sign_driver "$LAB/cache/test-signing" no-start.sys bad.sys 0.3.0
sign_driver "$TMP/stranger" running.sys stranger.sys 0.2.3
release 0.2.0 good.sys
release 0.2.1 good.sys
printf X | dd of="$RUN/releases/v0.2.1/btrfs.sys" bs=1 seek=9999 conv=notrunc status=none
release 0.2.2 good.sys
truncate -s -1 "$RUN/releases/v0.2.2/wob-manager.exe"
release 0.2.3 stranger.sys
# The text and its checksums are right here, but the driver changed after it was signed.
cp "$RUN/new/good.sys" "$RUN/new/damaged.sys"
printf X | dd of="$RUN/new/damaged.sys" bs=1 seek=9999 conv=notrunc status=none
release 0.2.4 damaged.sys
release 0.3.0 bad.sys
# Nothing starts this boot loader, so any program does.
release 0.4.0 good.sys wob-snapshot.exe
give_releases 0.2.0 0.2.1 0.2.2 0.2.3 0.2.4 0.3.0

start second
check second
start third
check third
# Windows can't open its disk without a driver, so it stops with a blue screen and restarts, again and again. The second
# start of the boot loader shows it.
(start broken) &
broken=$!
for _ in $(seq 600); do
    sleep 1
    [ "$(grep -ac '^LOADER-START' "$RUN/vm/serial.log")" -lt 2 ] || break
done
python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
wait "$broken" || true
[ "$(grep -ac '^LOADER-START' "$RUN/vm/serial.log")" -ge 2 ] || die "FAIL: Windows did not stop on the new driver, see $RUN/vm.log"
# "Snapshots" is the last line of the menu, and its page opens on the newest one.
start fourth up ret ret
check fourth
# The partitions behind it keep their numbers.
PART=disk WRITE=1 "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" sfdisk --quiet --delete {} 2
start fifth
check fifth
echo "PASS: only a right release is installed, it runs after a restart, and its snapshot brings the old one back"
