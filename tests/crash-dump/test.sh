#!/usr/bin/env bash
# Crash dumps: Windows gets blue screens on purpose, and writes each dump without our driver.
# After each one, the next start must have a small dump with the code of that blue screen. These are the moments:
#   - two starts in a row: after a dump, Windows makes a new page file at another place
#   - long after waking up, after two hibernations in a row
#   - after Linux took the blocks of the page file during hibernation. Windows must start fresh, and Linux's file must
#     stay whole, also after the next dump.
#   - after Linux made a snapshot, which shares the page file. The dump must be there, and the page file in the snapshot
#     must not change. Windows is then set to small dumps, as after an installation. The dumps before have the size
#     that Windows chooses.
#   - after our own snapshot program took one. Windows must be ready for a dump from the start.
# Usage: tests/crash-dump/test.sh VM [wake | taken | shared | own]
#   wake and taken want a driver from DEFINE=CRASH_ON_WAKE system/driver/build.sh. Windows then crashes right after
#   waking up, before our driver has looked at the disk. With wake, nothing changed and the dump must be good. With
#   taken, Linux took the blocks of the page file, and the boot loader must not wake Windows.
#   shared wants one from DEFINE=CRASH_ON_SHARED. Windows then crashes before it has replaced the page file that a
#   snapshot shares. There must be no dump, and the snapshot must not change.
#   own is only the last step, in about 2 minutes.
# On an NTFS VM, only the steps without Linux run. They must pass there too.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [wake | taken | shared | own]}"
case "${2:-}" in
"") plan=(crash crash sleep sleep work crash sleep-take crash small sleep-snapshot crash own) ;;
wake) plan=(sleep-crash) ;;
taken) plan=(sleep-take crash) ;;
shared) plan=(sleep-snapshot-crash) ;;
own) plan=(own) ;;
*) die "usage: test.sh VM [wake | taken | shared | own]" ;;
esac
if ! on_btrfs "$VM"; then plan=(crash crash sleep sleep work crash); fi
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-crash-dump}"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
[[ " ${plan[*]} " != *" own "* ]] || "$ROOT/apps/recovery/build.sh" "$RUN/job/wob-snapshot.exe"
printf '%s\n' "${plan[@]}" >"$RUN/job/plan.txt"
use_btrfs_progs
DISK="$RUN/vm/disk.qcow2"
# With Hyper-V's features, Windows tells QEMU about the crash, and QEMU stops the VM before the dump is written.
export HYPERV=0 ASLEEP=1 MEM="${MEM:-4G}" RUN_TIMEOUT="${RUN_TIMEOUT:-15m}"
log() { mtype -i "$RUN/vm/job.img@@1M" ::/out/log.txt 2>/dev/null | tr -d '\r'; }
# linux WHAT STEP
linux() {
    {
        echo "WHAT=$1 STEP=$2"
        cat "$HERE/linux.sh"
    } >"$RUN/linux.sh"
    BTRFS="$BTRFS" "$ROOT/tools/lab/linux-vm.sh" "$DISK" "$RUN/linux.sh" >"$RUN/linux-$1-$2.txt" 2>&1 ||
        die "Linux could not do '$1', see $RUN/linux-$1-$2.txt"
}
sum() { sed -n 's/^SUM //p' "$RUN/linux-$1.txt"; }

# Once the dump is written, Windows' own restart can freeze, on NTFS too. A person would then press reset.
press_reset() {
    local last='' line same=0
    while sleep 10; do
        python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" ping 2>/dev/null || continue
        line="$(log | tail -1 || true)"
        if [ "$line" = "$last" ]; then same=$((same + 1)); else same=0; fi
        last="$line"
        [[ "$line" == *crash && "$same" -ge 30 ]] || continue
        echo "The blue screen stayed after '$line', so the test pressed reset"
        python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" cmd system_reset >/dev/null || true
        same=0
    done
}
press_reset &
watcher=$!
trap 'kill "$watcher" 2>/dev/null || true' EXIT

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 || die "Windows did not stop by itself, see $RUN/vm.log"
taken=()
for step in "${!plan[@]}"; do
    [[ "${plan[step]}" == sleep* ]] || continue
    [ "$(log | tail -1)" = "$step begin ${plan[step]}" ] || die "Windows did not hibernate in step $step: $(log | tail -1)"
    case "${plan[step]}" in
    sleep-take) linux take "$step" && taken+=("$step") ;;
    sleep-snapshot*) linux snapshot "$step" && taken+=("$step") ;;
    esac
    cp "$RUN/vm/serial.log" "$RUN/serial-before-$step.txt"
    # The page file stays shared, so Windows would crash at each start.
    [ "${2:-}" != shared ] || export QEMU_ARGS=-no-reboot
    "$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "Windows did not stop after step $step, see $RUN/vm.log"
done
log | tee "$RUN/log.txt"

# good_dump STEP CODE: a 64-bit dump starts with PAGEDU64, and has the code of the blue screen at byte 56.
good_dump() {
    local dump="$RUN/vm/out/$1.dmp"
    mcopy -n -o -i "$RUN/vm/job.img@@1M" "::/out/$1.dmp" "$dump" 2>/dev/null || die "FAIL: no dump after step $1"
    [ "$(head -c 8 "$dump")" = PAGEDU64 ] && [ "$(od -An -tx4 -j56 -N4 "$dump" | tr -d ' ')" = "$2" ] || die "FAIL: the dump of step $1 is damaged"
    grep -q "^$1 .* refused 0$" "$RUN/log.txt" || die "FAIL: Windows could not get ready for the next dump after step $1"
}
for step in "${!plan[@]}"; do
    case "${plan[step]}" in
    crash) good_dump "$step" 000000ef ;;
    sleep) grep -q "^$step woken" "$RUN/log.txt" || die "FAIL: Windows did not go on after step $step" ;;
    sleep-crash) good_dump "$step" 000000e2 ;;
    sleep-snapshot-crash) [ "$(log | tail -1)" = "$step begin ${plan[step]}" ] || die "Windows did not crash, so this shows nothing" ;;
    own) grep -q "^$step refused 0$" "$RUN/log.txt" || die "FAIL: Windows could not get ready for a dump after our own snapshot" ;;
    sleep-*) grep -q "^$step fresh" "$RUN/log.txt" || die "FAIL: Windows woke up on a disk that changed in step $step" ;;
    esac
done
for step in "${taken[@]}"; do
    what="${plan[step]#sleep-}"
    before="$(sum "${what%-crash}-$step")"
    linux sum "$step"
    [ -n "$before" ] && [ "$before" = "$(sum "sum-$step")" ] || die "FAIL: a crash dump changed what Linux had from step $step"
done
if on_btrfs "$VM"; then
    "$ROOT/tools/lab/check-disk.sh" "$DISK" >"$RUN/check.txt" 2>&1 || die "FAIL: btrfs check found errors, see $RUN/check.txt"
fi
echo "PASS: ${plan[*]}"
