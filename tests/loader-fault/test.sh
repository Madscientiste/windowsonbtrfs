#!/usr/bin/env bash
# What our boot loader does when it can't start Windows. Windows itself never starts here.
# - Fault: the loader reads an address that does not exist, while it links file 20. The serial port must say where that
#   happened and what the loader was busy with. The screen shows the same, but only a person can check the picture.
# - Way back: the Windows folder does not exist. After a key at the error, the firmware must go on with its own menu.
# Usage: tests/loader-fault/test.sh VM      (a VM with Windows on btrfs)
# The screen goes in the run's folder. The VM's disks are removed at the end.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
BASE="$LAB/vms/$VM"
[ -f "$BASE/freeldr.ini" ] || die "$VM does not start from btrfs"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-loader-fault}"
mkdir -p "$RUN/vm"
name="fault-test-$$" # its own, or the build of another checkout gets in the way
pid=
cleanup() {
    [ -z "$pid" ] || ! kill -0 "$pid" 2>/dev/null || qmp quit || true
    rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm" "$RUN/esp.raw" "$RUN/signed" \
        "$LAB/bootloader-$name" "$LAB/cache/bootloader-build-$name"
}
trap cleanup EXIT

BUILD="$name" DEFINE=TEST_FAULT=20 "$ROOT/system/bootloader/build.sh"
loader="$LAB/bootloader-$name"
if [ -e "$BASE/secure-boot" ]; then
    "$ROOT/tools/lab/sign-efi.sh" "$loader" "$RUN/signed"
    loader="$RUN/signed"
    cp "$BASE/secure-boot" "$RUN/vm/"
fi
qemu-img create -q -f qcow2 -b "$BASE/disk.qcow2" -F qcow2 "$RUN/vm/disk.qcow2"
cp "$BASE/vars.fd" "$RUN/vm/vars.fd"
chmod u+w "$RUN/vm/vars.fd"
[ ! -d "$BASE/tpm" ] || cp -r "$BASE/tpm" "$RUN/vm/"
truncate -s 1M "$RUN/vm/job.img"
find_windows "$RUN/vm/disk.qcow2"
qemu-img convert -O raw --image-opts \
    "driver=raw,offset=$ESP_START,size=$ESP_SIZE,file.driver=qcow2,file.file.filename=$RUN/vm/disk.qcow2" "$RUN/esp.raw"
sed 's# */MSLOADER##' "$BASE/freeldr.ini" >"$RUN/freeldr.ini" # our own start, not Microsoft's
put_quibble "$RUN/esp.raw" "$loader" "$RUN/freeldr.ini"
start() {
    qemu-io -f qcow2 -c "write -q -s $RUN/esp.raw $ESP_START $ESP_SIZE" "$RUN/vm/disk.qcow2"
    # A computer that resets stops here.
    QEMU_ARGS=-no-reboot "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >"$RUN/vm.log" 2>&1 &
    pid=$!
}
qmp() { python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" "$@"; }

start
for _ in $(seq 60); do
    ! grep -aq 'It was busy with' "$RUN/vm/serial.log" 2>/dev/null || break
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
done
sleep 2 # for the message on the screen
! kill -0 "$pid" 2>/dev/null || "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/screen.png" || true
tr -d '\0\r' <"$RUN/vm/serial.log" >"$RUN/serial.txt"
grep -aE '^The boot loader stopped: page fault at loader\+[0-9a-f]+, address 700000000000\.$' "$RUN/serial.txt" ||
    die "FAIL: the loader did not say where it stopped, see $RUN/serial.txt"
grep -aiE '^It was busy with: linking file 20, [^ ]+, to [^ ]+\.(exe|sys|dll)\.$' "$RUN/serial.txt" ||
    die "FAIL: the loader did not name its step, see $RUN/serial.txt"
qmp quit || true
wait "$pid" || true

sed -i 's/^\(SystemPath=.*\)\\Windows/\1\\Missing/' "$RUN/freeldr.ini"
mcopy -o -i "$RUN/esp.raw" "$RUN/freeldr.ini" ::/EFI/WindowsOnBtrfs/freeldr.ini
start
for _ in $(seq 60); do
    sleep 1
    ! grep -aq 'Boot Manager' "$RUN/vm/serial.log" 2>/dev/null || break
    kill -0 "$pid" 2>/dev/null || die "FAIL: the computer reset when the loader gave up"
    # Enter starts Windows in the loader's menu, and leaves the error.
    ! grep -aq 'BdsDxe: starting' "$RUN/vm/serial.log" || qmp cmd send-key '{"keys": [{"type": "qcode", "data": "ret"}]}' >/dev/null || true
done
# The firmware's first line can still come just before a reset. Its menu can't.
grep -aq 'Boot Manager' "$RUN/vm/serial.log" || die "FAIL: the firmware's menu did not come, see $RUN/vm/serial.log"
echo "PASS (screen: $RUN/screen.png)"
