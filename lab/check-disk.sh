#!/usr/bin/env bash
# Check the btrfs partition of a lab VM's disk, file contents included, without copying it.
# Usage: lab/check-disk.sh DISK.qcow2                  (the VM must be off)
#        lab/check-disk.sh DISK.qcow2 COMMAND [ARG]... runs COMMAND instead, on the file {}
# QEMU shows the partition as a plain file through FUSE, so this needs no root and no space.
set -euo pipefail
. "$(dirname "$0")/env.sh"
use_btrfs_progs
DISK="${1:?usage: check-disk.sh DISK.qcow2 [COMMAND [ARG]...]}"
shift
TMP="$(mktemp -d)"
DAEMON=
trap '[ -z "$DAEMON" ] || { kill "$DAEMON"; wait "$DAEMON" || true; }; rm -rf "$TMP"' EXIT

qemu-img convert -O raw --image-opts \
    "driver=raw,offset=0,size=1048576,file.driver=qcow2,file.file.filename=$DISK" "$TMP/head"
truncate -s "$(qemu-img info --output=json "$DISK" | jq '."virtual-size"')" "$TMP/head"
# Windows is on the first partition of the type "basic data".
read -r START SIZE < <(sfdisk --json "$TMP/head" 2>/dev/null |
    jq -r '[.partitiontable.partitions[] | select(.type == "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7")][0] | "\(.start * 512) \(.size * 512)"')
touch "$TMP/windows"
qemu-storage-daemon \
    --blockdev "driver=file,node-name=file,filename=$DISK,read-only=on" \
    --blockdev driver=qcow2,node-name=disk,file=file,read-only=on \
    --blockdev "driver=raw,node-name=part,file=disk,offset=$START,size=$SIZE,read-only=on" \
    --export "type=fuse,id=e,node-name=part,mountpoint=$TMP/windows" >"$TMP/log" 2>&1 &
DAEMON=$!
for _ in $(seq 50); do
    [ "$(stat -c %s "$TMP/windows")" != "$SIZE" ] || break
    sleep 0.1
done
[ "$(stat -c %s "$TMP/windows")" = "$SIZE" ] || { cat "$TMP/log" >&2; die "QEMU did not show the partition"; }
CHECK="$LAB/tools/btrfs-progs-lab/btrfs" # from lab/btrfs-progs/build.sh
[ -x "$CHECK" ] || CHECK=btrfs
[ $# -gt 0 ] || set -- "$CHECK" check --readonly --check-data-csum {}
"${@//\{\}/$TMP/windows}" 2>&1
