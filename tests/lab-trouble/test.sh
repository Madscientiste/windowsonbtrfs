#!/usr/bin/env bash
# Kills the programs that the lab scripts use, and checks that each script says so in words that `wob prove` knows.
# Small stand-ins take the place of QEMU and btrfs.
# Usage: tests/lab-trouble/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'pkill -f "swtpm.*$TMP" || true; rm -rf "$TMP"' EXIT
export TMPDIR="$TMP"
fail() { echo "FAIL: $*" >&2; exit 1; }

export LAB="$TMP/lab"
# The real VMs of this computer, and its disk, don't matter here.
export WOB_COUNT_VMS=0 WOB_FREE_GB=0
BTRFS="$LAB/tools/btrfs-progs-7.3"
mkdir -p "$TMP/bin" "$TMP/root/tools" "$LAB/cache/linux-vm-2" "$BTRFS" "$LAB/vms/base" "$TMP/job"
cp -r "$HERE/../../tools/lab" "$TMP/root/tools/"
echo 'find_ovmf() { OVMF_CODE=none; }' >>"$TMP/root/tools/lab/env.sh"
touch "$LAB/cache/linux-vm-2/base.cpio" "$LAB/vms/base/os.txt" "$TMP/job/run.ps1"
cat >"$TMP/bin/qemu-system-x86_64" <<'SH'
#!/usr/bin/env bash
eval "$FAKE_QEMU"
SH
# Shows a file of the right size, as the real one does through FUSE.
cat >"$TMP/bin/qemu-storage-daemon" <<'SH'
#!/usr/bin/env bash
truncate -s "$(sed 's/.*,size=\([0-9]*\).*/\1/' <<<"$*")" "$(sed 's/.*mountpoint=\([^,]*\).*/\1/' <<<"$*")"
echo "$$" >"$LAB/daemon"
exec sleep 20
SH
cat >"$BTRFS/btrfs" <<'SH'
#!/usr/bin/env bash
eval "$FAKE_CHECK"
SH
chmod +x "$TMP/bin/"* "$BTRFS/btrfs"
export PATH="$TMP/bin:$BTRFS:$PATH" FAKE_QEMU=: FAKE_CHECK=:
truncate -s 8M "$TMP/disk.raw"
printf 'label: gpt\nstart=2048, size=4096, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n' | sfdisk --quiet "$TMP/disk.raw"
qemu-img convert -O qcow2 "$TMP/disk.raw" "$TMP/disk.qcow2"

# expect CODE WORDS SCRIPT [ARG]...: the script ends with this code, and says these words. No words: no trouble.
expect() {
    local code=0 want="$1" words="$2" script="$3"
    shift 3
    "$TMP/root/tools/lab/$script" "$@" >"$TMP/log" 2>&1 || code=$?
    [ "$code" = "$want" ] || fail "$script ended with $code, not $want: $(cat "$TMP/log")"
    if [ -n "$words" ]; then
        grep -q -- "$words" "$TMP/log" || fail "$script did not say '$words': $(cat "$TMP/log")"
    else
        ! grep -q '^error: \| Killed \|No space' "$TMP/log" || fail "$script told of trouble: $(cat "$TMP/log")"
    fi
}
disk="$TMP/disk.qcow2"
echo true >"$TMP/linux.sh"

# Two runs at once that need the same new file: one makes it, and the other waits.
mkdir "$TMP/makers"
cat >"$TMP/makers/docker" <<'SH'
#!/usr/bin/env bash
cd "$LAB/cache/linux-vm-2"
echo linux >>"$LAB/made"
touch base.cpio.new
sleep 0.5
mv base.cpio.new base.cpio
SH
cat >"$TMP/makers/curl" <<'SH'
#!/usr/bin/env bash
while [ "$1" != -o ]; do shift; done
echo download >>"$LAB/made"
echo text >"$2"
sleep 0.5
SH
cat >"$TMP/makers/git" <<'SH'
#!/usr/bin/env bash
case "$*" in
    *clone*) echo source >>"$LAB/made"; mkdir -p "${@: -1}"; sleep 0.5 ;;
    *) echo commit ;;
