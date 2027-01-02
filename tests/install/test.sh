#!/usr/bin/env bash
# Installs Windows on btrfs from the USB stick, in the free space of a disk that already holds a Linux.
# Windows must reach the desktop, start from its own entry in the firmware's list, and leave the Linux as it was,
# also when somebody opens the Linux files in Windows. WoB Manager must be there, with the daily snapshots on.
# Usage: tests/install/test.sh [VM]     (needs apps/installer/build.sh first)
#   VM: keeps the result as a base VM with this name
# VENTOY=1 starts our ISO from a Ventoy stick, instead of our own stick.
# SECURE_BOOT=1 turns Secure Boot on after the installation, with the lab's own keys. Windows then starts for the
# first time with our driver policy in place, without test mode.
# UNREADABLE=1 gives a read error in one program of WoB Manager on our own stick. Windows must work without WoB Manager then.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
find_ovmf
use_btrfs_progs
STICK="$LAB/installer/stick.img"
[ -z "${VENTOY:-}" ] || STICK="$LAB/installer/windows-on-btrfs.iso"
[ -f "$STICK" ] || die "run apps/installer/build.sh first"
KEYS="$LAB/cache/secure-boot"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-install}"
VM="${1:-}"
POLICY="$LAB/cache/policy/template.bin"
[ -z "${SECURE_BOOT:-}" ] || [ -f "$POLICY" ] || die "no $POLICY: run tools/lab/policy-template.sh VM first"
[ -z "$VM" ] || [ ! -e "$LAB/vms/$VM" ] || die "$VM already exists"
mkdir -p "$RUN/vm"
TMP="$(mktemp -d -p "$RUN")"
name="${VM:-install-$$}"
trap 'rm -rf "$TMP"; [ ! -L "$LAB/vms/$name" ] || unlink "$LAB/vms/$name"' EXIT
MIB=$((1 << 20))
FREE=$((3 << 30)) # where the Linux ends
disk="$RUN/vm/disk.qcow2"

# part START SIZE FILE: copies a part of the VM's disk to a file.
part() {
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=$1,size=$2,file.driver=qcow2,file.file.filename=$disk" "$3"
}
# The two partitions of the Linux itself, byte for byte.
linux_hash() {
    part "$((512 * MIB))" "$((FREE - 512 * MIB))" "$TMP/linux.part"
    sha256sum <"$TMP/linux.part"
}
# The files on the Linux's boot partition. Windows adds an empty folder
# "System Volume Information" to each disk it sees, and must leave the rest alone.
boot_files() {
    local dir
    dir="$(mktemp -d -p "$TMP")"
    part "$MIB" "$((511 * MIB))" "$TMP/linux.boot"
    mcopy -s -i "$TMP/linux.boot" ::/ "$dir/"
    (cd "$dir" && find . -path './System Volume Information' -prune -o -type d -print -o -type f -printf '%p %s\n' -exec sha256sum {} + | sort)
}
# same WHEN: stops when the Linux is not as it was before the installation.
same() {
    [ "$before" = "$(linux_hash)" ] || die "FAIL: the Linux has changed $1"
    boot_files >"$RUN/boot-files-now.txt"
    diff "$RUN/boot-files.txt" "$RUN/boot-files-now.txt" || die "FAIL: the Linux's boot partition has changed $1"
}

# A disk with a boot partition and a btrfs that spans two partitions, all with files on them.
truncate -s 70G "$TMP/disk.raw"
sfdisk -q "$TMP/disk.raw" <<'PARTITIONS'
label: gpt
start=1MiB, size=511MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B
start=512MiB, size=1280MiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4
start=1792MiB, size=1280MiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4
PARTITIONS
mformat -i "$TMP/disk.raw@@1M" -F -v ARCH -T $((511 * 2048)) ::
mmd -i "$TMP/disk.raw@@1M" ::/EFI ::/EFI/Microsoft ::/EFI/Microsoft/Boot
mmd -i "$TMP/disk.raw@@1M" ::/EFI/limine
echo "the other system's loader" | mcopy -i "$TMP/disk.raw@@1M" - ::/EFI/limine/limine.efi
echo "the other Windows' loader" | mcopy -i "$TMP/disk.raw@@1M" - ::/EFI/Microsoft/Boot/bootmgfw.efi
truncate -s 1280M "$TMP/root1.raw" "$TMP/root2.raw"
mkfs.btrfs -q -L arch -d single -m dup "$TMP/root1.raw" "$TMP/root2.raw"
dd if="$TMP/root1.raw" of="$TMP/disk.raw" bs=1M seek=512 conv=notrunc,sparse status=none
dd if="$TMP/root2.raw" of="$TMP/disk.raw" bs=1M seek=1792 conv=notrunc,sparse status=none
qemu-img convert -O qcow2 "$TMP/disk.raw" "$disk"
"$ROOT/tools/lab/linux-vm.sh" "$disk" "$HERE/linux.sh" >"$RUN/linux.log" 2>&1 || true
grep -aq '^READY' "$RUN/linux.log" || die "the Linux did not write its files, see $RUN/linux.log"
before="$(linux_hash)"
boot_files >"$RUN/boot-files.txt"

