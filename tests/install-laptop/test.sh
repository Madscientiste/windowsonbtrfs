#!/usr/bin/env bash
# Installs Windows on btrfs on a laptop with two disks and two systems:
#   disk 0: free space where an NTFS partition was, and the current Windows on NTFS
#   disk 1: an Arch Linux on one btrfs over two partitions, swap, and the only boot partition, which both systems share
# The new Windows must reach the desktop from its own boot entry. The Linux must not change, and the old Windows must start.
# Limine must still start the Linux after the installation, and no Windows may put itself in front of it.
# Usage: tests/install-laptop/test.sh [VM]     (needs apps/installer/build.sh first)
#   VM: the base VM that plays the current Windows, win11 by default
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
find_ovmf
use_btrfs_progs
STICK="$LAB/installer/stick.img"
[ -f "$STICK" ] || die "run apps/installer/build.sh first"
BASE="$LAB/vms/${1:-win11}"
[ -f "$BASE/os.txt" ] || die "no finished base VM at $BASE"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-install-laptop}"
mkdir -p "$RUN/vm"
TMP="$(mktemp -d -p "$RUN")"
name="install-laptop-$$"
DAEMON=
stop_daemon() {
    [ -n "$DAEMON" ] || return 0
    kill "$DAEMON"
    wait "$DAEMON" || true
    DAEMON=
}
trap 'stop_daemon; rm -rf "$TMP"; [ ! -L "$LAB/vms/$name" ] || unlink "$LAB/vms/$name"' EXIT
MIB=$((1 << 20))
one="$RUN/vm/disk.qcow2"
two="$RUN/vm/disk2.qcow2"
export DISK_BUS=nvme DISK2="$two"

# part DISK START SIZE FILE: copies a part of a VM's disk to a file.
part() {
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=$2,size=$3,file.driver=qcow2,file.file.filename=$1" "$4"
}

# Disk 0: the base VM's disk with 64 GiB more, which start with what is left of an NTFS partition.
SIZE="$(qemu-img info --output=json "$BASE/disk.qcow2" | jq '."virtual-size"')"
part "$BASE/disk.qcow2" 0 "$MIB" "$TMP/table"
truncate -s "$SIZE" "$TMP/table"
read -r BOOT_START BOOT_SIZE BOOT_ID < <(sfdisk --json "$TMP/table" 2>/dev/null |
    jq -r '.partitiontable.partitions[] | select(.type | startswith("C12A7328")) | "\(.start * 512) \(.size * 512) \(.uuid)"')
part "$BASE/disk.qcow2" "$BOOT_START" "$BOOT_SIZE" "$TMP/esp.raw"
qemu-img create -q -f qcow2 -b "$BASE/disk.qcow2" -F qcow2 "$one" "$((SIZE + (64 << 30)))"
touch "$TMP/one"
without_place qemu-storage-daemon --blockdev "driver=file,node-name=file,filename=$one" \
    --blockdev driver=qcow2,node-name=disk,file=file \
    --export "type=fuse,id=e,node-name=disk,mountpoint=$TMP/one,writable=on" >"$TMP/daemon.log" 2>&1 &
DAEMON=$!
for _ in $(seq 50); do
    [ "$(stat -c %s "$TMP/one")" != "$((SIZE + (64 << 30)))" ] || break
    sleep 0.1
done
sgdisk -e -d 1 "$TMP/one" >/dev/null # its boot partition moves to disk 1
OLD="$(sfdisk --json "$TMP/one" | jq '[.partitiontable.partitions[] | select(.type | startswith("EBD0A0A2"))][0].start * 512')"
FREE="$(sfdisk --json "$TMP/one" | jq '[.partitiontable.partitions[] | (.start + .size) * 512] | max')"
FREE=$(((FREE + MIB - 1) / MIB * MIB))
dd if="$TMP/one" of="$TMP/ntfs" bs=1M iflag=skip_bytes skip="$OLD" count=64 status=none
dd if="$TMP/ntfs" of="$TMP/one" bs=1M oflag=seek_bytes seek="$FREE" conv=notrunc status=none
stop_daemon

