#!/usr/bin/env bash
# Unplug test: the Linux disk of tests/linux-disks leaves and comes back while Windows runs: with a file on it that
# is closed while the disk is away, with one that stays open, and with nothing open. Windows must not crash, also not
# when it shuts down, must show the drive again each time, and must leave the disk as it was.
# Usage: tests/unplug/test.sh VM [HOW]
#   offline (the default): Windows takes the disk offline and back online, so its partitions leave and come back.
#   usb, nvme: QEMU pulls a USB disk, or a disk in a hot-plug slot. Windows counts both as hot-plug disks.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
VM="${1:?usage: test.sh VM [BUS]}"
BUS="${2:-offline}"
RUN="${RUN_DIR:-$LAB/runs/$(date +%Y%m%d-%H%M%S)-$VM-unplug-$BUS}"
mkdir -p "$RUN"
TMP="$(mktemp -d -p "$RUN")"
# The VM must not outlive the test, nor use the disk after it is gone.
trap 'python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" quit 2>/dev/null || true; rm -rf "$TMP" "$RUN/vm/disk.qcow2"' EXIT
disk="$TMP/linux.raw"
qmp() { python3 -I "$ROOT/tools/lab/qmp.py" "$RUN/vm/qmp.sock" cmd "$@"; }

echo "[1/3] Making the Linux disk"
"$ROOT/tests/linux-disks/make-disk.sh" "$disk" "$RUN/linux.log"
before="$(sha256sum <"$disk")"

case "$BUS" in
    offline)
        slot="-device ide-hd,drive=ld,bus=ide.2"
        device=""
        ;;
    nvme)
        slot="-global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -device pcie-root-port,id=hp,chassis=9"
        device='{"driver": "nvme", "id": "linux", "drive": "ld", "serial": "linux", "bus": "hp"}'
        ;;
    usb)
        slot=""
        device='{"driver": "usb-storage", "id": "linux", "drive": "ld"}'
        ;;
    *) die "HOW is offline, nvme or usb" ;;
esac
plug() { qmp device_add "$device" >/dev/null || echo "plug: the disk was still there" >>"$RUN/host.txt"; }
# A disk in a hot-plug slot only goes once Windows lets it go. Windows can refuse, and the test goes on to see why.
unplug() {
    qmp device_del '{"id": "linux"}' >/dev/null
    for _ in $(seq 60); do
        qmp qom-get '{"path": "/machine/peripheral/linux", "property": "type"}' >/dev/null 2>&1 || return 0
        sleep 1
    done
    echo "unplug: Windows did not let the disk go in 60 s" >>"$RUN/host.txt"
}
# step NAME: waits until Windows says NAME on its serial port.
step() {
    for _ in $(seq 900); do
        ! tr -d '\r' <"$RUN/vm/serial.log" 2>/dev/null | grep -aq "^STEP $1\$" || return 0
        kill -0 "$vm" 2>/dev/null || die "FAIL: the VM stopped before step $1, see $RUN/vm.log"
        sleep 1
    done
    die "FAIL: Windows never reached step $1"
}

echo "[2/3] Running Windows, and taking the disk away three times"
mkdir -p "$RUN/job"
cp "$HERE/job/run.ps1" "$RUN/job/"
echo "$BUS" >"$RUN/job/how.txt"
QEMU_ARGS="$slot -blockdev driver=raw,node-name=ld,file.driver=file,file.filename=$disk" RUN_DIR="$RUN/vm" \
    "$ROOT/tools/lab/vm.sh" run "$VM" "$RUN/job" >"$RUN/vm.log" 2>&1 &
vm=$!
for _ in $(seq 60); do
    [ -S "$RUN/vm/qmp.sock" ] && break
    sleep 1
done
if [ -n "$device" ]; then
    plug
    for round in mapped open closed; do
        step "unplug-$round"
        unplug
        step "plug-$round"
        plug
    done
fi
wait "$vm" || die "FAIL: the job in Windows, see $RUN/vm.log and $RUN/vm/out"

echo "[3/3] Checking"
[ "$before" = "$(sha256sum <"$disk")" ] || die "FAIL: Windows changed the Linux disk"
tr -d '\r' <"$RUN/vm/out/results.txt" >"$RUN/found.txt"
diff "$HERE/expected-$BUS.txt" "$RUN/found.txt" || die "FAIL: < is what was expected, > is what Windows saw"
echo "PASS: the Linux disk left and came back three times, and stayed as it was"
