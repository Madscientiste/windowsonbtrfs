#!/usr/bin/env bash
# Driver update test: tools/driver-update on a Windows whose own driver is the old one. In nine starts, Windows gets the new
# driver, hibernates with it, and goes back, from Windows and from Linux. One update ends in a power cut. After each start,
# Linux checks the whole disk.
# expected.txt has what Windows must say at each start.
# Usage: tests/driver-update/test.sh VM   (a VM on btrfs that can hibernate. Its driver is the old one.)
# NEW_DRIVER is the btrfs.sys to update to. Without it, that is the driver of the VM with another signature date and checksum.
# LOADER_DIR puts the boot loader of this folder in the VM first: quibble.efi and btrfs.efi, as in .lab/bootloader.
# NEW_LOADER_DIR tries a release that changes both: this loader comes first, then the driver, each with its own start. At the
# end, the old loader comes back under the new driver, then the old driver too. That takes two more starts.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-driver-update}"
TOOL="$ROOT/tools/driver-update"
BTRFS="$LAB/tools/btrfs-progs-lab/btrfs" # from tools/lab/btrfs-progs/build.sh
[ -x "$BTRFS" ] || BTRFS=btrfs
export RUN_TIMEOUT="${RUN_TIMEOUT:-10m}"
mkdir -p "$RUN"/{job/script,drivers,base,cut}
on_btrfs "$VM" || die "$VM does not start from btrfs"
cp "$HERE/job/run.ps1" "$ROOT/tools/lab/loaded-driver.cs" "$RUN/job/"
cp "$TOOL/update.ps1" "$RUN/job/script/"
job="$RUN/vm/job.img@@1M"

# loader FOLDER DIR: puts this boot loader on the disk in DIR.
loader() {
    LOADER_DIR="$1" "$ROOT/tools/lab/update-bootloader.sh" "$(realpath --relative-to="$(realpath "$LAB/vms")" "$2")"
    chmod u+w "$2/disk.qcow2"
}
cp "$HERE/expected.txt" "$RUN/"
[ -n "${NEW_LOADER_DIR:-}" ] || sed -i '/^1[01]:/d' "$RUN/expected.txt"
[ -z "${NEW_LOADER_DIR:-}" ] || [ -n "${LOADER_DIR:-}" ] || die "NEW_LOADER_DIR needs LOADER_DIR, to go back to"
if [ -n "${LOADER_DIR:-}" ]; then
    # The loader is written into the VM, so it gets a small one on top.
    cp -R "$LAB/vms/$VM"/{vars.fd,tpm,os.txt,freeldr.ini} "$RUN/base/"
    [ ! -e "$LAB/vms/$VM/secure-boot" ] || cp "$LAB/vms/$VM/secure-boot" "$RUN/base/"
    qemu-img create -q -f qcow2 -b "$LAB/vms/$VM/disk.qcow2" -F qcow2 "$RUN/base/disk.qcow2"
    loader "$LOADER_DIR" "$RUN/base"
    VM="$(realpath --relative-to="$(realpath "$LAB/vms")" "$RUN/base")"
fi

