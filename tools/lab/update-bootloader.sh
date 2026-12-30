#!/usr/bin/env bash
# Put the current Quibble build into a VM that starts from btrfs, without converting again.
# Usage: tools/lab/update-bootloader.sh VM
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
if [ -e "$LAB/vms/$VM/secure-boot" ]; then
    "$ROOT/tools/lab/sign-efi.sh" "$QUIBBLE" "$TMP/signed"
    QUIBBLE="$TMP/signed"
fi
find_windows "$DISK"
extract "$ESP_START" "$ESP_SIZE" "$TMP/esp.raw"
put_quibble "$TMP/esp.raw" "$QUIBBLE" "$LAB/vms/$VM/freeldr.ini"
chmod u+w "$DISK"
qemu-io -f qcow2 -c "write -q -s $TMP/esp.raw $ESP_START $ESP_SIZE" "$DISK"
echo "Quibble updated in $VM"
