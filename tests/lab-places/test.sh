#!/usr/bin/env bash
# Checks that tools/lab/place.py never hands out more than 4 places, also when many scripts start at the same moment.
# A small stand-in takes the place of QEMU.
# Usage: tests/lab-places/test.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
cleanup() {
    # shellcheck disable=SC2046  # one word for each job
    kill $(jobs -p) $(cat "$TMP/tpms" 2>/dev/null) 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT
fail() {
    echo "FAIL: $*" >&2; exit 1
}
# until_true COMMAND...: waits up to 10 seconds for it.
until_true() {
    for _ in {1..200}; do
        ! "$@" 2>/dev/null || return 0
        sleep 0.05
    done
    fail "this never came true: $*"
}

export LAB="$TMP/lab" TMPDIR="$TMP"
# The real VMs of this computer, and its disk, don't matter here.
export WOB_COUNT_VMS=0 WOB_FREE_GB=0
LINUX="$LAB/cache/linux-vm-2" BASE="$LAB/vms/base"
mkdir -p "$TMP/bin" "$TMP/root/tools" "$LINUX" "$BASE/tpm" "$TMP/job"
cp -R "$HERE/../../tools/lab" "$TMP/root/tools/"
echo 'find_ovmf() { OVMF_CODE=none; }' >>"$TMP/root/tools/lab/env.sh"
TOOLS="$TMP/root/tools/lab" PLACE="$TMP/root/tools/lab/place.py"

echo "== every start of QEMU asks for a place"
# vm.sh and linux-vm.sh ask when they start.
without="$(cd "$HERE/../.." && grep -rnE --include='*.sh' --include='*.py' 'qemu-system-x86_64"?,? .*-name' tools tests |
    grep -vE '^tools/lab/(vm|linux-vm)\.sh:|place\.py')" || true
[ -z "$without" ] || fail "put tools/lab/place.py in front of: $without"

echo "== no daemon keeps a place"
without="$(cd "$HERE/../.." && grep -rnE --include='*.sh' '^ *\(?(qemu-storage-daemon|swtpm socket)' tools tests |
    grep -v '^tests/lab-')" || true
[ -z "$without" ] || fail "put without_place in front of: $without"

echo "== a fifth command waits, and gets the place of one that was killed"
holders=()
for n in 1 2 3 4; do
    "$PLACE" bash -c 'touch "$0"; exec sleep 60' "$TMP/holds-$n" &
    holders+=($!)
    until_true test -e "$TMP/holds-$n"
done
"$PLACE" touch "$TMP/fifth" 2>"$TMP/fifth.log" &
until_true grep -q '^waiting: 4 VMs' "$TMP/fifth.log"
[ ! -e "$TMP/fifth" ] || fail "a fifth command had a place"
kill -9 "${holders[0]}"
until_true test -e "$TMP/fifth"
until_true grep -q '^a place is free' "$TMP/fifth.log"

echo "== a command that needs 2 places does not start with 1, and a later one does not go before it"
"$PLACE" --vms 2 touch "$TMP/two" 2>"$TMP/two.log" &
until_true grep -q '^waiting' "$TMP/two.log"
[ ! -e "$TMP/two" ] || fail "it started with 1 place"
"$PLACE" touch "$TMP/later" 2>"$TMP/later.log" &
until_true grep -q '^waiting' "$TMP/later.log"
[ ! -e "$TMP/later" ] || fail "a later command went first"
kill "${holders[1]}"
until_true test -e "$TMP/two"
until_true test -e "$TMP/later"
kill "${holders[@]:2}"

echo "== a TPM that stays keeps no place"
touch "$LINUX/base.cpio" "$BASE/os.txt" "$BASE/vars.fd" "$TMP/job/run.ps1"
echo true >"$TMP/linux.sh"
truncate -s 8M "$TMP/disk.raw"
printf 'label: gpt\nstart=2048, size=4096, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n' | sfdisk --quiet "$TMP/disk.raw"
qemu-img convert -O qcow2 "$TMP/disk.raw" "$TMP/disk.qcow2"
qemu-img create -q -f qcow2 "$BASE/disk.qcow2" 1M
mkdir "$TMP/running"
cat >"$TMP/bin/qemu-system-x86_64" <<'SH'
#!/usr/bin/env bash
touch "$RUNNING/$$"
sed 's/.* -vnc \([^ ]*\).*/\1/' <<<"$*" >"$RUNNING.screen"
# Until 4 ran at once, each one waits for the others. After that, one more would still show up.
for _ in {1..100}; do
    [ "$(ls "$RUNNING" | wc -l)" -lt 4 ] || touch "$RUNNING.full"
    [ ! -e "$RUNNING.full" ] || break
    sleep 0.1
