#!/usr/bin/env bash
# Make a base VM with our build of the driver in seconds: a small Linux writes the file, and Windows does not start.
# Usage: BUILD=NAME DRIVER_DIR=DIR LOADER_DIR=DIR tools/lab/swap-driver.sh READY VM
# READY is a VM that update-driver.sh made with DRIVER_NAME=btrfs-swap.sys. VM only stores its difference with READY.
set -euo pipefail
. "$(dirname "$0")/env.sh"
READY="$LAB/vms/${1:?usage: swap-driver.sh READY VM}"
VM="${2:?usage: swap-driver.sh READY VM}"
: "${BUILD:?}" "${DRIVER_DIR:?}" "${LOADER_DIR:?}"
[ -f "$READY/os.txt" ] || die "no finished base VM at $READY"
[ "$1" != "$VM" ] || die "the new VM needs another name than $VM"
can_replace "$VM"

TMP="$(mktemp -d -p "$LAB" swap-driver.XXXX)"
trap 'rm -rf "$TMP"' EXIT
NEW="$TMP/new"
mkdir "$NEW"
qemu-img create -q -f qcow2 -b "$READY/disk.qcow2" -F qcow2 "$NEW/disk.qcow2"
cp -r "$READY"/{vars.fd,tpm,freeldr.ini,os.txt} "$NEW/"
[ ! -e "$READY/secure-boot" ] || cp "$READY/secure-boot" "$NEW/"
echo "$BUILD" >"$NEW/build"
echo "$LOADER_DIR" >"$NEW/loader-dir"

cat >"$TMP/linux.sh" <<'I'
set -e
# Linux would replay a log that Windows left, and that is not the disk Windows expects.
[ "$(dd if=$WINDOWS bs=1 skip=65632 count=8 2>/dev/null | hexdump -v -e '1/1 "%02x"')" = 0000000000000000 ] ||
    { echo "error: Windows did not stop cleanly"; exit 1; }
driver=/mnt/Windows/System32/drivers/btrfs-swap.sys
mount -t btrfs $WINDOWS /mnt
[ -f $driver ]
# Into the same file, so that it keeps its Windows permissions.
cat /file >$driver
umount /mnt
# The second mount reads it from the disk.
mount -t btrfs -o ro $WINDOWS /mnt
echo "WRITTEN $(sha256sum <$driver)"
umount /mnt
I
FILE="$DRIVER_DIR/btrfs.sys" "$ROOT/tools/lab/linux-vm.sh" "$NEW/disk.qcow2" "$TMP/linux.sh" >"$TMP/log" ||
    { tail -n 20 "$TMP/log" >&2; die "Linux did not write the driver"; }
grep -q "^WRITTEN $(sha256sum <"$DRIVER_DIR/btrfs.sys")" "$TMP/log" || die "the driver on the disk is not the one of the build"

# The new VM is not in .lab/vms yet, so nobody sees it half made.
# To write the boot partition takes 300 MB, so it only happens for another boot loader.
cat "$LOADER_DIR"/{quibble,btrfs}.efi | sha256sum | cmp -s - "$READY/loader" ||
    "$ROOT/tools/lab/update-bootloader.sh" "../$(basename "$TMP")/new"
chmod a-w "$NEW/disk.qcow2" "$NEW/vars.fd"
make_room "$VM"
mv -T "$NEW" "$LAB/vms/$VM"
echo "Base VM ready: $LAB/vms/$VM"