# The stick, with the lab's answers to Windows' questions.
stick="$TMP/stick.img"
wob="$TMP/wob"
mkdir -p "$wob/extra"
# The first try fails, because the stick has no Windows number 99. It must give the free space back.
# The stick itself can be disk 0 or 1, and has no free space.
# Then half of the loader is missing beside this file, if it is there at all. The installer must not take that half from another folder.
# On a Ventoy stick, the program is on another drive than this file.
printf '%s\r\n' '@for %%d in (C D E F G H I J K L M N O P) do @if exist %%d:\wob\wob-install.exe set program="%%d:\wob\wob-install.exe"' \
    "@set install=%program% install --free-space $FREE" \
    '@for %%d in (0 1) do @%install% --disk %%d --image 99 & type "%~dp0..\wob-install.log" >>"%~dp0first-try.log"' \
    '@for %%d in (0 1) do @%program% restore-partitions --disk %%d --file "%~dp0partition-table-disk%%d-1.gpt" && echo restored %%d >>"%~dp0restored.txt"' \
    '@if exist "%~dp0loader\btrfs.efi" (ren "%~dp0loader\btrfs.efi" btrfs.off & %install% --disk 0 --image 99 & type "%~dp0..\wob-install.log" >"%~dp0half-loader.log" & ren "%~dp0loader\btrfs.off" btrfs.efi)' \
    '@%install% --size 68719476736 --disk 0 || (type "%~dp0..\wob-install.log" >>"%~dp0first-try.log" & %install% --size 68719476736 --disk 1)' '@wpeutil shutdown' >"$wob/start.cmd"
cp "$ROOT/tools/lab/answer/autounattend.xml" "$wob/unattend.xml"
cp "$ROOT"/tools/lab/answer/{specialize,finish,lab-runner}.ps1 "$wob/extra/"

if [ -n "${SECURE_BOOT:-}" ]; then
    mkdir "$TMP/unsigned" "$wob/loader"
    if [ -n "${VENTOY:-}" ]; then
        xorriso -osirrox on -indev "$STICK" -extract /wob/loader "$TMP/unsigned" 2>/dev/null
    else
        mcopy -i "$STICK@@1M" ::/wob/loader/quibble.efi ::/wob/loader/btrfs.efi "$TMP/unsigned/"
    fi
    "$ROOT/tools/lab/sign-efi.sh" "$TMP/unsigned" "$TMP/signed"
    cp "$TMP"/signed/*.efi "$wob/loader/"
    "$ROOT/system/driver/policy/make.sh" "$POLICY" "$LAB/cache/test-signing/cert.pem" "$KEYS/PK.key" "$KEYS/PK.crt" "$wob/policy"
fi
if [ -n "${VENTOY:-}" ]; then
    "$HERE/ventoy.sh" make "$STICK" "$wob" "$stick"
else
    cp --reflink=auto "$STICK" "$stick"
    mcopy -o -s -i "$stick@@1M" "$wob" ::/
fi
stick_drive="if=none,id=stick,file=$stick,format=raw"
if [ -n "${UNREADABLE:-}" ]; then
    read -r first last < <(mshowfat -i "$stick@@1M" ::/wob/programs/wob-snapshot.exe | sed 's/.*<\([0-9]*\)-\([0-9]*\)>.*/\1 \2/')
    bad="$(python3 -I "$HERE/unreadable.py" "$stick" "$MIB" "$first" "$last")"
    stick_drive="if=none,id=stick,driver=raw,file.driver=blkdebug,file.image.driver=file,file.image.filename=$stick"
    stick_drive+=",file.inject-error.0.event=none,file.inject-error.0.iotype=read,file.inject-error.0.errno=5,file.inject-error.0.sector=$bad"
