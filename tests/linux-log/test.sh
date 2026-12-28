#!/usr/bin/env bash
# Linux log test: Linux overwrites parts of a file on the Windows disk, calls them safe, and crashes.
# The new parts are then only in Linux's log. Windows has to find them when it starts.
# Usage: tests/linux-log/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-linux-log}"
mkdir -p "$RUN"
disk() { "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" "$@"; }

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1
grep -aq '^MADE' "$RUN/vm/serial.log" || die "Windows did not make the file"
"$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$HERE/linux.sh" >"$RUN/linux.log" 2>&1 || true
grep -aq '^SAFE' "$RUN/linux.log" || die "Linux did not write, see $RUN/linux.log"
disk btrfs inspect-internal dump-super {} | awk '$1 == "log_root" && $2 { found = 1 } END { exit !found }' || die "Linux left no log"

mdel -i "$RUN/vm/job.img@@1M" ::/job/done # or Windows skips the job
echo check | mcopy -o -i "$RUN/vm/job.img@@1M" - ::/job/check.txt
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1
grep -a '^PARTS' "$RUN/vm/serial.log" || die "FAIL: the check did not run"
grep -aq '^PARTS 64 new, 192 old, 0 wrong' "$RUN/vm/serial.log" || die "FAIL: Windows did not find what Linux wrote"
disk >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
echo "PASS: Windows replayed the log of Linux"
