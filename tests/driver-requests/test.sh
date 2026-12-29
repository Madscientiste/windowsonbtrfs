#!/usr/bin/env bash
# Driver requests test: a normal Windows user, in the group Users only, sends the requests that a review proved
# dangerous. Each must be refused, or answered without harm, and Windows must still run at the end.
# Some of them write to a kernel address, so run it only on a throwaway VM, as here.
# Usage: tests/driver-requests/test.sh VM   (a VM on btrfs)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-driver-requests}"
mkdir -p "$RUN"
trap '[ -n "${KEEP:-}" ] || rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm"' EXIT

RUN_DIR="$RUN/vm" RUN_TIMEOUT=25m "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 || true
tr -d '\r' <"$RUN/vm/serial.log" | grep -a '^WINDOWS' | LC_ALL=C sort >"$RUN/found.txt" || true
[ ! -s "$RUN/vm/crash.log" ] || echo "Windows crashed: $(head -c 300 "$RUN/vm/crash.log")"
"$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/btrfs-check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/btrfs-check.txt"
diff "$HERE/expected.txt" "$RUN/found.txt" || die "FAIL: < is what was expected, > is what happened"
echo "PASS: the driver refuses what a normal user must not do"
