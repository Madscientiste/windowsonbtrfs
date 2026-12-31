#!/usr/bin/env bash
# Below-a-file test: programs ask for names below a plain file, and move folders into themselves, on C: and on a second
# btrfs disk. That disk starts in a subvolume, so it shows the same top folder twice: as H:\ and as H:\$Root\top.
# Passes when each request gets its error and both disks are sound.
# Usage: tests/below-a-file/test.sh VM   (a VM on NTFS gives the wanted errors, without the second disk)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-below-a-file}"
use_btrfs_progs
mkdir -p "$RUN/job" "$RUN/root/top/deep"
trap 'rm -f "$RUN/top.img" "$RUN/vm/disk.qcow2"' EXIT

echo kept >"$RUN/root/top/deep/kept.txt"
truncate -s 1G "$RUN/top.img"
mkfs.btrfs -q -L LABTOP --subvol default:top --rootdir "$RUN/root" "$RUN/top.img"
cp "$HERE"/job/* "$RUN/job/"
btrfs inspect-internal dump-super "$RUN/top.img" | awk '$1 == "fsid" { print $2 }' >"$RUN/job/uuid.txt"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" "$RUN/top.img" >"$RUN/vm.log" 2>&1 || code=$?
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/results.txt" || die "the job did not start; see $RUN/vm.log"
cat "$RUN/results.txt"
btrfs check --readonly --check-data-csum "$RUN/top.img" >"$RUN/check-top.txt" 2>&1 || die "FAIL: the second disk is damaged, see $RUN/check-top.txt"
[ -z "${code:-}" ] || die "FAIL: a case got another error, or Windows stopped; see $RUN/vm.log"
[ ! -f "$LAB/vms/$VM/freeldr.ini" ] || "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 ||
    die "FAIL: the disk of Windows is damaged, see $RUN/check.txt"
echo "PASS: $(grep -c '^PASS' "$RUN/results.txt") cases, and the disks are sound"
