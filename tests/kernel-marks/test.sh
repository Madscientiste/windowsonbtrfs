#!/usr/bin/env bash
# Kernel marks test: Windows sets marks and changes files, then restarts and looks again.
# On btrfs a real Linux works on the disk in between: it reads one marked file, writes to another,
# copies a mark to other files, as root can, and crashes after a write it made safe with fsync.
# Windows must then drop every mark that no longer fits.
# Usage: tests/kernel-marks/test.sh VM   (run it on the NTFS VM too: both must pass)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-kernel-marks}"
mkdir -p "$RUN"
serial() { tr -d '\r' <"$RUN/vm/serial.log"; }

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 || die "FAIL: the first run broke, see $RUN/vm.log"
serial >"$RUN/first.txt" # the second run starts a new serial log
grep -aq '^MARKS done' "$RUN/first.txt" || die "FAIL: the first run did not finish"

if grep -aq '^MARKS file system btrfs' "$RUN/first.txt"; then
    TOOL="$LAB/cache/kernel-marks/xattr"
    if [ ! -f "$TOOL" ]; then
        mkdir -p "$(dirname "$TOOL")"
        docker run --rm -v "$HERE:/src:ro" -v "$(dirname "$TOOL"):/out" alpine:3 sh -euc '
            apk add -q gcc musl-dev
            gcc -static -Os -o /out/xattr.new /src/xattr.c'
        mv "$TOOL.new" "$TOOL"
    fi
    {
        echo 'mount -t btrfs "$WINDOWS" /mnt || exit 1'
        echo "base64 -d >/tmp/xattr <<'B'"
        base64 "$TOOL"
        echo 'B'
        cat <<'S'
chmod +x /tmp/xattr
d=/mnt/wobt/marks
cat $d/lx-keep >/dev/null || exit 1
echo more >>$d/lx-write || exit 1
/tmp/xattr $d/lx-keep $d/lx-target trusted.EA trusted.EA 0 || exit 1
/tmp/xattr $d/lx-keep $d/lx-user trusted.EA user.EA 40 || exit 1
sync
head -c 4096 /dev/zero | dd of=$d/lx-log bs=4096 conv=notrunc,fsync 2>/dev/null || exit 1
echo LINUX done
echo b >/proc/sysrq-trigger
sleep 60
S
    } >"$RUN/linux.sh"
    "$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$RUN/linux.sh" >"$RUN/linux.log" 2>&1 || true # it crashes on purpose
    grep -aq '^LINUX done' "$RUN/linux.log" || die "FAIL: Linux did not finish, see $RUN/linux.log"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" btrfs inspect-internal dump-super {} |
        awk '$1 == "log_root" && $2 { found = 1 } END { exit !found }' || die "FAIL: Linux left no log"
fi

mdel -i "$RUN/vm/job.img@@1M" ::/job/done # or Windows skips the job
echo check | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/check.txt
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "FAIL: the second run broke, see $RUN/vm.log"
serial | grep -aq '^MARKS done' || die "FAIL: the second run did not finish"

{ cat "$RUN/first.txt"; serial; } | grep -a '^MARKS \(PASS\|FAIL\)' | tee "$RUN/results.txt"
! grep -q '^MARKS FAIL' "$RUN/results.txt" || die "FAIL: $(grep -c '^MARKS FAIL' "$RUN/results.txt") checks failed"
echo "PASS: $(grep -c '^MARKS PASS' "$RUN/results.txt") checks"
