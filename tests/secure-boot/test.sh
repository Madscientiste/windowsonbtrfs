#!/usr/bin/env bash
# Secure Boot test: the boot loader checks the signature of each program it loads.
# 1. A good Windows must start.
# 2. Windows makes a driver without a signature inside a boot driver, and asks for test mode. It must start
#    again: the loader finds the driver in a catalog, and ignores test mode, however it is spelled.
#    Windows must say that Secure Boot is on.
# 3. The firmware turns Secure Boot off. Windows must start in test mode, and say that Secure Boot is off.
# 4. Linux changes one byte of a boot driver, with Secure Boot on again. The loader must refuse to start.
# Usage: tests/secure-boot/test.sh VM      (a VM from tools/lab/secure-boot.sh, or from tests/install with SECURE_BOOT=1)
# The screen of the refusal goes in the run's folder. The VM's disks are removed at the end.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM}"
[ -e "$LAB/vms/$VM/secure-boot" ] || die "$VM has Secure Boot off"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-secure-boot}"
mkdir -p "$RUN"
pid=
cleanup() {
    [ -z "$pid" ] || ! kill -0 "$pid" 2>/dev/null || python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit || true
    rm -rf "$RUN/vm/disk.qcow2" "$RUN/vm/job.img" "$RUN/vm/vars.fd" "$RUN/vm/tpm"
}
trap cleanup EXIT

RUN_DIR="$RUN/vm" "$ROOT/tools/lab/vm.sh" run "$VM" "$HERE/job" >"$RUN/vm.log" 2>&1 &
pid=$!
# Microsoft's loader starts the first entry, and this test is about ours. The job then makes every entry use ours.
! grep -q '^\[Backup\]' "$LAB/vms/$VM/freeldr.ini" || python3 "$HERE/../snapshot/keys.py" "$RUN/vm" "$RUN/menu" down ret
wait "$pid" || die "FAIL: Windows did not start twice; see $RUN/vm.log"
pid=
tr -d '\0\r' <"$RUN/vm/serial.log" >"$RUN/good-serial.txt"
tr -d '\0\r' <"$RUN/vm/out/options.txt" >"$RUN/options.txt"
! grep -a 'LOADER-SIGNATURES refused' "$RUN/good-serial.txt" || die "FAIL: the loader refused a good file"
mapfile -t reports < <(grep -a '^LOADER-SIGNATURES checked=' "$RUN/good-serial.txt")
[ "${#reports[@]}" -eq 2 ] || die "FAIL: ${#reports[@]} reports from the loader, not 2. Is its build older than the check?"
# report LINE: sets checked, catalog and ms from one report of the loader.
report() { read -r checked catalog ms < <(sed 's/.*checked=\([0-9]*\) catalog=\([0-9]*\) ms=\([0-9]*\).*/\1 \2 \3/' <<<"$1"); }

report "${reports[0]}"
echo "1. good Windows: $checked programs checked in $ms ms"
[ "$checked" -ge 50 ] || die "FAIL: only $checked programs were checked"
[ "$ms" -lt 1000 ] || die "FAIL: the check took $ms ms, and the limit is 1000"

report "${reports[1]}"
echo "2. with a catalog driver: $checked programs checked in $ms ms, $catalog through a catalog"
[ "$catalog" -ge 1 ] || die "FAIL: no program was checked through a catalog"
grep '^second:' "$RUN/options.txt" || die "FAIL: Windows did not report its second start"
! grep -i '^second:.*TESTSIGNING' "$RUN/options.txt" || die "FAIL: Windows started in test mode"
for word in TESTSIGNING X=TESTSIGNING; do
    grep -aq "^LOADER-SIGNATURES ignored $word\$" "$RUN/good-serial.txt" || die "FAIL: the loader did not say it ignored $word"
done

# says START ON: whether Windows reported in that start that Secure Boot is on (1) or off (0).
says() {
    local firmware=False
    [ "$2" = 0 ] || firmware=True
    grep "^$1 state:" "$RUN/options.txt" || die "FAIL: Windows did not report its $1 start"
    grep -q "^$1 state: firmware=$firmware registry=$2 status=0 enabled=$2 capable=1\$" "$RUN/options.txt" ||
        die "FAIL: Windows does not say what the firmware says about Secure Boot"
}
says second 1

fw_vars() { uvx --quiet --from virt-firmware==26.12.1 virt-fw-vars --inplace "$RUN/vm/vars.fd" "$@" 2>/dev/null; }
fw_vars --set-false SecureBootEnable
mdel -i "$RUN/vm/job.img@@1M" ::/job/done # or Windows skips the job
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 || die "FAIL: Windows did not start with Secure Boot off; see $RUN/vm.log"
tr -d '\0\r' <"$RUN/vm/out/options.txt" >"$RUN/options.txt"
says third 0
grep -i '^third:.*TESTSIGNING' "$RUN/options.txt" || die "FAIL: Windows did not start in test mode with Secure Boot off"
fw_vars --sb
echo "3. with Secure Boot off: a normal start in test mode"

"$ROOT/tools/lab/linux-vm.sh" "$RUN/vm/disk.qcow2" "$HERE/change.sh" >"$RUN/linux.log" 2>&1 || true
grep -a '^CHANGED' "$RUN/linux.log" || die "Linux did not change the driver; see $RUN/linux.log"

rm -f "$RUN/vm/serial.log" "$RUN/vm/qmp.sock" # or the loop below reads the good start's report
"$ROOT/tools/lab/vm.sh" again "$RUN/vm" >>"$RUN/vm.log" 2>&1 &
pid=$!
for _ in $(seq 120); do
    ! grep -aqE 'LOADER-SIGNATURES (refused|checked=)' "$RUN/vm/serial.log" 2>/dev/null || break
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
done
sleep 2 # for the message on the screen
tr -d '\0\r' <"$RUN/vm/serial.log" >"$RUN/changed-serial.txt"
! kill -0 "$pid" 2>/dev/null || "$ROOT/tools/lab/vm.sh" shot "$RUN/vm" "$RUN/refused.png" || true
grep -aE 'LOADER-SIGNATURES (refused|checked=)' "$RUN/changed-serial.txt" || die "FAIL: the loader said nothing in 2 minutes"
! grep -aq 'LOADER-SIGNATURES checked=' "$RUN/changed-serial.txt" || die "FAIL: Windows started from a changed driver"
grep -aq 'LOADER-SIGNATURES refused disk.sys: the file was changed' "$RUN/changed-serial.txt" ||
    die "FAIL: the loader stopped for another reason"
echo "4. PASS: the changed driver was refused (screen: $RUN/refused.png)"
