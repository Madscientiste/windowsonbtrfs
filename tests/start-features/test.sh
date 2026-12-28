#!/usr/bin/env bash
# Asks Windows what its boot loader gave it, then turns on Hyper-V and memory integrity and asks again.
# Usage: tests/start-features/test.sh VM      (run it on an NTFS VM too: Microsoft's own loader passes)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-start-features}"
mkdir -p "$RUN"
MEM="${MEM:-6G}" NESTED=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 ||
    die "the run did not finish; see $RUN/vm.log"
out="$RUN/vm/out"
bad=0
check() { if "${@:2}"; then echo "ok      $1"; else echo "MISSING $1"; bad=1; fi; }
last() { grep -Eq "$1" "$out/report-3.txt"; }
kernels="$(cat "$out"/report-?.txt | awk '/ntoskrnl/ { print $2 }' | sort -u | wc -l)"
check "the kernel's address changes at each start" [ "$kernels" -eq 3 ]
check "Windows' processor fixes are loaded" grep -q mcupdate "$out/report-1.txt"
# Windows keeps the older records, so each start has to add one.
records="$(cat "$out"/report-?.txt | grep '^measured boot logs *[0-9]' | sort -u | wc -l)"
check "the TPM has a record of each start" [ "$records" -eq 3 ]
check "Windows checks which programs may run" last '^code integrity +08-00-00-00-.[4-7C-F]'
check "the hypervisor runs" last 'Hypervisor successfully started'
check "Hyper-V starts a virtual machine" last 'start an empty VM +Running'
check "virtualization-based security runs" last '^VBS status.* 2'
check "memory integrity runs" last '^VBS services running.*2'
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
[ "$bad" = 0 ] || die "FAIL: the lines marked MISSING; the reports are in $out"
echo "PASS: Windows gets everything from its boot loader"
