#!/usr/bin/env bash
# A build of our boot loader reads an address that does not exist, while it links file 20. The screen and the serial
# port must say where that happened and what the loader was busy with. Windows itself never starts.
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
    [ -z "$pid" ] || ! kill -0 "$pid" 2>/dev/null || python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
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
qemu-io -f qcow2 -c "write -q -s $RUN/esp.raw $ESP_START $ESP_SIZE" "$RUN/vm/disk.qcow2"

"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >"$RUN/vm.log" 2>&1 &
pid=$!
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
echo "PASS (screen: $RUN/screen.png)"