# Disk 1. The boot partition keeps its unique number, because the firmware and the old Windows look for it.
truncate -s 3500M "$TMP/two.raw"
sfdisk -q "$TMP/two.raw" <<PARTITIONS
label: gpt
1: start=1MiB, size=16MiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7
2: start=17MiB, size=1280MiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4
5: start=1297MiB, size=1280MiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4
3: start=2577MiB, size=256MiB, type=0657FD6D-A4AB-43C4-84E5-0933C84B4F4F
4: start=2833MiB, size=512MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=$BOOT_ID
PARTITIONS
ESP=$((2833 * MIB))
mformat -i "$TMP/two.raw@@$ESP" -F -v ARCH -T $((512 * 2048)) ::
mkdir "$TMP/files"
mcopy -s -i "$TMP/esp.raw" ::/ "$TMP/files/"
fetch https://raw.githubusercontent.com/limine-bootloader/limine/v11.4.1-binary/BOOTX64.EFI \
    333f7a69379b1f47e019be215885cdc078b9edd6e9255cbe2f706d6c5ec0ef06 "$LAB/cache/limine/limine-11.4.1.efi"
"$ROOT/tools/lab/linux-vm.sh" prepare
mkdir -p "$TMP/files/EFI/limine" "$TMP/first"
cp "$LAB/cache/limine/limine-11.4.1.efi" "$TMP/files/EFI/limine/limine.efi"
cp "$HERE/limine.conf" "$TMP/files/EFI/limine/"
cp "$LAB/cache/linux-vm-2/vmlinuz" "$TMP/files/vmlinuz-linux"
install -m 755 "$HERE/start-init.sh" "$TMP/first/init"
(cat "$LAB/cache/linux-vm-2/base.cpio" && cd "$TMP/first" && echo init | cpio -o -H newc --quiet) >"$TMP/files/initramfs-linux.img"
mcopy -s -i "$TMP/two.raw@@$ESP" "$TMP/files"/* ::/
truncate -s 1280M "$TMP/root1.raw" "$TMP/root2.raw"
mkfs.btrfs -q -L arch -d single -m dup "$TMP/root1.raw" "$TMP/root2.raw" 2>/dev/null
dd if="$TMP/root2.raw" of="$TMP/two.raw" bs=1M seek=17 conv=notrunc,sparse status=none
dd if="$TMP/root1.raw" of="$TMP/two.raw" bs=1M seek=1297 conv=notrunc,sparse status=none
qemu-img convert -O qcow2 "$TMP/two.raw" "$two"
sed 's/vda3/vda5/g' "$HERE/../install/linux.sh" >"$TMP/linux.sh"
"$ROOT/tools/lab/linux-vm.sh" "$two" "$TMP/linux.sh" >"$RUN/linux.log" 2>&1 || true
grep -aq '^READY' "$RUN/linux.log" || die "the Linux did not write its files, see $RUN/linux.log"

# Everything in front of the boot partition: the partition table, the Linux and its swap.
linux_hash() {
    part "$two" 0 "$ESP" "$TMP/linux.part"
    sha256sum <"$TMP/linux.part"
}
# Windows keeps its own copy of the computer's boot entries in the file BCD, and refreshes it at each start. So that
# file and its logs may change. The old Windows has to start from it at the end. Windows also adds an empty folder
# "System Volume Information" to each disk it sees.
boot_files() {
    local dir
    dir="$(mktemp -d -p "$TMP")"
    part "$two" "$ESP" "$((512 * MIB))" "$TMP/linux.boot"
    mcopy -s -i "$TMP/linux.boot" ::/ "$dir/"
    (cd "$dir" && find . -path './System Volume Information' -prune -o -type d -print -o -type f -printf '%p %s\n' ! -name 'BCD*' -exec sha256sum {} + | grep -v '/BCD' | sort)
}
# same WHEN: stops when disk 1 is not as it was before the installation.
same() {
    [ "$before" = "$(linux_hash)" ] || die "FAIL: the Linux has changed $1"
    boot_files >"$RUN/boot-files-now.txt"
    diff "$RUN/boot-files.txt" "$RUN/boot-files-now.txt" || die "FAIL: the shared boot partition has changed $1"
}
before="$(linux_hash)"
boot_files >"$RUN/boot-files.txt"

# The stick, with the lab's answers to Windows' questions.
stick="$TMP/stick.img"
cp --reflink=auto "$STICK" "$stick"
printf '%s\r\n' "@\"%~dp0wob-install.exe\" disks --json >\"%~dp0disks.json\"" \
    "@for %%d in (0 1 2) do @if not exist %~dp0done \"%~dp0wob-install.exe\" install --disk %%d --free-space $FREE && echo x>%~dp0done" '@wpeutil shutdown' >"$TMP/start.cmd"
mcopy -o -i "$stick@@1M" "$TMP/start.cmd" ::/wob/
mcopy -o -i "$stick@@1M" "$ROOT/tools/lab/answer/autounattend.xml" ::/wob/unattend.xml
mmd -i "$stick@@1M" ::/wob/extra
mcopy -i "$stick@@1M" "$ROOT"/tools/lab/answer/{specialize,finish,lab-runner}.ps1 ::/wob/extra/

echo "Installing. Watch: VNC 127.0.0.1:$((5900 + ${VNC:-1}))"
fw_vars() { uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars -i "$@" 2>/dev/null; }
# first IN OUT ENTRY [AFTER]: puts an entry first in the boot list.
first() {
    fw_vars "$1" --output-json "$TMP/vars.json" || return 1
    python3 -I "$HERE/boot-order.py" "$TMP/vars.json" "$TMP/first.json" "${@:3}" || return 1
    fw_vars "$1" -o "$TMP/vars.fd" --set-json "$TMP/first.json" || return 1
    mv "$TMP/vars.fd" "$2"
}
# without IN OUT TEXT: leaves an entry out of the boot list.
without() {
    local entry
    entry="$(fw_vars "$1" --print | sed -n "s/^\(Boot[0-9A-F]*\) .*$3.*/\1/p")"
    [ -n "$entry" ] || die "FAIL: no $3 in the boot list"
    fw_vars "$1" -o "$2" --delete "$entry"
}
# starts_linux WHEN VARS: the computer must start Limine, and Limine must start the Linux. Both disks stay as they are.
# The installer's choice for the next start only is left out.
starts_linux() {
    local log="$RUN/limine-${1// /-}.log"
    qemu-img create -q -f qcow2 -b "$one" -F qcow2 "$TMP/one.qcow2"
    qemu-img create -q -f qcow2 -b "$two" -F qcow2 "$TMP/two.qcow2"
    fw_vars "$2" -o "$TMP/linux.fd" --delete BootNext
    "$ROOT/tools/lab/place.py" timeout 3m qemu-system-x86_64 -name lab-limine -machine q35,accel=kvm -cpu host -smp 2 -m 2G -no-reboot \
        -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE" -drive "if=pflash,format=raw,file=$TMP/linux.fd" \
        -drive "if=none,id=one,file=$TMP/one.qcow2,format=qcow2" -device nvme,serial=lab,drive=one \
        -drive "if=none,id=two,file=$TMP/two.qcow2,format=qcow2" -device nvme,serial=lab2,drive=two \
        -display none -monitor none -nic none -serial "file:$log" || true
    grep -aq '^LINUX-STARTED' "$log" || die "FAIL: Limine did not start the Linux $1, see $log"
}