esac
SH
chmod +x "$TMP/makers/"*
twice() { # twice WHAT COMMAND...
    local new="$TMP/new-$1" runs=() run
    mkdir "$new"
    for _ in 1 2; do
        LAB="$new" PATH="$TMP/makers:$PATH" "${@:2}" >>"$new/log" 2>&1 &
        runs+=($!)
    done
    for run in "${runs[@]}"; do wait "$run" || fail "two runs made one $1 at once: $(cat "$new/log")"; done
    [ "$(cat "$new/made")" = "$1" ] || fail "the $1 was made twice"
}
in_env() { bash -euc '. "$0"; "$@"' "$TMP/root/tools/lab/env.sh" "$@"; }
twice linux "$TMP/root/tools/lab/linux-vm.sh" prepare
twice download in_env fetch https://example.com "$(echo text | sha256sum | cut -c1-64)" "$TMP/file"
twice source in_env source_at name https://example.com tag commit

FAKE_QEMU='echo EXIT-CODE 3' expect 3 "" linux-vm.sh "$disk" "$TMP/linux.sh"
FAKE_QEMU='kill -9 $$' expect 1 "QEMU exit 137" linux-vm.sh "$disk" "$TMP/linux.sh"
RUN_TIMEOUT=1s FAKE_QEMU='exec sleep 9' expect 1 "QEMU exit 124" linux-vm.sh "$disk" "$TMP/linux.sh"
expect 1 "the lab itself failed" linux-vm.sh "$TMP/no-disk" "$TMP/linux.sh"

expect 0 "" check-disk.sh "$disk"
FAKE_CHECK='echo damage; exit 1' expect 1 "" check-disk.sh "$disk"
FAKE_CHECK='kill -9 $$' expect 137 " Killed " check-disk.sh "$disk"
FAKE_CHECK='kill -9 "$(cat "$LAB/daemon")"; sleep 0.2; exit 1' expect 1 "QEMU did not show" check-disk.sh "$disk"
expect 1 "the lab itself failed" check-disk.sh "$TMP/no-disk"

RUN_DIR="$TMP/run" expect 1 "the lab itself failed" vm.sh run base "$TMP/job"
# A VM that something killed after its restart: the first start of the job had already written "exit-ok".
# shellcheck disable=SC2016  # the stand-in for QEMU reads this code later
job_ends() { # job_ends FILE...: these are on the job's disk when the VM stops
    printf 'eval "img=$(printf "%%s\\n" "$@" | sed -n "s/^if=none,id=job.*file=//p")"; '
    printf 'mmd -i "$img@@1M" ::/out; '
    for file in "$@"; do printf 'echo exit-ok | mcopy -i "$img@@1M" - ::/%s; ' "$file"; done
}
qemu-img create -q -f qcow2 "$LAB/vms/base/disk.qcow2" 1M
mkdir -p "$LAB/vms/base/tpm" && touch "$LAB/vms/base/vars.fd"
FAKE_QEMU="$(job_ends out/status.txt)" RUN_DIR="$TMP/killed" expect 1 "the job never finished" vm.sh run base "$TMP/job"
FAKE_QEMU="$(job_ends job/done)" RUN_DIR="$TMP/no-status" expect 1 "the job never finished" vm.sh run base "$TMP/job"
FAKE_QEMU="$(job_ends out/status.txt)" RUN_DIR="$TMP/asleep" ASLEEP=1 expect 0 "" vm.sh run base "$TMP/job"
FAKE_QEMU="$(job_ends out/status.txt job/done)" RUN_DIR="$TMP/whole" expect 0 "" vm.sh run base "$TMP/job"
# The real TPM, but its number comes late, as on a busy computer.
mkdir "$TMP/late"
cat >"$TMP/late/swtpm" <<SH
#!/usr/bin/env bash
"$(command -v swtpm)" "\${@/%tpm.pid/tpm.late}"
(sleep 1; mv "$TMP/whole/tpm.late" "$TMP/whole/tpm.pid") >/dev/null 2>&1 &
SH
chmod +x "$TMP/late/swtpm"
PATH="$TMP/late:$PATH" expect 1 "at most 4 extra disks" vm.sh again "$TMP/whole" 1 2 3 4 5
# soon COMMAND...: waits up to 10 seconds for it.
soon() {
    for _ in {1..200}; do
        ! "$@" || return 0
        sleep 0.05
    done
    return 1
}
no_tpm() { ! pgrep -f "swtpm.*$TMP" >"$TMP/log"; }
soon no_tpm || fail "a TPM stays, although its VM never came: $(cat "$TMP/log")"
swtpm socket --tpm2 --tpmstate dir="$TMP/whole/tpm" --ctrl type=unixio,path="$TMP/whole/tpm.sock" \
    --pid file="$TMP/whole/tpm.pid" --daemon
