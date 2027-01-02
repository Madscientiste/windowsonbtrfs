#!/usr/bin/env bash
# Checks tools/lab/files.sh on a small made-up disk, and that NEW_JOB=1 runs the job of a VM again, without its old error. Nothing starts.
# Usage: tests/lab-files/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2 && exit 1; }

export LAB="$TMP/lab" WOB_COUNT_VMS=0 WOB_FREE_GB=0
export RUN="$LAB/runs/one"
BASE="$LAB/vms/base"
mkdir -p "$TMP/bin" "$TMP/root/tools" "$RUN" "$BASE"
cp -R "$HERE/../../tools/lab" "$TMP/root/tools/"
echo 'find_ovmf() { OVMF_CODE=none; }' >>"$TMP/root/tools/lab/env.sh"

truncate -s 80M "$TMP/disk.raw"
sfdisk -q "$TMP/disk.raw" <<'END'
label: gpt
start=2048, size=102400, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B
size=40960, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7
END
mformat -i "$TMP/disk.raw@@1M" -F -T 102400 ::
mmd -i "$TMP/disk.raw@@1M" ::/EFI
echo TimeOut=5 | mcopy -i "$TMP/disk.raw@@1M" - ::/EFI/freeldr.ini
qemu-img convert -O qcow2 "$TMP/disk.raw" "$BASE/disk.qcow2"
echo mine >"$BASE/build"
chmod a-w "$BASE/disk.qcow2"
truncate -s 64M "$RUN/job.img"
mformat -i "$RUN/job.img@@1M" -F -T 129024 ::
mmd -i "$RUN/job.img@@1M" ::/job ::/out
echo x | mcopy -i "$RUN/job.img@@1M" - ::/job/done

files() { "$TMP/root/tools/lab/files.sh" "$@" 2>"$TMP/error"; }
# holds TEXT ARG...: files.sh prints this text, and no more.
holds() {
    local text
    text="$(files "${@:2}")" || fail "files.sh ${*:2} stopped: $(cat "$TMP/error")"
    [ "$text" = "$1" ] || fail "files.sh ${*:2} gave '$text', not '$1'"
}
# refuses WORDS ARG...: files.sh stops with these words.
refuses() {
    ! files "${@:2}" >/dev/null </dev/null || fail "files.sh ${*:2} did not refuse"
    grep -q -- "$1" "$TMP/error" || fail "files.sh ${*:2} did not say '$1': $(cat "$TMP/error")"
}
put() { files "$@" >/dev/null || fail "files.sh $* stopped: $(cat "$TMP/error")"; }

echo TimeOut=0 >"$TMP/new.ini"
holds TimeOut=5 base boot get EFI/freeldr.ini
grep -q '^freeldr *ini' < <(files base boot ls EFI) || fail "ls does not show the file: $(cat "$TMP/error")"
refuses "is a base VM" base boot put "$TMP/new.ini" EFI/freeldr.ini
BUILD=theirs refuses "is a base VM" base boot put "$TMP/new.ini" EFI/freeldr.ini
BUILD=mine put base boot put "$TMP/new.ini" EFI/freeldr.ini
holds TimeOut=0 base boot get EFI/freeldr.ini
[ "$(stat -c %A "$BASE/disk.qcow2" | tr -dc w)" = "" ] || fail "the disk of the base VM can be changed now"

qemu-img create -q -f qcow2 -b "$BASE/disk.qcow2" -F qcow2 "$RUN/disk.qcow2"
BUILD=mine refuses "runs/one/disk.qcow2 is made from this disk" base boot put "$TMP/new.ini" EFI/freeldr.ini
echo TimeOut=9 | put "$RUN" boot put - EFI/freeldr.ini
files "$RUN" boot get EFI/freeldr.ini "$TMP/saved" && [ "$(cat "$TMP/saved")" = TimeOut=9 ] || fail "the file was not saved"
holds TimeOut=0 base boot get EFI/freeldr.ini
refuses "not found" "$RUN" boot get EFI/nothing
mkdir "$TMP/elsewhere"
for name in disk cut-1; do qemu-img create -q -f qcow2 -b "$RUN/disk.qcow2" -F qcow2 "$TMP/elsewhere/$name.qcow2"; done
put "$TMP/elsewhere" boot put "$TMP/new.ini" EFI/freeldr.ini
qemu-img create -q -f qcow2 -b "$TMP/elsewhere/disk.qcow2" -F qcow2 "$TMP/elsewhere/cut-1.qcow2"
refuses "cut-1.qcow2 is made from this disk" "$TMP/elsewhere" boot put "$TMP/new.ini" EFI/freeldr.ini

mkdir "$TMP/more" && echo text >"$TMP/more/a.txt"
put "$RUN" job put "$TMP/more" job/
holds text "$RUN" job get job/more/a.txt

# A stand-in for a VM that runs: it answers each connection as QEMU does.
python3 -I - "$RUN/qmp.sock" <<'PY' &
import json, socket, sys
server = socket.socket(socket.AF_UNIX)
server.bind(sys.argv[1])
server.listen()
while True:
    talk = server.accept()[0].makefile("rw")
    talk.write('{"QMP": {}}\n')
    talk.flush()
    for line in talk:
        talk.write('{"return": {}}\n')
        talk.flush()
PY
for _ in {1..200}; do
    [ ! -S "$RUN/qmp.sock" ] || break
    sleep 0.05
done
holds text "$RUN" job get job/more/a.txt
for part in job boot; do refuses "runs: stop it first" "$RUN" "$part" put "$TMP/new.ini" new.ini; done
refuses "can only be read when it is off" "$RUN" boot get EFI/freeldr.ini
kill %1

# The stand-in for Windows says whether the job is over, as it finds it.
cat >"$TMP/bin/qemu-system-x86_64" <<'SH'
#!/usr/bin/env bash
if mdir -i "$RUN/job.img@@1M" ::/job/done >/dev/null 2>&1; then echo over; else echo new; fi >"$RUN/found"
SH
chmod +x "$TMP/bin/qemu-system-x86_64"
again() { # again WHAT: what the next start finds
    rm -f "$RUN/qmp.sock"
    ASLEEP=1 PATH="$TMP/bin:$PATH" "$TMP/root/tools/lab/vm.sh" again "$RUN" >"$TMP/log" 2>&1 || fail "again stopped: $(cat "$TMP/log")"
    [ "$(cat "$RUN/found")" = "$1" ] || fail "the job was $(cat "$RUN/found"), not $1"
}
again over
mkdir -p "$RUN/out"
for _ in 1 2; do
    echo "exit-error: from the last time" | tee "$RUN/out/status.txt" >"$RUN/out/error.txt"
    mcopy -s -o -i "$RUN/job.img@@1M" "$RUN/out" ::/
    NEW_JOB=1 again new
    [ ! -e "$RUN/out/error.txt" ] && [ -e "$RUN/out/error-before.txt" ] || fail "the last error is not put aside"
done
echo "PASS: files.sh changes only a disk that nobody else needs, and NEW_JOB=1 runs the job again"