fi

echo "Installing. Watch: VNC 127.0.0.1:$((5900 + ${VNC:-1}))"
# The firmware's list already has a system. Its file is no program, so the firmware tries it and goes on to the next.
uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars -i "$OVMF_VARS" -o "$RUN/vm/vars.fd" \
    --append-boot-filepath '\EFI\limine\limine.efi' 2>/dev/null
part 0 "$MIB" "$TMP/table-before"
start=$SECONDS
"$ROOT/tools/lab/place.py" timeout 40m qemu-system-x86_64 -name lab-install -machine q35,accel=kvm -cpu host -smp 4 -m "${MEM:-4G}" \
    -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE" -drive "if=pflash,format=raw,file=$RUN/vm/vars.fd" \
    -drive "if=none,id=disk,file=$disk,format=qcow2,discard=unmap,detect-zeroes=unmap" \
    -device ide-hd,drive=disk,bus=ide.0 \
    -device qemu-xhci -drive "$stick_drive" \
    -device usb-storage,drive=stick,removable=on,bootindex=1 -device usb-tablet \
    -display none -vnc "127.0.0.1:${VNC:-1},to=99" -nic none -serial "file:$RUN/serial.log" \
    -qmp "unix:$RUN/vm/qmp.sock,server=on,wait=off" || die "FAIL: the stick did not finish"

mkdir "$TMP/results"
if [ -n "${VENTOY:-}" ]; then
    "$HERE/ventoy.sh" read "$stick" "$TMP/results"
else
    mcopy -s -n -i "$stick@@1M" ::/wob ::/wob-install.log "$TMP/results/" || die "FAIL: the installer left no log"
fi
cp "$TMP/results"/{wob/first-try.log,wob-install.log} "$RUN/" || die "FAIL: the installer left no log"
grep -q '^removed the new partitions' "$RUN/first-try.log" || die "FAIL: the first try left its partitions, see $RUN/first-try.log"
grep -q 'is the USB stick itself' "$RUN/first-try.log" || die "FAIL: the installer did not recognise its own stick"
[ ! -d "$TMP/results/wob/loader" ] || grep -q '^error: the stick misses .*btrfs.efi' "$TMP/results/wob/half-loader.log" ||
    die "FAIL: the installer took half of its loader from another folder"
cp "$TMP/results"/wob/{partition-table-*,restored.txt} "$RUN/" || die "FAIL: the installer kept no partition table"
for copy in "$RUN"/partition-table-*; do
    truncate -s "$(qemu-img info --output=json "$disk" | jq '."virtual-size"')" "$TMP/restored"
    sgdisk --load-backup="$copy" "$TMP/restored" >/dev/null || die "FAIL: sgdisk refuses $copy"
    cmp <(head -c 17408 "$TMP/restored") <(head -c 17408 "$TMP/table-before") || die "FAIL: $copy is not the table from before"
done
! grep '^error:' "$RUN/wob-install.log" || die "FAIL: see $RUN/wob-install.log"
[ -z "${UNREADABLE:-}" ] || grep '^WoB Manager is missing: ' "$RUN/wob-install.log" || die "FAIL: the log does not say that WoB Manager is missing"
echo "installed in $((SECONDS - start)) s"
find_windows "$disk"
part "$ESP_START" "$ESP_SIZE" "$TMP/new.boot"
mtype -i "$TMP/new.boot" ::/EFI/WindowsOnBtrfs/boot.log | cmp - "$LAB/bootloader${BUILD:+-$BUILD}/boot.log" ||
    die "FAIL: the installer made no empty boot log"
"$ROOT/tools/lab/check-disk.sh" "$disk" >"$RUN/check-1.txt" || die "FAIL: btrfs check, see $RUN/check-1.txt"

list="$(uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars -i "$RUN/vm/vars.fd" --print 2>/dev/null | grep '^Boot')"
echo "$list" >"$RUN/boot-list.txt"
number() { echo "$list" | sed -n "/$1/s/^Boot\([0-9A-F]\{4\}\).*/\1/p" | head -1; }
[[ "$(echo "$list" | sed -n 's/^BootOrder *: boot order: //p')" == *"$(number 'limine.efi')"*"$(number 'title="Windows on btrfs"')"* ]] ||
    die "FAIL: the new Windows starts before the system that was there, see $RUN/boot-list.txt"

