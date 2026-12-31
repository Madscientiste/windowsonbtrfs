#!/usr/bin/env bash
# Make a Ventoy stick with our ISO on it, as a disk image, or read a folder back from one.
# Usage: tests/install/ventoy.sh make ISO FOLDER OUT.img     puts ISO in the top folder, and FOLDER as wob
#        tests/install/ventoy.sh read STICK.img FOLDER       copies wob and wob-install.log to FOLDER
# It does what Ventoy2Disk.sh does, which only works on a real disk.
set -euo pipefail
. "$(dirname "$0")/../../tools/lab/env.sh"
VERSION=1.1.19
SHA256=7eaa775fc5ecaef75ee81b5f0e98c976560db8e1d4032190ea8d70144da1e4a9
CACHE="$LAB/cache/ventoy"
LINUX="$LAB/cache/linux-vm-2"
"$ROOT/tools/lab/linux-vm.sh" prepare
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# in_linux SCRIPT FOLDER [QEMU OPTIONS]: runs SCRIPT in a small Linux with the stick's first partition on /mnt,
# and a copy of FOLDER in /put.
in_linux() {
    mkdir "$TMP/root"
    cp -r "$2" "$TMP/root/put"
    cat >"$TMP/root/init" <<I
#!/bin/busybox sh
/bin/busybox --install -s /bin
export PATH=/bin
mount -t proc proc /proc
mount -t devtmpfs dev /dev
insmod /mod/exfat.ko
insmod /mod/virtio_blk.ko
mount -t exfat /dev/vda1 /mnt && ( set -e; $1 ) && umount /mnt && echo WORKED
sync
poweroff -f
I
    chmod +x "$TMP/root/init"
    (cd "$TMP/root" && find . | cpio -o -H newc --quiet) >"$TMP/top.cpio"
    cat "$LINUX/base.cpio" "$TMP/top.cpio" >"$TMP/initrd"
    "$ROOT/tools/lab/place.py" timeout 10m qemu-system-x86_64 -name lab-ventoy -machine q35,accel=kvm -cpu host -smp 2 -m 1G -display none -no-reboot \
        -kernel "$LINUX/vmlinuz" -initrd "$TMP/initrd" -append "console=ttyS0 loglevel=4 panic=-1" \
        -serial stdio -monitor none -nic none "${@:3}" </dev/null | tr -d '\r' >"$TMP/text" || true
    grep -q '^WORKED' "$TMP/text" || { cat "$TMP/text"; die "the small Linux could not use the stick"; }
}

case "${1:-}" in
make)
    iso="$2" folder="$3" out="$4"
    if [ ! -d "$CACHE/ventoy-$VERSION" ]; then
        mkdir -p "$CACHE"
        curl -fsSL -o "$TMP/ventoy.tar.gz" \
            "https://github.com/ventoy/Ventoy/releases/download/v$VERSION/ventoy-$VERSION-linux.tar.gz"
        echo "$SHA256  $TMP/ventoy.tar.gz" | sha256sum --check --quiet
        new="$(mktemp -d -p "$CACHE")"
        tar xzf "$TMP/ventoy.tar.gz" -C "$new"
        mv "$new/ventoy-$VERSION" "$CACHE/"
        rmdir "$new"
    fi
    ventoy="$CACHE/ventoy-$VERSION"
    small=65536 # the sectors of Ventoy's own partition
    files=$((($(stat -c %s "$iso") / 1048576 + 512) * 2048))
    truncate -s "$(((2048 + files + small) * 512))" "$out"
    printf 'label: dos\nstart=2048, size=%s, type=7, bootable\nsize=%s, type=ef\n' "$files" "$small" | sfdisk -q "$out"
    write() { dd of="$out" conv=notrunc iflag=fullblock status=none "$@"; }
    write if="$ventoy/boot/boot.img" bs=1 count=440
    xz -dc "$ventoy/boot/core.img.xz" | write bs=512 count=2047 seek=1
    xz -dc "$ventoy/ventoy/ventoy.disk.img.xz" | write bs=512 count="$small" seek="$((2048 + files))"
    write if=/dev/urandom bs=1 count=16 seek=384
    xz -dc "$ventoy/tool/x86_64/mkexfatfs_static.xz" >"$TMP/mkexfatfs"
    chmod +x "$TMP/mkexfatfs"
    truncate -s "$((files * 512))" "$TMP/files"
    "$TMP/mkexfatfs" -n Ventoy -s 256 "$TMP/files" >/dev/null
    dd if="$TMP/files" of="$out" bs=1M seek=1 conv=notrunc,sparse status=none
    # Ventoy's menu starts our ISO by itself. Its second menu, with "normal mode" and "wimboot mode", stays away.
    in_linux 'cat /dev/vdb >/mnt/windows-on-btrfs.iso; cp -r /put /mnt/wob; mkdir /mnt/ventoy
        echo "{\"control\": [{\"VTOY_DEFAULT_IMAGE\": \"/windows-on-btrfs.iso\"}, {\"VTOY_MENU_TIMEOUT\": \"3\"},
            {\"VTOY_SECONDARY_BOOT_MENU\": \"0\"}]}" >/mnt/ventoy/ventoy.json' "$folder" \
        -drive "file=$out,if=virtio,format=raw" -drive "file=$iso,if=virtio,format=raw,readonly=on"
    ;;
read)
    mkdir -p "$3" "$TMP/none"
    truncate -s 64M "$TMP/out"
    in_linux 'cd /mnt; tar cf /dev/vdb $(ls -d wob wob-install.log 2>/dev/null); cd /' "$TMP/none" \
        -drive "file=$2,if=virtio,format=raw" -drive "file=$TMP/out,if=virtio,format=raw"
    tar xf "$TMP/out" -C "$3"
    ;;
*) die "usage: ventoy.sh make ISO FOLDER OUT.img | read STICK.img FOLDER" ;;
esac
