#!/usr/bin/env bash
# Check the btrfs partition of a lab VM's disk, file contents included, without copying it.
# Usage: tools/lab/check-disk.sh DISK.qcow2                  (the VM must be off)
#        tools/lab/check-disk.sh DISK.qcow2 COMMAND [ARG]... runs COMMAND instead, on the file {}
# With WRITE=1, COMMAND may change the partition. With PART=boot, {} is the boot partition: see files.sh. With
# PART=disk, it is the whole disk.
# QEMU shows the partition as a plain file through FUSE, so this needs no root and no space.
set -euo pipefail
. "$(dirname "$0")/env.sh"
tell_trouble
[ "${PART:-}" = boot ] || use_btrfs_progs
DISK="${1:?usage: check-disk.sh DISK.qcow2 [COMMAND [ARG]...]}"
shift
TMP="$(mktemp -d)"
DAEMON=
trap '[ -z "$DAEMON" ] || { kill "$DAEMON"; wait "$DAEMON" || true; }; rm -rf "$TMP"' EXIT

RO=on W=off
[ -z "${WRITE:-}" ] || RO=off W=on
find_windows "$DISK"
[ -n "$WIN_NUMBER" ] || die "no Windows partition on $DISK"
START="$WIN_START" SIZE="$WIN_SIZE"
if [ "${PART:-}" = boot ]; then
    [ -n "$ESP_START" ] || die "no boot partition in front of Windows on $DISK"
    START="$ESP_START" SIZE="$ESP_SIZE"
fi
[ "${PART:-}" != disk ] || START=0 SIZE="$(qemu-img info --output=json "$DISK" | jq '."virtual-size"')"
touch "$TMP/part"
without_place qemu-storage-daemon \
    --blockdev "driver=file,node-name=file,filename=$DISK,read-only=$RO" \
    --blockdev "driver=qcow2,node-name=disk,file=file,read-only=$RO" \
    --blockdev "driver=raw,node-name=part,file=disk,offset=$START,size=$SIZE,read-only=$RO" \
    --export "type=fuse,id=e,node-name=part,mountpoint=$TMP/part,writable=$W" >"$TMP/log" 2>&1 &
DAEMON=$!
for _ in $(seq 50); do
    [ "$(stat -c %s "$TMP/part")" != "$SIZE" ] || break
    sleep 0.1
done
[ "$(stat -c %s "$TMP/part")" = "$SIZE" ] || { cat "$TMP/log" >&2; die "QEMU did not show the partition"; }
CHECK="$LAB/tools/btrfs-progs-lab/btrfs" # from tools/lab/btrfs-progs/build.sh
[ -x "$CHECK" ] || CHECK=btrfs
[ $# -gt 0 ] || set -- "$CHECK" check --readonly --check-data-csum {}
code=0
"${@//\{\}/$TMP/part}" 2>&1 || code=$?
kill -0 "$DAEMON" 2>/dev/null || die "QEMU did not show the partition until the end"
exit "$code"