soon [ -s "$TMP/whole/tpm.pid" ]
running="$(cat "$TMP/whole/tpm.pid")"
mkdir "$TMP/no-tpm"
printf '#!/bin/sh\nexit 1\n' >"$TMP/no-tpm/swtpm"
chmod +x "$TMP/no-tpm/swtpm"
PATH="$TMP/no-tpm:$PATH" expect 1 "the lab itself failed" vm.sh again "$TMP/whole"
kill "$running" || fail "a second start stopped the TPM of the VM that runs"
touch "$TMP/run/writes.raw" # but no disk
expect 1 "the lab itself failed" lose-writes.sh "$TMP/run"

# answer DIR STATUS: takes the place of the QEMU that runs in DIR, for one connection.
answer() {
    mkdir "$1"
    python3 -I - "$1/qmp.sock" "$2" <<'PY' &
import json, socket, sys
server = socket.socket(socket.AF_UNIX)
server.bind(sys.argv[1])
server.listen()
talk = server.accept()[0].makefile("rw")
print("{}", file=talk, flush=True)
for line in talk:
    print(json.dumps({"return": {"status": sys.argv[2]}}), file=talk, flush=True)
PY
    until [ -S "$1/qmp.sock" ]; do sleep 0.1; done
    sleep 0.1 # until it listens
}
answer "$TMP/fine" running
expect 0 "" qmp.py "$TMP/fine/qmp.sock" quit
answer "$TMP/full" io-error
expect 0 "No space left on device" qmp.py "$TMP/full/qmp.sock" quit
answer "$TMP/shot" io-error
expect 1 "No space left on device" vm.sh shot "$TMP/shot" "$TMP/shot.png"
expect 1 "no screenshot" vm.sh shot "$TMP/full" "$TMP/shot.png" # that VM is gone
! grep -q "the lab itself failed" "$TMP/log" || fail "a VM that had stopped was called trouble"

# A cut test of the driver's log, where the cut leaves a log or not. Windows is a stand-in here.
cuts="$TMP/cuts"
mkdir -p "$cuts/tests" "$cuts/tools/lab"
cp -R "$HERE/../safe-write-cut" "$cuts/tests/"
cp "$HERE/../../tools/lab/env.sh" "$cuts/tools/lab/"
# shellcheck disable=SC2016  # env.sh runs this code later
echo 'sleep() { command sleep 0.05; }; python3() { touch "$RUN/vm/quit"; }' >>"$cuts/tools/lab/env.sh"
touch "$LAB/vms/base/freeldr.ini"
cat >"$cuts/tools/lab/vm.sh" <<'SH'
#!/usr/bin/env bash
dir="${RUN_DIR:-$2}"
[ "$1" = run ] || dir="$2"
mkdir -p "$dir" && touch "$dir/disk.qcow2" && rm -f "$dir/quit"
printf '%s\n' CHECK-DONE 'START a 1' 'START b 1' 'START c 1' end >"$dir/serial.log"
[ "$1" = again ] || until [ -e "$dir/quit" ]; do sleep 0.05; done
SH
printf '#!/usr/bin/env bash\necho LOG-REPLAYED\n' >"$cuts/tools/lab/linux-vm.sh"
# shellcheck disable=SC2016  # the stand-ins read this code later
{
    printf '#!/usr/bin/env bash\necho "log_root $LOG_ROOT"\n' >"$cuts/tools/lab/check-disk.sh"
    printf '#!/usr/bin/env bash\ntouch "${@: -1}"\n' >"$TMP/makers/qemu-img"
    printf '#!/usr/bin/env bash\n[ "$4" != - ] || cat >/dev/null\n' >"$TMP/makers/mcopy"
}
chmod +x "$cuts/tools/lab/"*.sh "$TMP/makers/"*
cut_once() { LOG_ROOT="$1" RUN_DIR="$TMP/cut-$1" PATH="$TMP/makers:$PATH" bash "$cuts/tests/safe-write-cut/test.sh" base 1 >"$TMP/log" 2>&1; }
cut_once 4096 || fail "a cut that left a log did not pass: $(cat "$TMP/log")"
! cut_once 0 || fail "a cut test passed without a log on the disk"
grep -q "proves nothing" "$TMP/log" || fail "it did not say why: $(cat "$TMP/log")"
echo "PASS: every dead program is told"
