#!/usr/bin/env bash
# A real Linux with Arch's kernel hibernates with a btrfs mounted, another system writes to it, and Linux wakes up.
# Cases: A. freeze_filesystems 0, drive changed. B. 1, changed. C. 1, unchanged.
# Usage: tests/linux-hibernate/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
use_btrfs_progs
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-linux-hibernate}"
mkdir -p "$RUN"
TMP="$(mktemp -d -p "$RUN")"
trap 'rm -rf "$TMP"' EXIT

PKG="$LAB/cache/arch-kernel/linux-7.3.11.arch1-2-x86_64.pkg.tar.zst"
fetch https://archive.archlinux.org/packages/l/linux/linux-7.3.11.arch1-2-x86_64.pkg.tar.zst \
    a26197d0d41e819ac89554e80f9383137c5e7e8441145ac5bd81e28d14beec82 "$PKG"
tar --zstd -xOf "$PKG" usr/lib/modules/7.3.11-arch1-2/vmlinuz >"$TMP/vmlinuz"
[ -f "$LAB/cache/linux-vm-2/base.cpio" ] || "$ROOT/tools/lab/linux-vm.sh" prepare
mkdir -p "$TMP/root"/{bin,proc,sys,dev,mnt,tmp}
(cd "$TMP/root" && cpio -id --quiet bin/busybox <"$LAB/cache/linux-vm-2/base.cpio")
cp "$HERE/init" "$TMP/root/init"
(cd "$TMP/root" && find . | cpio -o -H newc --quiet) >"$TMP/initrd"

boot() { # boot CASE MODE [FREEZE]
    "$ROOT/tools/lab/place.py" timeout 3m qemu-system-x86_64 -name lab-linux-hibernate -machine q35,accel=kvm -cpu host -smp 2 -m 1G -display none -no-reboot -nic none \
        -kernel "$TMP/vmlinuz" -initrd "$TMP/initrd" -append "console=ttyS0 no_console_suspend mode=$2 freeze=${3:-0}" \
        -serial stdio -monitor none -drive "file=$TMP/swap.raw,if=virtio,format=raw" \
        -drive "file=$TMP/data.raw,if=virtio,format=raw" </dev/null | tr -d '\r' >>"$RUN/$1.log" || true
}
run_case() { # run_case NAME FREEZE CHANGE
    rm -f "$TMP/swap.raw" "$TMP/data.raw"
    truncate -s 1G "$TMP/swap.raw" "$TMP/data.raw"
    mkfs.btrfs -q -L shared "$TMP/data.raw"
    boot "$1" first "$2"
    [ "$3" = no ] || boot "$1" other
    boot "$1" resume
    btrfs check --readonly --check-data-csum "$TMP/data.raw" >"$RUN/$1-check.txt" 2>&1 && echo "STEP CHECK clean" >>"$RUN/$1.log" ||
        echo "STEP CHECK errors" >>"$RUN/$1.log"
    grep -a '^STEP\|^DMESG' "$RUN/$1.log" | sed "s/^/$1: /"
}
want() { grep -aq "^STEP $2" "$RUN/$1.log" || echo "FAIL: $1 did not show: $2"; }

{
    run_case A 0 yes
    run_case B 1 yes
    run_case C 1 no
    for c in A B C; do
        want $c 'RESUMED'; ! grep -aq '^STEP NO-IMAGE\|^STEP HIBERNATE-FAILED' "$RUN/$c.log" || echo "FAIL: $c did not hibernate"
    done
    want A 'NEW-WRITE ok'
    ! grep -aq '^STEP OTHER-FILES right' "$RUN/A.log" || echo "FAIL: A kept the other system's files"
    want B 'MOUNT ro'; want B 'NEW-WRITE refused'; want B 'REMOUNT writable'; want B 'OTHER-FILES right'
    want B 'LINUX-FILES right'; want B 'CHECK clean'
    grep -aq 'DMESG.*modified unexpectedly' "$RUN/B.log" || echo "FAIL: B did not show the message of btrfs"
    want C 'MOUNT rw'; want C 'OPEN-FILE-WRITE ok'; want C 'NEW-WRITE ok'; want C 'LINUX-FILES right'; want C 'CHECK clean'
} | tee "$RUN/result.txt"
! grep -q '^FAIL' "$RUN/result.txt" || die "FAIL: see $RUN/result.txt"
echo "PASS: with freeze_filesystems 1, Linux noticed the change during hibernation and wrote nothing"
