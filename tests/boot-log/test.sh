#!/usr/bin/env bash
# The boot log of three starts, one after the other on the same disk (docs/boot-log.md):
#   1. a normal start, with Microsoft's loader
#   2. the same Windows with our own loader, and Secure Boot the other way round when the VM allows it
#   3. a build of our loader that hangs while it links file 20: the log must name that file
# Usage: tests/boot-log/test.sh VM      (a VM with Windows on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
BASE="$LAB/vms/$VM"
on_btrfs "$VM" || die "$VM does not start from btrfs"
LOADER="${LOADER:-$LAB/bootloader${BUILD:+-$BUILD}}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-boot-log}"
mkdir -p "$RUN"
name="bootlog-hang-$$"
pid=
cleanup() {
    [ -z "$pid" ] || ! kill -0 "$pid" 2>/dev/null || python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm" "$RUN/esp.raw" "$RUN/signed" \
        "$LAB/bootloader-$name" "$LAB/cache/bootloader-build-$name"
}
trap cleanup EXIT

get_esp() {
    qemu-img convert -U -O raw --image-opts \
        "driver=raw,offset=$ESP_START,size=$ESP_SIZE,file.driver=qcow2,file.file.filename=$RUN/vm/disk.qcow2" "$RUN/esp.raw"
}
# install BUILD INI: puts a loader and its menu on the boot partition of the run's disk.
install() {
    get_esp
    put_quibble "$RUN/esp.raw" "$1" "$2"
    qemu-io -f qcow2 -c "write -q -s $RUN/esp.raw $ESP_START $ESP_SIZE" "$RUN/vm/disk.qcow2"
}
# check START LINE... STEP: the log's block of that start must have each line, and end with the last one.
check() {
    get_esp
    fsck.fat -n "$RUN/esp.raw" >"$RUN/fsck-$1.txt" || die "FAIL: the boot partition is damaged, see $RUN/fsck-$1.txt"
    python3 "$HERE/bootlog.py" "$RUN/esp.raw" "$@" || die "FAIL: the log of start $1 is wrong"
}

# "again" wants the files of an earlier run. This one never starts.
mkdir -p "$RUN/vm" "$RUN/signed"
qemu-img create -q -f qcow2 -b "$BASE/disk.qcow2" -F qcow2 "$RUN/vm/disk.qcow2"
cp "$BASE/vars.fd" "$RUN/vm/vars.fd"
chmod u+w "$RUN/vm/vars.fd"
cp -r "$BASE/tpm" "$RUN/vm/"
[ ! -e "$BASE/secure-boot" ] || cp "$BASE/secure-boot" "$RUN/vm/"
find_windows "$RUN/vm/disk.qcow2"

job_disk() {
    rm -f "$RUN/vm/job.img" "$RUN/vm/serial.log" "$RUN/vm/qmp.sock"
    truncate -s 64M "$RUN/vm/job.img"
    echo 'start=2048, type=c' | sfdisk --quiet "$RUN/vm/job.img"
    mformat -i "$RUN/vm/job.img@@1M" -F -v LABJOB -T 129024 ::
    mcopy -s -i "$RUN/vm/job.img@@1M" "$HERE/job" ::/job
}
secure=off build="$LOADER"
if [ -e "$BASE/secure-boot" ]; then
    secure=on build="$RUN/signed"
    "$ROOT/tools/lab/sign-efi.sh" "$LOADER" "$build"
fi

install "$build" "$BASE/freeldr.ini"
job_disk
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >"$RUN/vm.log" 2>&1 || die "FAIL: Windows did not start, see $RUN/vm.log"
cat "$RUN/vm/out/results.txt"
check 1 "secure boot: $secure" "started by: microsoft" "handed over to Windows"

sed 's# */MSLOADER##' "$BASE/freeldr.ini" >"$RUN/freeldr.ini"
if [ "$secure" = on ]; then
    find_ovmf
    cp "$OVMF_VARS" "$RUN/vm/vars.fd"
    rm "$RUN/vm/secure-boot"
fi
install "$LOADER" "$RUN/freeldr.ini"
job_disk
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "FAIL: Windows did not start by our own loader, see $RUN/vm.log"
mtype -i "$RUN/vm/job.img@@1M" ::/out/results.txt
check 2 "secure boot: off" "started by: own" "handed over to Windows"

BUILD="$name" DEFINE=TEST_FREEZE=20 "$ROOT/system/bootloader/build.sh"
install "$LAB/bootloader-$name" "$RUN/freeldr.ini"
job_disk
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
pid=$!
for _ in $(seq 60); do
    sleep 2
    get_esp
    ! mtype -i "$RUN/esp.raw" ::/EFI/WindowsOnBtrfs/boot.log 2>/dev/null | grep -q 'still busy' || break
done
python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit # the power goes
wait "$pid" || true
pid=
check 3 "started by: own" "still busy with: linking file 20, "
echo "PASS"
