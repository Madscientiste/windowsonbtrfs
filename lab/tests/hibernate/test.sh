#!/usr/bin/env bash
# Hibernation test: Windows hibernates and the VM powers off. Started again, Windows must go on
# where it was: the job shows a secret that only its memory held. Then it hibernates once more
# and the VM comes back with less memory. Windows must refuse that resume and start fresh.
# After each stop, Linux reads the start of hiberfil.sys and checks the whole btrfs disk.
# Usage: lab/tests/hibernate/test.sh VM      (a VM from lab/patch-driver.sh)
# MEM is the VM's memory in GiB (default 4G). The last start gets 1 GiB less.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../env.sh"
VM="${1:?usage: test.sh VM}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-hibernate}"
export MEM="${MEM:-4G}" RUN_TIMEOUT="${RUN_TIMEOUT:-15m}"
[[ "$MEM" =~ ^[2-9]G$ ]] || die "MEM must be 2G to 9G"
BTRFS="$LAB/tools/btrfs-progs-lab/btrfs" # from lab/build-btrfs-progs.sh
[ -x "$BTRFS" ] || BTRFS=btrfs
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"

# boot NAME COMMAND...: one start of the VM, until it powers off by itself. Sets "header".
boot() {
    local name="$1"
    shift
    rm -f "$RUN/vm/qmp.sock"
    "$@" >>"$RUN/vm.log" 2>&1 || die "$name: the VM did not stop by itself; see $RUN/vm.log"
    mtype -i "$RUN/vm/job.img@@1M" ::/out/log.txt 2>/dev/null | tr -d '\r' >"$RUN/log-$name.txt" || true
    "$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/check-$name.txt" 2>&1 ||
        die "$name: btrfs check found errors, see $RUN/check-$name.txt"
    header="$("$ROOT/lab/check-disk.sh" "$RUN/vm/disk.qcow2" python3 -I "$HERE/header.py" "$BTRFS" {})"
    echo "$name: btrfs check: no error. hiberfil.sys starts with $header"
}
# said NAME WORD: the job's line that starts with WORD, in its log as it was after that start.
said() { grep -a "^$2" "$RUN/log-$1.txt" | head -1 || true; }

boot hibernate env RUN_DIR="$RUN/vm" "$ROOT/lab/vm.sh" run "$VM" "$RUN/job"
read -r _ hash _ pid < <(said hibernate HASH) || die "the job did not start; see $RUN/vm.log"
[ "$header" = HIBR ] && [ -z "$(said hibernate RESUMED)" ] || die "Windows did not hibernate: no saved session in hiberfil.sys"

boot resume "$ROOT/lab/vm.sh" again "$RUN/vm"
read -r _ secret _ pid_after < <(said resume RESUMED) || die "Windows did not resume: $(said resume FRESH)"
[ "$(printf %s "$secret" | sha256sum | cut -c1-64)" = "${hash,,}" ] || die "the secret after the resume is not the one from before"
[ "$pid_after" = "$pid" ] || die "another process answered after the resume"
echo "resume: the job (process $pid) went on, with the secret from before"
[ "$header" = HIBR ] || die "Windows did not hibernate a second time"

boot refused env MEM="$((${MEM%G} - 1))G" "$ROOT/lab/vm.sh" again "$RUN/vm"
[ -z "$(said refused RESUMED-AGAIN)" ] || die "Windows resumed on a machine with less memory"
fresh="$(said refused FRESH)"
[ -n "$fresh" ] || die "Windows did not start after the refused resume; see $RUN/vm.log"
[ "$header" != HIBR ] || die "the saved session is still there after a fresh start"
[[ "$fresh" == *"file ok" ]] || die "the file written after the first resume is damaged"
echo "refused: Windows started fresh, and the file written after the resume is intact"
echo "PASS: hibernate, resume, and a refused resume"
