#!/usr/bin/env bash
# Linux permissions test: Linux makes private and public files on the Windows disk. In Windows, the account that is
# linked to the Linux user must have the same rights as in Linux, and another account must not get more.
# The linked user then saves files in the ways that programs do. Linux must find its owner, group and mode unchanged.
# Usage: tests/linux-permissions/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-linux-permissions}"
mkdir -p "$RUN"
DISK="$RUN/vm/disk.qcow2"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1
grep -aq '^READY' "$RUN/vm/serial.log" || die "Windows did not make the users"
"$ROOT/tools/lab/linux-vm.sh" "$DISK" "$HERE/linux.sh" >"$RUN/linux.txt" 2>&1
grep -aq '^MADE' "$RUN/linux.txt" || die "Linux did not make the files, see $RUN/linux.txt"

mdel -i "$RUN/vm/job.img@@1M" ::/job/done # or Windows skips the job
echo check | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/check.txt
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1
grep -aq '^CHECKED' "$RUN/vm/serial.log" || die "the check in Windows did not finish, see $RUN/vm/out"
"$ROOT/tools/lab/linux-vm.sh" "$DISK" "$HERE/check.sh" >"$RUN/check.txt" 2>&1

cat "$RUN/check.txt" "$RUN/vm/serial.log" | tr -d '\r' | grep -a '^LINUX\|^WINDOWS' | LC_ALL=C sort >"$RUN/found.txt"
"$ROOT/tools/lab/check-disk.sh" "$DISK" >"$RUN/btrfs-check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/btrfs-check.txt"
diff "$HERE/expected.txt" "$RUN/found.txt" || die "FAIL: < is what was expected, > is what happened"
echo "PASS: Linux's permissions count in Windows, and Windows keeps them"
