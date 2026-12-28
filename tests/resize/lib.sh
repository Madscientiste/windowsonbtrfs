# shellcheck shell=bash
# Shared by tests/resize and tests/resize-cut. Needs RUN and VM.

# start_run GIB: C: shrinks to GIB. Builds wob-resize, and puts the job in $RUN/job. The disks go when the test ends.
start_run() {
    "$ROOT/resize/build.sh" >/dev/null
    mkdir -p "$RUN/job"
    cp "$HERE/../resize/job/"* "$ROOT/target/x86_64-pc-windows-gnu/release/wob-resize.exe" "$RUN/job/"
    echo "$1" >"$RUN/job/size-gib.txt"
    [ -n "${KEEP:-}" ] || trap 'rm -f "$RUN"/vm/*.qcow2 "$RUN"/vm/*.img' EXIT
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

# check_disk DISK.qcow2: btrfs check, and the file system must fit in its partition.
check_disk() {
    if "$ROOT/lab/check-disk.sh" "$1" >"$RUN/check.txt" 2>&1; then
        echo "btrfs check: no error"
    else
        echo "FAIL: btrfs check found errors, see $RUN/check.txt"
        return 1
    fi
    local fs part
    fs="$("$ROOT/lab/check-disk.sh" "$1" btrfs inspect-internal dump-super {} | awk '$1 == "dev_item.total_bytes" { print $2 }')"
    part="$("$ROOT/lab/check-disk.sh" "$1" stat -c %s {})"
    echo "file system: $fs bytes, partition: $part bytes"
    [ -n "$fs" ] && [ "$fs" -le "$part" ] || { echo "FAIL: the file system is larger than its partition"; return 1; }
}
