#!/usr/bin/env bash
# Windows writes a new boot manager on the boot partition, as it does for Secure Boot. It must not replace our
# loader, and Windows must still start from btrfs, twice.
# Usage: tests/boot-manager-update/test.sh VM      (a VM from tests/install/test.sh, with SECURE_BOOT=1)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-boot-manager-update}"
RUN_TIMEOUT="${RUN_TIMEOUT:-25m}" RUN_DIR="$RUN" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" ||
    die "FAIL: Windows did not start 3 times, see $RUN"
tr -d '\r' <"$RUN/out/results.txt"
grep -q '^replaced: True' "$RUN/out/results.txt" || die "Windows did not write its boot manager, so this test proves nothing"
grep -q '^started 3 times' "$RUN/out/results.txt" || die "FAIL: Windows did not start 3 times"
[ "$(tr -d '\0\r' <"$RUN/serial.log" | grep -ac '^LOADER-START microsoft')" -eq 3 ] || die "FAIL: our loader was not in each start"
echo "PASS: Windows updated its boot manager, and our loader still starts it"
