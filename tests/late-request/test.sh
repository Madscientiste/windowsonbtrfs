#!/usr/bin/env bash
# Late request test: a part of Windows asks a btrfs disk something after the driver let go of it, in a shutdown.
# Only a driver from DEFINE=ASK_AT_SHUTDOWN system/driver/build.sh asks at that moment. With another one, this only
# shows that Windows shuts down.
# Usage: tests/late-request/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-late-request}"
mkdir -p "$RUN"

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 || die "FAIL: Windows did not shut down, see $RUN/vm.log"
answers="$(tr -d '\r' <"$RUN/vm/serial.log" | sed -n 's/^LATE //p' | sort -u)" # one for each btrfs disk
case "$answers" in
answered) echo "PASS: the disk answered after the shutdown let go of it" ;;
"") echo "PASS: Windows shut down. This driver does not ask the disk at that moment" ;;
*) die "FAIL: a volume lost its list of disks" ;;
esac
