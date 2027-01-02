#!/usr/bin/env bash
# Linux and Windows take turns on one btrfs drive, also while Windows hibernates. tests/README.md says how.
# Usage: tests/shared-drive/test.sh VM   (a VM on btrfs that can hibernate)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-shared-drive}"
export MEM="${MEM:-4G}" RUN_TIMEOUT="${RUN_TIMEOUT:-15m}"
mkdir -p "$RUN"
TMP="$(mktemp -d -p "$RUN")"
trap 'rm -rf "$TMP" "$RUN/vm/disk.qcow2"' EXIT

# disk FILE LABEL SIZE [DIR]: a GPT disk with one btrfs partition of the type "Linux file system".
disk() {
    truncate -s "$3" "$TMP/part.raw"
    mkfs.btrfs -q -L "$2" ${4:+--rootdir "$4"} "$TMP/part.raw"
    local size
    size="$(stat -c %s "$TMP/part.raw")"
    truncate -s "$((size + 2 * 1048576))" "$1"
    echo "start=1MiB, size=$((size / 512)), type=0FC63DAF-8483-4772-8E79-3D69D8477DE4" | sfdisk -q --label gpt "$1"
    dd if="$TMP/part.raw" of="$1" bs=1M seek=1 conv=notrunc,sparse status=none
    btrfs inspect-internal dump-super "$TMP/part.raw" | awk '$1 == "fsid" { print $2 }' >>"$TMP/job/uuids.txt"
    rm "$TMP/part.raw"
}
linux() {
    { echo "ROUND=$1"; cat "$HERE/linux.sh"; } >"$TMP/linux.sh"
    qemu-img create -q -f qcow2 -F raw -b "$TMP/shared.raw" "$TMP/linux.qcow2"
    BTRFS="$BTRFS" "$ROOT/tools/lab/linux-vm.sh" "$TMP/linux.qcow2" "$TMP/linux.sh" >"$RUN/linux-$1.txt" 2>&1 || true
    qemu-img commit -q "$TMP/linux.qcow2"
    rm "$TMP/linux.qcow2"
    grep -a '^FAIL\|^CHECK\|^VERIFY\|^SCRUB\|^OWNER\|^EDIT\|^BEFORE' "$RUN/linux-$1.txt" | sed "s/^/linux $1: /"
    grep -aq "^LINUX-DONE $1" "$RUN/linux-$1.txt" || echo "FAIL: the Linux turn $1 did not finish; see $RUN/linux-$1.txt"
}
# windows N: what Windows said in its run N. Each start of QEMU begins a new serial log.
windows() {
    cat "$RUN/vm/serial.log" 2>/dev/null | tr -d '\r' | sed -n 's/^WIN //p' >"$RUN/windows-$1.txt"
    sed "s/^/windows $1: /" "$RUN/windows-$1.txt"
}

mkdir -p "$TMP/job" "$TMP/sys"
cp "$HERE/job/"*.ps1 "$TMP/job/"
"$ROOT/apps/updater/build.sh" "$TMP/job/wob-update.exe"
echo 'Linux closes the drive 01234567-89ab-cdef-0123-456789abcdef' >"$TMP/sys/.shared-with-windows"
disk "$TMP/shared.raw" shared 3G
disk "$TMP/linuxsys.raw" linuxsys 300M "$TMP/sys"
{
    linux seed
    ASLEEP=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$TMP/job" "$TMP/shared.raw" "$TMP/linuxsys.raw" >"$RUN/vm.log" 2>&1 ||
        echo "FAIL: the first Windows run failed; see $RUN/vm.log"
    windows 1
    grep -q '^ENABLE ' "$RUN/windows-1.txt" || echo "FAIL: the drive was not shared"
    grep -q '^ENABLE shared . linux=True on=True' "$RUN/windows-1.txt" || echo "FAIL: the list does not say that Windows may write"
    grep -q '^OFF shared . linux=True on=False' "$RUN/windows-1.txt" || echo "FAIL: the list does not say that Windows may only read"
    grep -q '^REFUSED linuxsys: set up Linux first' "$RUN/windows-1.txt" || echo "FAIL: a drive that Linux does not protect was not refused"
    grep -q '^REFUSED no drive: no internal' "$RUN/windows-1.txt" || echo "FAIL: a wrong UUID was not refused"
    [ "$(grep -c '^LOST 1' "$RUN/windows-1.txt")" = 2 ] || echo "FAIL: a drive without its Linux half, or without a disk, was not turned off"
    grep -q '^OFF write refused: .*protect' "$RUN/windows-1.txt" || echo "FAIL: the drive stayed writable after \"off\""
    for line in 'an open file, on=False, Readonly=0' 'a running program, on=True, Readonly=1' 'a mapped file, on=True, Readonly=1'; do
        grep -q "^BUSY ${line%%,*}, .*restart Windows" "$RUN/windows-1.txt" || echo "FAIL: with ${line%%,*}, nobody was told to restart Windows"
        grep -q "^STILL OPEN $line" "$RUN/windows-1.txt" || echo "FAIL: the drive did not stay as it was with $line"
    done
    [ "$(grep -c '^ENABLE shared . linux=True on=True' "$RUN/windows-1.txt")" = 4 ] || echo "FAIL: the drive was not writable each time"
    grep -q '^READY' "$RUN/windows-1.txt" || echo "FAIL: Windows did not hibernate"
    linux asleep
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" "$TMP/shared.raw" "$TMP/linuxsys.raw" >>"$RUN/vm.log" 2>&1 ||
        echo "FAIL: Windows did not finish after waking up; see $RUN/vm.log"
    windows 2
    grep -q '^RESUMED' "$RUN/windows-2.txt" || echo "FAIL: Windows did not go on after waking up"
    grep -q '^file open during sleep: refused' "$RUN/windows-2.txt" || echo "FAIL: a file open during sleep still read old data"
    linux last
} | tee "$RUN/result.txt"
! grep -q 'FAIL' "$RUN/result.txt" || die "FAIL: see $RUN/result.txt"
echo "PASS: Linux and Windows took turns on one drive, also across hibernation"
