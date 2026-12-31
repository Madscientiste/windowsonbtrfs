#!/usr/bin/env bash
# The boot log of seven starts, one after the other on the same disk (docs/boot-log.md):
#   1. Microsoft's loader starts Windows, with Secure Boot on when the VM has it.
#   2. After a made-up freeze in the log, the menu starts the older loader, and that one Microsoft's. Windows must come.
#   3. Our own loader starts Windows, with Secure Boot off.
#   4. A build of our loader hangs while it links file 20, and the power goes. The log must name that file.
#   5. The menu of that build starts our normal loader as the older one, without Microsoft's. Windows must come.
#   6. The firmware refuses three times to end for our loader, then agrees. Windows must come.
#   7. The firmware always refuses. The log must not leave it at "handed over to Windows".
# Usage: tests/boot-log/test.sh VM      (a VM with Windows on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
BASE="$LAB/vms/$VM"
on_btrfs "$VM" || die "$VM does not start from btrfs"
LOADER="$(loader_of "$VM")"
[ -f "$LOADER/boot.log" ] || die "the boot loader in $LOADER has no boot log: build it, or set BUILD"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-boot-log}"
name="bootlog-hang-$$"
pid=
cleanup() {
    [ -z "$pid" ] || ! kill -0 "$pid" 2>/dev/null || python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm" "$RUN/esp.raw" "$RUN/signed" \
        "$LAB/bootloader-$name" "$LAB/cache/bootloader-build-$name"
}
trap cleanup EXIT
mkdir -p "$RUN/vm" "$RUN/signed"

get_esp() {
    qemu-img convert -U -O raw --image-opts \
        "driver=raw,offset=$ESP_START,size=$ESP_SIZE,file.driver=qcow2,file.file.filename=$RUN/vm/disk.qcow2" "$RUN/esp.raw"
}
fsck_text() { sed '$d' <(fsck.fat -n "$RUN/esp.raw"); } # without the count of files
# install BUILD INI [OLDER [LOG]]: puts a loader and its menu on the boot partition of the run's disk, and makes a new job disk.
install() {
    get_esp
    put_quibble "$RUN/esp.raw" "$1" "$2"
    [ -z "${3:-}" ] || mcopy -o -i "$RUN/esp.raw" "$3/quibble.efi" ::/EFI/WindowsOnBtrfs/loader-old.efi
    [ -z "${4:-}" ] || mcopy -o -i "$RUN/esp.raw" "$4" ::/EFI/WindowsOnBtrfs/boot.log
    fsck_text >"$RUN/fsck.txt"
    qemu-io -f qcow2 -c "write -q -s $RUN/esp.raw $ESP_START $ESP_SIZE" "$RUN/vm/disk.qcow2"
    job_disk
}
# check START LINE... STEP: the log's block of that start must have each line, and end with the last one.
check() {
    get_esp
    fsck_text | diff "$RUN/fsck.txt" - || die "FAIL: start $1 damaged the boot partition"
    python3 "$HERE/bootlog.py" "$RUN/esp.raw" "$@" || die "FAIL: the log of start $1 is wrong"
}

qemu-img create -q -f qcow2 -b "$BASE/disk.qcow2" -F qcow2 "$RUN/vm/disk.qcow2"
cp -R "$BASE/vars.fd" "$BASE/tpm" "$RUN/vm/"
chmod u+w "$RUN/vm/vars.fd"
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
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >"$RUN/vm.log" 2>&1 || die "FAIL: Windows did not start, see $RUN/vm.log"
cat "$RUN/vm/out/results.txt"
check 1 "secure boot: $secure" "started by: microsoft" "handed over to Windows"

# start_older NAME: chooses the older loader in the menu, and waits until Windows has done its job.
start_older() {
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    python3 "$HERE/../snapshot/keys.py" "$RUN/vm" "$RUN/$1" up ret
    wait "$pid" || die "FAIL: Windows did not start by the older loader, see $RUN/vm.log"
    pid=
    mtype -i "$RUN/vm/job.img@@1M" ::/out/results.txt
}
mcopy -n -i "$RUN/esp.raw" ::/EFI/WindowsOnBtrfs/boot.log "$RUN/boot.log"
text="=== start 2 ===
$(grep -am 1 '^loader: ' "$RUN/boot.log")
   9.10 s  still busy with: a made-up file"
printf '%s\n%*s\n' "$text" $((2046 - ${#text})) '' |
    dd of="$RUN/boot.log" bs=2048 seek=2 conv=notrunc status=none
install "$build" "$BASE/freeldr.ini" "$build" "$RUN/boot.log"
start_older older-microsoft
check 3 "secure boot: $secure" "starting the older boot loader"
check 4 "secure boot: $secure" "started by: microsoft" "handed over to Windows"

sed 's# */MSLOADER##' "$BASE/freeldr.ini" >"$RUN/freeldr.ini"
if [ "$secure" = on ]; then
    find_ovmf
    cp "$OVMF_VARS" "$RUN/vm/vars.fd"
    rm "$RUN/vm/secure-boot"
fi
install "$LOADER" "$RUN/freeldr.ini"
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "FAIL: Windows did not start by our own loader, see $RUN/vm.log"
mtype -i "$RUN/vm/job.img@@1M" ::/out/results.txt
check 5 "secure boot: off" "started by: own" "handed over to Windows"

# start_until TEXT: starts the VM, and takes its power away once the log has that text.
start_until() {
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    for _ in $(seq 60); do
        sleep 2
        get_esp
        ! grep -q "$1" <(mtype -i "$RUN/esp.raw" ::/EFI/WindowsOnBtrfs/boot.log 2>/dev/null) || break
    done
    python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit
    wait "$pid" || true
    pid=
}
BUILD="$name" DEFINE=TEST_FREEZE=20 "$ROOT/system/bootloader/build.sh"
install "$LAB/bootloader-$name" "$RUN/freeldr.ini" "$LOADER"
start_until 'linking file 20, '
check 6 "started by: own" "still busy with: linking file 20, "

job_disk
start_older older-own
check 7 "starting the older boot loader"
check 8 "started by: own" "handed over to Windows"

BUILD="$name" DEFINE=TEST_EXIT=3 "$ROOT/system/bootloader/build.sh"
install "$LAB/bootloader-$name" "$RUN/freeldr.ini"
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "FAIL: Windows did not start after three refusals, see $RUN/vm.log"
mtype -i "$RUN/vm/job.img@@1M" ::/out/results.txt
check 9 "started by: own" "handed over to Windows"

BUILD="$name" DEFINE=TEST_EXIT=99 "$ROOT/system/bootloader/build.sh"
install "$LAB/bootloader-$name" "$RUN/freeldr.ini"
start_until 'stopped: '
check 10 "error: boot returned EFI_INVALID_PARAMETER" "stopped: our own start of Windows failed"
echo "PASS"