# The laptop starts Limine first.
fw_vars "$BASE/vars.fd" -o "$TMP/laptop.fd" --append-boot-filepath '\EFI\limine\limine.efi'
first "$TMP/laptop.fd" "$RUN/vm/vars.fd" limine.efi
starts_linux "before the installation" "$RUN/vm/vars.fd"
cp -r "$BASE/tpm" "$RUN/vm/tpm"
start=$SECONDS
"$ROOT/tools/lab/place.py" timeout 40m qemu-system-x86_64 -name lab-install-laptop -machine q35,accel=kvm -cpu host -smp 4 -m "${MEM:-4G}" \
    -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE" -drive "if=pflash,format=raw,file=$RUN/vm/vars.fd" \
    -drive "if=none,id=one,file=$one,format=qcow2,discard=unmap,detect-zeroes=unmap" -device nvme,serial=lab,drive=one \
    -drive "if=none,id=two,file=$two,format=qcow2" -device nvme,serial=lab2,drive=two \
    -device qemu-xhci -drive "if=none,id=stick,file=$stick,format=raw" \
    -device usb-storage,drive=stick,removable=on,bootindex=1 -device usb-tablet \
    -display none -vnc "127.0.0.1:${VNC:-1},to=99" -nic none -serial "file:$RUN/serial.log" \
    -qmp "unix:$RUN/vm/qmp.sock,server=on,wait=off" || die "FAIL: the stick did not finish"
