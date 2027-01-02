# shellcheck shell=bash
# Shared by tests/resize, tests/resize-cut and tests/grow-cut. Needs RUN and VM.

# start_run GIB: C: shrinks to GIB. Builds wob-resize, and puts the job in $RUN/job. The disks go when the test ends.
start_run() {
    "$ROOT/apps/resize/build.sh" >/dev/null
    mkdir -p "$RUN/job"
    cp "$HERE/../resize/job/"* "$ROOT/target/x86_64-pc-windows-gnu/release/wob-resize.exe" "$RUN/job/"
    echo "$1" >"$RUN/job/size-gib.txt"
    [ -n "${KEEP:-}" ] || trap 'rm -f "$RUN"/vm/*.qcow2 "$RUN"/vm/*.img "$RUN"/vm/writes.raw' EXIT
}

# partitions DISK.qcow2: one line per partition: start, size, type and id.
partitions() {
    local head
    head="$(mktemp)"
    qemu-img convert -O raw --image-opts "driver=raw,offset=0,size=1048576,file.driver=qcow2,file.file.filename=$1" "$head"
    truncate -s "$(qemu-img info --output=json "$1" | jq '."virtual-size"')" "$head"
    sfdisk --json "$head" 2>/dev/null | jq -r '.partitiontable.partitions[] | "\(.start) \(.size) \(.type) \(.uuid)"'
    rm -f "$head"
}

# sizes DISK.qcow2: the bytes of the file system, and of its partition.
sizes() {
    local fs
    fs="$("$ROOT/tools/lab/check-disk.sh" "$1" btrfs inspect-internal dump-super {} | awk '$1 == "dev_item.total_bytes" { print $2 }')"
    echo "$fs $("$ROOT/tools/lab/check-disk.sh" "$1" stat -c %s {})"
}

# check_disk DISK.qcow2: btrfs check, and the file system must fit in its partition.
check_disk() {
    if "$ROOT/tools/lab/check-disk.sh" "$1" >"$RUN/check.txt" 2>&1; then
        echo "btrfs check: no error"
    else
        echo "FAIL: btrfs check found errors, see $RUN/check.txt"
        return 1
    fi
    local fs part
    read -r fs part <<<"$(sizes "$1")"
    echo "file system: $fs bytes, partition: $part bytes"
    [ -n "$fs" ] && [ "$fs" -le "$part" ] || { echo "FAIL: the file system is larger than its partition"; return 1; }
}

# same_table DISK.qcow2 DISK.qcow2: the partition tables differ at most in the size of C:, the one
# partition of the type "basic data".
same_table() {
    local size_of_c='$3 == "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7" { $2 = "-" } 1'
    diff <(partitions "$1" | awk "$size_of_c") <(partitions "$2" | awk "$size_of_c")
}
