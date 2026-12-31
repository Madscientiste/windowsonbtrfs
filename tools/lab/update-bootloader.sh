#!/usr/bin/env bash
# Put the current Quibble build into a VM that starts from btrfs, without converting again.
# Usage: tools/lab/update-bootloader.sh VM
# The loader from before stays beside it as the older one, which the boot menu offers after a failed start. It must have
# a good start in the boot log, so that a loader that froze before Windows never replaces one that worked.
# BUILD=NAME takes the build that system/bootloader/build.sh made with the same BUILD. LOADER_DIR takes it from another folder.
set -euo pipefail
. "$(dirname "$0")/env.sh"

VM="${1:?usage: update-bootloader.sh VM}"
DISK="$LAB/vms/$VM/disk.qcow2"
QUIBBLE="${LOADER_DIR:-$LAB/bootloader${BUILD:+-$BUILD}}"
[ -f "$LAB/vms/$VM/freeldr.ini" ] || die "$VM has no freeldr.ini, so it does not start from btrfs"
[ -f "$QUIBBLE/quibble.efi" ] || die "no boot loader in $QUIBBLE: run ${BUILD:+BUILD=$BUILD }system/bootloader/build.sh first"

TMP="$(mktemp -d -p "$LAB" update-quibble.XXXX)"
trap 'rm -rf "$TMP"; chmod a-w "$DISK"' EXIT

# extract OFFSET LENGTH FILE: copies a range of the VM disk into a raw file.
extract() {
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=$1,size=$2,file.driver=qcow2,file.file.filename=$DISK" "$3"
}
find_windows "$DISK"
extract "$ESP_START" "$ESP_SIZE" "$TMP/esp.raw"
mkdir "$TMP/older"
older="$TMP/older/quibble.efi"
if ! mcopy -i "$TMP/esp.raw" ::/EFI/WindowsOnBtrfs/loader.efi "$older" 2>/dev/null || same_loader "$QUIBBLE/quibble.efi" "$older"; then
    older=
elif ! worked "$TMP/esp.raw" "$older"; then
    echo "The loader from before has no good start in the boot log, so it does not become the older one" >&2
    older=
fi
if [ -e "$LAB/vms/$VM/secure-boot" ]; then
    "$ROOT/tools/lab/sign-efi.sh" "$QUIBBLE" "$TMP/signed"
    if [ -n "$older" ]; then
        cp "$QUIBBLE/btrfs.efi" "$TMP/older/"
        "$ROOT/tools/lab/sign-efi.sh" "$TMP/older" "$TMP/older-signed"
        older="$TMP/older-signed/quibble.efi"
    fi
    QUIBBLE="$TMP/signed"
fi
put_quibble "$TMP/esp.raw" "$QUIBBLE" "$LAB/vms/$VM/freeldr.ini"
[ -z "$older" ] || keep_older "$TMP/esp.raw" "$older"
chmod u+w "$DISK"
qemu-io -f qcow2 -c "write -q -s $TMP/esp.raw $ESP_START $ESP_SIZE" "$DISK"
echo "Quibble updated in $VM"
