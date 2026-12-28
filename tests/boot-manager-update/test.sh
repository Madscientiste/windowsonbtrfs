#!/usr/bin/env bash
# Windows writes a new boot manager on the boot partition, as it does for Secure Boot. It must not replace our
# loader, and Windows must still start from btrfs, twice.
# Usage: tests/boot-manager-update/test.sh VM      (a VM from tests/install/test.sh, with SECURE_BOOT=1)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
[ -f "$LAB/vms/$VM/secure-boot" ] || die "$VM has Secure Boot off, and Windows then writes no boot manager"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-boot-manager-update}"
RUN_TIMEOUT="${RUN_TIMEOUT:-25m}" RUN_DIR="$RUN" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" ||
    die "FAIL: Windows did not start 3 times, see $RUN"
tr -d '\r' <"$RUN/out/results.txt"
grep -q '^replaced: True' "$RUN/out/results.txt" || die "Windows did not write its boot manager, so this test proves nothing"
grep -q '^started 3 times' "$RUN/out/results.txt" || die "FAIL: Windows did not start 3 times"
ours() { tr -d '\r' <"$RUN/out/state-$1.txt" | awk 'tolower($0) ~ /(loader|bootx64)\.efi / { print $1, $NF }' | sort -u; }
[ "$(ours 1 | wc -l)" -eq 2 ] && [ "$(ours 1)" = "$(ours 3)" ] || die "FAIL: Windows changed our loader, see $RUN/out/state-3.txt"
[ "$(tr -d '\0\r' <"$RUN/serial.log" | grep -ac '^LOADER-START microsoft')" -eq 3 ] || die "FAIL: our loader was not in each start"
! tr -d '\0\r' <"$RUN/serial.log" | grep -aq '^LOADER-START own' || die "FAIL: the new boot manager did not start Windows, so ours did"
echo "PASS: Windows updated its boot manager, and our loader still starts it"
