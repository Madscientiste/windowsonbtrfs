#!/usr/bin/env bash
# Hibernation test, in six starts of one VM. After each stop, Linux reads the start of hiberfil.sys
# and checks the whole btrfs disk.
#   1. Windows hibernates and the VM powers off.
#   2. Windows goes on where it was: the job shows a secret that only its memory held. The host cuts
#      the power at once. The saved session must already be unusable, or the next start would resume
#      it on a disk that moved on.
#   3. Windows starts fresh, and the file written after the resume is intact. It hibernates again.
#   4. The VM comes back with less memory. Windows must refuse that resume and start fresh. It
#      hibernates a third time, and the host hides the boot manager's settings file (BCD).
#   5. The boot manager stops on its Recovery screen, and turns the VM off after a while (or the host
#      cuts the power). The host puts the settings back: the boot manager could now resume the session.
#   6. Quibble sees the same session again, so it discards it and Windows starts fresh.
# Usage: tests/hibernate/test.sh VM      (a VM from tools/lab/update-driver.sh)
# MEM is the VM's memory in GiB (default 4G). The starts from the fourth on get 1 GiB less.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
export ASLEEP=1 # most starts here end in hibernation
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-hibernate}"
export MEM="${MEM:-4G}" RUN_TIMEOUT="${RUN_TIMEOUT:-15m}"
[[ "$MEM" =~ ^[2-9]G$ ]] || die "MEM must be 2G to 9G"
BTRFS="$LAB/tools/btrfs-progs-lab/btrfs" # from tools/lab/btrfs-progs/build.sh
[ -x "$BTRFS" ] || BTRFS=btrfs
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"

# stopped NAME: what Linux finds once the VM is off. Sets "header".
stopped() {
    local name="$1"
    tr -d '\r' <"$RUN/vm/serial.log" >"$RUN/serial-$name.log"
    mtype -i "$RUN/vm/job.img@@1M" ::/out/log.txt 2>/dev/null | tr -d '\r' >"$RUN/log-$name.txt" || true
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$name.txt" 2>&1 ||
        die "$name: btrfs check found errors, see $RUN/check-$name.txt"
    header="$("$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" python3 -I "$HERE/header.py" "$BTRFS" {})"
    echo "$name: btrfs check: no error. hiberfil.sys starts with $header"
}
# boot NAME COMMAND...: one start of the VM, until it powers off by itself.
boot() {
    local name="$1"
    shift
    rm -f "$RUN/vm/qmp.sock" "$RUN/vm/serial.log"
    "$@" >>"$RUN/vm.log" 2>&1 || die "$name: the VM did not stop by itself; see $RUN/vm.log"
    stopped "$name"
}
# power_cut NAME WORD SECONDS COMMAND...: one start of the VM. Cuts the power as soon as the job sends a line
# that starts with WORD, or after SECONDS, unless the VM stops first. Sets "heard" to that line, empty if none
# came. NAME.png keeps the last screen seen.
power_cut() {
    local name="$1" word="$2" seconds="$3" pid t
    shift 3
    rm -f "$RUN/vm/qmp.sock" "$RUN/vm/serial.log"
    "$@" >>"$RUN/vm.log" 2>&1 &
    pid=$!
    heard=
    for ((t = 0; t < seconds * 5; t++)); do
        sleep 0.2
        heard="$(tr -d '\r' <"$RUN/vm/serial.log" 2>/dev/null | grep -a "^$word" | head -1 || true)"
        [ -z "$heard" ] || break
        kill -0 "$pid" 2>/dev/null || break
        ((t % 25)) || "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/$name.png" 2>/dev/null || true
    done
    python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit 2>/dev/null || true
    wait "$pid" || true
    stopped "$name"
}
# rename_bcd FROM TO: renames the boot manager's settings file on the VM's EFI partition.
rename_bcd() {
    local disk="$RUN/vm/disk.qcow2"
    find_windows "$disk"
    qemu-img convert -O raw --image-opts \
        "driver=raw,offset=$ESP_START,size=$ESP_SIZE,file.driver=qcow2,file.file.filename=$disk" "$RUN/esp.raw"
    mren -i "$RUN/esp.raw" "::/EFI/Microsoft/Boot/$1" "::/EFI/Microsoft/Boot/$2"
    qemu-io -f qcow2 -c "write -q -s $RUN/esp.raw $ESP_START $ESP_SIZE" "$disk"
}
# said NAME WORD: the job's line that starts with WORD, in its log as it was after that start.
said() { grep -a "^$2" "$RUN/log-$1.txt" | head -1 || true; }
# fresh NAME N: checks that Windows started fresh for the Nth time, with the file from after the resume.
fresh() {
    local line
    line="$(said "$1" "FRESH $2 ")"
    [ -n "$line" ] || die "$1: Windows did not start fresh; see $RUN/vm.log and $RUN/log-$1.txt"
    grep -aq '^LOADER-START microsoft' "$RUN/serial-$1.log" || die "$1: Microsoft's loader did not start Windows"
    ! grep -aq '^LOADER-START own' "$RUN/serial-$1.log" || die "$1: Microsoft's loader gave up, and ours took over"
    [[ "$line" == *"file ok" ]] || die "$1: the file written after the first resume is damaged"
}