done
sleep 0.3
ls "$RUNNING" | wc -l >>"$RUNNING.most"
rm "$RUNNING/$$"
echo EXIT-CODE 0
SH
# As the real one when QEMU never comes: it stays.
cat >"$TMP/bin/swtpm" <<'SH'
#!/usr/bin/env bash
sleep 60 >/dev/null 2>&1 &
echo $! | tee -a "$TPMS" >"$(sed 's/.*--pid file=\([^ ]*\).*/\1/' <<<"$*")"
SH
chmod +x "$TMP/bin/"*
QEMU="$(command -v qemu-system-x86_64)"
export PATH="$TMP/bin:$PATH" RUNNING="$TMP/running" TPMS="$TMP/tpms"
mkdir "$TMP/alone"
touch "$TMP/alone.full"
VNC=90 RUNNING="$TMP/alone" ASLEEP=1 RUN_DIR="$TMP/run-0" "$TOOLS/vm.sh" run base "$TMP/job" >"$TMP/vm-0.log" 2>&1 ||
    fail "$(cat "$TMP/vm-0.log")"
kill -0 "$(cat "$TPMS")" || fail "the stand-in for the TPM did not stay"
timeout 10 "$PLACE" --vms 4 true || fail "a place is lost, although no VM runs"

echo "== VMs that want the same screen port at the same moment all start"
# The real QEMU, with the port that vm.sh gave to the stand-in.
screens=()
for _ in {1..4}; do
    timeout 3 "$QEMU" -machine none -nodefaults -display none -vnc "$(cat "$TMP/alone.screen")" 2>>"$TMP/screens.log" &
    screens+=($!)
done
for screen in "${screens[@]}"; do
    code=0
    wait "$screen" || code=$?
    [ "$code" = 124 ] || fail "QEMU ended by itself: $(cat "$TMP/screens.log")"
done

echo "== 12 VMs that start at the same moment, from vm.sh and linux-vm.sh"
starts=()
for n in {1..6}; do
    ASLEEP=1 RUN_DIR="$TMP/run-$n" "$TOOLS/vm.sh" run base "$TMP/job" >"$TMP/vm-$n.log" 2>&1 &
    starts+=($!)
    "$TOOLS/linux-vm.sh" "$TMP/disk.qcow2" "$TMP/linux.sh" >"$TMP/linux-$n.log" 2>&1 &
    starts+=($!)
done
for start in "${starts[@]}"; do wait "$start" || fail "a VM did not run: $(tail -n 3 "$TMP"/{vm,linux}-*.log)"; done
[ "$(wc -l <"$RUNNING.most")" = 12 ] || fail "not all 12 VMs ran"
most="$(sort -n "$RUNNING.most" | tail -n 1)"
[ "$most" -le 4 ] || fail "$most VMs ran at once"
[ -e "$RUNNING.full" ] || fail "only $most VMs ran at once, and there are 4 places"

