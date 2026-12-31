#!/usr/bin/env bash
# For the tests that start one VM a few times. Source it after tools/lab/env.sh, with the run's folder in $RUN.
# The job writes "ok: ..." and "FAIL: ..." lines in results.txt, and "NAME done" at the end of each start.
seen=0

# check NAME: stops if the last start did not reach its end, or a step failed.
check() {
    tr -d '\r' <"$RUN/vm/out/results.txt" | tail -n +$((seen + 1)) | tee "$RUN/$1.txt"
    seen=$((seen + $(wc -l <"$RUN/$1.txt")))
    grep -qx "$1 done" "$RUN/$1.txt" || die "FAIL: the $1 start did not finish, see $RUN/vm.log"
    ! grep -q '^FAIL' "$RUN/$1.txt" || die "FAIL: see above"
    "$ROOT/tools/lab/check-disk.sh" "$RUN/vm/disk.qcow2" >"$RUN/$1-check.txt" 2>&1 || die "FAIL: btrfs check, see $RUN/$1-check.txt"
}

# start NAME [KEY]...: starts the VM again, and presses the keys in the boot menu. EXTRA_DISK is a second disk.
start() {
    rm -f "$RUN/vm/qmp.sock"
    NEW_JOB=1 "$ROOT/tools/lab/vm.sh" again "$RUN/vm" ${EXTRA_DISK:+"$EXTRA_DISK"} >>"$RUN/vm.log" 2>&1 &
    python3 "$ROOT/tests/snapshot/keys.py" "$RUN/vm" "$RUN/$1" "${@:2}"
    wait $! || die "Windows did not finish; see $RUN/vm.log"
}
