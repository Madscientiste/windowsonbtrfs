#!/usr/bin/env bash
# Low-memory test: Windows uses more memory than it has, so it lives from its page file while files are saved.
# Fails when Windows is silent for a minute: the driver then waits for memory that only the driver can read back.
# Usage: tests/low-memory/test.sh VM [SECONDS]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [SECONDS]}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-low-memory}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$RUN/job/"
echo "${2:-90}" >"$RUN/job/seconds.txt"
serial="$RUN/vm/serial.log"
MEM=3G RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
pid=$!
beats() { tr -d '\0' <"$serial" 2>/dev/null | grep -ac '^BEAT\|^ALIVE' || true; }
last=0 silent=0
while kill -0 "$pid" 2>/dev/null; do
    sleep 1
    now="$(beats)"
    if [ "${now:-0}" = "$last" ]; then silent=$((silent + 1)); else silent=0 last="$now"; fi
    # Starting and stopping Windows takes longer.
    [ "$silent" -lt "$([ "$last" = 0 ] && echo 300 || echo 60)" ] || {
        "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/frozen.png"
        [ -n "${KEEP:-}" ] || python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
        die "FAIL: Windows froze after $last seconds of work; see $RUN/frozen.png"
    }
done
tr -d '\0\r' <"$serial" | grep -a '^BEAT' | tail -n 1
tr -d '\0\r' <"$serial" | grep -aq '^ALIVE' || die "FAIL: the job did not finish; see $RUN/vm.log"
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/check.txt"
fi
echo "PASS: low memory"
