#!/usr/bin/env bash
# Put the current Quibble build into a VM from lab/to-btrfs.sh or lab/update-driver.sh, without converting again.
# Usage: lab/update-bootloader.sh VM-btrfs-VERSION
# BUILD=NAME takes the build that bootloader/build.sh made with the same BUILD.
set -euo pipefail
. "$(dirname "$0")/env.sh"

VM="${1:?usage: update-quibble.sh VM-btrfs-VERSION}"
DISK="$LAB/vms/$VM/disk.qcow2"
VERSION="${VM##*-btrfs-}"
QUIBBLE="$LAB/quibble/${VERSION%%-patched*}${BUILD:+-$BUILD}"
[ -f "$LAB/vms/$VM/freeldr.ini" ] || die "$VM was not made by lab/to-btrfs.sh"
[ -f "$QUIBBLE/quibble.efi" ] || die "no Quibble build in $QUIBBLE"

TMP="$(mktemp -d -p "$LAB" update-quibble.XXXX)"
trap 'rm -rf "$TMP"; chmod a-w "$DISK"' EXIT

# extract OFFSET LENGTH FILE: copies a range of the VM disk into a raw file.
extract() {
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=$1,size=$2,file.driver=qcow2,file.file.filename=$DISK" "$3"
}
if [ -e "$LAB/vms/$VM/secure-boot" ]; then
    "$ROOT/lab/sign-efi.sh" "$QUIBBLE" "$TMP/signed"
    QUIBBLE="$TMP/signed"
fi
extract 0 $((1024 * 1024)) "$TMP/head.raw"
truncate -s "$(qemu-img info --output=json "$DISK" | jq '."virtual-size"')" "$TMP/head.raw"
# The copy lacks the backup partition table at the end of the disk, so sfdisk warns.
read -r START SIZE < <(sfdisk --json "$TMP/head.raw" 2>/dev/null |
    jq -r '.partitiontable.partitions[0] | "\(.start * 512) \(.size * 512)"')
extract "$START" "$SIZE" "$TMP/esp.raw"
put_quibble "$TMP/esp.raw" "$QUIBBLE" "$LAB/vms/$VM/freeldr.ini"
chmod u+w "$DISK"
qemu-io -f qcow2 -c "write -q -s $TMP/esp.raw $START $SIZE" "$DISK"
echo "Quibble updated in $VM"