boot hibernate env RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job"
read -r _ hash _ pid < <(said hibernate HASH) || die "the job did not start; see $RUN/vm.log"
[ "$header" = HIBR ] && [ -z "$(said hibernate RESUMED)" ] || die "Windows did not hibernate: no saved session in hiberfil.sys"

power_cut resume 'RESUMED ' 600 "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
[ -n "$heard" ] || die "Windows did not resume; see $RUN/resume.png"
read -r _ secret _ pid_after <<<"$heard"
[ "$(printf %s "$secret" | sha256sum | cut -c1-64)" = "${hash,,}" ] || die "the secret after the resume is not the one from before"
[ "$pid_after" = "$pid" ] || die "another process answered after the resume"
[ "$(boot_log "$RUN/vm/disk.qcow2" | grep '^session: ')" = "session: woken" ] || die "the boot log does not say that Windows was woken"
echo "resume: the job (process $pid) went on with the secret from before, and the power was cut at once"
[ "$header" != HIBR ] || die "the session can still be resumed after the cut, on a disk that moved on"

boot fresh "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
fresh fresh 1
[ "$header" = HIBR ] || die "Windows did not hibernate a second time"
echo "fresh: Windows started fresh after the cut, and the file written after the resume is intact"

MEM="$((${MEM%G} - 1))G"
boot refused "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
[ -z "$(said refused 'RESUMED-AGAIN 1')" ] || die "Windows resumed on a machine with less memory"
fresh refused 2
[ "$(grep -c 'BdsDxe: starting' "$RUN/serial-refused.log")" = 2 ] || die "Quibble did not restart the machine once after the refused resume"
echo "refused: Quibble restarted the machine once, and Windows started fresh"
[ "$header" = HIBR ] || die "Windows did not hibernate a third time; see $RUN/vm/out/error.txt"

rename_bcd BCD BCD.hidden
power_cut stuck 'FRESH 3 ' 180 "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
[ -z "$heard" ] || die "the boot manager did not stop on its error screen, so this test can't check the way out"
[ "$header" = HIBR ] || die "the session went away while the boot manager was stuck"
echo "stuck: the boot manager stopped and Windows never started (last screen in $RUN/stuck.png)"
rename_bcd BCD.hidden BCD

boot last "$ROOT/tools/lab/vm.sh" again "$RUN/vm"
[ -z "$(said last 'RESUMED-AGAIN 2')" ] || die "Quibble handed the same session to the boot manager a second time"
fresh last 3
[ "$(grep -c 'BdsDxe: starting' "$RUN/serial-last.log")" = 1 ] || die "the machine restarted on the way to a fresh start"
[ "$header" != HIBR ] || die "the saved session is still there after a fresh start"
echo "last: Quibble discarded the session that failed before, and Windows started fresh"
echo "PASS: hibernate, resume, a power cut after the resume, a refused resume, and a stuck boot manager"