mcopy -n -i "$stick@@1M" ::/wob/disks.json ::/wob-install.log "$RUN/" || die "FAIL: the installer left no log"
! grep '^error:' "$RUN/wob-install.log" || die "FAIL: see $RUN/wob-install.log"
echo "installed in $((SECONDS - start)) s"
same "during the installation"
fw_vars "$RUN/vm/vars.fd" --print | grep '^Boot' >"$RUN/boot-list.txt"
starts_linux "after the installation" "$RUN/vm/vars.fd"
# The new Windows must come last. The test then puts it first, as a person who picks it at each start.
first "$RUN/vm/vars.fd" "$RUN/vm/vars.fd" "Windows on btrfs" limine.efi ||
    die "FAIL: the new Windows starts before the systems that were there, see $RUN/boot-list.txt"

ln -s "$RUN/vm" "$LAB/vms/$name"
xorriso -as mkisofs -quiet -J -V LABANSWER -o "$RUN/vm/answer.iso" "$ROOT/tools/lab/answer"
"$ROOT/tools/lab/vm.sh" resume "$name" >"$RUN/first-start.log" 2>&1 ||
    die "FAIL: Windows did not finish its setup, see $RUN/first-start.log"
same "during the setup of Windows"
for job in boot install; do
    RUN_DIR="$RUN/$job" "$ROOT/tools/lab/vm.sh" run "$name" "$HERE/../$job/job" >"$RUN/$job.log" 2>&1 ||
        die "FAIL: the $job job in the new Windows, see $RUN/$job.log"
    same "in the $job job"
done
# The second disk's own loader is Microsoft's, and starts the old Windows. That one was installed on a SATA disk,
# and Windows can't start when its disk becomes an NVMe one.
# The lab's firmware would start Limine before it, so Limine's entry is left out here.
without "$RUN/vm/vars.fd" "$TMP/old.fd" 'limine\.efi'
mv "$TMP/old.fd" "$RUN/vm/vars.fd"
DISK_BUS=sata BOOT_DISK2=1 RUN_DIR="$RUN/old" "$ROOT/tools/lab/vm.sh" run "$name" "$HERE/old" >"$RUN/old.log" 2>&1 ||
    die "FAIL: the old Windows, see $RUN/old.log"
[ "$before" = "$(linux_hash)" ] || die "FAIL: the old Windows has changed the Linux"
# The boot list as the last start of the new Windows left it. The test itself had put that Windows first, so only its
# entry goes: whatever else stands in front of Limine now would start, and the Linux would not.
without "$RUN/install/vars.fd" "$TMP/end.fd" 'title="Windows on btrfs"'
starts_linux "at the end" "$TMP/end.fd"
echo "PASS: both Windows start, Limine starts the Linux, and the Linux did not change ($((SECONDS - start)) s)"