echo "== the VMs of a script use the places of that script"
cat >"$TMP/one-by-one.sh" <<'SH'
#!/usr/bin/env bash
for n in 1 2 3; do "$PLACE" true || exit 1; done
SH
cat >"$TMP/two-at-once.sh" <<'SH'
#!/usr/bin/env bash
"$PLACE" bash -c 'touch "$0"; exec sleep 30' "$1.first" &
until [ -e "$1.first" ]; do sleep 0.05; done
rm "$1.first"
"$PLACE" touch "$1"
code=$?
kill $!
exit "$code"
SH
chmod +x "$TMP"/*.sh
export PLACE
# Only 1 place is left, so a second one would wait for ever.
"$PLACE" --vms 3 bash -c 'touch "$0"; exec sleep 60' "$TMP/three" &
holder=$!
until_true test -e "$TMP/three"
timeout 10 "$PLACE" "$TMP/one-by-one.sh" || fail "a script could not start one VM after the other"
timeout 10 "$PLACE" "$PLACE" true || fail "a script that becomes place.py waits for itself"
kill "$holder"
! timeout 25 "$PLACE" "$TMP/two-at-once.sh" "$TMP/second" 2>"$TMP/second.log" || fail "a script had 2 VMs in 1 place"
[ ! -e "$TMP/second" ] || fail "the second VM of a script ran in the place of the first"
grep -q 'place.py --vms 2 SCRIPT' "$TMP/second.log" || fail "the error does not say what to write: $(cat "$TMP/second.log")"
timeout 10 "$PLACE" --vms 2 "$TMP/two-at-once.sh" "$TMP/second" || fail "a script could not use its 2 places"

echo "== a VM without a place is seen, with the script that started it"
mkfifo "$TMP/silent"
bash -c 'exec -a qemu-system-test bash -c "read -rt 60 <>$0" -name lab-test' "$TMP/silent" &
seen() {
    WOB_COUNT_VMS=1 python3 -I - "$TOOLS" $$ <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
import place
sys.exit(not any(int(sys.argv[2]) in line for line in place.running_vms()))
PY
}
until_true seen
python3 -I - "$TOOLS" <<'PY' || fail "it counts wrong"
import sys
sys.path.insert(0, sys.argv[1])
from place import taken
assert taken([10], [[12, 11, 10, 1]]) == 1, "a VM in its place counts once"
assert taken([10, 10], [[11, 10, 1]]) == 2, "a place counts while its VM is off"
assert taken([10], [[10], [10], [7, 1]]) == 3, "other VMs, and more than the places, count too"
PY
mkdir "$TMP/locks"
python3 -I - "$TOOLS" "$TMP/locks" <<'PY' || fail "it does not look at the real VMs"
import subprocess, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import place
def room(others):
    place.running_vms = lambda: [[1]] * others
    return place.take(locks, 1)
locks = Path(sys.argv[2])
assert not room(4), "4 VMs without a place leave no room"
gone = subprocess.Popen(["true"])
gone.wait()
(locks / "lane-1").write_text(str(gone.pid))
held = place.lock(locks / "lane-1")
assert not room(4)
assert room(3), "a VM that outlives its script counts once"
PY

echo "== the disks"
says() { # says WORDS COMMAND...: it fails with these words
    ! "${@:2}" >"$TMP/disk.log" 2>&1 || fail "it started, and should say '$1'"
    grep -q "$1" "$TMP/disk.log" || fail "it did not say '$1': $(cat "$TMP/disk.log")"
}
says "a run needs 9999999 GB" env WOB_FREE_GB=9999999 "$PLACE" true
echo "0" >"$LAB/disk-limit"
truncate -s 0 "$LAB/file" && head -c 3M /dev/zero >"$LAB/file"
says "over the limit of 0 GB" "$PLACE" true
echo "100 $TMP/nowhere" >"$LAB/disk-limit"
says "names the folder $TMP/nowhere" "$PLACE" true
rm "$LAB/disk-limit"

echo "== the command starts as if nothing was in between"
[ "$("$PLACE" bash -c 'trap -p')" = "" ] || fail "the command ignores a signal: $("$PLACE" bash -c 'trap -p')"
code=0
"$PLACE" bash -c 'exit 7' || code=$?
[ "$code" = 7 ] || fail "the exit code was $code, not 7"
code=0
"$PLACE" no-such-command 2>"$TMP/said" || code=$?
[ "$code" = 127 ] || fail "the exit code was $code, not 127"
grep -q "can't start no-such-command" "$TMP/said" || fail "it did not say what is missing: $(cat "$TMP/said")"
[ "$("$PLACE" --vms 2 -- echo -- -n)" = "-- -n" ] || fail "it does not take -- in front of the command"

echo "== Ctrl+C ends it without a word, also while it waits"
"$PLACE" --vms 4 bash -c 'touch "$0"; exec sleep 60' "$TMP/four" &
holder=$!
until_true test -e "$TMP/four"
python3 -I - "$PLACE" <<'PY' || fail "Ctrl+C does not end it well"
import signal, subprocess, sys
signal.signal(signal.SIGINT, signal.SIG_DFL)  # a test in the background ignores it
waits = subprocess.Popen([sys.argv[1], "true"], stderr=subprocess.PIPE, text=True)
assert waits.stderr.readline().startswith("waiting"), "it did not wait"
waits.send_signal(signal.SIGINT)
said = waits.communicate(timeout=10)[1]
assert waits.returncode == -signal.SIGINT and not said, (waits.returncode, said)
PY
kill "$holder"

echo "== a lock file of somebody else"
mkdir -p "$TMP/other/locks/queue"
says "can't write $TMP/other/locks/queue" env LAB="$TMP/other" "$PLACE" true
echo "PASS: at most 4 VMs run at once"
