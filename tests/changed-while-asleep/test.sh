#!/usr/bin/env bash
# Windows hibernates while it writes files. Then Linux changes the disk, and Windows wakes up.
# Windows remembers an old disk, so it must start fresh without a single write from the old session.
# Usage: tests/changed-while-asleep/test.sh VM [--untouched]   (a VM that can hibernate)
# With --untouched, Linux changes nothing and Windows must go on where it was.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [--untouched]}"
MODE="${2:-}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-changed-while-asleep}"
export MEM="${MEM:-4G}" RUN_TIMEOUT="${RUN_TIMEOUT:-8m}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
DISK="$RUN/vm/disk.qcow2"

log() { mtype -i "$RUN/vm/job.img@@1M" ::/out/log.txt 2>/dev/null | tr -d '\r'; }
# checked NAME: btrfs check, outside of Windows.
checked() {
    "$ROOT/tools/lab/check-disk.sh" "$DISK" >"$RUN/check-$1.txt" 2>&1 || die "$1: btrfs check found errors, see $RUN/check-$1.txt"
    echo "$1: btrfs check: no error"
}

ASLEEP=1 RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || die "the VM did not stop by itself; see $RUN/vm.log"
[ "$(log | tail -1)" = READY ] || die "Windows did not hibernate: $(log | tail -1)"
checked asleep
if [ "$MODE" != --untouched ]; then
    "$ROOT/tools/lab/linux-vm.sh" "$DISK" "$HERE/linux.sh" >"$RUN/linux.txt" 2>&1 || die "Linux could not change the disk; see $RUN/linux.txt"
    checked changed
fi

"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "Windows did not finish after waking up; see $RUN/vm.log"
last="$(log | tail -1)"
checked awake
if [ "$MODE" = --untouched ]; then
    [ "$last" = RESUMED ] || die "Windows did not go on: $last"
    echo "PASS: nothing changed, and Windows went on"
    exit
fi
"$ROOT/tools/lab/linux-vm.sh" "$DISK" "$HERE/check.sh" >"$RUN/files.txt" 2>&1 || die "$(grep FILES "$RUN/files.txt"): Windows wrote over Linux"
[ "$last" = FRESH ] || die "Windows went on with an old idea of the disk: $last"
echo "PASS: Windows started fresh, and all of Linux's files are whole"
