#!/usr/bin/env bash
# Start a small Linux on a lab VM's disk and run a script in it, to see what a real Linux kernel makes of our btrfs.
# Usage: tools/lab/linux-vm.sh DISK.qcow2 SCRIPT [OUT]   (the Windows VM must be off; Linux may change the disk)
# The Windows partition is $WINDOWS, not mounted yet. What SCRIPT writes to /dev/vdb ends up in the file OUT.
# "linux-vm.sh prepare" only makes the kernel and the first files of that Linux, in .lab/cache/linux-vm-2.
# SCRIPT's text goes to this script's output, kernel messages included. The exit code is SCRIPT's.
# FILE=PATH puts a file into that Linux, as /file.
# BTRFS=FILE puts a static btrfs program into that Linux, such as the one of use_btrfs_progs.
set -euo pipefail
. "$(dirname "$0")/env.sh"
tell_trouble
DISK="${1:?usage: linux-vm.sh DISK.qcow2 SCRIPT [OUT]}"
[ "$DISK" = prepare ] || SCRIPT="${2:?usage: linux-vm.sh DISK.qcow2 SCRIPT [OUT]}"
CACHE="$LAB/cache/linux-vm-2"
# shellcheck disable=SC2329  # one_at_a_time calls it
make_linux() {
    [ ! -f "$CACHE/base.cpio" ] || return 0
    mkdir -p "$CACHE"
    docker run --rm --cpus 2 -v "$CACHE:/out" debian:trixie bash -euc '
        cd /tmp
        apt-get update -qq
        apt-get install -y -qq --no-install-recommends busybox-static cpio xz-utils >/dev/null 2>&1
        kernel=$(apt-cache depends linux-image-cloud-amd64 | sed -n "s/.*Depends: //p" | head -1)
        apt-get download "$kernel" >/dev/null 2>&1
        dpkg-deb -x linux-image-*.deb k
        mkdir -p r/{bin,mod,proc,sys,dev,mnt,tmp}
        cp /bin/busybox r/bin/
        for m in xor raid6_pq libcrc32c blake2b_generic xxhash_generic btrfs exfat virtio_blk; do
            find k -name "$m.ko.xz" -exec sh -c "xz -dc \$1 >r/mod/$m.ko" _ {} \;
        done
        (cd r && find . | cpio -o -H newc --quiet) >/out/base.cpio.new
        cp k/boot/vmlinuz-* /out/vmlinuz
        mv /out/base.cpio.new /out/base.cpio
        chown '"$(id -u):$(id -g)"' /out/*'
}
[ -f "$CACHE/base.cpio" ] || one_at_a_time linux-vm-2 make_linux
[ "$DISK" != prepare ] || exit 0
# This starts the script again, with the same number, once there is a place for a VM.
[ "${WOB_PLACE:-}" = "$$" ] || LAB="$LAB" exec "$ROOT/tools/lab/place.py" "$0" "$@"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
find_windows "$DISK"
{ echo "WINDOWS=/dev/vda$WIN_NUMBER"; cat "$SCRIPT"; } >"$TMP/script"
cat >"$TMP/init" <<'I'
#!/bin/busybox sh
/bin/busybox --install -s /bin
export PATH=/bin
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev
for m in xor raid6_pq libcrc32c blake2b_generic xxhash_generic btrfs virtio_blk; do insmod /mod/$m.ko; done
sh /script
echo "EXIT-CODE $?"
umount /mnt 2>/dev/null
sync
poweroff -f
I
chmod +x "$TMP/init"
files='init\nscript\n'
[ -z "${BTRFS:-}" ] || { mkdir "$TMP/bin" && cp "$BTRFS" "$TMP/bin/btrfs" && files+='bin/btrfs\n'; }
[ -z "${FILE:-}" ] || { cp "$FILE" "$TMP/file" && files+='file\n'; }
(cd "$TMP" && printf "$files" | cpio -o -H newc --quiet) >"$TMP/top.cpio"
cat "$CACHE/base.cpio" "$TMP/top.cpio" >"$TMP/initrd"
OUT="${3:-$TMP/out}"
truncate -s 1G "$OUT"
timeout "${RUN_TIMEOUT:-3m}" qemu-system-x86_64 -name lab-linux -machine q35,accel=kvm -cpu host -smp 2 -m 1G -display none -no-reboot \
    -kernel "$CACHE/vmlinuz" -initrd "$TMP/initrd" -append "console=ttyS0 loglevel=6 panic=-1" -serial stdio -monitor none -nic none \
    -drive "file=$DISK,if=virtio,format=qcow2,discard=unmap" -drive "file=$OUT,if=virtio,format=raw" </dev/null | tr -d '\r' | tee "$TMP/text" || die "QEMU exit $?"
code="$(sed -n 's/^EXIT-CODE //p' "$TMP/text")"
exit "${code:-99}"
