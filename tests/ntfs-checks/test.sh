#!/usr/bin/env bash
# Runs the checks written in system/driver/ntfs-checks.toml, one for each Windows file that asks for the file system's name.
# Run it on an NTFS VM too: a check that fails there is wrong itself.
# Usage: tests/ntfs-checks/test.sh VM
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-ntfs-checks}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
"$ROOT/system/driver/ntfs-checks.py" check
"$ROOT/system/driver/ntfs-checks.py" tests >"$RUN/job/checks.ps1"
rc=0
RUN_DIR="$RUN/vm" RUN_TIMEOUT=15m "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || rc=$?
cat "$RUN/vm/out/results.txt" || true
[ "$rc" = 0 ] || die "FAIL: see $RUN/vm.log"
echo "PASS: ntfs checks"