if [ -n "${SECURE_BOOT:-}" ]; then
    owner="$(uuidgen)"
    uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars -i "$RUN/vm/vars.fd" -o "$TMP/vars.fd" \
        --enroll-cert "$KEYS/PK.crt" --add-kek "$owner" "$KEYS/KEK.crt" --add-db "$owner" "$KEYS/db.crt" --sb 2>/dev/null
    mv "$TMP/vars.fd" "$RUN/vm/vars.fd"
    echo "keys in $KEYS" >"$RUN/vm/secure-boot"
fi
ln -s "$RUN/vm" "$LAB/vms/$name"
xorriso -as mkisofs -quiet -J -V LABANSWER -o "$RUN/vm/answer.iso" "$ROOT/tools/lab/answer"
"$ROOT/tools/lab/vm.sh" resume "$name" >"$RUN/first-start.log" 2>&1 ||
    die "FAIL: Windows did not finish its setup, see $RUN/first-start.log"
same "during the setup of Windows"
"$ROOT/tools/lab/check-disk.sh" "$disk" >"$RUN/check-2.txt" || die "FAIL: btrfs check, see $RUN/check-2.txt"

RUN_DIR="$RUN/beside" "$ROOT/tools/lab/vm.sh" run "$name" "$HERE/job" >"$RUN/beside.log" 2>&1 ||
    die "FAIL: Windows and the Linux disk, see $RUN/beside.log"
disk="$RUN/beside/disk.qcow2"
same "while Windows read it"
for log in "$RUN/vm/serial.log" "$RUN/beside/serial.log"; do
    grep -aq '^LOADER-START microsoft' "$log" || die "FAIL: Microsoft's loader did not start Windows, see $log"
    ! grep -aq '^LOADER-START own' "$log" || die "FAIL: Microsoft's loader gave up, and ours took over, see $log"
done
grep -q '^fast startup: 0' "$RUN/beside/out/start.txt" || die "FAIL: the installer left Fast Startup on"
grep -q '^crash dumps: 3, then 2' "$RUN/beside/out/start.txt" || die "FAIL: not small crash dumps, or a later choice was lost"
grep -qF 'driver object: \FileSystem\CsvFs' "$RUN/beside/out/start.txt" || die "FAIL: the driver has another name, so apps like Windows Terminal don't start"
grep -q 'writing was refused' "$RUN/beside/out/results.txt" || die "FAIL: Windows and the Linux disk, see $RUN/beside/out"
grep -q '^linux user 1000: lab' "$RUN/beside/out/start.txt" || die "FAIL: the account is not linked to Linux's first user"
tr -d '\r' <"$RUN/beside/out/manager.txt" >"$TMP/manager.txt"
if [ -n "${UNREADABLE:-}" ]; then
    expected='WoB Manager: False'
else
    expected='WoB Manager: True
daily snapshots: True, keeps 7
start menu: wob-manager.exe
licence: True
others can change C:\Program Files\Windows on btrfs: False'
fi
diff - "$TMP/manager.txt" <<READY || die "FAIL: WoB Manager is not ready to use, or half of it is there"
$expected
others can change C:\Snapshots: False
others can change C:\Snapshots\Daily: False
READY
if [ -n "${SECURE_BOOT:-}" ]; then
    grep -q '^secure boot: True' "$RUN/beside/out/start.txt" || die "FAIL: Secure Boot is off, see $RUN/beside/out/start.txt"
    ! grep -qi TESTSIGNING "$RUN/beside/out/start.txt" || die "FAIL: Windows runs in test mode"
fi
if [ -n "$VM" ]; then
    unlink "$LAB/vms/$VM"
    disk="$RUN/vm/disk.qcow2"
    find_windows "$disk"
    part "$ESP_START" "$ESP_SIZE" "$TMP/new.boot"
    mcopy -i "$TMP/new.boot" ::/EFI/WindowsOnBtrfs/freeldr.ini "$RUN/vm/" # for tools/lab/update-driver.sh
    mv "$RUN/vm" "$LAB/vms/$VM"
fi
echo "PASS: Windows is installed in $((SECONDS - start)) s, and the Linux beside it did not change"
