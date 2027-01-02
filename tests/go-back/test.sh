#!/usr/bin/env bash
# Tests "wob-snapshot start", the program behind "Restart and try it" in WoB Manager. Windows restarts by itself from one step to the
# next, and nobody touches the boot menu:
#   1. A normal user can't leave a choice for the boot loader. The PC then restarts with a damaged choice.
#   2. The normal Windows comes. The next restart has the choice of a snapshot that is deleted.
#   3. The normal Windows comes. A program stops a restart, and the user cancels it. No choice stays. Then a left choice
#      must not stop Windows from waking after hibernation.
#   4. The snapshot starts, and the start after it is normal. A change that waited for a restart is done.
#   5. A snapshot that can't start gets a reset. The normal Windows comes.
# Usage: tests/go-back/test.sh VM      (a VM from tools/lab/update-driver.sh, with a boot loader that can start once)
# Needs tools/lab/btrfs-progs/build.sh once.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
. "$HERE/../snapshot-manager/starts.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-go-back}"
mkdir -p "$RUN/job"
cp "$HERE/job/"* "$HERE/../snapshot-attack/job/"{tool.ps1,btrfs.cs} "$RUN/job/"
"$ROOT/apps/recovery/build.sh" "$RUN/job/wob-snapshot.exe"
hand=
trap '[ -z "$hand" ] || kill "$hand" 2>/dev/null || true' EXIT

# part WORD NAME COMMAND...: starts the VM, and presses a key or the reset button when the job says WORD.
part() {
    local word="$1" name="$2" vm
    shift 2
    "$@" >>"$RUN/vm.log" 2>&1 &
    vm=$!
    python3 -I "$HERE/hand.py" "$RUN/vm" "$word" "$RUN/$word.png" &
    hand=$!
    wait "$vm" || die "Windows did not finish; see $RUN/vm.log"
    wait "$hand" || die "FAIL: Windows did not come to the step \"$word\", see $RUN/vm/out/results.txt"
    check "$name"
}
export RUN_DIR="$RUN/vm"
ASLEEP=1 part blocked asleep "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job"
part broken last "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
echo "PASS: a snapshot starts once, and every wrong or left choice leads to the normal Windows"