# start NAME COMMAND...: one start of the VM, until it is off. Then Linux checks the disk, and what Windows said so far.
start() {
    local name="$1"
    shift
    rm -f "$RUN/vm/qmp.sock" "$RUN/vm/serial.log"
    "$@" >>"$RUN/vm.log" 2>&1 || die "$name: Windows did not finish; see $RUN/vm.log"
    tr -d '\r' <"$RUN/vm/serial.log" >"$RUN/serial-$name.log"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$name.txt" 2>&1 ||
        die "FAIL: $name: btrfs check found errors, see $RUN/check-$name.txt"
    tr -d '\r' <"$RUN/vm/out/log.txt" >"$RUN/found.txt"
    head -n "$(wc -l <"$RUN/found.txt")" "$RUN/expected.txt" | diff - "$RUN/found.txt" ||
        die "FAIL: < is what was expected at start $name, > is what happened"
    echo "start $name: the disk is sound"
}
# next NAME: the job goes on with its next step.
next() {
    start "$1" env NEW_JOB=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
}
# cut NAME: like next, but the power goes as soon as the job waits for that. The new driver must then be on the disk.
cut() {
    while kill -0 $$ 2>/dev/null; do
        sleep 1
        [[ "$("$ROOT/tools/lab/files.sh" "$RUN/vm" job get out/log.txt 2>/dev/null | tr -d '\0')" != *"$1: waits for the power cut"* ]] || break
    done && python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit &
    # ASLEEP=1, because the job of this start never ends.
    start "$1" env NEW_JOB=1 ASLEEP=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
    local file
    file="Windows/System32/drivers/$(tr -d '\r' <"$RUN/new.txt" | tail -n 1)"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" "$BTRFS" restore --path-regex "^/(|Windows(|/System32(|/drivers(|/${file##*/}))))$" {} "$RUN/cut" >>"$RUN/vm.log" 2>&1
    cmp -s "$RUN/cut/$file" "$RUN/new/btrfs.sys" ||
        die "FAIL: after the power cut, $(tr -dc '\0' <"$RUN/cut/$file" | wc -c) bytes of the new driver are zero, of $(stat -c %s "$RUN/cut/$file")"
}
# from_linux WORD: the way back from Linux must answer with a line that starts with WORD.
from_linux() {
    FILE="$TOOL/back-from-linux.sh" "$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$HERE/linux.sh" >"$RUN/linux-$1.txt" 2>&1 || true
    grep -a "^$1: " "$RUN/linux-$1.txt" || die "FAIL: back-from-linux.sh did not say $1, see $RUN/linux-$1.txt"
}
# folder NAME DRIVER: an update as a person makes it, with this driver.
folder() {
    mkdir "$RUN/$1"
    cp "$TOOL/update.ps1" "$RUN/$1/"
    cp "$2" "$RUN/$1/btrfs.sys"
    (cd "$RUN/$1" && sha256sum btrfs.sys >SHA256SUMS)
}

start 1 env RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job"

# A driver with the signature of someone else, one that changed after its signature, a third one, and the new one when there is none.
cp "$RUN/vm/out/old.sys" "$RUN/drivers/"
[ -z "${NEW_DRIVER:-}" ] || cp "$NEW_DRIVER" "$RUN/drivers/new.sys"
docker build -q -t lab-winbtrfs "$ROOT/system/driver" >/dev/null
docker run --rm --network none --user "$(id -u):$(id -g)" -v "$RUN/drivers:/drivers" -v "$LAB/cache/test-signing:/key:ro" \
    lab-winbtrfs bash -euc '
    cd /drivers
    sign() { osslsigncode sign -ph -h sha256 -n "$2" -certs "$1/cert.pem" -key "$1/key.pem" -in old.sys -out "$2"; }
    [ -f new.sys ] || sign /key new.sys
    sign /key third.sys
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=Stranger" -addext extendedKeyUsage=codeSigning \
        -keyout /tmp/key.pem -out /tmp/cert.pem 2>/dev/null
    sign /tmp stranger.sys' >"$RUN/sign.log" 2>&1 || die "can't sign the drivers, see $RUN/sign.log"
folder new "$RUN/drivers/new.sys"
folder third "$RUN/drivers/third.sys"
python3 -c 'import sys; d = bytearray(open(sys.argv[1], "rb").read()); d[len(d) // 2] ^= 1; open(sys.argv[2], "wb").write(d)' \
    "$RUN"/drivers/{new,changed}.sys
folder changed "$RUN/drivers/changed.sys"
folder stranger "$RUN/drivers/stranger.sys"
folder damaged "$RUN/drivers/new.sys"
printf x >>"$RUN/damaged/btrfs.sys"
sum="$(sha256sum <"$RUN/drivers/new.sys" | cut -c 1-64)"
name="${sum:0:8}"
printf '%s\r\n' "$sum" "btrfs-${name^^}.sys" >"$RUN/new.txt"
mcopy -s -i "$job" "$RUN"/{new,third,changed,stranger,damaged,new.txt} ::/job/
echo "old driver: $(sha256sum <"$RUN/drivers/old.sys" | cut -c 1-8), new driver: $name"

if [ -n "${NEW_LOADER_DIR:-}" ]; then
    cp "$RUN/base/freeldr.ini" "$RUN/vm/"
    loader "$NEW_LOADER_DIR" "$RUN/vm"
fi
next 2
start 3-asleep env NEW_JOB=1 ASLEEP=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
header="$("$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" python3 -I "$HERE/../hibernate/header.py" "$BTRFS" {})"
[ "$header" = HIBR ] || die "FAIL: Windows did not hibernate"
start 3-awake "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
for step in 4 5 6; do next "$step"; done
from_linux DONE
next 7
from_linux STOPPED
cut 8
next 9
if [ -n "${NEW_LOADER_DIR:-}" ]; then
    loader "$LOADER_DIR" "$RUN/vm"
    next 10
    next 11
fi
diff "$RUN/expected.txt" "$RUN/found.txt" || die "FAIL: < is what was expected, > is what happened"
echo "PASS: driver update"
