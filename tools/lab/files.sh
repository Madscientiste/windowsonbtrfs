#!/usr/bin/env bash
# Reads and changes files on the two small partitions of a lab VM, without starting it, without root and without a copy.
# Usage: tools/lab/files.sh VM boot|job ls [PATH]
#        tools/lab/files.sh VM boot|job get PATH [FILE]     without FILE, it prints what is in PATH
#        tools/lab/files.sh VM boot|job put FILE PATH       with - as FILE, it writes what comes in
# VM is the folder of a run, or the name of a base VM.
#   boot   the boot partition, such as EFI/WindowsOnBtrfs/freeldr.ini. The VM must be off
#   job    the disk of the job: job/ has its files, and out/ its results. ls and get also work while the VM runs
# A base VM only takes a file with the BUILD=NAME that made it. No disk may need the one that changes.
# To run the job of a VM again, use NEW_JOB=1 tools/lab/vm.sh again.
set -euo pipefail
. "$(dirname "$0")/env.sh"

usage() {
    sed -n '3,5s/^# //p' "$0" >&2
    exit 1
}
[ $# -ge 3 ] || usage
DIR="$1" PART="$2" DO="$3"
shift 3
[ -d "$DIR" ] || DIR="$LAB/vms/$DIR"
[ -d "$DIR" ] || die "no VM at $DIR"
case "$PART" in
boot) disk="$DIR/disk.qcow2" ;;
job) disk="$DIR/job.img" ;;
*) usage ;;
esac
[ -e "$disk" ] || die "$DIR has no $(basename "$disk")"

runs() { python3 -I "$ROOT/tools/lab/qmp.py" "$DIR/qmp.sock" ping 2>/dev/null; }

# on_disk COMMAND...: runs it on the partition, which is {}.
on_disk() {
    if [ "$PART" = job ]; then
        "${@//\{\}/$disk@@1M}"
    else
        PART=boot "$ROOT/tools/lab/check-disk.sh" "$disk" "$@"
    fi
}

may_change() {
    local other
    ! runs || die "the VM in $DIR runs: stop it first"
    [ "$PART" = boot ] || return 0
    if [ "$(dirname "$(realpath "$DIR")")" = "$(realpath -m "$LAB/vms")" ]; then
        [ -n "${BUILD:-}" ] && [ "$(cat "$DIR/build" 2>/dev/null)" = "$BUILD" ] ||
            die "$(basename "$DIR") is a base VM. Only the BUILD=NAME that made it may change it"
    fi
    other="$(made_from "$disk" "$LAB"/vms/*/*.qcow2 "$LAB"/runs/*/*.qcow2 "$LAB"/runs/*/*/*.qcow2 "$DIR"/*.qcow2)"
    [ -z "$other" ] || die "$other is made from this disk, and a change would break it"
}

case "$DO:$#" in
ls:[01])
    [ "$PART" = job ] || ! runs || die "the VM in $DIR runs: its boot partition can only be read when it is off"
    on_disk mdir -i {} "::/${1:-}"
    ;;
get:[12])
    [ "$PART" = job ] || ! runs || die "the VM in $DIR runs: its boot partition can only be read when it is off"
    if [ $# = 2 ]; then
        on_disk mcopy -s -n -i {} "::/$1" "$2"
    else
        # check-disk.sh puts errors and output together, so the file takes a way of its own.
        tmp="$(mktemp -d)"
        trap 'rm -rf "$tmp"' EXIT
        on_disk mcopy -n -i {} "::/$1" "$tmp/file" >&2
        cat "$tmp/file"
    fi
    ;;
put:2)
    may_change
    if [ "$PART" = boot ] && [ ! -w "$disk" ]; then # a finished base VM
        trap 'chmod a-w "$disk"' EXIT
        chmod u+w "$disk"
    fi
    WRITE=1 on_disk mcopy -s -o -i {} "$1" "::/$2"
    ;;
*) usage ;;
esac
